use super::*;
use crate::wayland::fake::Compositor;

const NETWORK_PATH: &str = "/org/freedesktop/NetworkManager";
const WIRED_PATH: &str = "/org/freedesktop/NetworkManager/Devices/1";
const WIFI_PATH: &str = "/org/freedesktop/NetworkManager/Devices/2";
const POINT_PATH: &str = "/org/freedesktop/NetworkManager/AccessPoint/7";
const LEGION: &str = "sys/bus/platform/drivers/legion/legion";
const MOUSE: &str = "sys/bus/usb/devices/1-2";

const GONE_PATH: &str = "/org/freedesktop/NetworkManager/Devices/9";

#[derive(Default)]
struct FakeNetworks {
    loses_a_device: AtomicBool,
    has_a_broken_device: bool,
}

#[interface(name = "org.freedesktop.NetworkManager")]
impl FakeNetworks {
    #[zbus(property)]
    fn devices(&self) -> Vec<OwnedObjectPath> {
        let gone = self.loses_a_device.swap(false, Ordering::Relaxed) || self.has_a_broken_device;
        let gone = gone.then_some(GONE_PATH);
        [WIRED_PATH]
            .into_iter()
            .chain(gone)
            .chain([WIFI_PATH])
            .map(|path| path.try_into().unwrap())
            .collect()
    }
}

struct FakeDevice {
    kind: u32,
    state: u32,
}

#[interface(name = "org.freedesktop.NetworkManager.Device")]
impl FakeDevice {
    #[zbus(property)]
    fn device_type(&self) -> u32 {
        self.kind
    }

    #[zbus(property)]
    fn state(&self) -> u32 {
        self.state
    }

    #[zbus(signal, name = "StateChanged")]
    async fn announce(
        emitter: &SignalEmitter<'_>,
        new: u32,
        old: u32,
        reason: u32,
    ) -> zbus::Result<()>;
}

struct FakeWireless(String);

#[interface(name = "org.freedesktop.NetworkManager.Device.Wireless")]
impl FakeWireless {
    #[zbus(property)]
    fn active_access_point(&self) -> OwnedObjectPath {
        self.0.as_str().try_into().unwrap()
    }
}

struct FakeAccessPoint;

#[interface(name = "org.freedesktop.NetworkManager.AccessPoint")]
impl FakeAccessPoint {
    #[zbus(property)]
    fn ssid(&self) -> Vec<u8> {
        b"Caf\xc3\xa9, upstairs".to_vec()
    }
}

struct Surroundings {
    world: World,
    compositor: Compositor,
}

impl Surroundings {
    async fn new() -> Self {
        let world = World::new().await;
        for (name, text) in [
            ("issupportgsync", "1"),
            ("issupportigpumode", "1"),
            ("igpumode", "0"),
            ("gsync", "0"),
        ] {
            world.write(&format!("{LEGION}/{name}"), text);
        }
        let server = world.fakes.object_server();
        server
            .at(NETWORK_PATH, FakeNetworks::default())
            .await
            .unwrap();
        let wired = FakeDevice {
            kind: 1,
            state: 100,
        };
        server.at(WIRED_PATH, wired).await.unwrap();
        let wifi = FakeDevice { kind: 2, state: 30 };
        server.at(WIFI_PATH, wifi).await.unwrap();
        server
            .at(WIFI_PATH, FakeWireless(POINT_PATH.into()))
            .await
            .unwrap();
        server.at(POINT_PATH, FakeAccessPoint).await.unwrap();
        let name = "org.freedesktop.NetworkManager";
        world.fakes.request_name(name).await.unwrap();
        let compositor = Compositor::start(world.folder.path());
        Self { world, compositor }
    }

    async fn agent(&self) -> Watch {
        let state = self.world.folder.path().join("state");
        fs::create_dir_all(&state).unwrap();
        let mut laptop = Arc::into_inner(self.world.laptop().await).unwrap();
        laptop.desktop.wayland = Some(self.compositor.socket.clone());
        laptop.state = Some(state);
        let session = laptop.session.clone();
        serve(&session, Arc::new(laptop), self.world.file(), true)
            .await
            .unwrap()
    }

    async fn networks(&self, change: impl FnOnce(&mut FakeNetworks)) {
        let networks = self
            .world
            .fakes
            .object_server()
            .interface::<_, FakeNetworks>(NETWORK_PATH)
            .await
            .unwrap();
        change(&mut *networks.get_mut().await);
    }

    async fn wifi(&self, state: u32) {
        let device = self
            .world
            .fakes
            .object_server()
            .interface::<_, FakeDevice>(WIFI_PATH)
            .await
            .unwrap();
        let old = std::mem::replace(&mut device.get_mut().await.state, state);
        device.announce(state, old, 0).await.unwrap();
    }

    fn plug_mouse(&self) {
        for (name, text) in [
            ("idVendor", "046d"),
            ("idProduct", "c52b"),
            ("product", "Mouse"),
            ("removable", "removable"),
        ] {
            self.world.write(&format!("{MOUSE}/{name}"), text);
        }
    }

    fn unplug_mouse(&self) {
        fs::remove_dir_all(self.world.folder.path().join(MOUSE)).unwrap();
    }
}

impl World {
    fn write(&self, path: &str, text: &str) {
        let path = self.folder.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

fn rule(trigger: Value) -> Value {
    json!({
        "name": trigger["type"], "exclusive": false, "triggers": [trigger],
        "steps": [{ "type": "notification", "text": "x" }]
    })
}

fn on(kind: &str) -> Value {
    json!({ "type": kind })
}

#[test]
fn surroundings_fire_rules() {
    zbus::block_on(async {
        let around = Surroundings::new().await;
        let watch = around.agent().await;
        let devices = watch.messages.clone();
        let test = async {
            let agent = AgentProxy::new(&around.world.client).await.unwrap();
            let mut runs = agent.receive_run_changed().await.unwrap();
            let text = rules(json!([
                rule(json!({ "type": "wifi-connected", "networks": ["Café, upstairs"] })),
                rule(on("wifi-disconnected")),
                rule(json!({ "type": "user-inactive", "after": 10 })),
                rule(on("user-active")),
                rule(on("displays-off")),
                rule(on("displays-on")),
                rule(on("hdr-on")),
                rule(on("hdr-off")),
                rule(json!({ "type": "device-connected", "devices": ["046d:c52b Mouse"] })),
                rule(json!({ "type": "device-disconnected", "devices": ["046d:c52b Mouse"] })),
                rule(json!({ "type": "custom-preset", "preset": "Silent" })),
            ]));
            let warnings = agent.save_rules(&text).await.unwrap();
            assert_eq!(
                parsed(Ok(warnings)),
                json!([{
                    "rule": "custom-preset",
                    "message": "When Custom Mode preset changes: Silent no longer exists.",
                    "notes": []
                }])
            );

            around.wifi(100).await;
            assert_eq!(finished(&mut runs, "wifi-connected").await["state"], "done");
            around.wifi(30).await;
            finished(&mut runs, "wifi-disconnected").await;

            around.compositor.idle(10, true);
            finished(&mut runs, "user-inactive").await;
            around.compositor.idle(10, false);
            finished(&mut runs, "user-active").await;

            around.compositor.displays(false);
            finished(&mut runs, "displays-off").await;
            around.compositor.displays(true);
            finished(&mut runs, "displays-on").await;
            around.compositor.hdr(true);
            finished(&mut runs, "hdr-on").await;
            around.compositor.hdr(false);
            finished(&mut runs, "hdr-off").await;

            around.plug_mouse();
            devices.send(Message::DevicesChanged).unwrap();
            finished(&mut runs, "device-connected").await;
            around.unplug_mouse();
            devices.send(Message::DevicesChanged).unwrap();
            finished(&mut runs, "device-disconnected").await;

            around.world.write(PROFILE, "custom");
            let toolkit = SignalEmitter::new(&around.world.fakes, TOOLKIT_PATH).unwrap();
            toolkit.power_mode_changed("godmode").await.unwrap();
            around.world.choose_preset("Silent").await;
            let run = finished(&mut runs, "custom-preset").await;
            assert_eq!(run["cause"], "custom-preset");
        };
        alongside(watch, test).await;
    });
}

#[test]
fn a_device_that_disappears_meanwhile_does_not_hide_the_wifi() {
    zbus::block_on(async {
        let around = Surroundings::new().await;
        let system = around.world.bus.connect().await;
        let networks = async || crate::wifi::networks(&system).await;
        let lose = |networks: &mut FakeNetworks| {
            *networks.loses_a_device.get_mut() = true;
        };
        around.networks(lose).await;
        assert_eq!(networks().await.unwrap(), Some([].into()));
        around.wifi(100).await;
        around.networks(lose).await;
        let connected = Some(["Café, upstairs".to_owned()].into());
        assert_eq!(networks().await.unwrap(), connected);
        around
            .networks(|networks| networks.has_a_broken_device = true)
            .await;
        assert!(networks().await.is_err());
    });
}

#[test]
fn the_catalog_describes_the_surroundings() {
    zbus::block_on(async {
        let around = Surroundings::new().await;
        around.wifi(100).await;
        around.plug_mouse();
        let watch = around.agent().await;
        let test = async {
            let agent = AgentProxy::new(&around.world.client).await.unwrap();
            let catalog = parsed(agent.get_catalog().await);
            let find = |kind: &str| {
                let entries = catalog["triggers"].as_array().unwrap();
                entries.iter().find(|e| e["type"] == kind).unwrap().clone()
            };
            let networks = &find("wifi-connected")["fields"][0];
            assert_eq!(networks["suggested"], json!(["Café, upstairs"]));
            assert_eq!(networks["hint"], "Leave empty for any Wi-Fi network.");
            let device = &find("device-connected")["fields"][0];
            assert_eq!(device["input"], "devices");
            assert_eq!(device["choices"][0]["value"], "046d:c52b Mouse");
            let modes = &find("gpu-mode")["fields"][0]["choices"];
            let modes: Vec<_> = modes.as_array().unwrap().iter().collect();
            assert!(modes.iter().all(|mode| mode["blocked"].is_null()));
            assert!(modes.iter().any(|mode| mode["label"] == "dGPU"));
            assert_eq!(
                find("custom-preset")["fields"][0]["choices"][0]["value"],
                "Default"
            );
            for kind in ["user-active", "user-inactive", "displays-off", "hdr-on"] {
                assert_eq!(find(kind)["unavailable"], json!(null), "{kind}");
            }
        };
        alongside(watch, test).await;
    });
}

#[test]
fn what_is_missing_is_explained() {
    zbus::block_on(async {
        let world = World::new().await;
        world.write("sys/class/rfkill/rfkill0/type", "wlan");
        let watch = world.agent().await;
        let test = async {
            let agent = AgentProxy::new(&world.client).await.unwrap();
            let catalog = parsed(agent.get_catalog().await);
            for (kind, reason) in [
                ("user-inactive", "No desktop session was found."),
                (
                    "wifi-connected",
                    "No Wi-Fi managed by NetworkManager or iwd was found.",
                ),
                ("hdr-on", "No desktop session was found."),
            ] {
                let entries = catalog["triggers"].as_array().unwrap();
                let entry = entries.iter().find(|e| e["type"] == kind).unwrap();
                assert_eq!(entry["unavailable"], reason);
                assert_eq!(entry["unsupported"], false);
            }
            let steps = catalog["steps"].as_array().unwrap();
            let flip = steps.iter().find(|e| e["type"] == "flip-to-start");
            assert_eq!(flip.unwrap()["unsupported"], true);
        };
        alongside(watch, test).await;
    });
}

#[test]
fn a_gpu_mode_changed_by_a_restart_and_the_present_state_count_at_login() {
    zbus::block_on(async {
        let around = Surroundings::new().await;
        around.wifi(100).await;
        around.world.write("state/gpu-mode", "on");
        let mut wifi = rule(on("wifi-connected"));
        wifi["run_on_startup"] = json!(true);
        let mut screens = rule(on("displays-on"));
        screens["run_on_startup"] = json!(true);
        let gpu = rule(json!({ "type": "gpu-mode", "mode": "off" }));
        let text = rules(json!([wifi, screens, gpu]));
        around.world.write_rules(&text, 0o600);
        let agent = AgentProxy::new(&around.world.client).await.unwrap();
        let mut runs = agent.receive_run_changed().await.unwrap();
        let watch = around.agent().await;
        let test = async {
            for name in ["wifi-connected", "displays-on", "gpu-mode"] {
                assert_eq!(finished(&mut runs, name).await["cause"], "startup");
            }
            let file = around.world.folder.path().join("state/gpu-mode");
            assert_eq!(fs::read_to_string(file).unwrap(), "off");
        };
        alongside(watch, test).await;
    });
}
