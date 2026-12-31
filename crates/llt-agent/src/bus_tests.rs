mod triggers;

use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, PipeReader, Read},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::channel,
    },
    time::{Duration, Instant},
};

use futures_util::{
    StreamExt,
    future::{Either, pending, select},
};
use llt_core::Sysfs;
use serde_json::{Value, json};
use tempfile::TempDir;
use zbus::{
    Connection, OwnedFd, OwnedObjectPath, OwnedVariant, connection, fdo, interface,
    object_server::SignalEmitter,
};

use crate::{
    engine::Message,
    host::Laptop,
    macros::{Helper, Macros},
    rfkill::Rfkill,
    serve, service,
    session::DesktopSession,
    sound::Tools,
    watch::Watch,
};

mod desktop;

const BUS_CONFIG: &str = r#"<busconfig>
<type>session</type>
<listen>unix:dir=FOLDER</listen>
<policy context="default">
<allow send_destination="*" eavesdrop="true"/>
<allow eavesdrop="true"/>
<allow own="*"/>
</policy>
</busconfig>"#;
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
const PROFILE: &str = "sys/firmware/acpi/platform_profile";
const TOOLKIT_PATH: &str = "/io/github/LinuxLegionToolkit";
const LOGIN_PATH: &str = "/org/freedesktop/login1";
const USER_PATH: &str = "/org/freedesktop/login1/user/self";
const SESSION_PATH: &str = "/org/freedesktop/login1/session/_32";
const GAMES_PATH: &str = "/com/feralinteractive/GameMode";

type Calls = Arc<Mutex<Vec<String>>>;

pub(crate) struct Bus {
    daemon: Child,
    address: String,
}

impl Bus {
    pub(crate) fn start(folder: &TempDir) -> Self {
        let config = folder.path().join("bus.conf");
        let text = BUS_CONFIG.replace("FOLDER", folder.path().to_str().unwrap());
        fs::write(&config, text).unwrap();
        let mut daemon = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Self {
            daemon,
            address: address.trim().to_owned(),
        }
    }

    pub(crate) async fn connect(&self) -> Connection {
        connection::Builder::address(self.address.as_str())
            .method_timeout(ANSWER_TIMEOUT)
            .build()
            .await
            .unwrap()
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

struct FakeToolkit {
    calls: Calls,
    preset: &'static str,
    profile: PathBuf,
}

impl FakeToolkit {
    fn note(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }
}

#[interface(name = "io.github.LinuxLegionToolkit1")]
impl FakeToolkit {
    #[zbus(signal)]
    async fn power_mode_changed(emitter: &SignalEmitter<'_>, mode: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn preset_changed(emitter: &SignalEmitter<'_>, name: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn special_key_pressed(emitter: &SignalEmitter<'_>, key: &str) -> zbus::Result<()>;

    fn set_feature(&self, name: &str, value: &str) -> fdo::Result<()> {
        self.note(format!("{name}={value}"));
        let kernel = match value {
            "quiet" => "low-power",
            "performance" => "performance",
            _ => {
                return Err(fdo::Error::NotSupported(
                    "Power Mode was not changed. Needs the power adapter.".into(),
                ));
            }
        };
        fs::write(&self.profile, kernel).unwrap();
        Ok(())
    }

    fn get_custom_mode(&self) -> String {
        json!({
            "on": false, "blocked": null, "active": self.preset,
            "presets": [{ "name": "Default", "limits": {} }],
            "limits": []
        })
        .to_string()
    }

    fn cycle_preset(&self) -> String {
        self.note("cycle".into());
        json!({
            "on": true, "blocked": null, "active": "Silent",
            "presets": [
                { "name": "Default", "limits": {} },
                { "name": "Silent", "limits": {} }
            ],
            "limits": []
        })
        .to_string()
    }

    fn apply_preset(&self, name: &str) -> String {
        self.note(format!("preset {name}"));
        String::new()
    }

    fn set_brightness(&self, level: i32) -> String {
        self.note(format!("brightness {level}"));
        String::new()
    }

    fn set_profile(&self, profile: i32) -> String {
        self.note(format!("profile {profile}"));
        String::new()
    }

    fn set_effects(&self, profile: i32, effects: &str) -> String {
        self.note(format!("effects {profile} {effects}"));
        String::new()
    }

    fn set_logo(&self, on: bool) -> String {
        self.note(format!("logo {on}"));
        String::new()
    }

    fn select_rgb_preset(&self, preset: i32) -> String {
        self.note(format!("rgb preset {preset}"));
        String::new()
    }
}

struct FakeLogin {
    locks: Arc<AtomicU32>,
    lock_end: Arc<Mutex<Option<PipeReader>>>,
}

#[interface(name = "org.freedesktop.login1.Manager")]
impl FakeLogin {
    #[zbus(property)]
    fn lid_closed(&self) -> bool {
        false
    }

    fn inhibit(&self, what: &str, _who: &str, _why: &str, mode: &str) -> OwnedFd {
        assert_eq!((what, mode), ("sleep", "delay"));
        self.locks.fetch_add(1, Ordering::Relaxed);
        let (reader, writer) = std::io::pipe().unwrap();
        *self.lock_end.lock().unwrap() = Some(reader);
        std::os::fd::OwnedFd::from(writer).into()
    }

    #[zbus(signal)]
    async fn prepare_for_sleep(emitter: &SignalEmitter<'_>, start: bool) -> zbus::Result<()>;
}

struct FakeUser;

#[interface(name = "org.freedesktop.login1.User")]
impl FakeUser {
    #[zbus(property)]
    fn display(&self) -> (String, OwnedObjectPath) {
        ("2".into(), SESSION_PATH.try_into().unwrap())
    }
}

pub(crate) struct FakeSession {
    pub(crate) locked: bool,
    pub(crate) active: bool,
}

#[interface(name = "org.freedesktop.login1.Session")]
impl FakeSession {
    #[zbus(property)]
    fn locked_hint(&self) -> bool {
        self.locked
    }

    #[zbus(property)]
    fn active(&self) -> bool {
        self.active
    }
}

struct FakeGames {
    clients: i32,
    hangs: bool,
}

#[interface(name = "com.feralinteractive.GameMode")]
impl FakeGames {
    #[zbus(property)]
    async fn client_count(&self) -> i32 {
        if self.hangs {
            pending::<()>().await;
        }
        self.clients
    }

    #[zbus(signal)]
    async fn game_registered(emitter: &SignalEmitter<'_>, pid: i32, path: &str)
    -> zbus::Result<()>;
}

struct FakeNotifications(Calls);

#[interface(name = "org.freedesktop.Notifications")]
impl FakeNotifications {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        _app: &str,
        _replaces: u32,
        _icon: &str,
        _summary: &str,
        body: &str,
        _actions: Vec<String>,
        _hints: HashMap<String, OwnedVariant>,
        _timeout: i32,
    ) -> u32 {
        self.0.lock().unwrap().push(format!("note {body}"));
        1
    }
}

struct FakeSystemd(Calls);

type Properties = Vec<(String, OwnedVariant)>;
type Commands = Vec<(String, Vec<String>, Vec<String>)>;

#[interface(name = "org.freedesktop.systemd1.Manager")]
impl FakeSystemd {
    fn start_transient_unit(
        &self,
        _name: &str,
        _mode: &str,
        properties: Properties,
        _auxiliary: Vec<(String, Properties)>,
    ) -> OwnedObjectPath {
        let (_, command) = properties
            .into_iter()
            .find(|(name, _)| name == "ExecStartEx")
            .unwrap();
        let commands = Commands::try_from(command).unwrap();
        let (file, argv, flags) = &commands[0];
        assert_eq!(file, &argv[0]);
        let call = format!("start {argv:?} {flags:?}");
        self.0.lock().unwrap().push(call);
        "/job/1".try_into().unwrap()
    }
}

#[zbus::proxy(
    interface = "io.github.LinuxLegionToolkit.Agent1",
    default_service = "io.github.LinuxLegionToolkit.Agent",
    default_path = "/io/github/LinuxLegionToolkit/Agent"
)]
trait Agent {
    fn get_rules(&self) -> zbus::Result<String>;
    fn save_rules(&self, rules: &str) -> zbus::Result<String>;
    fn run_rule(&self, name: &str) -> zbus::Result<u64>;
    fn get_warnings(&self) -> zbus::Result<String>;
    fn check_rule(&self, rule: &str) -> zbus::Result<String>;
    fn get_catalog(&self) -> zbus::Result<String>;
    fn get_runs(&self) -> zbus::Result<String>;
    fn get_display(&self) -> zbus::Result<String>;
    fn set_display(&self, name: &str, value: &str) -> zbus::Result<()>;
    fn turn_off_displays(&self) -> zbus::Result<()>;
    #[zbus(signal)]
    fn run_changed(&self, run: String) -> zbus::Result<()>;
}

pub(crate) struct World {
    pub(crate) folder: TempDir,
    calls: Calls,
    locks: Arc<AtomicU32>,
    lock_end: Arc<Mutex<Option<PipeReader>>>,
    fakes: Connection,
    pub(crate) client: Connection,
    pub(crate) bus: Bus,
}

impl World {
    pub(crate) async fn new() -> Self {
        let folder = TempDir::new().unwrap();
        for (path, text) in [
            (PROFILE, "balanced"),
            (
                "sys/firmware/acpi/platform_profile_choices",
                "low-power balanced performance",
            ),
            ("sys/class/power_supply/ADP0/type", "Mains"),
            ("sys/class/power_supply/ADP0/online", "1"),
        ] {
            let path = folder.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fs::create_dir(folder.path().join("proc")).unwrap();
        let bus = Bus::start(&folder);
        let calls = Calls::default();
        let (locks, lock_end) = (Arc::default(), Arc::default());
        let fakes = bus.connect().await;
        let server = fakes.object_server();
        let toolkit = FakeToolkit {
            calls: Arc::clone(&calls),
            preset: "Default",
            profile: folder.path().join(PROFILE),
        };
        let login = FakeLogin {
            locks: Arc::clone(&locks),
            lock_end: Arc::clone(&lock_end),
        };
        let session = FakeSession {
            locked: false,
            active: true,
        };
        let games = FakeGames {
            clients: 0,
            hangs: false,
        };
        let notifications = FakeNotifications(Arc::clone(&calls));
        let systemd = FakeSystemd(Arc::clone(&calls));
        let desktop = "/org/freedesktop/Notifications";
        server.at(TOOLKIT_PATH, toolkit).await.unwrap();
        server.at(LOGIN_PATH, login).await.unwrap();
        server.at(USER_PATH, FakeUser).await.unwrap();
        server.at(SESSION_PATH, session).await.unwrap();
        server.at(GAMES_PATH, games).await.unwrap();
        server.at(desktop, notifications).await.unwrap();
        server
            .at("/org/freedesktop/systemd1", systemd)
            .await
            .unwrap();
        for name in [
            "io.github.LinuxLegionToolkit",
            "org.freedesktop.login1",
            "com.feralinteractive.GameMode",
            "org.freedesktop.Notifications",
            "org.freedesktop.systemd1",
        ] {
            fakes.request_name(name).await.unwrap();
        }
        let client = bus.connect().await;
        Self {
            folder,
            calls,
            locks,
            lock_end,
            fakes,
            client,
            bus,
        }
    }

    fn write_rules(&self, text: &str, mode: u32) {
        fs::create_dir_all(self.file().parent().unwrap()).unwrap();
        fs::write(self.file(), text).unwrap();
        fs::set_permissions(self.file(), fs::Permissions::from_mode(mode)).unwrap();
    }

    fn file(&self) -> PathBuf {
        self.folder.path().join("config/automation.json")
    }

    fn tool(&self, name: &str) -> PathBuf {
        self.folder.path().join("bin").join(name)
    }

    fn stand_in(&self, name: &str) -> Option<PathBuf> {
        Some(self.tool(name)).filter(|tool| tool.exists())
    }

    async fn laptop(&self) -> Arc<Laptop> {
        let session = self.bus.connect().await;
        Arc::new(Laptop {
            sys: Sysfs::new(self.folder.path().join("sys")),
            proc: self.folder.path().join("proc"),
            toolkit: self.bus.connect().await,
            system: self.bus.connect().await,
            session: session.clone(),
            desktop: DesktopSession {
                wayland: None,
                x11: None,
                niri: None,
                bus: session.clone(),
                sys: Sysfs::new(self.folder.path().join("sys")),
                kscreen: self.stand_in("kscreen-doctor"),
            },
            sound_tools: Tools::find(|name| self.stand_in(name)),
            sounds: Default::default(),
            rfkill: Rfkill {
                sys: Sysfs::new(self.folder.path().join("sys")),
                device: self.folder.path().join("rfkill"),
            },
            before_airplane_mode: Default::default(),
            in_foreground: AtomicBool::new(true),
            sleep_lock: Mutex::default(),
            macros: Macros::start(
                self.folder.path().join("config/macros.json"),
                Helper::quick(self.bus.connect().await),
                session,
            )
            .unwrap(),
        })
    }

    pub(crate) async fn agent(&self) -> Watch {
        let laptop = self.laptop().await;
        let session = laptop.session.clone();
        serve(&session, laptop, self.file(), true).await.unwrap()
    }

    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }

    pub(crate) async fn change_session(&self, change: impl FnOnce(&mut FakeSession)) {
        let session = self
            .fakes
            .object_server()
            .interface::<_, FakeSession>(SESSION_PATH)
            .await
            .unwrap();
        let mut fake = session.get_mut().await;
        change(&mut fake);
        let emitter = session.signal_emitter();
        fake.locked_hint_changed(emitter).await.unwrap();
        fake.active_changed(emitter).await.unwrap();
    }

    async fn choose_preset(&self, name: &'static str) {
        let toolkit = self
            .fakes
            .object_server()
            .interface::<_, FakeToolkit>(TOOLKIT_PATH)
            .await
            .unwrap();
        toolkit.get_mut().await.preset = name;
        toolkit.preset_changed(name).await.unwrap();
    }

    async fn change_games(&self, change: impl FnOnce(&mut FakeGames)) {
        let games = self
            .fakes
            .object_server()
            .interface::<_, FakeGames>(GAMES_PATH)
            .await
            .unwrap();
        change(&mut *games.get_mut().await);
        games.game_registered(7, "/game").await.unwrap();
    }

    pub(crate) async fn run_steps(&self, steps: Value) -> Value {
        let agent = AgentProxy::new(&self.client).await.unwrap();
        let mut runs = agent.receive_run_changed().await.unwrap();
        let text = rules(json!([{ "name": "Steps", "steps": steps }]));
        agent.save_rules(&text).await.unwrap();
        agent.run_rule("Steps").await.unwrap();
        finished(&mut runs, "Steps").await
    }

    pub(crate) async fn run_before_sleep(&self, steps: Value) -> Value {
        let agent = AgentProxy::new(&self.client).await.unwrap();
        let mut runs = agent.receive_run_changed().await.unwrap();
        let rule = json!({ "name": "Night", "triggers": [{ "type": "sleep" }], "steps": steps });
        agent.save_rules(&rules(json!([rule]))).await.unwrap();
        agent.get_runs().await.unwrap();
        self.sleep(true).await;
        finished(&mut runs, "Night").await
    }

    pub(crate) async fn sleep(&self, start: bool) {
        let emitter = SignalEmitter::new(&self.fakes, LOGIN_PATH).unwrap();
        emitter.prepare_for_sleep(start).await.unwrap();
    }
}

pub(crate) async fn alongside(watch: Watch, test: impl Future<Output = ()>) {
    let forward = Box::pin(watch.forward());
    match select(forward, Box::pin(test)).await {
        Either::Left(_) => panic!("the watchers ended early"),
        Either::Right(_) => {}
    }
}

async fn finished(runs: &mut RunChangedStream, rule: &str) -> Value {
    while let Some(signal) = runs.next().await {
        let run: Value = serde_json::from_str(signal.args().unwrap().run()).unwrap();
        if run["rule"] == rule && run["state"] != "running" {
            return run;
        }
    }
    panic!("the signals ended");
}

pub(crate) fn parsed(text: zbus::Result<String>) -> Value {
    serde_json::from_str(&text.unwrap()).unwrap()
}

fn rules(rules: Value) -> String {
    json!({ "version": 1, "rules": rules }).to_string()
}

#[test]
fn rules_are_saved_run_and_reported() {
    zbus::block_on(async {
        let world = World::new().await;
        let watch = world.agent().await;
        let test = async {
            let agent = AgentProxy::new(&world.client).await.unwrap();
            let empty = parsed(agent.get_rules().await);
            assert_eq!(empty, json!({ "version": 1, "enabled": true, "rules": [] }));
            let mut runs = agent.receive_run_changed().await.unwrap();
            let text = rules(json!([{
                "name": "Everything",
                "steps": [
                    { "type": "power-mode", "value": "quiet" },
                    { "type": "power-mode", "value": "quiet" },
                    { "type": "power-mode", "value": "extreme" },
                    { "type": "custom-preset", "preset": "Default" },
                    { "type": "keyboard-brightness", "level": 3 },
                    { "type": "lighting-profile", "profile": 2 },
                    { "type": "notification", "text": "<hi>" },
                    { "type": "program", "command": ["true", "a b", "$HOME;ls"] }
                ]
            }]));
            let warnings = agent.save_rules(&text).await.unwrap();
            assert!(warnings.contains("Power Mode: Extreme is not available on this laptop."));
            assert!(warnings.contains("No compatible keyboards found."));
            assert!(world.file().exists());

            let id = agent.run_rule("Everything").await.unwrap();
            let run = finished(&mut runs, "Everything").await;
            assert_eq!((&run["id"], &run["state"]), (&json!(id), &json!("failed")));
            assert_eq!(
                run["steps"][2]["error"],
                "Power Mode was not changed. Needs the power adapter."
            );
            let calls = world.calls();
            assert_eq!(
                calls[..6],
                [
                    "power-mode=quiet",
                    "power-mode=extreme",
                    "preset Default",
                    "brightness 3",
                    "profile 2",
                    "note &lt;hi&gt;"
                ]
            );
            assert!(calls[6].starts_with("start [\"/"));
            assert!(calls[6].ends_with("true\", \"a b\", \"$HOME;ls\"] [\"no-env-expand\"]"));
            assert_eq!(parsed(agent.get_runs().await)[0], run);
        };
        alongside(watch, test).await;
    });
}

#[test]
fn wrong_rules_change_nothing_and_say_why() {
    zbus::block_on(async {
        let world = World::new().await;
        let watch = world.agent().await;
        let test = async {
            let agent = AgentProxy::new(&world.client).await.unwrap();
            let bad = rules(json!([{ "name": "Loud", "steps": [{ "type": "bang" }] }]));
            let place = "Action \"Loud\", step 1: \"bang\" is not a known type.";
            let problem = agent.save_rules(&bad).await.unwrap_err().to_string();
            assert!(problem.contains(place), "{problem}");
            assert!(!world.file().exists());
            let missing = agent.run_rule("Loud").await.unwrap_err().to_string();
            assert!(missing.contains("There is no action \"Loud\"."));
            assert!(world.calls().is_empty());
        };
        alongside(watch, test).await;
    });
}

#[test]
fn the_catalog_describes_this_laptop() {
    zbus::block_on(async {
        let world = World::new().await;
        let watch = world.agent().await;
        let test = async {
            let agent = AgentProxy::new(&world.client).await.unwrap();
            let catalog = parsed(agent.get_catalog().await);
            let find = |list: &str, kind: &str| {
                let entries = catalog[list].as_array().unwrap();
                entries.iter().find(|e| e["type"] == kind).cloned()
            };
            let mode = find("steps", "power-mode").unwrap();
            assert_eq!(mode["label"], "Power Mode");
            assert_eq!(mode["fields"][0]["choices"].as_array().unwrap().len(), 3);
            assert_eq!(mode["fields"][0]["choices"][0]["label"], "Quiet");
            let preset = find("steps", "custom-preset").unwrap();
            assert_eq!(preset["fields"][0]["choices"][0]["value"], "Default");
            let lighting = find("steps", "keyboard-brightness").unwrap();
            assert_eq!(lighting["unavailable"], "No compatible keyboards found.");
            assert!(find("steps", "battery").unwrap()["unavailable"].is_string());
            assert!(find("triggers", "battery-below").unwrap()["unavailable"].is_string());
            assert_eq!(
                find("triggers", "startup").unwrap()["unavailable"],
                json!(null)
            );
        };
        alongside(watch, test).await;
    });
}

#[test]
fn signals_of_the_laptop_and_the_desktop_fire_rules() {
    zbus::block_on(async {
        let world = World::new().await;
        let watch = world.agent().await;
        let test = async {
            let agent = AgentProxy::new(&world.client).await.unwrap();
            let mut runs = agent.receive_run_changed().await.unwrap();
            let rule = |name: &str, trigger: Value, step: Value| json!({ "name": name, "triggers": [trigger], "steps": [step] });
            let on = |kind: &str| json!({ "type": kind });
            let note = || json!({ "type": "notification", "text": "x" });
            let quiet = json!({ "type": "power-mode", "mode": "quiet" });
            let fast = json!({ "type": "power-mode", "value": "performance" });
            let text = rules(json!([
                rule("lock", on("screen-locked"), note()),
                rule("mode", quiet, note()),
                rule("game", on("game-running"), note()),
                rule("sleep", on("sleep"), note()),
                rule("resume", on("resume"), fast)
            ]));
            agent.save_rules(&text).await.unwrap();

            world.change_session(|session| session.locked = true).await;
            assert_eq!(finished(&mut runs, "lock").await["state"], "done");

            fs::write(world.folder.path().join(PROFILE), "low-power").unwrap();
            SignalEmitter::new(&world.fakes, TOOLKIT_PATH)
                .unwrap()
                .power_mode_changed("quiet")
                .await
                .unwrap();
            assert_eq!(finished(&mut runs, "mode").await["cause"], "power-mode");

            world.change_games(|games| games.clients = 1).await;
            assert_eq!(finished(&mut runs, "game").await["state"], "done");

            assert_eq!(world.locks.load(Ordering::Relaxed), 1);
            world.sleep(true).await;
            assert_eq!(finished(&mut runs, "sleep").await["state"], "done");
            let mut end = world.lock_end.lock().unwrap().take().unwrap();
            let released = blocking::unblock(move || end.read_to_end(&mut Vec::new()).is_ok());
            assert!(released.await);

            world.change_session(|session| session.active = false).await;
            world.calls();
            world.sleep(false).await;
            let run = finished(&mut runs, "resume").await;
            assert_eq!(
                run["steps"][0]["error"],
                "Nothing was changed. Another user is using the laptop."
            );
            assert!(world.calls().is_empty());
            assert_eq!(world.locks.load(Ordering::Relaxed), 2);
        };
        alongside(watch, test).await;
    });
}

#[test]
fn a_hanging_gamemode_does_not_hold_up_other_rules() {
    zbus::block_on(async {
        let world = World::new().await;
        let watch = world.agent().await;
        let test = async {
            let agent = AgentProxy::new(&world.client).await.unwrap();
            let mut runs = agent.receive_run_changed().await.unwrap();
            let text = rules(json!([{
                "name": "lock",
                "triggers": [{ "type": "screen-locked" }],
                "steps": [{ "type": "notification", "text": "x" }]
            }]));
            agent.save_rules(&text).await.unwrap();
            world.change_games(|games| games.hangs = true).await;
            let start = Instant::now();
            world.change_session(|session| session.locked = true).await;
            finished(&mut runs, "lock").await;
            assert!(start.elapsed() < ANSWER_TIMEOUT / 2);
        };
        alongside(watch, test).await;
    });
}

#[test]
fn a_broken_file_is_reported_and_set_aside_by_the_next_save() {
    zbus::block_on(async {
        let world = World::new().await;
        world.write_rules("{", 0o600);
        let watch = world.agent().await;
        let test = async {
            let agent = AgentProxy::new(&world.client).await.unwrap();
            let problem = agent.get_rules().await.unwrap_err().to_string();
            assert!(problem.contains("not valid JSON"), "{problem}");
            agent.save_rules(&rules(json!([]))).await.unwrap();
            assert!(agent.get_rules().await.is_ok());
            assert!(world.file().with_extension("broken.json").exists());
        };
        alongside(watch, test).await;
    });
}

#[test]
fn a_repaired_file_is_used_again_and_not_replaced() {
    zbus::block_on(async {
        let world = World::new().await;
        let mine = rules(json!([{ "name": "Mine", "steps": [{ "type": "delay", "seconds": 1 }] }]));
        world.write_rules(&mine, 0o666);
        let watch = world.agent().await;
        let test = async {
            let agent = AgentProxy::new(&world.client).await.unwrap();
            let problem = agent.get_rules().await.unwrap_err().to_string();
            assert!(problem.contains("others may write"), "{problem}");
            fs::set_permissions(world.file(), fs::Permissions::from_mode(0o600)).unwrap();
            assert!(agent.save_rules(&rules(json!([]))).await.is_err());
            assert_eq!(fs::read_to_string(world.file()).unwrap(), mine);
            let found = parsed(agent.get_rules().await);
            assert_eq!(found["rules"][0]["name"], "Mine");
        };
        alongside(watch, test).await;
    });
}

#[test]
fn saved_rules_are_known_before_anyone_can_replace_them() {
    zbus::block_on(async {
        let world = World::new().await;
        let mine = rules(json!([{ "name": "Mine", "steps": [{ "type": "delay", "seconds": 1 }] }]));
        world.write_rules(&mine, 0o600);
        let (sender, receiver) = channel();
        let laptop = world.laptop().await;
        service::Agent::new(laptop, world.file(), sender, Arc::default(), Arc::default()).unwrap();
        let Message::Rules(program) = receiver.try_recv().unwrap() else {
            panic!("the rules must come first");
        };
        assert_eq!(program.rules[0].name, "Mine");
    });
}

#[test]
fn startup_runs_once_per_login() {
    let folder = TempDir::new().unwrap();
    let runtime = Some(folder.path().as_os_str());
    assert!(crate::is_first_start(runtime, "2"));
    assert!(!crate::is_first_start(runtime, "2"));
    assert!(crate::is_first_start(runtime, "5"));
    assert!(!crate::is_first_start(runtime, ""));
    assert!(!crate::is_first_start(runtime, "5"));
    assert!(crate::is_first_start(None, "2"));
}

#[test]
fn lighting_steps_reach_the_service_for_every_kind_of_keyboard() {
    zbus::block_on(async {
        let world = World::new().await;
        let watch = world.agent().await;
        let folder = TempDir::new().unwrap();
        let file = folder.path().join("effects.json");
        fs::write(&file, "[1]").unwrap();
        let import =
            |file: &str| json!({ "type": "import-lighting-profile", "profile": 6, "file": file });
        let test = async {
            let agent = AgentProxy::new(&world.client).await.unwrap();
            let mut runs = agent.receive_run_changed().await.unwrap();
            let text = rules(json!([{
                "name": "Lights",
                "steps": [
                    { "type": "rgb-keyboard-preset", "preset": "3" },
                    { "type": "rgb-keyboard-preset", "preset": "off" },
                    { "type": "white-keyboard-backlight", "value": "low" },
                    { "type": "panel-logo-backlight", "value": "on" },
                    import(file.to_str().unwrap()),
                    import("/nonexistent.json")
                ]
            }]));
            let warnings = agent.save_rules(&text).await.unwrap();
            assert_eq!(warnings.matches("Keyboard backlight: ").count(), 3);
            agent.run_rule("Lights").await.unwrap();
            let run = finished(&mut runs, "Lights").await;
            assert_eq!(
                run["steps"][5]["error"],
                "The lighting file \"/nonexistent.json\" was not found."
            );
            assert!(warnings.contains("This laptop has no light on the lid."));
            assert_eq!(
                world.calls(),
                [
                    "rgb preset 3",
                    "rgb preset 0",
                    "white-keyboard-backlight=low",
                    "logo true",
                    "effects 6 [1]"
                ]
            );
            let bad = json!([{ "name": "Bad", "steps": [{ "type": "rgb-keyboard-preset", "preset": "5" }] }]);
            assert!(agent.save_rules(&rules(bad)).await.is_err());
        };
        alongside(watch, test).await;
    });
}

#[test]
fn warnings_come_with_loaded_rules_and_with_a_draft() {
    zbus::block_on(async {
        let world = World::new().await;
        let night = json!({
            "name": "Night", "run_on_startup": true,
            "triggers": [{ "type": "charger-connected" }, { "type": "charger-disconnected" }],
            "steps": [{ "type": "wifi", "value": "off" }]
        });
        world.write_rules(&rules(json!([night])), 0o600);
        let watch = world.agent().await;
        let test = async {
            let agent = AgentProxy::new(&world.client).await.unwrap();
            let loaded = parsed(agent.get_warnings().await);
            let messages: Vec<_> = loaded.as_array().unwrap().iter().collect();
            assert_eq!(messages.len(), 3);
            assert!(messages.iter().all(|warning| warning["rule"] == "Night"));
            assert_eq!(
                messages[1]["message"],
                "For safety, this step is skipped on startup: Wi-Fi: Off."
            );

            let mut draft = night;
            draft["name"] = json!("");
            draft["steps"] = json!([{ "type": "notification", "text": "" }]);
            let found = parsed(agent.check_rule(&draft.to_string()).await);
            assert_eq!(found.as_array().unwrap().len(), 1);
            assert_eq!(found[0]["notes"][0]["part"], "match");
            assert!(agent.check_rule("[]").await.is_err());
            let saved = parsed(agent.get_rules().await);
            assert_eq!(saved["rules"][0]["name"], "Night");
        };
        alongside(watch, test).await;
    });
}
