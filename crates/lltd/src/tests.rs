use std::{
    fs,
    os::unix::fs::symlink,
    path::Path,
    sync::{atomic::Ordering, mpsc::channel},
    thread,
    time::Duration,
};

use llt_core::{FeatureId, Sysfs, custom, features};
use tempfile::TempDir;

use super::Hardware;

const PROFILE: &str = "firmware/acpi/platform_profile";
const LIMIT: &str = "class/firmware-attributes/lenovo-wmi-other-0/attributes/ppt_pl1_spl";
const DEFAULT_WATTS: i32 = 70;
const SLOW_WATTS: i32 = 55;

const WHITE_LIGHT: &str =
    "bus/platform/drivers/ideapad_acpi/VPC2004:00/leds/platform::kbd_backlight";

struct Laptop {
    root: TempDir,
    hardware: Hardware,
}

impl Laptop {
    fn in_custom_mode() -> Self {
        let root = TempDir::new().unwrap();
        let state = root.path().join("state");
        fs::create_dir(&state).unwrap();
        let hardware = Hardware {
            sys: Sysfs::new(root.path()),
            state,
            ..Hardware::default()
        };
        let laptop = Self { root, hardware };
        let handler = "class/platform-profile/platform-profile-0";
        laptop.set("class/dmi/id/bios_version", "RXCN79WW");
        laptop.set("class/power_supply/ADP0/type", "Mains");
        laptop.set("class/power_supply/ADP0/online", "1");
        laptop.set(PROFILE, "balanced");
        laptop.set(
            &format!("{PROFILE}_choices"),
            "low-power balanced performance max-power custom",
        );
        laptop.set(&format!("{handler}/choices"), "balanced custom");
        symlink(
            laptop.path(PROFILE),
            laptop.path(&format!("{handler}/profile")),
        )
        .unwrap();
        for (name, value) in [
            ("current", DEFAULT_WATTS),
            ("default", DEFAULT_WATTS),
            ("min", 50),
            ("max", 110),
        ] {
            laptop.set(&format!("{LIMIT}/{name}_value"), &value.to_string());
        }
        laptop.set(&format!("{LIMIT}/scalar_increment"), "1");
        laptop
            .hardware
            .save_in_use("", preset("Slow", SLOW_WATTS))
            .unwrap();
        assert_eq!(laptop.watts(), SLOW_WATTS);
        laptop
    }

    fn path(&self, path: &str) -> std::path::PathBuf {
        self.root.path().join(path)
    }

    fn set(&self, path: &str, value: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, value).unwrap();
    }

    fn custom(&self) -> custom::CustomMode {
        custom::read(&self.hardware.sys, &self.hardware.state).unwrap()
    }

    fn watts(&self) -> i32 {
        self.custom().limits[0].value
    }

    fn mode(&self) -> String {
        features::read(&self.hardware.sys, FeatureId::PowerMode)
            .unwrap()
            .value
    }

    fn choose(&self, mode: &str) {
        self.hardware
            .set_feature(FeatureId::PowerMode, mode)
            .unwrap();
    }

    fn block_state(&self, state: &Path) {
        fs::create_dir(state.join("custom-mode.new")).unwrap();
    }
}

fn preset(name: &str, watts: i32) -> custom::Preset {
    custom::Preset {
        name: name.into(),
        limits: [("ppt_pl1_spl".into(), watts)].into(),
    }
}

#[test]
fn a_refused_extreme_keeps_the_preset() {
    let laptop = Laptop::in_custom_mode();
    laptop.set("class/power_supply/ADP0/online", "0");
    let hardware = &laptop.hardware;
    assert!(
        hardware
            .set_feature(FeatureId::PowerMode, "extreme")
            .is_err()
    );
    assert_eq!(laptop.mode(), "godmode");
    assert!(hardware.custom_applied.load(Ordering::Relaxed));
}

#[test]
fn the_preset_is_applied_again_when_custom_mode_comes_back() {
    let laptop = Laptop::in_custom_mode();
    let restarted = Hardware {
        sys: laptop.hardware.sys.clone(),
        state: laptop.hardware.state.clone(),
        ..Hardware::default()
    };
    let forget = || laptop.set(&format!("{LIMIT}/current_value"), "80");
    forget();
    laptop.set(PROFILE, "balanced");
    restarted.keep_preset_applied();
    assert_eq!(laptop.watts(), 80);
    laptop.set(PROFILE, "custom");
    restarted.keep_preset_applied();
    assert_eq!(laptop.watts(), SLOW_WATTS);
    laptop.choose("quiet");
    forget();
    laptop.set(PROFILE, "custom");
    laptop.hardware.keep_preset_applied();
    assert_eq!(laptop.watts(), SLOW_WATTS);
}

#[test]
fn a_preset_that_cannot_be_remembered_stays_applied() {
    let laptop = Laptop::in_custom_mode();
    laptop.block_state(&laptop.hardware.state);
    let faster = preset("Fast", 100);
    let error = laptop.hardware.save_in_use("", faster).unwrap_err();
    assert!(error.to_string().contains("is applied"), "{error}");
    laptop.hardware.keep_preset_applied();
    assert_eq!(laptop.watts(), 100);
    assert!(laptop.hardware.custom_applied.load(Ordering::Relaxed));
}

#[test]
fn the_power_service_is_asked_before_the_mode_is_written() {
    let mut laptop = Laptop::in_custom_mode();
    let profile = laptop.path(PROFILE);
    laptop.hardware.power_service = Some(Box::new(move |mode| {
        assert_eq!(mode, "quiet");
        assert_eq!(fs::read_to_string(&profile).unwrap(), "custom");
        fs::write(&profile, "low-power").unwrap();
    }));
    laptop.choose("quiet");
    assert_eq!(laptop.mode(), "quiet");
}

#[test]
fn a_power_service_that_does_nothing_does_not_stop_the_change() {
    let mut laptop = Laptop::in_custom_mode();
    laptop.hardware.power_service = Some(Box::new(|_| {}));
    laptop.choose("performance");
    assert_eq!(laptop.mode(), "performance");
}

#[test]
fn a_blocked_mode_never_reaches_the_power_service() {
    let mut laptop = Laptop::in_custom_mode();
    laptop.set("class/power_supply/ADP0/online", "0");
    laptop.hardware.power_service = Some(Box::new(|mode| panic!("asked for {mode}")));
    let id = FeatureId::PowerMode;
    assert!(laptop.hardware.set_feature(id, "performance").is_err());
}

fn with_white_light() -> Laptop {
    let laptop = Laptop::in_custom_mode();
    laptop.set(&format!("{WHITE_LIGHT}/max_brightness"), "2");
    laptop.set(&format!("{WHITE_LIGHT}/brightness"), "0");
    laptop
}

#[test]
fn the_desktop_sets_the_white_backlight_so_its_own_control_follows() {
    let mut laptop = with_white_light();
    let level = laptop.path(&format!("{WHITE_LIGHT}/brightness"));
    let file = level.clone();
    laptop.hardware.desktop_light = Some(Box::new(move |request| {
        assert_eq!(request.light, "platform::kbd_backlight");
        assert_eq!(request.level, 2);
        fs::write(&file, "2\n").unwrap();
    }));
    let id = FeatureId::WhiteKeyboardBacklight;
    laptop.hardware.set_feature(id, "high").unwrap();
    assert_eq!(fs::read_to_string(&level).unwrap(), "2\n");
}

#[test]
fn the_white_backlight_is_written_when_the_desktop_does_nothing() {
    let mut laptop = with_white_light();
    laptop.hardware.desktop_light = Some(Box::new(|_| {}));
    let id = FeatureId::WhiteKeyboardBacklight;
    laptop.hardware.set_feature(id, "low").unwrap();
    let level = laptop.path(&format!("{WHITE_LIGHT}/brightness"));
    assert_eq!(fs::read_to_string(level).unwrap(), "1");
}

#[test]
fn cycling_presets_applies_the_next_one_only_in_custom_mode() {
    let laptop = Laptop::in_custom_mode();
    let hardware = &laptop.hardware;
    let active = || laptop.custom().presets.active;
    assert_eq!(active(), "Slow");
    hardware.cycle_preset().unwrap();
    assert_eq!(
        (active().as_str(), laptop.watts()),
        ("Default", DEFAULT_WATTS)
    );
    hardware.cycle_preset().unwrap();
    assert_eq!((active().as_str(), laptop.watts()), ("Slow", SLOW_WATTS));

    laptop.choose("quiet");
    hardware.cycle_preset().unwrap();
    assert_eq!(active(), "Default");
    assert_eq!(
        (laptop.mode().as_str(), laptop.watts()),
        ("quiet", SLOW_WATTS)
    );

    custom::delete(&hardware.sys, &hardware.state, "Slow").unwrap();
    hardware.cycle_preset().unwrap();
    assert_eq!(active(), "Default");
}

#[test]
fn a_new_preset_is_announced_before_the_new_mode_can_be_seen() {
    let laptop = Laptop::in_custom_mode();
    let hardware = &laptop.hardware;
    laptop.choose("quiet");
    let mut announced = Vec::new();
    let mut apply = |name: &str| {
        let custom = hardware.change_custom(
            |hw| hw.activate(Some(name)),
            |name| {
                assert_eq!(laptop.mode(), "godmode");
                assert!(hardware.exclusive.try_lock().is_err());
                announced.push(name.to_owned());
            },
        );
        custom.unwrap().presets.active
    };
    assert_eq!(apply("Default"), "Default");
    assert_eq!(apply("Default"), "Default");
    assert_eq!(apply("Slow"), "Slow");
    assert_eq!(announced, ["Default", "Slow"]);
}

#[test]
fn a_preset_that_was_not_applied_is_not_announced() {
    let laptop = Laptop::in_custom_mode();
    let result = laptop.hardware.change_custom(
        |hw| hw.activate(Some("Gone")),
        |name| panic!("announced {name}"),
    );
    assert!(result.is_err());
    assert_eq!(laptop.custom().presets.active, "Slow");
}

#[test]
fn the_preset_is_only_told_once_it_is_applied() {
    let laptop = Laptop::in_custom_mode();
    let hardware = &laptop.hardware;
    let (started, applying) = channel();
    thread::scope(|scope| {
        scope.spawn(move || {
            hardware
                .change_custom(
                    |hw| {
                        started.send(()).unwrap();
                        thread::sleep(Duration::from_millis(100));
                        hw.activate(Some("Default"))
                    },
                    |_| {},
                )
                .unwrap();
        });
        applying.recv().unwrap();
        assert_eq!(hardware.custom_mode().unwrap().presets.active, "Default");
    });
}
