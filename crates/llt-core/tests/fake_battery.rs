use std::{
    fs,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use llt_core::{
    Sysfs,
    battery::{self, Battery, Tracker},
    charger,
};
use tempfile::TempDir;

struct Supplies(TempDir);

impl Supplies {
    fn new() -> Self {
        let supplies = Self(TempDir::new().unwrap());
        supplies.set("ADP0", &[("type", "Mains"), ("online", "1")]);
        supplies
    }

    fn set(&self, name: &str, values: &[(&str, &str)]) {
        let dir = self.0.path().join("class/power_supply").join(name);
        fs::create_dir_all(&dir).unwrap();
        for (file, value) in values {
            fs::write(dir.join(file), format!("{value}\n")).unwrap();
        }
    }

    fn legion(&self, attr: &str, value: &str) {
        let dir = self.0.path().join("bus/platform/drivers/legion/legion");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(attr), value).unwrap();
    }

    fn read(&self) -> Option<Battery> {
        battery::read(&Sysfs::new(self.0.path()))
    }
}

const FULL: [(&str, &str); 13] = [
    ("type", "Battery"),
    ("present", "1"),
    ("status", "Full"),
    ("capacity", "100"),
    ("energy_now", "76900000"),
    ("energy_full", "76900000"),
    ("energy_full_design", "84000000"),
    ("power_now", "0"),
    ("voltage_now", "17796000"),
    ("cycle_count", "200"),
    ("manufacturer", "COSMX"),
    ("model_name", "L23X4PF1"),
    ("charge_types", "Fast [Standard] Long_Life"),
];

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

#[test]
fn a_full_battery_has_no_time_left_and_no_made_up_values() {
    let supplies = Supplies::new();
    supplies.set("BAT0", &FULL);
    let battery = supplies.read().unwrap();
    assert_eq!(battery.charge.watts, Some(0.0));
    assert_eq!(battery.charge.health_percent.unwrap().round(), 92.0);
    assert_eq!(battery.seconds_left, None);
    let pack = &battery.packs[0];
    assert_eq!(pack.volts, Some(17.796));
    assert_eq!(pack.manufacturer.as_deref(), Some("COSMX"));
    assert_eq!((pack.celsius, &pack.made), (None, &None));
    let adapter = battery.adapter.unwrap();
    assert!(adapter.connected && !adapter.weak && adapter.usb_watts.is_none());
}

#[test]
fn missing_and_foreign_batteries_are_not_shown() {
    let supplies = Supplies::new();
    assert_eq!(supplies.read(), None);
    supplies.set("BAT0", &FULL);
    supplies.set("BAT0", &[("present", "0")]);
    assert_eq!(supplies.read(), None);
    supplies.set("AAA_mouse", &FULL);
    supplies.set("AAA_mouse", &[("scope", "Device")]);
    assert_eq!(supplies.read(), None);
}

#[test]
fn power_is_signed_and_gives_the_time_left() {
    let supplies = Supplies::new();
    supplies.set("BAT0", &FULL);
    let state = |status, energy| {
        supplies.set(
            "BAT0",
            &[
                ("status", status),
                ("energy_now", energy),
                ("power_now", "20000000"),
            ],
        );
        let battery = supplies.read().unwrap();
        (battery.charge.watts, battery.seconds_left)
    };
    assert_eq!(state("Discharging", "40000000"), (Some(-20.0), Some(7200)));
    assert_eq!(state("Charging", "66900000"), (Some(20.0), Some(1800)));
    assert_eq!(state("Not charging", "66900000"), (None, None));

    supplies.set("BAT0", &[("charge_types", "Fast Standard [Long_Life]")]);
    assert_eq!(state("Charging", "66900000"), (Some(20.0), None));

    supplies.set(
        "BAT0",
        &[("power_now", "-20000000"), ("status", "Discharging")],
    );
    assert_eq!(supplies.read().unwrap().charge.watts, Some(-20.0));
}

#[test]
fn charge_attributes_are_converted_to_energy() {
    let supplies = Supplies::new();
    supplies.set(
        "BAT1",
        &[
            ("type", "Battery"),
            ("status", "Discharging"),
            ("capacity", "50"),
            ("charge_now", "2000000"),
            ("charge_full", "4000000"),
            ("charge_full_design", "5000000"),
            ("current_now", "1000000"),
            ("voltage_now", "16000000"),
            ("voltage_min_design", "15000000"),
            ("cycle_count", "0"),
            ("temp", "315"),
            ("manufacture_year", "2025"),
            ("manufacture_month", "3"),
            ("manufacture_day", "7"),
        ],
    );
    let battery = supplies.read().unwrap();
    assert_eq!(battery.charge.energy_wh, Some(30.0));
    assert_eq!(battery.charge.health_percent, Some(80.0));
    assert_eq!(battery.charge.watts, Some(-16.0));
    assert_eq!(battery.charge.cycles, None);
    assert_eq!(battery.packs[0].celsius, Some(31.5));
    assert_eq!(battery.packs[0].made.as_deref(), Some("2025-03-07"));
}

#[test]
fn several_batteries_are_added_up() {
    let supplies = Supplies::new();
    supplies.set("BAT0", &FULL);
    supplies.set("BAT1", &FULL);
    supplies.set(
        "BAT1",
        &[
            ("status", "Discharging"),
            ("capacity", "0"),
            ("energy_now", "0"),
            ("energy_full", "23100000"),
            ("energy_full_design", "16000000"),
            ("power_now", "10000000"),
        ],
    );
    let battery = supplies.read().unwrap();
    assert_eq!(battery.packs.len(), 2);
    assert_eq!(
        (battery.charge.percent, battery.charge.status.as_str()),
        (77, "Discharging")
    );
    assert_eq!(battery.charge.watts, Some(-10.0));
    assert_eq!(battery.charge.health_percent, Some(100.0));
    assert_eq!(battery.charge.cycles, None);
}

#[test]
fn weak_and_usb_chargers_are_recognized() {
    let supplies = Supplies::new();
    supplies.set("BAT0", &FULL);
    supplies.legion("isacfitforoc", "0");
    supplies.legion("powerchargemode", "1");
    supplies.set(
        "usb",
        &[
            ("type", "USB"),
            ("online", "1"),
            ("voltage_max", "20000000"),
            ("current_max", "5000000"),
        ],
    );
    let adapter = || supplies.read().unwrap().adapter.unwrap();
    assert!(adapter().weak);
    assert_eq!(adapter().usb_watts, Some(100.0));
    supplies.set("usb", &[("voltage_max", "17350000")]);
    assert_eq!(adapter().usb_watts, None);
    supplies.set("usb", &[("online", "0")]);
    supplies.set("ADP0", &[("online", "0")]);
    assert!(!adapter().connected && !adapter().weak);
}

#[test]
fn only_a_clear_answer_makes_a_charger_weak() {
    let supplies = Supplies::new();
    let low = || charger::low_wattage(&Sysfs::new(supplies.0.path()));
    assert_eq!(low(), None);
    for (fit, mode, expected) in [
        ("1", "1", Some(false)),
        ("0", "2", Some(true)),
        ("0", "1", Some(true)),
        ("1", "3", Some(true)),
        ("1", "0", None),
        ("0", "0", None),
        ("?", "1", Some(false)),
        ("?", "2", Some(true)),
        ("0", "?", Some(true)),
        ("?", "?", None),
    ] {
        supplies.legion("isacfitforoc", fit);
        supplies.legion("powerchargemode", mode);
        assert_eq!(low(), expected, "{fit} {mode}");
    }
    supplies.legion("isacfitforoc", "0");
    supplies.legion("powerchargemode", "2");
    supplies.set("ADP0", &[("online", "0")]);
    assert_eq!(low(), Some(false));
}

#[test]
fn time_on_battery_starts_when_unplugged() {
    let supplies = Supplies::new();
    supplies.set("BAT0", &FULL);
    let tracker = Tracker::default();
    let update = |seconds| {
        let mut battery = supplies.read().unwrap();
        tracker.update(&mut battery, at(seconds));
        battery
    };
    assert_eq!(update(100).on_battery, None);

    supplies.set("ADP0", &[("online", "0")]);
    let drain = |power| supplies.set("BAT0", &[("status", "Discharging"), ("power_now", power)]);
    for (seconds, power) in [(200, "20000000"), (230, "45000000"), (260, "15000000")] {
        drain(power);
        update(seconds);
    }
    let on_battery = update(290).on_battery.unwrap();
    assert_eq!((on_battery.since, on_battery.unplugged_then), (200, true));
    assert_eq!(on_battery.lowest_watts, Some(15.0));
    assert_eq!(on_battery.highest_watts, Some(45.0));

    supplies.set("ADP0", &[("online", "1")]);
    supplies.set("BAT0", &[("status", "Charging")]);
    assert_eq!(update(300).on_battery, None);
}

#[test]
fn a_start_on_battery_does_not_claim_to_know_when_it_was_unplugged() {
    let supplies = Supplies::new();
    supplies.set("BAT0", &FULL);
    supplies.set("ADP0", &[("online", "0")]);
    let mut battery = supplies.read().unwrap();
    Tracker::default().update(&mut battery, at(50));
    let on_battery = battery.on_battery.unwrap();
    assert!(!on_battery.unplugged_then);
    assert_eq!((on_battery.since, on_battery.lowest_watts), (50, None));
}

#[test]
fn short_peaks_barely_move_the_time_left() {
    let supplies = Supplies::new();
    supplies.set("BAT0", &FULL);
    supplies.set(
        "BAT0",
        &[("status", "Discharging"), ("power_now", "10000000")],
    );
    let tracker = Tracker::default();
    let mut calm = supplies.read().unwrap();
    tracker.update(&mut calm, at(0));
    supplies.set("BAT0", &[("power_now", "60000000")]);
    let mut peak = supplies.read().unwrap();
    let unsmoothed = peak.seconds_left.unwrap();
    tracker.update(&mut peak, at(2));
    assert!(peak.seconds_left.unwrap() > 4 * unsmoothed);
    tracker.update(&mut peak, at(3600));
    assert_eq!(peak.seconds_left, Some(unsmoothed));
}
