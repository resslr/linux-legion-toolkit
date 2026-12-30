mod trouble;

use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use futures_util::{StreamExt, future::pending};
use llt_core::macros::{KEYS_NAME, KEYS_PATH};
use serde_json::{Value, json};
use zbus::{Connection, fdo, interface, message::Header, object_server::SignalEmitter};

use crate::bus_tests::{World, alongside, parsed};

const A: u16 = 30;
const SHIFT: u16 = 42;
const NEW: &str = "Your password is needed.";

#[derive(Default)]
struct Desk {
    calls: Vec<String>,
    client: Option<String>,
    run: u32,
    playing: Option<u8>,
    refuses: Option<&'static str>,
    only_known: bool,
    unanswered: bool,
    hangs: bool,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Desk>>);

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.0.lock().unwrap()
    }

    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut self.desk().calls)
    }

    fn note(&self, call: String) {
        self.desk().calls.push(call);
    }

    async fn hang(&self) {
        let hangs = self.desk().hangs;
        if hangs {
            pending::<()>().await;
        }
    }
}

struct FakeHelper(Shared);

fn progress(playing: Option<u8>) -> String {
    json!({ "listening": true, "keyboards": 1, "occupied": 0, "unusable": 0, "playing": playing })
        .to_string()
}

#[interface(name = "io.github.LinuxLegionToolkit.Keys1")]
impl FakeHelper {
    async fn start(
        &self,
        _session: u32,
        document: &str,
        ask: bool,
        paused: bool,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        let document = llt_core::macros::parse(document).unwrap();
        let (refuses, unanswered) = {
            let mut desk = self.0.desk();
            let numbers: Vec<_> = document.numbers().iter().map(u8::to_string).collect();
            let how = if ask { "ask" } else { "start" };
            let held = if paused { " paused" } else { "" };
            desk.calls
                .push(format!("{how} {}{held}", numbers.join(",")));
            let refuses = if desk.only_known && !ask {
                Some(NEW)
            } else {
                desk.refuses
            };
            (refuses, desk.unanswered)
        };
        if unanswered {
            pending::<()>().await;
        }
        if let Some(problem) = refuses {
            return Err(fdo::Error::AccessDenied(problem.into()));
        }
        self.0.desk().client = header.sender().map(ToString::to_string);
        Self::changed(&emitter, &progress(None)).await?;
        Ok(())
    }

    fn end(&self, _session: u32) {
        let mut desk = self.0.desk();
        desk.client = None;
        desk.calls.push("end".into());
    }

    async fn pause(&self, paused: bool) {
        self.0.hang().await;
        self.0
            .note(if paused { "pause" } else { "go on" }.to_owned());
    }

    async fn play(
        &self,
        number: u8,
        run: u32,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        self.0.hang().await;
        {
            let mut desk = self.0.desk();
            desk.calls.push(format!("play {number}"));
            (desk.run, desk.playing) = (run, Some(number));
        }
        Self::changed(&emitter, &progress(Some(number))).await?;
        Ok(())
    }

    async fn stop(&self, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) -> fdo::Result<()> {
        self.0.hang().await;
        self.0.note("stop".into());
        let run = self.0.desk().run;
        Self::changed(&emitter, &progress(None)).await?;
        Self::ended(&emitter, run, true, "").await?;
        Ok(())
    }

    #[zbus(signal)]
    async fn changed(emitter: &SignalEmitter<'_>, progress: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn ended(
        emitter: &SignalEmitter<'_>,
        run: u32,
        stopped: bool,
        problem: &str,
    ) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "io.github.LinuxLegionToolkit.Macros1",
    default_service = "io.github.LinuxLegionToolkit.Agent",
    default_path = "/io/github/LinuxLegionToolkit/Agent"
)]
trait Macros {
    fn get_macros(&self) -> zbus::Result<String>;
    fn save_macros(&self, macros: &str) -> zbus::Result<()>;
    fn set_enabled(&self, enabled: bool) -> zbus::Result<()>;
    fn get_status(&self) -> zbus::Result<String>;
    fn allow(&self) -> zbus::Result<()>;
    fn set_recording(&self, recording: bool) -> zbus::Result<()>;
    fn stop_macro(&self) -> zbus::Result<()>;
    #[zbus(signal)]
    fn status_changed(&self, status: String) -> zbus::Result<()>;
}

struct Desktop {
    world: World,
    shared: Shared,
    helper: Connection,
}

impl Desktop {
    async fn new() -> Self {
        let desktop = Self::without_helper().await;
        desktop.helper.request_name(KEYS_NAME).await.unwrap();
        desktop
    }

    async fn without_helper() -> Self {
        let world = World::new().await;
        let shared = Shared::default();
        let helper = world.bus.connect().await;
        let fake = FakeHelper(shared.clone());
        helper.object_server().at(KEYS_PATH, fake).await.unwrap();
        Self {
            world,
            shared,
            helper,
        }
    }

    fn file(&self) -> PathBuf {
        self.world.folder.path().join("config/macros.json")
    }

    fn leave_from_an_earlier_run(&self, text: &str) {
        fs::create_dir_all(self.file().parent().unwrap()).unwrap();
        fs::write(self.file(), text).unwrap();
    }

    async fn macros(&self) -> MacrosProxy<'_> {
        MacrosProxy::new(&self.world.client).await.unwrap()
    }

    fn emitter(&self) -> SignalEmitter<'_> {
        SignalEmitter::new(&self.helper, KEYS_PATH).unwrap()
    }

    async fn end_run(&self, problem: &str) {
        let run = self.shared.desk().run;
        let emitter = self.emitter();
        FakeHelper::changed(&emitter, &progress(None))
            .await
            .unwrap();
        FakeHelper::ended(&emitter, run, false, problem)
            .await
            .unwrap();
    }

    async fn until_called(&self, wanted: &str) {
        let start = Instant::now();
        while !self.shared.desk().calls.iter().any(|call| call == wanted) {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "{wanted}: {:?}",
                self.shared.desk().calls
            );
            pause(5).await;
        }
        self.shared.calls();
    }
}

async fn pause(milliseconds: u64) {
    blocking::unblock(move || std::thread::sleep(Duration::from_millis(milliseconds))).await;
}

async fn until(macros: &MacrosProxy<'_>, wanted: impl Fn(&Value) -> bool) -> Value {
    let start = Instant::now();
    loop {
        let status = parsed(macros.get_status().await);
        if wanted(&status) {
            return status;
        }
        assert!(start.elapsed() < Duration::from_secs(8), "{status}");
        pause(5).await;
    }
}

async fn until_state(macros: &MacrosProxy<'_>, state: &str) -> Value {
    until(macros, |status| status["state"] == state).await
}

async fn ready_with(desktop: &Desktop, recorded: Value) -> MacrosProxy<'_> {
    let macros = desktop.macros().await;
    until_unlocked(desktop, &macros).await;
    macros.save_macros(&document(recorded)).await.unwrap();
    until_state(&macros, "ready").await;
    desktop.shared.calls();
    macros
}

async fn until_unlocked(desktop: &Desktop, macros: &MacrosProxy<'_>) {
    macros
        .save_macros(&document(json!({ "0": tap(SHIFT) })))
        .await
        .unwrap();
    until(macros, |status| {
        status["state"] == "ready" && status["message"].is_null()
    })
    .await;
    desktop.shared.calls();
}

fn key(code: u16, pressed: bool, delay: u32) -> Value {
    json!({ "type": "key", "code": code, "pressed": pressed, "delay": delay })
}

fn tap(code: u16) -> Value {
    json!({ "events": [key(code, true, 0), key(code, false, 20)] })
}

fn document(macros: Value) -> String {
    json!({ "version": 1, "enabled": true, "macros": macros }).to_string()
}

#[test]
fn macros_are_handed_over_once_they_are_on() {
    zbus::block_on(async {
        let desktop = Desktop::new().await;
        let old = desktop.file().with_file_name("macros-permission.json");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, "{}").unwrap();
        let watch = desktop.world.agent().await;
        let test = async {
            let macros = desktop.macros().await;
            assert!(!old.exists());
            assert_eq!(
                parsed(macros.get_macros().await),
                json!({ "version": 1, "enabled": false, "macros": {} })
            );
            assert_eq!(parsed(macros.get_status().await)["state"], "off");
            macros.set_enabled(true).await.unwrap();
            until_state(&macros, "empty").await;
            assert!(desktop.shared.calls().is_empty());

            macros
                .save_macros(&document(json!({ "1": tap(A), "7": tap(A) })))
                .await
                .unwrap();
            until_state(&macros, "ready").await;
            until(&macros, |status| {
                status["listening"] == true && status["keyboards"] == 1
            })
            .await;
            assert_eq!(
                desktop.shared.calls()[0]
                    .split(' ')
                    .take(2)
                    .collect::<Vec<_>>(),
                ["ask", "1,7"]
            );
            assert_eq!(fs::metadata(desktop.file()).unwrap().mode() & 0o777, 0o600);

            macros.set_enabled(true).await.unwrap();
            macros.set_enabled(false).await.unwrap();
            let status = until_state(&macros, "off").await;
            assert_eq!(status["keyboards"], 0);
            let calls = desktop.shared.calls();
            assert_eq!(
                calls
                    .iter()
                    .filter(|call| *call != "go on")
                    .collect::<Vec<_>>(),
                ["end"]
            );
        };
        alongside(watch, test).await;
    });
}

#[test]
fn a_restart_asks_nothing_and_a_refusal_waits_for_the_user() {
    zbus::block_on(async {
        let desktop = Desktop::new().await;
        desktop.leave_from_an_earlier_run(&document(json!({ "1": tap(A) })));
        desktop.shared.desk().only_known = true;
        let watch = desktop.world.agent().await;
        let test = async {
            let macros = desktop.macros().await;
            let status = until_state(&macros, "not-allowed").await;
            assert_eq!(status["message"], NEW);
            assert!(desktop.shared.calls()[0].starts_with("start 1"));
            pause(600).await;
            assert!(desktop.shared.calls().is_empty());

            desktop.shared.desk().refuses = Some("No password.");
            macros.allow().await.unwrap();
            until(&macros, |status| status["message"] == "No password.").await;
            assert!(desktop.shared.calls()[0].starts_with("ask 1"));
            desktop.shared.desk().refuses = None;
            macros.allow().await.unwrap();
            until_state(&macros, "ready").await;
        };
        alongside(watch, test).await;
    });
}

#[test]
fn whatever_keeps_macros_from_playing_pauses_them() {
    zbus::block_on(async {
        let desktop = Desktop::new().await;
        let watch = desktop.world.agent().await;
        let test = async {
            let macros = ready_with(&desktop, json!({ "1": tap(A) })).await;
            desktop.world.sleep(true).await;
            desktop.until_called("pause").await;
            desktop.world.sleep(false).await;
            desktop.until_called("go on").await;

            macros.set_recording(true).await.unwrap();
            desktop.until_called("pause").await;
            desktop.world.sleep(true).await;
            desktop.world.sleep(false).await;
            pause(50).await;
            assert!(desktop.shared.calls().is_empty());
            macros.set_recording(false).await.unwrap();
            desktop.until_called("go on").await;

            let lock = |locked| {
                desktop
                    .world
                    .change_session(move |session| session.locked = locked)
            };
            lock(true).await;
            desktop.until_called("pause").await;
            lock(false).await;
            desktop.until_called("go on").await;

            let app = desktop.world.bus.connect().await;
            let recorder = MacrosProxy::new(&app).await.unwrap();
            recorder.set_recording(true).await.unwrap();
            desktop.until_called("pause").await;
            app.clone().close().await.unwrap();
            desktop.until_called("go on").await;

            let front = |active| {
                desktop
                    .world
                    .change_session(move |session| session.active = active)
            };
            front(false).await;
            desktop.until_called("end").await;
            until_state(&macros, "starting").await;
            front(true).await;
            desktop.until_called("start 1").await;
            until_state(&macros, "ready").await;
        };
        alongside(watch, test).await;
    });
}

#[test]
fn turning_macros_off_ends_an_open_question() {
    zbus::block_on(async {
        let desktop = Desktop::new().await;
        desktop.shared.desk().unanswered = true;
        let watch = desktop.world.agent().await;
        let test = async {
            let macros = desktop.macros().await;
            let mut changes = macros.receive_status_changed().await.unwrap();
            macros
                .save_macros(&document(json!({ "1": tap(A) })))
                .await
                .unwrap();
            let first = changes.next().await.unwrap();
            assert!(first.args().unwrap().status.contains("asking"));
            macros.set_enabled(false).await.unwrap();
            desktop.until_called("end").await;
            until_state(&macros, "off").await;
            desktop.shared.desk().unanswered = false;
            macros.set_enabled(true).await.unwrap();
            until_state(&macros, "ready").await;
        };
        alongside(watch, test).await;
    });
}

#[test]
fn rules_play_and_switch_macros_and_say_why_not() {
    zbus::block_on(async {
        let desktop = Desktop::new().await;
        let watch = desktop.world.agent().await;
        let test = async {
            let macros = ready_with(&desktop, json!({ "1": tap(A) })).await;
            let step = |action: &str| json!({ "type": "macro", "action": action });
            let steps = [step("play-1"), step("play-5"), step("off"), step("play-1")];
            let end = async {
                desktop.until_called("play 1").await;
                until(&macros, |status| status["playing"] == 1).await;
                desktop.end_run("").await;
            };
            let run = desktop.world.run_steps(json!(steps));
            let (run, ()) = futures_util::future::join(run, end).await;
            assert_eq!(run["state"], "failed");
            assert_eq!(run["steps"][0]["error"], Value::Null);
            assert_eq!(
                run["steps"][1]["error"],
                "There is no macro on number pad 5."
            );
            assert_eq!(run["steps"][2]["error"], Value::Null);
            assert_eq!(run["steps"][3]["error"], "Macros are turned off.");
            until_state(&macros, "off").await;
            assert_eq!(parsed(macros.get_macros().await)["enabled"], false);
            desktop.world.run_steps(json!([step("toggle")])).await;
            until_state(&macros, "ready").await;
        };
        alongside(watch, test).await;
    });
}

#[test]
fn a_broken_file_is_kept_and_wrong_macros_are_refused() {
    zbus::block_on(async {
        let desktop = Desktop::new().await;
        desktop.leave_from_an_earlier_run("{");
        let watch = desktop.world.agent().await;
        let test = async {
            let macros = desktop.macros().await;
            let problem = macros.get_macros().await.unwrap_err().to_string();
            assert!(problem.contains("not valid JSON"), "{problem}");
            let wrong = json!({ "1": { "events": [key(A, true, 0)] } });
            let problem = macros.save_macros(&document(wrong)).await.unwrap_err();
            assert!(problem.to_string().contains("never released"), "{problem}");
            assert_eq!(fs::read_to_string(desktop.file()).unwrap(), "{");
            macros
                .save_macros(&document(json!({ "1": tap(A) })))
                .await
                .unwrap();
            let kept = desktop.file().with_extension("broken.json");
            assert_eq!(fs::read_to_string(kept).unwrap(), "{");
        };
        alongside(watch, test).await;
    });
}

#[test]
fn contents_of_a_repaired_file_are_handed_over_without_a_question() {
    zbus::block_on(async {
        let desktop = Desktop::new().await;
        desktop.leave_from_an_earlier_run("{");
        desktop.shared.desk().only_known = true;
        let watch = desktop.world.agent().await;
        let test = async {
            let macros = desktop.macros().await;
            assert!(macros.get_macros().await.is_err());
            desktop.leave_from_an_earlier_run(&document(json!({ "2": tap(A) })));
            macros.get_macros().await.unwrap();
            until_state(&macros, "not-allowed").await;
            assert!(desktop.shared.calls()[0].starts_with("start 2"));
        };
        alongside(watch, test).await;
    });
}
