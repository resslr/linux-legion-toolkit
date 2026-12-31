use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
};

use llt_core::{
    Error, FeatureId, Status, Sysfs,
    custom::{self, Preset},
    features, gpu_mode,
};
use tempfile::TempDir;

const LEGION: &str = "bus/platform/drivers/legion/legion";
const BATTERY: &str = "class/power_supply/BAT0";

const LOGO: &str = "class/leds/platform::ylogo";
const PORTS: &str = "class/leds/platform::ioport";
const IDEAPAD_LEDS: &str = "bus/platform/drivers/ideapad_acpi/VPC2004:00/leds";
const POWER_LIMIT: &str =
    "class/firmware-attributes/lenovo-wmi-other-0/attributes/ppt_pl1_spl/current_value";

const LENOVO_CURVE: [u8; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 8, 8];

fn fan_point(index: usize) -> String {
    format!("class/hwmon/hwmon9/pwm1_auto_point{}_pwm", index + 1)
}

struct Fake(TempDir);

impl Fake {
    fn new() -> Self {
        let fake = Self(TempDir::new().unwrap());
        for (path, value) in [
            ("class/dmi/id/sys_vendor", "LENOVO"),
            ("class/dmi/id/product_name", "83KY"),
            ("class/dmi/id/product_version", "Legion 7 16IAX10"),
            ("class/dmi/id/bios_version", "RXCN79WW"),
        ] {
            fake.set(path, value);
        }
        fake
    }

    fn full() -> Self {
        let fake = Self::new();
        let limit = "class/firmware-attributes/lenovo-wmi-other-0/attributes";
        let hwmon = "class/hwmon/hwmon6";
        let ideapad = "bus/platform/drivers/ideapad_acpi/VPC2004:00";
        for (path, value) in [
            ("firmware/acpi/platform_profile".into(), "performance"),
            (
                "firmware/acpi/platform_profile_choices".into(),
                "low-power balanced performance max-power custom",
            ),
            ("class/power_supply/ADP0/type".into(), "Mains"),
            ("class/power_supply/ADP0/online".into(), "1"),
            (format!("{BATTERY}/type"), "Battery"),
            (
                format!("{BATTERY}/charge_types"),
                "Fast [Standard] Long_Life",
            ),
            (format!("{BATTERY}/capacity"), "80"),
            (format!("{BATTERY}/status"), "Not charging"),
            (format!("{BATTERY}/energy_full"), "90000000"),
            (format!("{BATTERY}/energy_full_design"), "100000000"),
            (format!("{ideapad}/usb_charging"), "1"),
            (format!("{ideapad}/fn_lock"), "0"),
            (format!("{LEGION}/issupportgsync"), "2"),
            (format!("{LEGION}/issupportigpumode"), "3"),
            (format!("{LEGION}/gsync"), "1"),
            (format!("{LEGION}/igpumode"), "0"),
            (format!("{LEGION}/winkey"), "1"),
            (format!("{LEGION}/touchpad"), "1"),
            (format!("{LOGO}/max_brightness"), "1"),
            (format!("{LOGO}/brightness"), "1"),
            (format!("{PORTS}/max_brightness"), "2"),
            (format!("{PORTS}/brightness"), "0"),
            (format!("{limit}/ppt_pl1_spl/current_value"), "70"),
            (format!("{limit}/ppt_pl1_spl/default_value"), "70"),
            (format!("{limit}/ppt_pl1_spl/min_value"), "50"),
            (format!("{limit}/ppt_pl1_spl/max_value"), "110"),
            (format!("{limit}/ppt_pl1_spl/scalar_increment"), "1"),
            (format!("{limit}/ppt_pl1_tau/current_value"), "56"),
            (format!("{limit}/ppt_pl1_tau/min_value"), "0"),
            (format!("{limit}/ppt_pl1_tau/max_value"), "0"),
            (format!("{hwmon}/name"), "lenovo_wmi_other"),
            (format!("{hwmon}/fan1_input"), "2300"),
            (format!("{hwmon}/fan1_max"), "5700"),
        ] {
            fake.set(&path, value);
        }
        fake.add_custom_mode();
        fake
    }

    fn add_custom_mode(&self) {
        let handler = "class/platform-profile/platform-profile-0";
        self.set(&format!("{handler}/choices"), "balanced custom");
        symlink(
            self.0.path().join("firmware/acpi/platform_profile"),
            self.0.path().join(format!("{handler}/profile")),
        )
        .unwrap();
        self.set(&format!("{LEGION}/fancurve_speed_unit"), "level");
        self.set(&format!("{LEGION}/fan_fullspeed"), "1");
        self.set(
            &format!("{LEGION}/fan1_level_rpm_table"),
            "1700 1900 2000 2300 2500 2900 3500 4000 4900 5700",
        );
        self.set(
            &format!("{LEGION}/cpu_longterm_powerlimit_defaults"),
            "low-power:55 balanced:70 performance:95 max-power:205 custom:70",
        );
        self.set("class/hwmon/hwmon9/name", "legion_hwmon");
        for (index, pwm) in [25, 51, 76, 102, 127, 153, 178, 204, 204, 204]
            .iter()
            .enumerate()
        {
            self.set(&fan_point(index), &pwm.to_string());
        }
    }

    fn add_keyboard(&self, product: &str, descriptor: &[u8]) {
        let device = "class/hidraw/hidraw0/device";
        let id = format!("HID_ID=0003:0000048D:{product}");
        self.set(&format!("{device}/uevent"), &id);
        let path = self.0.path().join(device).join("report_descriptor");
        fs::write(path, descriptor).unwrap();
    }

    fn add_usb(&self, name: &str, removable: &str, class: u8) {
        let device = format!("bus/usb/devices/{name}");
        self.set(&format!("{device}/removable"), removable);
        self.set(&format!("{device}/authorized"), "1");
        let descriptors = [9, 4, 0, 0, 1, class, 1, 0, 0];
        let path = self.0.path().join(device).join("descriptors");
        fs::write(path, descriptors).unwrap();
    }

    fn set(&self, path: &str, value: &str) {
        let path = self.0.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("{value}\n")).unwrap();
    }

    fn get(&self, path: &str) -> String {
        fs::read_to_string(self.0.path().join(path)).unwrap()
    }

    fn sys(&self) -> Sysfs {
        Sysfs::new(self.0.path())
    }

    fn value(&self, id: FeatureId) -> String {
        features::read(&self.sys(), id).unwrap().value
    }
}

#[test]
fn reads_a_full_machine() {
    let status = Status::read(&Fake::full().sys()).unwrap();
    let values: Vec<_> = status
        .features
        .iter()
        .map(|f| (f.id.name(), f.value.as_str()))
        .collect();
    assert_eq!(
        values,
        [
            ("power-mode", "performance"),
            ("battery", "normal"),
            ("hybrid-mode", "on"),
            ("always-on-usb", "on"),
            ("fn-lock", "off"),
            ("win-key", "off"),
            ("touchpad-lock", "off"),
            ("panel-logo-backlight", "on"),
        ]
    );
    assert!(status.problems.is_empty(), "{:?}", status.problems);
    assert_eq!(status.fans[0].max_rpm, Some(5700));
    assert_eq!(status.battery.unwrap().charge.health_percent, Some(90.0));
    assert_eq!(status.limits[0].range.unwrap().max, 110);
    assert_eq!(status.limits[1].range, None);
}

#[test]
fn machine_without_drivers_has_no_features() {
    let fake = Fake::new();
    let status = Status::read(&fake.sys()).unwrap();
    assert!(status.features.is_empty() && status.problems.is_empty());
    assert!(matches!(
        features::read(&fake.sys(), FeatureId::HybridMode),
        Err(Error::Unsupported(FeatureId::HybridMode))
    ));
}

#[test]
fn hybrid_mode_combines_mux_and_igpu_mode() {
    let fake = Fake::full();
    for (gsync, igpu, expected) in [
        ("1", "0", "on"),
        ("1", "1", "onigpuonly"),
        ("1", "2", "onauto"),
        ("0", "0", "off"),
        ("0", "1", "off"),
    ] {
        fake.set(&format!("{LEGION}/gsync"), gsync);
        fake.set(&format!("{LEGION}/igpumode"), igpu);
        assert_eq!(fake.value(FeatureId::HybridMode), expected);
    }
}

#[test]
fn locks_are_the_inverse_of_enabled() {
    let fake = Fake::full();
    fake.set(&format!("{LEGION}/winkey"), "0");
    assert_eq!(fake.value(FeatureId::WinKey), "on");
}

#[test]
fn peripheral_batteries_are_ignored() {
    let fake = Fake::full();
    fake.set("class/power_supply/AAA_mouse/type", "Battery");
    fake.set("class/power_supply/AAA_mouse/scope", "Device");
    assert_eq!(fake.value(FeatureId::Battery), "normal");
}

#[test]
fn unexpected_values_are_reported_not_guessed() {
    let fake = Fake::full();
    fake.set("firmware/acpi/platform_profile", "brand-new");
    let status = Status::read(&fake.sys()).unwrap();
    assert_eq!(status.problems.len(), 1);
    assert!(status.problems[0].contains("brand-new"));
}

#[test]
fn set_writes_kernel_values() {
    let fake = Fake::full();
    let sys = fake.sys();
    features::set(&sys, FeatureId::PowerMode, "quiet").unwrap();
    assert_eq!(fake.get("firmware/acpi/platform_profile"), "low-power");
    features::set(&sys, FeatureId::FnLock, "on").unwrap();
    assert_eq!(fake.value(FeatureId::FnLock), "on");
    assert!(features::set(&sys, FeatureId::Battery, "conservation").is_err());
    assert_eq!(fake.get(&format!("{BATTERY}/charge_types")), "Long_Life");
}

#[test]
fn toggles_write_what_the_driver_expects() {
    let fake = Fake::full();
    for (id, path, on, off) in [
        (FeatureId::AlwaysOnUsb, "usb_charging", "1", "0"),
        (FeatureId::WinKey, "winkey", "0", "1"),
        (FeatureId::TouchpadLock, "touchpad", "0", "1"),
    ] {
        let dir = match id {
            FeatureId::AlwaysOnUsb => "bus/platform/drivers/ideapad_acpi/VPC2004:00",
            _ => LEGION,
        };
        for (value, raw) in [("on", on), ("off", off)] {
            features::set(&fake.sys(), id, value).unwrap();
            assert_eq!(fake.get(&format!("{dir}/{path}")), raw, "{id} {value}");
        }
    }
}

#[test]
fn switches_of_other_models_need_their_attribute() {
    let fake = Fake::full();
    for (id, attribute) in [
        (FeatureId::FlipToStart, "flip_to_start"),
        (FeatureId::OverDrive, "overdrive"),
    ] {
        assert!(matches!(
            features::set(&fake.sys(), id, "on"),
            Err(Error::Unsupported(_))
        ));
        let path = format!("{LEGION}/{attribute}");
        fake.set(&path, "0");
        for (value, raw) in [("on", "1"), ("off", "0")] {
            features::set(&fake.sys(), id, value).unwrap();
            assert_eq!(fake.get(&path), raw);
            assert_eq!(fake.value(id), value);
        }
    }
}

#[test]
fn the_camera_switch_only_touches_built_in_cameras() {
    let (fake, id) = (Fake::full(), FeatureId::Camera);
    let authorized = |name: &str| {
        let value = fake.get(&format!("bus/usb/devices/{name}/authorized"));
        value.trim().to_owned()
    };
    let unsupported = || matches!(features::read(&fake.sys(), id), Err(Error::Unsupported(_)));
    fake.add_usb("3-1", "removable", 0x0e);
    fake.add_usb("3-2", "fixed", 0x03);
    assert!(unsupported());

    fake.add_usb("3-3", "fixed", 0x0e);
    fake.add_usb("3-4", "fixed", 0x0e);
    assert_eq!(fake.value(id), "on");
    features::set(&fake.sys(), id, "off").unwrap();
    assert_eq!(fake.value(id), "off");
    assert_eq!(
        ["3-1", "3-2", "3-3", "3-4"].map(authorized),
        ["1", "1", "0", "0"]
    );

    fake.set("bus/usb/devices/3-4/authorized", "1");
    assert_eq!(fake.value(id), "on");
    features::set(&fake.sys(), id, "on").unwrap();
    assert_eq!(authorized("3-3"), "1");

    fake.set("class/dmi/id/sys_vendor", "Other");
    assert!(unsupported());
}

#[test]
fn instant_boot_combines_both_chargers() {
    let fake = Fake::full();
    let id = FeatureId::InstantBoot;
    let ac = format!("{LEGION}/instant_boot_ac");
    let usb = format!("{LEGION}/instant_boot_usb_pd");
    fake.set(&ac, "1");
    assert!(matches!(
        features::read(&fake.sys(), id),
        Err(Error::Unsupported(_))
    ));
    fake.set(&usb, "0");
    assert_eq!(fake.value(id), "acadapter");
    for (value, raw) in [
        ("acadapterandusbpowerdelivery", ("1", "1")),
        ("usbpowerdelivery", ("0", "1")),
        ("off", ("0", "0")),
        ("acadapter", ("1", "0")),
    ] {
        features::set(&fake.sys(), id, value).unwrap();
        assert_eq!((fake.get(&ac).as_str(), fake.get(&usb).as_str()), raw);
        assert_eq!(fake.value(id), value);
    }
    let read_only = fs::Permissions::from_mode(0o444);
    fs::set_permissions(fake.0.path().join(&usb), read_only).unwrap();
    assert!(features::set(&fake.sys(), id, "usbpowerdelivery").is_err());
    assert_eq!(fake.value(id), "acadapter");
}

#[test]
fn lights_use_the_levels_of_the_driver() {
    let fake = Fake::full();
    let level = |light: &str| fake.get(&format!("{light}/brightness"));
    let switch = |id, value| {
        features::set(&fake.sys(), id, value).unwrap();
        assert_eq!(fake.value(id), value);
    };
    switch(FeatureId::PanelLogoBacklight, "off");
    assert_eq!(level(LOGO), "0");
    switch(FeatureId::PanelLogoBacklight, "on");
    assert_eq!(level(LOGO), "1");

    fake.set(&format!("{LOGO}/max_brightness"), "2");
    assert_eq!(fake.value(FeatureId::PanelLogoBacklight), "on");
    switch(FeatureId::PanelLogoBacklight, "on");
    assert_eq!(level(LOGO), "2");

    fake.set(&format!("{PORTS}/brightness"), "1");
    assert_eq!(fake.value(FeatureId::PortsBacklight), "off");
    switch(FeatureId::PortsBacklight, "on");
    assert_eq!(level(PORTS), "2");
    switch(FeatureId::PortsBacklight, "off");
    assert_eq!(level(PORTS), "1");
}

#[test]
fn lights_the_firmware_does_not_have_are_left_alone() {
    let fake = Fake::full();
    let ports = features::set(&fake.sys(), FeatureId::PortsBacklight, "on");
    assert!(matches!(ports, Err(Error::Unsupported(_))));
    assert_eq!(fake.get(&format!("{PORTS}/brightness")), "0\n");

    fake.set(&format!("{LOGO}/brightness"), "7");
    assert!(matches!(
        features::read(&fake.sys(), FeatureId::PanelLogoBacklight),
        Err(Error::Parse { .. })
    ));
    fake.set("class/dmi/id/product_name", "82JU");
    fake.set("class/dmi/id/product_version", "Legion 5 15ACH6H");
    assert!(
        features::read(&fake.sys(), FeatureId::PanelLogoBacklight)
            .is_err_and(|e| matches!(e, Error::Unsupported(_)))
    );
}

#[test]
fn the_white_backlight_has_the_levels_of_the_driver() {
    let id = FeatureId::WhiteKeyboardBacklight;
    let fake = Fake::full();
    let unsupported =
        |fake: &Fake| matches!(features::read(&fake.sys(), id), Err(Error::Unsupported(_)));
    assert!(unsupported(&fake));
    let own = format!("{LEGION}/leds/platform::kbd_backlight_1");
    let ideapad = format!("{IDEAPAD_LEDS}/platform::kbd_backlight");
    for (light, max, levels) in [
        (&own, "2", &[("off", "0"), ("low", "1"), ("high", "2")][..]),
        (&ideapad, "1", &[("off", "0"), ("on", "1")]),
    ] {
        fake.set(&format!("{light}/max_brightness"), max);
        fake.set(&format!("{light}/brightness"), "0");
        let feature = features::read(&fake.sys(), id).unwrap();
        let expected: Vec<_> = levels.iter().map(|(value, _)| *value).collect();
        assert_eq!(feature.values(), expected);
        for (value, raw) in levels.iter().rev() {
            features::set(&fake.sys(), id, value).unwrap();
            assert_eq!(fake.get(&format!("{light}/brightness")).trim(), *raw);
        }
    }
    assert!(features::set(&fake.sys(), id, "high").is_err());
    fake.set(&format!("{ideapad}/brightness"), "3");
    assert!(matches!(
        features::read(&fake.sys(), id),
        Err(Error::Parse { .. })
    ));
}

#[test]
fn the_white_backlight_is_hidden_on_color_keyboards() {
    let fake = Fake::full();
    let light = format!("{LEGION}/leds/platform::kbd_backlight");
    fake.set(&format!("{light}/max_brightness"), "2");
    fake.set(&format!("{light}/brightness"), "0");
    let shown = |fake: &Fake| {
        let status = Status::read(&fake.sys()).unwrap();
        let id = FeatureId::WhiteKeyboardBacklight;
        (status.features.iter().any(|f| f.id == id), status.lighting)
    };
    assert_eq!(shown(&fake), (true, false));
    fake.add_keyboard("0000C193", &[0x85, 0x07, 0x96, 0xBF, 0x03, 0xB1, 0x00]);
    assert_eq!(shown(&fake), (false, true));
    let four_zones = [
        0xA1, 0x01, 0x85, 0xCC, 0x75, 0x08, 0x95, 0x20, 0xB1, 0x00, 0xC0,
    ];
    fake.add_keyboard("0000C985", &four_zones);
    assert_eq!(shown(&fake), (false, true));
    fake.add_keyboard("0000C100", &four_zones);
    assert_eq!(shown(&fake), (true, false));
}

#[test]
fn a_gpu_mode_change_waits_for_the_restart() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    let (sys, state) = (fake.sys(), state.path());
    assert!(gpu_mode::request(&sys, state, "off").is_err());
    assert!(!state.join("gpu-mode.json").exists());

    fake.set("bus/pci/devices/0000:02:00.0/vendor", "0x10de");
    fake.set("bus/pci/devices/0000:02:00.0/class", "0x030000");
    fake.set("bus/pci/devices/0000:02:00.0/driver/uevent", "");
    gpu_mode::request(&sys, state, "off").unwrap();
    assert_eq!(fake.get(&format!("{LEGION}/gsync")), "0");
    fake.set(&format!("{LEGION}/gsync"), "1");
    let shown = |fake: &Fake| {
        let mut status = Status::read(&fake.sys()).unwrap();
        gpu_mode::show_requested(&mut status, state);
        let feature = status
            .features
            .into_iter()
            .find(|f| f.id == FeatureId::HybridMode)
            .unwrap();
        (feature.value, feature.requested)
    };
    assert_eq!(shown(&fake), ("on".into(), Some("off".into())));

    gpu_mode::request(&sys, state, "on").unwrap();
    assert_eq!(shown(&fake), ("on".into(), None));

    let other_boot = r#"{"boot":"another","value":"off"}"#;
    fs::write(state.join("gpu-mode.json"), other_boot).unwrap();
    assert_eq!(shown(&fake), ("on".into(), None));
}

#[test]
fn high_power_modes_need_the_adapter() {
    let fake = Fake::full();
    fake.set("firmware/acpi/platform_profile", "balanced");
    fake.set("class/power_supply/ADP0/online", "0");
    for mode in ["performance", "extreme", "godmode"] {
        assert!(matches!(
            features::set(&fake.sys(), FeatureId::PowerMode, mode),
            Err(Error::NotAllowed(_))
        ));
    }
    assert_eq!(fake.value(FeatureId::PowerMode), "balance");
    features::set(&fake.sys(), FeatureId::PowerMode, "quiet").unwrap();
}

#[test]
fn refused_changes_write_nothing() {
    let fake = Fake::full();
    let before = Status::read(&fake.sys()).unwrap();
    for (id, value) in [
        (FeatureId::PowerMode, "nonsense"),
        (FeatureId::HybridMode, "off"),
        (FeatureId::HybridMode, "onigpuonly"),
        (FeatureId::HybridMode, "onauto"),
    ] {
        assert!(features::set(&fake.sys(), id, value).is_err(), "{id}");
    }
    assert_eq!(Status::read(&fake.sys()).unwrap(), before);
}

fn use_preset(sys: &Sysfs, state: &Path, name: Option<&str>) -> llt_core::Result<()> {
    custom::remember(state, &custom::activate(sys, state, name)?)
}

fn curve_of(sys: &Sysfs, state: &Path) -> [u8; 10] {
    custom::read(sys, state).unwrap().fan_curve.unwrap().levels
}

fn preset(name: &str, watts: i32, fan_curve: Option<[u8; 10]>) -> Preset {
    Preset {
        name: name.into(),
        limits: BTreeMap::from([("ppt_pl1_spl".into(), watts)]),
        fan_curve,
    }
}

#[test]
fn a_preset_is_saved_and_applied() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    let (sys, state) = (fake.sys(), state.path());
    let before = custom::read(&sys, state).unwrap();
    assert!(!before.on && before.blocked.is_none() && !custom::configured(state));
    assert_eq!(before.presets.presets[0].limits["ppt_pl1_spl"], 70);
    assert_eq!(before.power_modes["performance"]["ppt_pl1_spl"], 95);
    assert!(!before.power_modes.contains_key("extreme"));

    let curve = [1, 1, 2, 3, 5, 6, 8, 9, 10, 10];
    custom::save(&sys, state, "", preset(" Gaming ", 100, Some(curve))).unwrap();
    assert_eq!(fake.get(POWER_LIMIT), "70\n");
    use_preset(&sys, state, Some("Gaming")).unwrap();
    let after = custom::read(&sys, state).unwrap();
    assert!(after.on);
    assert_eq!(after.presets.active, "Gaming");
    assert_eq!(custom::active(&sys, state).as_deref(), Some("Gaming"));
    let fans = after.fan_curve.unwrap();
    assert_eq!((fans.levels, fans.default), (curve, LENOVO_CURVE));
    assert_eq!(fake.get(&format!("{LEGION}/fan_fullspeed")), "0");
    assert_eq!(fake.get(POWER_LIMIT), "100");

    custom::save(&sys, state, "Gaming", preset("Play", 90, Some(curve))).unwrap();
    assert!(custom::delete(&sys, state, "Play").is_err());
    use_preset(&sys, state, Some("Default")).unwrap();
    assert_eq!(fake.get(POWER_LIMIT), "70");
    custom::delete(&sys, state, "Play").unwrap();
    use_preset(&sys, state, None).unwrap();
    assert!(custom::leave(&sys, state).unwrap());
    assert!(!custom::leave(&sys, state).unwrap());
    let restored = custom::read(&sys, state).unwrap().fan_curve.unwrap();
    assert_eq!(restored.levels, LENOVO_CURVE);
    assert_eq!(custom::read(&sys, state).unwrap().presets.presets.len(), 1);
}

#[test]
fn unsafe_presets_are_refused() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    let too_slow = Some([1, 1, 1, 1, 1, 1, 1, 1, 1, 1]);
    for bad in [
        preset("Slow", 70, too_slow),
        preset("Hot", 111, None),
        preset("", 70, None),
        preset("Default", 70, None),
        Preset {
            limits: BTreeMap::from([("ppt_pl1_tau".into(), 10)]),
            ..preset("Fixed", 70, None)
        },
    ] {
        assert!(custom::save(&fake.sys(), state.path(), "", bad).is_err());
    }
    assert!(!custom::configured(state.path()));
}

#[test]
fn only_known_limits_can_be_changed() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    let dir = POWER_LIMIT.replace("ppt_pl1_spl/current_value", "dgpu_enable");
    for (name, value) in [
        ("current_value", "1"),
        ("min_value", "0"),
        ("max_value", "1"),
    ] {
        fake.set(&format!("{dir}/{name}"), value);
    }
    let custom = custom::read(&fake.sys(), state.path()).unwrap();
    assert!(custom.limits.iter().all(|limit| limit.id != "dgpu_enable"));
    let mut risky = preset("Risky", 70, None);
    risky.limits.insert("dgpu_enable".into(), 0);
    assert!(custom::save(&fake.sys(), state.path(), "", risky).is_err());
}

#[test]
fn a_failed_preset_leaves_custom_mode() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    let point = fake.0.path().join(fan_point(9));
    fs::set_permissions(&point, fs::Permissions::from_mode(0o444)).unwrap();
    let faster = preset("Fast", 70, Some([2, 3, 4, 5, 6, 7, 8, 9, 10, 10]));
    custom::save(&fake.sys(), state.path(), "", faster).unwrap();
    let error = use_preset(&fake.sys(), state.path(), Some("Fast")).unwrap_err();
    assert!(
        error.to_string().contains("went back to Performance"),
        "{error}"
    );
    assert!(!error.plain().contains(fake.0.path().to_str().unwrap()));
    assert_eq!(fake.value(FeatureId::PowerMode), "performance");
    let custom = custom::read(&fake.sys(), state.path()).unwrap();
    assert_eq!(custom.presets.active, "Default");
    assert_eq!(custom.fan_curve.unwrap().levels, LENOVO_CURVE);
}

#[test]
fn a_refused_preset_is_not_saved() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    let (sys, state) = (fake.sys(), state.path());
    let point = fake.0.path().join(fan_point(9));
    fs::set_permissions(&point, fs::Permissions::from_mode(0o444)).unwrap();
    let faster = preset("Fast", 70, Some([2, 3, 4, 5, 6, 7, 8, 9, 10, 10]));
    assert!(custom::save_in_use(&sys, state, "", faster).is_err());
    let custom = custom::read(&sys, state).unwrap();
    assert_eq!(custom.presets.presets.len(), 1);
}

#[test]
fn the_curve_is_not_restored_while_extreme_hides_it() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    let (sys, state) = (fake.sys(), state.path());
    let quiet = [1, 1, 1, 1, 1, 1, 1, 1, 3, 5];
    custom::save(&sys, state, "", preset("Quiet", 70, Some(quiet))).unwrap();
    use_preset(&sys, state, Some("Quiet")).unwrap();
    features::set(&sys, FeatureId::PowerMode, "extreme").unwrap();
    assert!(!custom::leave(&sys, state).unwrap());
    assert_eq!(curve_of(&sys, state), quiet);
    features::set(&sys, FeatureId::PowerMode, "balance").unwrap();
    assert!(custom::leave(&sys, state).unwrap());
    assert_eq!(curve_of(&sys, state), LENOVO_CURVE);
}

#[test]
fn a_preset_in_use_can_change_on_battery() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    let (sys, state) = (fake.sys(), state.path());
    use_preset(&sys, state, None).unwrap();
    fake.set("class/power_supply/ADP0/online", "0");
    custom::save_in_use(&sys, state, "Default", preset("Default", 60, None)).unwrap();
    assert_eq!(fake.value(FeatureId::PowerMode), "godmode");
    assert_eq!(fake.get(POWER_LIMIT), "60");
}

#[test]
fn unknown_fan_curve_units_are_never_written() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    fake.set(&format!("{LEGION}/fancurve_speed_unit"), "percent");
    let custom = custom::read(&fake.sys(), state.path()).unwrap();
    assert!(custom.fan_curve.is_none());
    assert_eq!(custom.presets.presets[0].fan_curve, None);
    let curve = Some([1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    custom::save(&fake.sys(), state.path(), "", preset("Fans", 70, curve)).unwrap();
    assert!(use_preset(&fake.sys(), state.path(), Some("Fans")).is_err());
    assert_eq!(fake.get(&fan_point(9)), "204\n");
}

#[test]
fn a_curve_that_cannot_be_backed_up_is_never_replaced() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    let (sys, state) = (fake.sys(), state.path());
    fake.set(&fan_point(0), "0");
    let unusual = curve_of(&sys, state);
    let quiet = preset("Quiet", 70, Some([1, 1, 1, 1, 1, 1, 1, 1, 3, 5]));
    custom::save(&sys, state, "", quiet).unwrap();
    let error = use_preset(&sys, state, Some("Quiet")).unwrap_err();
    assert!(error.to_string().contains("backed up"), "{error}");
    assert_eq!(curve_of(&sys, state), unusual);
    assert_eq!(fake.value(FeatureId::PowerMode), "performance");
    assert!(!state.join("fan-curve.json").exists());
}

#[test]
fn a_curve_that_was_not_restored_is_always_reported() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    let (sys, state) = (fake.sys(), state.path());
    let profile = "firmware/acpi/platform_profile";
    custom::save(&sys, state, "", preset("Any", 70, None)).unwrap();
    fake.set(profile, "custom");
    let read_only = fs::Permissions::from_mode(0o444);
    fs::set_permissions(fake.0.path().join(profile), read_only).unwrap();
    fs::write(state.join("fan-curve.json"), "broken").unwrap();
    fs::write(state.join("fan-curve-replaced.json"), "true").unwrap();
    let error = custom::activate(&sys, state, None).unwrap_err().to_string();
    assert!(error.contains("press Fn+Q"), "{error}");
    assert!(error.contains("fan curve was not restored"), "{error}");
}
