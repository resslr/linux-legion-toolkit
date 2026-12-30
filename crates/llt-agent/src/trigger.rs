use std::collections::BTreeSet;

use llt_core::FeatureId;

use crate::{
    clock::LocalTime,
    spec::{Field, Input, Kind},
    usb,
    watching::SHORTEST_IDLE,
    world::World,
};

const LONGEST_IDLE: u32 = 120 * 60;
const SHORTEST_PERIOD: u32 = 10;
const LONGEST_PERIOD: u32 = 24 * 60 * 60;
const ONE_MINUTE: u32 = 60;
const MINUTES_OF_A_WEEK: i64 = 7 * 24 * 60;
const CUSTOM_MODE: &str = "godmode";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    Startup,
    Sleep,
    Resume,
    Sunrise,
    Sunset,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Happening {
    Change,
    Moment(Moment),
    Minute(LocalTime),
    Period(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Trigger {
    Charger(bool),
    LowWattageCharger,
    BatteryBelow(u32),
    BatteryAbove(u32),
    PowerMode(String),
    Apps { names: Vec<String>, running: bool },
    Game(bool),
    Time { at: u16, days: Vec<u8> },
    TimeRange { from: u16, to: u16, days: Vec<u8> },
    Moment(Moment),
    LidClosed(bool),
    Locked(bool),
    ExternalDisplay(bool),
    Periodic(u32),
    Daylight(bool),
    Wifi(Vec<String>),
    NoWifi,
    Inactive(u32),
    Active,
    Usb { ids: Vec<String>, connected: bool },
    DisplaysOn(bool),
    Hdr(bool),
    PresetInUse(String),
    GpuMode(String),
}

impl Trigger {
    pub fn is_moment(&self) -> bool {
        matches!(
            self,
            Self::Moment(_) | Self::Time { .. } | Self::Periodic(_)
        )
    }

    pub fn repeats_by_design(&self) -> bool {
        matches!(self, Self::Periodic(_) | Self::Inactive(_) | Self::Active)
    }

    pub fn holds(&self, world: &World) -> Option<bool> {
        match self {
            Self::Charger(on) => world.charger.map(|now| now == *on),
            Self::LowWattageCharger => world.low_wattage,
            Self::BatteryBelow(percent) => world.battery.map(|now| u32::from(now) < *percent),
            Self::BatteryAbove(percent) => world.battery.map(|now| u32::from(now) > *percent),
            Self::PowerMode(mode) => world.power_mode.as_ref().map(|now| now == mode),
            Self::Apps { names, running } => world.any_running(names).map(|now| now == *running),
            Self::Game(running) => world.game().map(|now| now == *running),
            Self::TimeRange { .. } => self.is_at(world.time?),
            Self::LidClosed(closed) => world.lid_closed.map(|now| now == *closed),
            Self::Locked(locked) => world.is_locked().map(|now| now == *locked),
            Self::ExternalDisplay(on) => world.external_display.map(|now| now == *on),
            Self::Daylight(light) => world.daylight.map(|now| now == *light),
            Self::Wifi(names) => world.wifi.as_ref().map(|networks| {
                !networks.is_empty()
                    && (names.is_empty() || names.iter().any(|name| networks.contains(name)))
            }),
            Self::NoWifi => world.wifi.as_ref().map(BTreeSet::is_empty),
            Self::Inactive(seconds) => world.idle.get(seconds).copied(),
            Self::Active => world.idle.get(&SHORTEST_IDLE).map(|idle| !idle),
            Self::Usb { ids, connected } => world
                .usb
                .as_ref()
                .map(|present| ids.iter().any(|id| present.contains(id)) == *connected),
            Self::DisplaysOn(on) => world.displays_on.map(|now| now == *on),
            Self::Hdr(on) => world.hdr.map(|now| now == *on),
            Self::PresetInUse(preset) => world.preset_in_use(preset),
            Self::GpuMode(mode) => world.gpu_mode.as_ref().map(|now| now == mode),
            Self::Time { .. } | Self::Moment(_) | Self::Periodic(_) => Some(false),
        }
    }

    pub fn fires(&self, before: &World, after: &World, happening: Happening) -> bool {
        match (self, happening) {
            (Self::Moment(wanted), Happening::Moment(moment)) => *wanted == moment,
            (Self::Time { .. }, Happening::Minute(now)) => self.is_at(now) == Some(true),
            (Self::Periodic(period), Happening::Period(passed)) => *period == passed,
            (Self::GpuMode(_), Happening::Moment(Moment::Startup)) | (_, Happening::Change) => {
                self.holds(before) == Some(false) && self.holds(after) == Some(true)
            }
            _ => false,
        }
    }

    pub fn excludes(&self, other: &Self) -> bool {
        self.is_moment() && other.is_moment()
            || self.is_opposite_of(other)
            || other.is_opposite_of(self)
            || self.never_meets(other)
    }

    fn is_opposite_of(&self, other: &Self) -> bool {
        let all_in = |some: &[String], names: &[String]| some.iter().all(|s| names.contains(s));
        match (self, other) {
            (Self::Charger(a), Self::Charger(b))
            | (Self::Game(a), Self::Game(b))
            | (Self::LidClosed(a), Self::LidClosed(b))
            | (Self::Locked(a), Self::Locked(b))
            | (Self::ExternalDisplay(a), Self::ExternalDisplay(b))
            | (Self::Daylight(a), Self::Daylight(b))
            | (Self::DisplaysOn(a), Self::DisplaysOn(b))
            | (Self::Hdr(a), Self::Hdr(b)) => a != b,
            (Self::PowerMode(a), Self::PowerMode(b))
            | (Self::PresetInUse(a), Self::PresetInUse(b))
            | (Self::GpuMode(a), Self::GpuMode(b)) => a != b,
            (Self::PowerMode(mode), Self::PresetInUse(_)) => mode != CUSTOM_MODE,
            (Self::Charger(false), Self::LowWattageCharger)
            | (Self::Wifi(_), Self::NoWifi)
            | (Self::Inactive(_), Self::Active) => true,
            (Self::BatteryBelow(below), Self::BatteryAbove(above)) => {
                below.saturating_sub(*above) < 2
            }
            (
                Self::Apps {
                    names,
                    running: true,
                },
                Self::Apps {
                    names: closed,
                    running: false,
                },
            ) => all_in(names, closed),
            (
                Self::Usb {
                    ids,
                    connected: true,
                },
                Self::Usb {
                    ids: gone,
                    connected: false,
                },
            ) => all_in(ids, gone),
            _ => false,
        }
    }

    fn never_meets(&self, other: &Self) -> bool {
        let at = |now| Some(self.is_at(now)? && other.is_at(now)?);
        (0..MINUTES_OF_A_WEEK)
            .map(|minute| at(LocalTime(minute)))
            .all(|meets| meets == Some(false))
    }

    fn is_at(&self, now: LocalTime) -> Option<bool> {
        match self {
            Self::Time { at, days } => {
                Some(now.minute_of_day() == *at && days.contains(&now.weekday()))
            }
            Self::TimeRange { from, to, days } => Some(in_range(now, *from, *to, days)),
            _ => None,
        }
    }

    pub fn ended(&self, before: &World, after: &World) -> bool {
        self.holds(before) == Some(true) && self.holds(after) == Some(false)
    }
}

fn in_range(now: LocalTime, from: u16, to: u16, days: &[u8]) -> bool {
    let minute = now.minute_of_day();
    let today = days.contains(&now.weekday());
    let yesterday = days.contains(&((now.weekday() + 6) % 7));
    if from < to {
        today && (from..to).contains(&minute)
    } else {
        (today && minute >= from) || (yesterday && minute < to)
    }
}

pub fn kinds() -> Vec<Kind<Trigger>> {
    let plain =
        |id, label, trigger: Trigger| Kind::new(id, label, vec![], move |_| trigger.clone());
    let percent = |initial| {
        vec![Field::new(
            "percent",
            "Percentage",
            Input::Number {
                min: 1,
                max: 99,
                unit: "%",
                initial,
            },
        )]
    };
    let apps = |id, label, running| {
        let input = Input::List {
            max_items: 20,
            max_length: 255,
        };
        Kind::new(
            id,
            label,
            vec![Field::new("apps", "Apps", input)],
            move |item| Trigger::Apps {
                names: item.list("apps"),
                running,
            },
        )
    };
    let time = |id, label, initial| Field::new(id, label, Input::Time { initial });
    let days = || Field::new("days", "Days", Input::Days);
    let duration = |id, label, min, max| {
        let input = Input::Duration {
            min,
            max,
            initial: ONE_MINUTE,
        };
        vec![Field::new(id, label, input)]
    };
    let devices = |id, label, connected| {
        Kind::new(
            id,
            label,
            vec![Field::new("devices", "Devices", Input::Devices)],
            move |item| Trigger::Usb {
                ids: item
                    .list("devices")
                    .iter()
                    .filter_map(|entry| usb::id_of(entry))
                    .map(str::to_owned)
                    .collect(),
                connected,
            },
        )
    };
    vec![
        plain(
            "charger-connected",
            "When AC power adapter is connected",
            Trigger::Charger(true),
        ),
        plain(
            "low-wattage-charger-connected",
            "When low wattage AC power adapter is connected",
            Trigger::LowWattageCharger,
        ),
        plain(
            "charger-disconnected",
            "When AC power adapter is disconnected",
            Trigger::Charger(false),
        ),
        Kind::new(
            "battery-below",
            "When battery percentage goes below",
            percent(20),
            |item| Trigger::BatteryBelow(item.number("percent")),
        ),
        Kind::new(
            "battery-above",
            "When battery percentage goes above",
            percent(80),
            |item| Trigger::BatteryAbove(item.number("percent")),
        ),
        Kind::new(
            "power-mode",
            "When Power Mode is changed",
            vec![Field::new(
                "mode",
                "Power Mode",
                Input::value_of(FeatureId::PowerMode),
            )],
            |item| Trigger::PowerMode(item.text("mode")),
        ),
        Kind::new(
            "custom-preset",
            "When Custom Mode preset changes",
            vec![Field::new(
                "preset",
                "Preset",
                Input::Choice { known: vec![] },
            )],
            |item| Trigger::PresetInUse(item.text("preset")),
        ),
        Kind::new(
            "gpu-mode",
            "When GPU Working Mode is changed",
            vec![Field::new(
                "mode",
                "GPU Working Mode",
                Input::value_of(FeatureId::HybridMode),
            )],
            |item| Trigger::GpuMode(item.text("mode")),
        ),
        apps("app-running", "When app starts", true),
        apps("app-stopped", "When app closes", false),
        plain("game-running", "When game is running", Trigger::Game(true)),
        plain("game-stopped", "When game closes", Trigger::Game(false)),
        Kind::new(
            "time",
            "At specified time",
            vec![time("at", "Time", "08:00"), days()],
            |item| Trigger::Time {
                at: item.minute("at"),
                days: item.days("days"),
            },
        ),
        Kind::new(
            "time-range",
            "Within time range",
            vec![
                time("from", "From", "22:00"),
                time("to", "To", "06:00"),
                days(),
            ],
            |item| Trigger::TimeRange {
                from: item.minute("from"),
                to: item.minute("to"),
                days: item.days("days"),
            },
        ),
        plain("sunrise", "Sunrise", Trigger::Moment(Moment::Sunrise)),
        plain("sunset", "Sunset", Trigger::Moment(Moment::Sunset)),
        plain(
            "daylight",
            "Between sunrise and sunset",
            Trigger::Daylight(true),
        ),
        plain(
            "night",
            "Between sunset and sunrise",
            Trigger::Daylight(false),
        ),
        Kind::new(
            "periodic",
            "Periodic action",
            duration("period", "Period", SHORTEST_PERIOD, LONGEST_PERIOD),
            |item| Trigger::Periodic(item.number("period")),
        ),
        Kind::new(
            "user-inactive",
            "When user becomes inactive",
            duration("after", "After", SHORTEST_IDLE, LONGEST_IDLE),
            |item| Trigger::Inactive(item.number("after")),
        ),
        plain("user-active", "When user becomes active", Trigger::Active),
        plain("startup", "On startup", Trigger::Moment(Moment::Startup)),
        plain("sleep", "Before sleep", Trigger::Moment(Moment::Sleep)),
        plain("resume", "On resume", Trigger::Moment(Moment::Resume)),
        plain("lid-opened", "Lid opened", Trigger::LidClosed(false)),
        plain("lid-closed", "Lid closed", Trigger::LidClosed(true)),
        plain("screen-locked", "Session locked", Trigger::Locked(true)),
        plain(
            "screen-unlocked",
            "Session unlocked",
            Trigger::Locked(false),
        ),
        plain(
            "display-connected",
            "When external display is connected",
            Trigger::ExternalDisplay(true),
        ),
        plain(
            "display-disconnected",
            "When external display is disconnected",
            Trigger::ExternalDisplay(false),
        ),
        plain(
            "displays-on",
            "When displays turn on",
            Trigger::DisplaysOn(true),
        ),
        plain(
            "displays-off",
            "When displays turn off",
            Trigger::DisplaysOn(false),
        ),
        plain("hdr-on", "When HDR turns on", Trigger::Hdr(true)),
        plain("hdr-off", "When HDR turns off", Trigger::Hdr(false)),
        Kind::new(
            "wifi-connected",
            "When Wi-Fi is connected",
            vec![Field::new(
                "networks",
                "Wi-Fi networks",
                Input::OptionalList {
                    max_items: 20,
                    max_length: 32,
                    hint: "Leave empty for any Wi-Fi network.",
                },
            )],
            |item| Trigger::Wifi(item.list("networks")),
        ),
        plain(
            "wifi-disconnected",
            "When Wi-Fi is disconnected",
            Trigger::NoWifi,
        ),
        devices("device-connected", "When device is connected", true),
        devices("device-disconnected", "When device is disconnected", false),
    ]
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::spec;

    fn never(first: serde_json::Value, second: serde_json::Value) -> bool {
        let read = |item| spec::read(&kinds(), &serde_json::from_value(item).unwrap()).unwrap();
        let (first, second) = (read(first), read(second));
        let answer = first.excludes(&second);
        assert_eq!(answer, second.excludes(&first));
        answer
    }

    fn plain(first: &str, second: &str) -> bool {
        never(json!({ "type": first }), json!({ "type": second }))
    }

    #[test]
    fn opposite_states_exclude_each_other() {
        for (first, second) in [
            ("charger-connected", "charger-disconnected"),
            ("low-wattage-charger-connected", "charger-disconnected"),
            ("game-running", "game-stopped"),
            ("lid-opened", "lid-closed"),
            ("screen-locked", "screen-unlocked"),
            ("display-connected", "display-disconnected"),
            ("displays-on", "displays-off"),
            ("hdr-on", "hdr-off"),
            ("daylight", "night"),
            ("wifi-connected", "wifi-disconnected"),
            ("sunrise", "sunset"),
        ] {
            assert!(plain(first, second), "{first} {second}");
        }
        for (first, second) in [
            ("charger-connected", "low-wattage-charger-connected"),
            ("charger-connected", "charger-connected"),
            ("lid-closed", "display-connected"),
            ("startup", "charger-connected"),
            ("screen-locked", "displays-off"),
        ] {
            assert!(!plain(first, second), "{first} {second}");
        }
    }

    #[test]
    fn values_that_cannot_be_true_together_exclude_each_other() {
        let below = |percent: u32| json!({ "type": "battery-below", "percent": percent });
        let above = |percent: u32| json!({ "type": "battery-above", "percent": percent });
        assert!(never(below(20), above(80)));
        assert!(never(below(31), above(30)));
        assert!(!never(below(32), above(30)));
        let mode = |mode: &str| json!({ "type": "power-mode", "mode": mode });
        let preset = |preset: &str| json!({ "type": "custom-preset", "preset": preset });
        assert!(never(mode("quiet"), mode("balance")));
        assert!(!never(mode("quiet"), mode("quiet")));
        assert!(never(preset("A"), preset("B")));
        assert!(never(preset("A"), mode("quiet")));
        assert!(!never(preset("A"), mode("godmode")));
        let idle = json!({ "type": "user-inactive", "after": 60 });
        assert!(never(idle, json!({ "type": "user-active" })));
    }

    #[test]
    fn lists_exclude_each_other_only_if_nothing_is_left() {
        let apps = |kind: &str, names: &[&str]| json!({ "type": kind, "apps": names });
        assert!(never(
            apps("app-running", &["mpv"]),
            apps("app-stopped", &["vlc", "mpv"])
        ));
        assert!(!never(
            apps("app-running", &["mpv", "vlc"]),
            apps("app-stopped", &["mpv"])
        ));
        let usb = |kind: &str| json!({ "type": kind, "devices": ["046d:c52b Mouse"] });
        assert!(never(usb("device-connected"), usb("device-disconnected")));
    }

    #[test]
    fn times_exclude_each_other_if_they_never_meet() {
        let range = |from: &str, to: &str, days: &[&str]| json!({ "type": "time-range", "from": from, "to": to, "days": days });
        let at = |at: &str| json!({ "type": "time", "at": at });
        assert!(never(
            range("08:00", "10:00", &[]),
            range("10:00", "12:00", &[])
        ));
        assert!(!never(
            range("22:00", "06:00", &[]),
            range("05:00", "12:00", &[])
        ));
        assert!(never(
            range("22:00", "06:00", &["mon"]),
            range("05:00", "12:00", &["mon"])
        ));
        assert!(never(at("12:00"), range("22:00", "06:00", &[])));
        assert!(!never(at("23:00"), range("22:00", "06:00", &[])));
    }
}
