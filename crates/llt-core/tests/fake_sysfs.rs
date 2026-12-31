use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
};

use llt_core::{
    Error, FeatureId, Status, Sysfs,
    custom::{self, Preset},
    features,
};
use tempfile::TempDir;

const IDEAPAD: &str = "bus/platform/drivers/ideapad_acpi/VPC2004:00";
const BATTERY: &str = "class/power_supply/BAT0";

const POWER_LIMIT: &str =
    "class/firmware-attributes/lenovo-wmi-other-0/attributes/ppt_pl1_spl/current_value";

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
            (format!("{IDEAPAD}/usb_charging"), "1"),
            (format!("{IDEAPAD}/fn_lock"), "0"),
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

    fn lock(&self, path: &str) {
        let read_only = fs::Permissions::from_mode(0o444);
        fs::set_permissions(self.0.path().join(path), read_only).unwrap();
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
            ("always-on-usb", "on"),
            ("fn-lock", "off"),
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
        features::read(&fake.sys(), FeatureId::FnLock),
        Err(Error::Unsupported(FeatureId::FnLock))
    ));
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

fn add_touchpad(fake: &Fake, name: &str, bus: &str, keys: &str, properties: &str) -> String {
    let dir = format!("class/input/{name}");
    for (file, text) in [
        ("id/bustype", bus),
        ("capabilities/key", keys),
        ("capabilities/abs", "2e0800000000003"),
        ("properties", properties),
        ("inhibited", "0"),
    ] {
        fake.set(&format!("{dir}/{file}"), text);
    }
    format!("{dir}/inhibited")
}

#[test]
fn the_touchpad_lock_only_touches_built_in_touchpads() {
    const TOUCHPAD: &str = "e520 10000 0 0 0 0";
    const PEN_TABLET: &str = "e521 10000 0 0 0 0";
    let (fake, id) = (Fake::full(), FeatureId::TouchpadLock);
    let others = [
        add_touchpad(&fake, "input1", "0003", TOUCHPAD, "5"),
        add_touchpad(&fake, "input2", "0005", TOUCHPAD, "5"),
        add_touchpad(&fake, "input3", "0018", TOUCHPAD, "2"),
        add_touchpad(&fake, "input4", "0018", PEN_TABLET, "5"),
        add_touchpad(&fake, "input5", "0018", "30000 0 0 0 0", "0"),
    ];
    assert!(matches!(
        features::set(&fake.sys(), id, "on"),
        Err(Error::Unsupported(_))
    ));
    let own = add_touchpad(&fake, "input6", "0018", TOUCHPAD, "5");
    for (value, raw) in [("on", "1"), ("off", "0"), ("on", "1")] {
        features::set(&fake.sys(), id, value).unwrap();
        assert_eq!(
            (fake.get(&own).as_str(), fake.value(id)),
            (raw, value.into())
        );
    }
    assert!(others.iter().all(|other| fake.get(other) == "0\n"));
}

#[test]
fn flip_to_start_only_changes_its_own_byte() {
    let (fake, id) = (Fake::full(), FeatureId::FlipToStart);
    let variable = "firmware/efi/efivars/FBSWIF-d743491e-f484-4952-a87d-8d5dd189b70c";
    let path = fake.0.path().join(variable);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    assert!(matches!(
        features::set(&fake.sys(), id, "on"),
        Err(Error::Unsupported(_))
    ));
    fs::write(&path, [7, 0, 0, 0, 1, 9, 0, 0]).unwrap();
    assert_eq!(fake.value(id), "on");
    fake.lock(variable);
    features::set(&fake.sys(), id, "on").unwrap();
    assert!(features::set(&fake.sys(), id, "off").is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    features::set(&fake.sys(), id, "off").unwrap();
    assert_eq!(fs::read(&path).unwrap(), [7, 0, 0, 0, 0, 9, 0, 0]);
    assert_eq!(fake.value(id), "off");

    for unknown in [
        &[7, 0, 0, 0, 2, 0, 0, 0][..],
        &[6, 0, 0, 0, 1, 0, 0, 0],
        &[7, 0, 0, 0, 1],
        &[],
    ] {
        fs::write(&path, unknown).unwrap();
        assert!(matches!(
            features::set(&fake.sys(), id, "on"),
            Err(Error::Parse { .. })
        ));
        assert_eq!(fs::read(&path).unwrap(), unknown);
    }
}

#[test]
fn the_white_backlight_has_the_levels_of_the_driver() {
    let id = FeatureId::WhiteKeyboardBacklight;
    let fake = Fake::full();
    let unsupported =
        |fake: &Fake| matches!(features::read(&fake.sys(), id), Err(Error::Unsupported(_)));
    assert!(unsupported(&fake));
    let light = format!("{IDEAPAD}/leds/platform::kbd_backlight");
    for (max, levels) in [
        ("2", &[("off", "0"), ("low", "1"), ("high", "2")][..]),
        ("1", &[("off", "0"), ("on", "1")]),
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
    fake.set(&format!("{light}/brightness"), "3");
    assert!(matches!(
        features::read(&fake.sys(), id),
        Err(Error::Parse { .. })
    ));
}

#[test]
fn the_white_backlight_is_hidden_on_color_keyboards() {
    let fake = Fake::full();
    let light = format!("{IDEAPAD}/leds/platform::kbd_backlight");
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
    for id in [FeatureId::PowerMode, FeatureId::FnLock] {
        assert!(features::set(&fake.sys(), id, "nonsense").is_err(), "{id}");
    }
    assert_eq!(Status::read(&fake.sys()).unwrap(), before);
}

fn use_preset(sys: &Sysfs, state: &Path, name: Option<&str>) -> llt_core::Result<()> {
    custom::remember(state, &custom::activate(sys, state, name)?)
}

fn preset(name: &str, watts: i32) -> Preset {
    Preset {
        name: name.into(),
        limits: BTreeMap::from([("ppt_pl1_spl".into(), watts)]),
    }
}

#[test]
fn a_preset_is_saved_and_applied() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    let (sys, state) = (fake.sys(), state.path());
    let before = custom::read(&sys, state).unwrap();
    assert!(!before.on && before.blocked.is_none() && !custom::configured(state));
    assert_eq!(before.presets.presets[0].limits["ppt_pl1_spl"], 70);

    custom::save(&sys, state, "", preset(" Gaming ", 100)).unwrap();
    assert_eq!(fake.get(POWER_LIMIT), "70\n");
    use_preset(&sys, state, Some("Gaming")).unwrap();
    let after = custom::read(&sys, state).unwrap();
    assert!(after.on);
    assert_eq!(after.presets.active, "Gaming");
    assert_eq!(custom::active(&sys, state).as_deref(), Some("Gaming"));
    assert_eq!(fake.get(POWER_LIMIT), "100");

    custom::save(&sys, state, "Gaming", preset("Play", 90)).unwrap();
    assert!(custom::delete(&sys, state, "Play").is_err());
    use_preset(&sys, state, Some("Default")).unwrap();
    assert_eq!(fake.get(POWER_LIMIT), "70");
    custom::delete(&sys, state, "Play").unwrap();
    assert_eq!(custom::read(&sys, state).unwrap().presets.presets.len(), 1);
}

#[test]
fn a_locked_power_mode_is_always_reported() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    fake.set("firmware/acpi/platform_profile", "custom");
    fake.lock("firmware/acpi/platform_profile");
    fake.set(POWER_LIMIT, "90");
    fake.lock(POWER_LIMIT);
    let error = custom::activate(&fake.sys(), state.path(), None).unwrap_err();
    assert!(error.to_string().contains("press Fn+Q"), "{error}");
}

#[test]
fn presets_of_older_versions_lose_only_their_fan_curve() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    let (sys, state) = (fake.sys(), state.path());
    let old = r#"{"active": "Old", "presets": [{"name": "Old",
        "limits": {"ppt_pl1_spl": 95}, "fan_curve": [1, 1, 1, 1, 1, 1, 1, 1, 3, 5]}]}"#;
    fs::write(state.join("custom-mode.json"), old).unwrap();
    assert_eq!(
        custom::read(&sys, state).unwrap().presets.presets,
        [preset("Old", 95)]
    );
    use_preset(&sys, state, None).unwrap();
    assert_eq!(fake.get(POWER_LIMIT), "95");
}

#[test]
fn unsafe_presets_are_refused() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    for bad in [
        preset("Hot", 111),
        preset("", 70),
        preset("Default", 70),
        Preset {
            limits: BTreeMap::from([("ppt_pl1_tau".into(), 10)]),
            ..preset("Fixed", 70)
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
    let mut risky = preset("Risky", 70);
    risky.limits.insert("dgpu_enable".into(), 0);
    assert!(custom::save(&fake.sys(), state.path(), "", risky).is_err());
}

#[test]
fn a_failed_preset_leaves_custom_mode() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    fake.lock(POWER_LIMIT);
    let faster = preset("Fast", 100);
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
}

#[test]
fn a_refused_preset_is_not_saved() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    let (sys, state) = (fake.sys(), state.path());
    fake.lock(POWER_LIMIT);
    let faster = preset("Fast", 100);
    assert!(custom::save_in_use(&sys, state, "", faster).is_err());
    let custom = custom::read(&sys, state).unwrap();
    assert_eq!(custom.presets.presets.len(), 1);
}

#[test]
fn a_preset_in_use_can_change_on_battery() {
    let (fake, state) = (Fake::full(), TempDir::new().unwrap());
    let (sys, state) = (fake.sys(), state.path());
    use_preset(&sys, state, None).unwrap();
    fake.set("class/power_supply/ADP0/online", "0");
    custom::save_in_use(&sys, state, "Default", preset("Default", 60)).unwrap();
    assert_eq!(fake.value(FeatureId::PowerMode), "godmode");
    assert_eq!(fake.get(POWER_LIMIT), "60");
}
