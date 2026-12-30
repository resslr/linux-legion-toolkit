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
const LEGION: &str = "bus/platform/drivers/legion/legion";
const LENOVO: [u8; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 8, 8];
const SLOW: [u8; 10] = [1, 1, 1, 1, 1, 1, 1, 1, 3, 5];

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
        laptop.set(&format!("{LEGION}/fancurve_speed_unit"), "level");
        laptop.set("class/hwmon/hwmon9/name", "legion_hwmon");
        for (index, level) in LENOVO.iter().enumerate() {
            let pwm = u32::from(*level) * 255 / 10;
            laptop.set(
                &format!("class/hwmon/hwmon9/pwm1_auto_point{}_pwm", index + 1),
                &pwm.to_string(),
            );
        }
        laptop.hardware.save_in_use("", slow("Slow")).unwrap();
        assert_eq!(laptop.levels(), SLOW);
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

    fn levels(&self) -> [u8; 10] {
        self.custom().fan_curve.unwrap().levels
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
        for file in ["custom-mode.new", "fan-curve-replaced.new"] {
            fs::create_dir(state.join(file)).unwrap();
        }
    }
}

fn slow(name: &str) -> custom::Preset {
    custom::Preset {
        name: name.into(),
        limits: Default::default(),
        fan_curve: Some(SLOW),
    }
}

#[test]
fn a_missing_preset_does_not_keep_the_custom_curve() {
    let laptop = Laptop::in_custom_mode();
    assert!(laptop.hardware.activate(Some("Gone")).is_err());
    laptop.choose("quiet");
    assert_eq!(laptop.levels(), LENOVO);
}

#[test]
fn extreme_starts_with_lenovos_curve() {
    let laptop = Laptop::in_custom_mode();
    laptop.choose("extreme");
    assert_eq!(laptop.levels(), LENOVO);
    assert_eq!(laptop.mode(), "extreme");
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
    assert_eq!((laptop.mode().as_str(), laptop.levels()), ("godmode", SLOW));
}

#[test]
fn the_curve_is_restored_after_the_service_restarts() {
    let laptop = Laptop::in_custom_mode();
    laptop.set(PROFILE, "max-power");
    let restarted = Hardware {
        sys: laptop.hardware.sys.clone(),
        state: laptop.hardware.state.clone(),
        ..Hardware::default()
    };
    restarted.keep_preset_applied();
    assert_eq!(laptop.levels(), SLOW);
    laptop.set(PROFILE, "balanced");
    restarted.keep_preset_applied();
    assert_eq!(laptop.levels(), LENOVO);
}

#[test]
fn a_preset_that_cannot_be_remembered_stays_applied() {
    let laptop = Laptop::in_custom_mode();
    laptop.block_state(&laptop.hardware.state);
    let faster = custom::Preset {
        fan_curve: Some(LENOVO),
        ..slow("Fast")
    };
    let error = laptop.hardware.save_in_use("", faster).unwrap_err();
    assert!(error.to_string().contains("is applied"), "{error}");
    laptop.hardware.keep_preset_applied();
    assert_eq!(laptop.levels(), LENOVO);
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
    assert_eq!((laptop.mode().as_str(), laptop.levels()), ("quiet", LENOVO));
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
fn a_charger_has_to_stay_weak_to_be_called_weak() {
    let laptop = Laptop::in_custom_mode();
    let weak = || laptop.hardware.look_at_charger().low_since().is_some();
    laptop.set(&format!("{LEGION}/isacfitforoc"), "1");
    assert!(!weak());
    laptop.set(&format!("{LEGION}/isacfitforoc"), "0");
    assert!(!weak());
    assert!(laptop.hardware.look_at_charger().settling());
}

#[test]
fn cycling_presets_applies_the_next_one_only_in_custom_mode() {
    let laptop = Laptop::in_custom_mode();
    let hardware = &laptop.hardware;
    let active = || laptop.custom().presets.active;
    assert_eq!(active(), "Slow");
    hardware.cycle_preset().unwrap();
    assert_eq!((active().as_str(), laptop.levels()), ("Default", LENOVO));
    hardware.cycle_preset().unwrap();
    assert_eq!((active().as_str(), laptop.levels()), ("Slow", SLOW));

    laptop.choose("quiet");
    hardware.cycle_preset().unwrap();
    assert_eq!(active(), "Default");
    assert_eq!((laptop.mode().as_str(), laptop.levels()), ("quiet", LENOVO));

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
