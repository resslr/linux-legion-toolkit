use std::sync::{Arc, Mutex, mpsc};

use tempfile::TempDir;
use zbus::{interface, object_server::SignalEmitter};

use super::*;
use crate::{
    bus_tests::Bus,
    screens::BuiltIn,
    watching::{Follower, follow},
};

const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Desk {
    mode: usize,
    scale: f64,
    colors: u32,
    neighbour_x: i32,
    applied: u32,
    power: i32,
    idle_since: Option<Instant>,
    sticks: bool,
}

type SharedDesk = Arc<Mutex<Desk>>;

const MODES: [(&str, i32, i32, f64, &str); 4] = [
    ("2560x1600@165.000", 2560, 1600, 165.0, "fixed"),
    ("2560x1600@165.000+vrr", 2560, 1600, 165.0, "variable"),
    ("2560x1600@60.002", 2560, 1600, 60.002, "fixed"),
    ("1920x1200@60.000", 1920, 1200, 60.0, "fixed"),
];

struct FakeDisplays(SharedDesk);

fn mode(index: usize, current: bool) -> MonitorMode {
    let (id, width, height, hertz, kind) = MODES[index];
    let mut properties = Properties::from([("refresh-rate-mode".into(), text(kind))]);
    if current {
        properties.insert("is-current".into(), true.into());
    }
    MonitorMode {
        id: id.into(),
        width,
        height,
        hertz,
        preferred_scale: 1.25,
        scales: vec![1.0, 1.25, 1.495, 2.0],
        properties,
    }
}

fn text(value: &'static str) -> OwnedVariant {
    Variant::from(value).try_into().unwrap()
}

fn name(connector: &str) -> MonitorName {
    MonitorName {
        connector: connector.into(),
        vendor: "LEN".into(),
        product: "Panel".into(),
        serial: "1".into(),
    }
}

fn place(x: i32, scale: f64, connector: &str) -> Place {
    Place {
        x,
        y: 0,
        scale,
        transform: 0,
        primary: x == 0,
        monitors: vec![name(connector)],
        properties: Properties::new(),
    }
}

type ShownMonitor = (MonitorName, Vec<MonitorMode>, Properties);
type ShownPlace = (i32, i32, f64, u32, bool, Vec<MonitorName>, Properties);
type ReceivedMonitor = (String, String, Properties);
type ReceivedPlace = (i32, i32, f64, u32, bool, Vec<ReceivedMonitor>);

#[interface(name = "org.gnome.Mutter.DisplayConfig")]
impl FakeDisplays {
    fn get_current_state(&self) -> (u32, Vec<ShownMonitor>, Vec<ShownPlace>, Properties) {
        let desk = self.0.lock().unwrap();
        let modes = (0..MODES.len()).map(|index| mode(index, index == desk.mode));
        let colors: OwnedVariant = Variant::from(vec![0u32, 1]).try_into().unwrap();
        let built_in = Properties::from([
            ("is-builtin".into(), true.into()),
            ("supported-color-modes".into(), colors),
            ("color-mode".into(), desk.colors.into()),
        ]);
        let places = [
            place(0, desk.scale, "eDP-1"),
            place(desk.neighbour_x, 1.0, "DP-3"),
        ];
        let places = places.map(|p| {
            (
                p.x,
                p.y,
                p.scale,
                p.transform,
                p.primary,
                p.monitors,
                p.properties,
            )
        });
        (
            7,
            vec![
                (name("DP-3"), vec![mode(3, true)], Properties::new()),
                (name("eDP-1"), modes.collect(), built_in),
            ],
            places.into(),
            Properties::from([("layout-mode".into(), 1u32.into())]),
        )
    }

    fn apply_monitors_config(
        &self,
        serial: u32,
        method: u32,
        places: Vec<ReceivedPlace>,
        _properties: Properties,
    ) {
        assert_eq!((serial, method), (7, TEMPORARY));
        let mut desk = self.0.lock().unwrap();
        desk.applied += 1;
        if desk.sticks {
            return;
        }
        for (x, _, scale, _, _, monitors) in places {
            let (connector, id, settings) = &monitors[0];
            if connector == "eDP-1" {
                desk.mode = MODES.iter().position(|mode| mode.0 == id).unwrap();
                desk.scale = scale;
                desk.colors = number(settings, "color-mode").unwrap();
            } else {
                desk.neighbour_x = x;
            }
        }
    }

    #[zbus(property)]
    fn power_save_mode(&self) -> i32 {
        self.0.lock().unwrap().power
    }

    #[zbus(property)]
    fn set_power_save_mode(&self, mode: i32) {
        self.0.lock().unwrap().power = mode;
    }

    #[zbus(signal)]
    async fn monitors_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

struct FakeIdle(SharedDesk);

#[interface(name = "org.gnome.Mutter.IdleMonitor")]
impl FakeIdle {
    fn get_idletime(&self) -> u64 {
        let since = self.0.lock().unwrap().idle_since;
        since.map_or(0, |since| since.elapsed().as_millis() as u64)
    }

    fn add_user_active_watch(&self) -> u32 {
        3
    }

    #[zbus(signal)]
    async fn watch_fired(emitter: &SignalEmitter<'_>, id: u32) -> zbus::Result<()>;
}

struct Shell {
    desk: SharedDesk,
    served: Connection,
    mutter: Mutter,
    _bus: Bus,
    _folder: TempDir,
}

impl Shell {
    fn start() -> Self {
        let folder = TempDir::new().unwrap();
        let bus = Bus::start(&folder);
        let desk = SharedDesk::new(Mutex::new(Desk {
            scale: 1.25,
            neighbour_x: 2048,
            idle_since: Some(Instant::now()),
            ..Desk::default()
        }));
        let (served, client) = zbus::block_on(async {
            let served = bus.connect().await;
            let family = &FAMILIES[0];
            let server = served.object_server();
            let displays = FakeDisplays(Arc::clone(&desk));
            server.at(family.displays_path, displays).await.unwrap();
            let idle = FakeIdle(Arc::clone(&desk));
            server.at(family.idle_path, idle).await.unwrap();
            served.request_name(family.idle).await.unwrap();
            served.request_name(family.displays).await.unwrap();
            (served, bus.connect().await)
        });
        Self {
            desk,
            served,
            mutter: Mutter::find(&client).unwrap(),
            _bus: bus,
            _folder: folder,
        }
    }

    fn built_in(&self) -> BuiltIn {
        BuiltIn(Box::new(self.mutter.clone()))
    }

    fn move_the_mouse(&self) {
        self.desk.lock().unwrap().idle_since = Some(Instant::now());
        zbus::block_on(async {
            let emitter = SignalEmitter::new(&self.served, FAMILIES[0].idle_path).unwrap();
            FakeIdle::watch_fired(&emitter, 3).await.unwrap();
        });
    }

    fn follow(&self, wanted: Wanted) -> (Follower, mpsc::Receiver<Seen>) {
        let mutter = self.mutter.clone();
        let (sender, reports) = channel();
        let open = move |_| mutter.clone().watch(wanted.clone());
        let (follower, _) = follow([].into(), open, move |seen| {
            let _ = sender.send(seen);
        });
        (follower, reports)
    }
}

fn wait_for(reports: &mpsc::Receiver<Seen>, what: impl Fn(&Seen) -> bool) {
    while !what(&reports.recv_timeout(PATIENCE).unwrap()) {}
}

#[test]
fn the_display_changes_only_for_this_session_and_neighbours_make_room() {
    let shell = Shell::start();
    let display = shell.built_in();
    assert_eq!(display.refresh_rates().unwrap(), [60, 165].into());
    display.set_refresh_rate(60).unwrap();
    assert_eq!(shell.desk.lock().unwrap().mode, 2);
    display.set_refresh_rate(60).unwrap();
    assert_eq!(shell.desk.lock().unwrap().applied, 1);
    display.set_refresh_rate(165).unwrap();
    assert_eq!(shell.desk.lock().unwrap().mode, 0);

    assert_eq!(display.scales().unwrap(), [100, 125, 150, 200]);
    display.set_scale(200).unwrap();
    assert_eq!(shell.desk.lock().unwrap().neighbour_x, 1280);
    display.set_scale(150).unwrap();
    assert_eq!(shell.desk.lock().unwrap().scale, 1.495);

    assert_eq!(
        display.set_hdr(true).unwrap(),
        "HDR is on.",
        "GNOME has a setting for HDR"
    );
    display.set_resolution("1920x1200").unwrap();
    assert_eq!(shell.desk.lock().unwrap().colors, 1);
    display.set_hdr(false).unwrap();
    assert_eq!(shell.mutter.hdr(), Some(true));
}

#[test]
fn a_change_that_did_not_happen_is_reported() {
    let shell = Shell::start();
    shell.desk.lock().unwrap().sticks = true;
    let display = shell.built_in();
    let error = "The built-in display did not switch to 60 Hz.";
    assert_eq!(display.set_refresh_rate(60).unwrap_err(), error);
}

#[test]
fn inactivity_starts_after_the_time_and_ends_with_input() {
    let shell = Shell::start();
    let wanted = Wanted {
        idle: [1, 2].into(),
        ..Wanted::default()
    };
    let (_follower, reports) = shell.follow(wanted);
    wait_for(&reports, |seen| seen.idle[&1] && !seen.idle[&2]);
    wait_for(&reports, |seen| seen.idle[&2]);
    shell.move_the_mouse();
    wait_for(&reports, |seen| !seen.idle[&1] && !seen.idle[&2]);
}

#[test]
fn displays_that_were_turned_off_come_back_with_input() {
    let shell = Shell::start();
    let wanted = Wanted {
        displays: true,
        ..Wanted::default()
    };
    let (_follower, reports) = shell.follow(wanted);
    wait_for(&reports, |seen| seen.displays_on == Some(true));
    shell.mutter.turn_off().unwrap();
    wait_for(&reports, |seen| seen.displays_on == Some(false));
    sleep(Duration::from_millis(300));
    assert_eq!(shell.desk.lock().unwrap().power, POWER_OFF);
    shell.move_the_mouse();
    wait_for(&reports, |seen| seen.displays_on == Some(true));
}
