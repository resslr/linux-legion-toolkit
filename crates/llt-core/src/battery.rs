use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;

use crate::{Sysfs, charger};

const SUPPLIES: &str = "class/power_supply";
const CHARGING: &str = "Charging";
const DISCHARGING: &str = "Discharging";
const FULL: &str = "Full";
const USB_PD_VOLTS: [f64; 8] = [5.0, 9.0, 12.0, 15.0, 20.0, 28.0, 36.0, 48.0];
const USB_MAX_AMPS: f64 = 5.0;
const SMOOTHING: Duration = Duration::from_secs(60);
const LOWEST_USEFUL_RATE: f64 = 1.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Charge {
    pub percent: u8,
    pub status: String,
    pub watts: Option<f64>,
    pub health_percent: Option<f64>,
    pub cycles: Option<u32>,
    pub energy_wh: Option<f64>,
    pub full_wh: Option<f64>,
    pub design_wh: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pack {
    #[serde(flatten)]
    pub charge: Charge,
    pub name: String,
    pub volts: Option<f64>,
    pub celsius: Option<f64>,
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub technology: Option<String>,
    pub made: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Adapter {
    pub connected: bool,
    pub weak: bool,
    pub usb_watts: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OnBattery {
    pub since: u64,
    pub unplugged_then: bool,
    pub lowest_watts: Option<f64>,
    pub highest_watts: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Battery {
    #[serde(flatten)]
    pub charge: Charge,
    pub seconds_left: Option<u64>,
    pub limited: bool,
    pub packs: Vec<Pack>,
    pub adapter: Option<Adapter>,
    pub on_battery: Option<OnBattery>,
}

impl Battery {
    fn running(&self) -> bool {
        match &self.adapter {
            Some(adapter) => !adapter.connected,
            None => self.charge.status == DISCHARGING,
        }
    }

    fn estimate(&mut self, watts: Option<f64>) {
        self.seconds_left = watts
            .filter(|watts| watts.abs() >= LOWEST_USEFUL_RATE)
            .and_then(|watts| {
                let energy = self.charge.energy_wh?;
                let missing = if watts < 0.0 {
                    energy
                } else if self.limited {
                    return None;
                } else {
                    self.charge.full_wh? - energy
                };
                (missing > 0.0).then(|| (missing / watts.abs() * 3600.0) as u64)
            });
    }
}

pub fn read(sys: &Sysfs) -> Option<Battery> {
    let dirs = system_batteries(sys);
    let packs: Vec<_> = dirs.iter().filter_map(|dir| pack(sys, dir)).collect();
    let charge = combine(&packs)?;
    let mut battery = Battery {
        seconds_left: None,
        limited: dirs.iter().any(|dir| {
            sys.read(dir.join("charge_types"))
                .is_ok_and(|types| types.contains("[Long_Life]"))
        }),
        packs,
        adapter: adapter(sys),
        on_battery: None,
        charge,
    };
    battery.estimate(battery.charge.watts);
    Some(battery)
}

pub(crate) fn first(sys: &Sysfs) -> Option<PathBuf> {
    system_batteries(sys).into_iter().next()
}

fn system_batteries(sys: &Sysfs) -> Vec<PathBuf> {
    supplies(sys, &["Battery"])
}

fn supplies(sys: &Sysfs, kinds: &[&str]) -> Vec<PathBuf> {
    sys.children(SUPPLIES)
        .into_iter()
        .filter(|dir| {
            sys.read(dir.join("type"))
                .is_ok_and(|kind| kinds.contains(&kind.as_str()))
                && !sys.read(dir.join("scope")).is_ok_and(|s| s == "Device")
        })
        .collect()
}

fn pack(sys: &Sysfs, dir: &Path) -> Option<Pack> {
    if sys.read(dir.join("present")).is_ok_and(|p| p == "0") {
        return None;
    }
    let micro = |name: &str| {
        sys.parse::<f64>(dir.join(name))
            .ok()
            .filter(|n| n.is_finite())
            .map(|n| n / 1e6)
    };
    let text = |name: &str| sys.read(dir.join(name)).ok().filter(|s| !s.is_empty());
    let volts = micro("voltage_now").filter(|v| *v > 0.0);
    let nominal = micro("voltage_min_design").filter(|v| *v > 0.0).or(volts);
    let capacity = |suffix: &str| {
        micro(&format!("energy_{suffix}"))
            .or_else(|| Some(micro(&format!("charge_{suffix}"))? * nominal?))
    };
    let status = sys.read(dir.join("status")).ok()?;
    let power = micro("power_now").or_else(|| Some(micro("current_now")? * volts?));
    let full_wh = capacity("full").filter(|wh| *wh > 0.0);
    let design_wh = capacity("full_design").filter(|wh| *wh > 0.0);
    Some(Pack {
        charge: Charge {
            percent: sys.parse::<u8>(dir.join("capacity")).ok()?.min(100),
            watts: power.and_then(|watts| signed(watts.abs(), &status)),
            status,
            health_percent: health(full_wh, design_wh),
            cycles: sys.parse(dir.join("cycle_count")).ok().filter(|n| *n > 0),
            energy_wh: capacity("now"),
            full_wh,
            design_wh,
        },
        name: dir.file_name()?.to_str()?.to_owned(),
        volts,
        celsius: sys
            .parse::<f64>(dir.join("temp"))
            .ok()
            .map(|tenths| tenths / 10.0)
            .filter(|celsius| (-40.0..=120.0).contains(celsius)),
        manufacturer: text("manufacturer"),
        model: text("model_name"),
        technology: text("technology").filter(|name| name != "Unknown"),
        made: made(sys, dir),
    })
}

fn signed(watts: f64, status: &str) -> Option<f64> {
    match status {
        _ if watts == 0.0 => Some(0.0),
        DISCHARGING => Some(-watts),
        CHARGING | FULL => Some(watts),
        _ => None,
    }
}

fn health(full: Option<f64>, design: Option<f64>) -> Option<f64> {
    Some(full? / design? * 100.0)
}

fn made(sys: &Sysfs, dir: &Path) -> Option<String> {
    let part = |name: &str| {
        sys.parse::<u16>(dir.join(format!("manufacture_{name}")))
            .ok()
    };
    let year = part("year").filter(|year| (2000..2100).contains(year))?;
    let month = part("month").filter(|month| (1..=12).contains(month))?;
    let day = part("day").filter(|day| (1..=31).contains(day))?;
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

fn combine(packs: &[Pack]) -> Option<Charge> {
    if let [only] = packs {
        return Some(only.charge.clone());
    }
    let first = packs.first()?;
    let charges = || packs.iter().map(|pack| &pack.charge);
    let status = [DISCHARGING, CHARGING]
        .into_iter()
        .find(|status| charges().any(|c| c.status == *status))
        .or_else(|| charges().map(|c| c.status.as_str()).find(|s| *s != FULL))
        .unwrap_or(&first.charge.status);
    let energy_wh = charges().map(|c| c.energy_wh).sum::<Option<f64>>();
    let full_wh = charges().map(|c| c.full_wh).sum::<Option<f64>>();
    let design_wh = charges().map(|c| c.design_wh).sum::<Option<f64>>();
    let average = charges().map(|c| f64::from(c.percent)).sum::<f64>() / packs.len() as f64;
    let percent = energy_wh
        .zip(full_wh)
        .map_or(average, |(energy, full)| energy / full * 100.0);
    Some(Charge {
        percent: percent.round().clamp(0.0, 100.0) as u8,
        status: status.to_owned(),
        watts: charges().map(|c| c.watts).sum(),
        health_percent: health(full_wh, design_wh),
        cycles: None,
        energy_wh,
        full_wh,
        design_wh,
    })
}

pub fn adapter_connected(sys: &Sysfs) -> Option<bool> {
    supplies(sys, &["Mains", "USB"])
        .iter()
        .filter_map(|dir| online(sys, dir))
        .reduce(|a, b| a || b)
}

fn online(sys: &Sysfs, dir: &Path) -> Option<bool> {
    sys.parse::<u8>(dir.join("online")).ok().map(|n| n > 0)
}

fn adapter(sys: &Sysfs) -> Option<Adapter> {
    let connected = adapter_connected(sys)?;
    Some(Adapter {
        connected,
        weak: charger::low_wattage(sys) == Some(true),
        usb_watts: supplies(sys, &["USB"])
            .iter()
            .filter(|dir| online(sys, dir) == Some(true))
            .find_map(|dir| usb_watts(sys, dir)),
    })
}

fn usb_watts(sys: &Sysfs, dir: &Path) -> Option<f64> {
    let micro = |name: &str| Some(sys.parse::<f64>(dir.join(name)).ok()? / 1e6);
    let volts = micro("voltage_max").filter(|volts| USB_PD_VOLTS.contains(volts))?;
    let amps = micro("current_max").filter(|amps| *amps > 0.0 && *amps <= USB_MAX_AMPS)?;
    Some(volts * amps)
}

#[derive(Default)]
pub struct Tracker(Mutex<History>);

#[derive(Default)]
struct History {
    adapter_seen: bool,
    on_battery: Option<OnBattery>,
    rate: Option<(SystemTime, f64)>,
}

impl Tracker {
    pub fn update(&self, battery: &mut Battery, now: SystemTime) {
        let mut history = self.0.lock().unwrap_or_else(|e| e.into_inner());
        history.follow_power_source(battery, now);
        let rate = history.smooth(battery.charge.watts, now);
        battery.estimate(rate);
        battery.on_battery.clone_from(&history.on_battery);
    }
}

impl History {
    fn follow_power_source(&mut self, battery: &Battery, now: SystemTime) {
        if !battery.running() {
            self.adapter_seen = true;
            self.on_battery = None;
            return;
        }
        let unplugged_then = self.adapter_seen;
        let stretch = self.on_battery.get_or_insert_with(|| OnBattery {
            since: now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs(),
            unplugged_then,
            lowest_watts: None,
            highest_watts: None,
        });
        if let Some(used) = battery.charge.watts.map(|w| -w).filter(|used| *used > 0.0) {
            stretch.lowest_watts = Some(stretch.lowest_watts.map_or(used, |w| w.min(used)));
            stretch.highest_watts = Some(stretch.highest_watts.map_or(used, |w| w.max(used)));
        }
    }

    fn smooth(&mut self, watts: Option<f64>, now: SystemTime) -> Option<f64> {
        let watts = watts.filter(|w| *w != 0.0);
        self.rate = watts.map(|watts| match self.rate {
            Some((then, rate)) if rate.signum() == watts.signum() => {
                let elapsed = now.duration_since(then).unwrap_or(SMOOTHING);
                let keep = (-elapsed.as_secs_f64() / SMOOTHING.as_secs_f64()).exp();
                (now, rate * keep + watts * (1.0 - keep))
            }
            _ => (now, watts),
        });
        self.rate.map(|(_, rate)| rate)
    }
}
