use std::process;

use super::*;
use crate::{
    desktop_step::{self, DesktopStep},
    radios::Switch,
    rfkill::{Kind, tests::Kernel},
    stand_in,
};

const NETWORK_PATH: &str = "/org/freedesktop/NetworkManager";
const ADAPTER_PATH: &str = "/org/bluez/hci0";
const PACTL: &str = r#"
case "$*" in
    *list*) cat sinks.json ;;
    *) echo '[{ "name": "a", "mute": true, "channel_map": "mono" }]' > sinks.json ;;
esac
"#;

struct FakeNetwork {
    calls: Calls,
    flags: u32,
    wifi: bool,
    modem: bool,
    stuck: bool,
}

#[interface(name = "org.freedesktop.NetworkManager")]
impl FakeNetwork {
    #[zbus(property)]
    fn radio_flags(&self) -> u32 {
        self.flags
    }

    #[zbus(property)]
    fn wireless_enabled(&self) -> bool {
        self.wifi
    }

    #[zbus(property)]
    fn set_wireless_enabled(&mut self, on: bool) {
        self.calls.lock().unwrap().push(format!("wifi {on}"));
        self.wifi = if self.stuck { self.wifi } else { on };
    }

    #[zbus(property)]
    fn wwan_enabled(&self) -> bool {
        self.modem
    }

    #[zbus(property)]
    fn set_wwan_enabled(&mut self, on: bool) {
        self.calls.lock().unwrap().push(format!("modem {on}"));
        self.modem = on;
    }
}

struct FakeAdapter {
    calls: Calls,
    powered: bool,
}

#[interface(name = "org.bluez.Adapter1")]
impl FakeAdapter {
    #[zbus(property)]
    fn powered(&self) -> bool {
        self.powered
    }

    #[zbus(property)]
    fn set_powered(&mut self, on: bool) {
        self.calls.lock().unwrap().push(format!("bluetooth {on}"));
        self.powered = on;
    }
}

struct FakeApp(Calls);

#[interface(name = "io.github.LinuxLegionToolkit.App")]
impl FakeApp {
    fn activate(&self, token: &str) {
        self.0.lock().unwrap().push(format!("activate {token:?}"));
    }
}

impl World {
    async fn add_radios(&self, flags: u32) {
        let server = self.fakes.object_server();
        let network = FakeNetwork {
            calls: Arc::clone(&self.calls),
            flags,
            wifi: true,
            modem: true,
            stuck: false,
        };
        let adapter = FakeAdapter {
            calls: Arc::clone(&self.calls),
            powered: true,
        };
        server.at("/", fdo::ObjectManager).await.unwrap();
        server.at(NETWORK_PATH, network).await.unwrap();
        server.at(ADAPTER_PATH, adapter).await.unwrap();
        for name in ["org.freedesktop.NetworkManager", "org.bluez"] {
            self.fakes.request_name(name).await.unwrap();
        }
    }

    async fn change_network(&self, change: impl FnOnce(&mut FakeNetwork)) {
        let network = self
            .fakes
            .object_server()
            .interface::<_, FakeNetwork>(NETWORK_PATH)
            .await
            .unwrap();
        change(&mut *network.get_mut().await);
    }
}

async fn unavailable(laptop: &Laptop, kind: &str) -> Option<String> {
    let found = desktop_step::choices(laptop, kind).await;
    found.err().map(|missing| missing.reason)
}

#[test]
fn wifi_is_switched_alone_and_read_back() {
    zbus::block_on(async {
        let world = World::new().await;
        let laptop = world.laptop().await;
        let switch = async |switch| DesktopStep::Wifi(switch).carry_out(&laptop).await;
        let problem = switch(Switch::Off).await.unwrap_err();
        assert_eq!(problem, "This laptop has no Wi-Fi.");
        assert_eq!(unavailable(&laptop, "wifi").await.unwrap(), problem);

        world.add_radios(1).await;
        assert!(unavailable(&laptop, "wifi").await.is_none());
        let said = |text: &str| Ok(Some(text.to_owned()));
        assert_eq!(switch(Switch::On).await, said("Wi-Fi is on."));
        assert!(world.calls().is_empty());
        assert_eq!(switch(Switch::Off).await, said("Wi-Fi is off."));
        assert_eq!(switch(Switch::Toggle).await, said("Wi-Fi is on."));
        assert_eq!(world.calls(), ["wifi false", "wifi true"]);

        world.change_network(|network| network.stuck = true).await;
        let problem = switch(Switch::Off).await.unwrap_err();
        assert_eq!(problem, "Wi-Fi is still on.");

        world.calls();
        laptop.in_foreground.store(false, Ordering::Relaxed);
        assert!(switch(Switch::Off).await.is_err());
        assert!(world.calls().is_empty());

        world.change_network(|network| network.flags = 0).await;
        assert_eq!(
            unavailable(&laptop, "airplane-mode").await.unwrap(),
            "This laptop has no Wi-Fi."
        );
    });
}

#[test]
fn airplane_mode_brings_back_what_was_on() {
    zbus::block_on(async {
        let world = World::new().await;
        world.add_radios(3).await;
        world.change_network(|network| network.modem = false).await;
        let laptop = world.laptop().await;
        let switch = async |switch| {
            let done = DesktopStep::AirplaneMode(switch).carry_out(&laptop).await;
            done.unwrap().unwrap()
        };
        assert_eq!(switch(Switch::Off).await, "Airplane mode is off.");
        assert!(world.calls().is_empty());
        assert_eq!(switch(Switch::Toggle).await, "Airplane mode is on.");
        assert_eq!(world.calls(), ["wifi false", "bluetooth false"]);
        assert_eq!(switch(Switch::On).await, "Airplane mode is on.");
        assert!(world.calls().is_empty());
        assert_eq!(switch(Switch::Toggle).await, "Airplane mode is off.");
        assert_eq!(world.calls(), ["wifi true", "bluetooth true"]);
    });
}

#[test]
fn radios_are_switched_by_the_kernel_without_network_manager() {
    zbus::block_on(async {
        let world = World::new().await;
        let radios = [
            (Kind::Wifi, false, false),
            (Kind::Bluetooth, false, false),
            (Kind::Modem, true, false),
        ];
        let kernel = Kernel::start(world.folder.path(), &radios);
        let laptop = world.laptop().await;
        assert!(unavailable(&laptop, "wifi").await.is_none());
        let wifi = async |switch| DesktopStep::Wifi(switch).carry_out(&laptop).await;
        assert_eq!(wifi(Switch::Toggle).await, Ok(Some("Wi-Fi is off.".into())));
        assert!(kernel.rfkill.is_on(Kind::Bluetooth));
        assert_eq!(wifi(Switch::On).await, Ok(Some("Wi-Fi is on.".into())));

        let airplane = async |switch| DesktopStep::AirplaneMode(switch).carry_out(&laptop).await;
        airplane(Switch::On).await.unwrap();
        let on =
            || [Kind::Wifi, Kind::Bluetooth, Kind::Modem].map(|kind| kernel.rfkill.is_on(kind));
        assert_eq!(on(), [false; 3]);
        airplane(Switch::Off).await.unwrap();
        assert_eq!(on(), [true, true, false]);

        let hard = world.folder.path().join("sys/class/rfkill/rfkill0/hard");
        fs::write(hard, "1").unwrap();
        let problem = wifi(Switch::On).await.unwrap_err();
        assert!(problem.contains("may block it"), "{problem}");
    });
}

#[test]
fn a_user_who_may_not_switch_radios_is_told_so() {
    zbus::block_on(async {
        let world = World::new().await;
        let kernel = Kernel::start(world.folder.path(), &[(Kind::Wifi, false, false)]);
        let device = kernel.rfkill.device.clone();
        drop(kernel);
        fs::remove_file(device).unwrap();
        let laptop = world.laptop().await;
        let problem = unavailable(&laptop, "wifi").await.unwrap();
        assert!(problem.contains("/dev/rfkill"), "{problem}");
        assert!(problem.contains("NetworkManager"), "{problem}");
    });
}

#[test]
fn the_app_is_shown_or_started() {
    zbus::block_on(async {
        let world = World::new().await;
        let laptop = world.laptop().await;
        let _ = DesktopStep::ShowToolkit.carry_out(&laptop).await;
        assert!(world.calls().iter().all(|call| call.starts_with("start ")));

        let server = world.fakes.object_server();
        let app = FakeApp(Arc::clone(&world.calls));
        server.at(TOOLKIT_PATH, app).await.unwrap();
        let name = "io.github.LinuxLegionToolkit.App";
        world.fakes.request_name(name).await.unwrap();
        DesktopStep::ShowToolkit.carry_out(&laptop).await.unwrap();
        assert_eq!(world.calls(), ["activate \"\""]);
    });
}

#[test]
fn the_open_app_of_the_toolkit_is_never_closed() {
    zbus::block_on(async {
        let world = World::new().await;
        let name = "io.github.LinuxLegionToolkit.App";
        world.fakes.request_name(name).await.unwrap();
        let folder = world.folder.path().join("proc");
        let folder = folder.join(process::id().to_string());
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("cmdline"), "python3").unwrap();
        fs::write(folder.join("cgroup"), "0::/app.slice/x.scope").unwrap();
        let step = DesktopStep::CloseApps(vec!["python3".into()]);
        let laptop = world.laptop().await;
        let problem = step.carry_out(&laptop).await.unwrap_err();
        assert!(problem.contains("this toolkit"), "{problem}");
    });
}

#[test]
fn results_are_part_of_the_run() {
    zbus::block_on(async {
        let world = World::new().await;
        world.add_radios(1).await;
        let tools = world.folder.path().join("bin");
        stand_in::tool(&tools, "pactl", PACTL);
        let speaker = r#"[{ "name": "a", "mute": false, "channel_map": "mono" }]"#;
        fs::write(tools.join("sinks.json"), speaker).unwrap();
        let watch = world.agent().await;
        let test = async {
            let agent = AgentProxy::new(&world.client).await.unwrap();
            let mut runs = agent.receive_run_changed().await.unwrap();
            let text = rules(json!([{
                "name": "Quiet",
                "steps": [
                    { "type": "cycle-custom-preset" },
                    { "type": "speaker", "value": "mute" },
                    { "type": "wifi", "value": "off" },
                    { "type": "turn-off-displays" }
                ]
            }]));
            let warnings = agent.save_rules(&text).await.unwrap();
            assert!(warnings.contains("Turn off displays: No desktop session was found."));
            agent.run_rule("Quiet").await.unwrap();
            let run = finished(&mut runs, "Quiet").await;
            let results: Vec<_> = (0..3).map(|step| &run["steps"][step]["result"]).collect();
            assert_eq!(
                results,
                [
                    "Custom Mode uses the preset Silent.",
                    "The speaker is muted.",
                    "Wi-Fi is off."
                ]
            );
            assert!(run["steps"][3]["error"].is_string());
            assert_eq!(world.calls(), ["cycle", "wifi false"]);
        };
        alongside(watch, test).await;
    });
}
