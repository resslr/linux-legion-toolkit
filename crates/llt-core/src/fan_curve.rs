use std::{
    fs,
    path::{Path, PathBuf},
    thread::sleep,
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::{
    Result, Sysfs,
    fan_temps::{self, StepTemperatures},
    features::LEGION,
    invalid,
    sensors::hwmon,
    store,
};

const ORIGINAL_FILE: &str = "fan-curve.json";
const REPLACED_FILE: &str = "fan-curve-replaced.json";
pub const POINTS: usize = 10;
pub const MAX_LEVEL: u8 = 10;
pub const MINIMUM: Levels = [1, 1, 1, 1, 1, 1, 1, 1, 3, 5];
const FALLBACK: Levels = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
const MAX_PWM: u32 = 255;
const CHECK_DELAY: Duration = Duration::from_millis(100);
const CHECKS: usize = 2;

pub type Levels = [u8; POINTS];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanCurve {
    pub levels: Levels,
    pub minimum: Levels,
    pub default: Levels,
    pub max_level: u8,
    pub rpm: Vec<Vec<u32>>,
    pub temperatures: Vec<StepTemperatures>,
}

pub fn read(sys: &Sysfs, state: &Path) -> Result<Option<FanCurve>> {
    let Some(dir) = supported_dir(sys) else {
        return Ok(None);
    };
    let levels = levels(sys, &dir)?;
    let rpm: Vec<_> = (1..=4).filter_map(|fan| rpm_table(sys, fan)).collect();
    let usable = Some(levels).filter(|levels| check(levels).is_ok());
    Ok(Some(FanCurve {
        levels,
        minimum: MINIMUM,
        default: original(state)?.or(usable).unwrap_or(FALLBACK),
        max_level: MAX_LEVEL,
        temperatures: fan_temps::read(sys, &rpm),
        rpm,
    }))
}

pub fn remember_original(sys: &Sysfs, state: &Path) -> Result<()> {
    let Some(dir) = supported_dir(sys) else {
        return Ok(());
    };
    if original(state)?.is_some() {
        return Ok(());
    }
    let levels = levels(sys, &dir)?;
    check(&levels).map_err(|_| {
        invalid(format!(
            "Lenovo's fan curve {levels:?} is unusual and cannot be backed up, so it was not replaced."
        ))
    })?;
    store::save(&state.join(ORIGINAL_FILE), &levels)
        .map_err(|e| invalid(format!("Lenovo's fan curve could not be backed up: {e}.")))
}

pub fn replace(sys: &Sysfs, state: &Path, levels: &Levels) -> Result<()> {
    check(levels)?;
    if !is_replaced(state) {
        store::save(&state.join(REPLACED_FILE), &true)
            .map_err(|e| invalid(format!("The fan curve was not changed: {e}.")))?;
    }
    write(sys, levels)
}

pub fn is_replaced(state: &Path) -> bool {
    state.join(REPLACED_FILE).exists()
}

pub fn restore_original(sys: &Sysfs, state: &Path) -> Result<()> {
    if !is_replaced(state) {
        return Ok(());
    }
    if let Some(levels) = original(state)?
        && supported_dir(sys).is_some()
    {
        write(sys, &levels)?;
    }
    fs::remove_file(state.join(REPLACED_FILE))
        .map_err(|e| invalid(format!("The restored fan curve could not be noted: {e}.")))
}

fn original(state: &Path) -> Result<Option<Levels>> {
    let file = state.join(ORIGINAL_FILE);
    let levels: Option<Levels> =
        store::load(&file).map_err(|e| invalid(store::unreadable(&file, &e)))?;
    levels.as_ref().map_or(Ok(()), check)?;
    Ok(levels)
}

pub fn stop_full_speed(sys: &Sysfs) -> Result<()> {
    let flag = format!("{LEGION}/fan_fullspeed");
    if supported_dir(sys).is_none() || !sys.exists(&flag) || sys.read(&flag)? == "0" {
        return Ok(());
    }
    sys.write(&flag, "0")?;
    sleep(CHECK_DELAY);
    match sys.read(&flag)?.as_str() {
        "0" => Ok(()),
        _ => Err(invalid(
            "The fans stay at full speed and ignore the fan curve. Restart the laptop.",
        )),
    }
}

pub fn check(levels: &Levels) -> Result<()> {
    for (index, (level, minimum)) in levels.iter().zip(MINIMUM).enumerate() {
        if !(minimum..=MAX_LEVEL).contains(level) {
            return Err(invalid(format!(
                "Point {} of the fan curve must be between {minimum} and {MAX_LEVEL}.",
                index + 1
            )));
        }
    }
    if levels.is_sorted() {
        Ok(())
    } else {
        Err(invalid(
            "The fans cannot slow down as the laptop gets hotter.",
        ))
    }
}

fn write(sys: &Sysfs, wanted: &Levels) -> Result<()> {
    check(wanted)?;
    let dir = supported_dir(sys)
        .ok_or_else(|| invalid("The fan curve of this laptop cannot be changed."))?;
    let current = levels(sys, &dir)?;
    let raised = (0..POINTS).rev().filter(|i| wanted[*i] > current[*i]);
    let lowered = (0..POINTS).filter(|i| wanted[*i] < current[*i]);
    for index in raised.chain(lowered) {
        sys.write(point(&dir, index), &to_pwm(wanted[index]).to_string())?;
    }
    for _ in 0..CHECKS {
        sleep(CHECK_DELAY);
        let actual = levels(sys, &dir)?;
        if actual != *wanted {
            return Err(invalid(format!(
                "The laptop kept the fan curve {actual:?} instead of {wanted:?}."
            )));
        }
    }
    Ok(())
}

fn supported_dir(sys: &Sysfs) -> Option<PathBuf> {
    let unit = sys.read(format!("{LEGION}/fancurve_speed_unit")).ok()?;
    hwmon(sys, "legion_hwmon").filter(|dir| unit == "level" && sys.exists(point(dir, POINTS - 1)))
}

fn point(dir: &Path, index: usize) -> PathBuf {
    dir.join(format!("pwm1_auto_point{}_pwm", index + 1))
}

fn levels(sys: &Sysfs, dir: &Path) -> Result<Levels> {
    let mut levels = [0; POINTS];
    for (index, level) in levels.iter_mut().enumerate() {
        *level = to_level(sys.parse::<u8>(point(dir, index))?);
    }
    Ok(levels)
}

fn rpm_table(sys: &Sysfs, fan: usize) -> Option<Vec<u32>> {
    let text = sys
        .read(format!("{LEGION}/fan{fan}_level_rpm_table"))
        .ok()?;
    let speeds: Vec<u32> = text
        .split_whitespace()
        .map_while(|n| n.parse().ok())
        .collect();
    (speeds.len() == usize::from(MAX_LEVEL)).then_some(speeds)
}

fn to_pwm(level: u8) -> u32 {
    (u32::from(level) * MAX_PWM + u32::from(MAX_LEVEL) / 2) / u32::from(MAX_LEVEL)
}

fn to_level(pwm: u8) -> u8 {
    let level = (u32::from(pwm) * u32::from(MAX_LEVEL) + MAX_PWM / 2) / MAX_PWM;
    u8::try_from(level).unwrap_or(MAX_LEVEL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_match_the_driver_conversion() {
        for level in 0..=MAX_LEVEL {
            let shown = u8::try_from(u32::from(level) * MAX_PWM / 10).unwrap();
            assert_eq!(to_level(shown), level);
            let stored = (to_pwm(level) * 10 + MAX_PWM / 2) / MAX_PWM;
            assert_eq!(stored, u32::from(level));
        }
    }

    #[test]
    fn unsafe_curves_are_refused() {
        for levels in [
            [0, 1, 1, 1, 1, 1, 1, 1, 3, 5],
            [1, 1, 1, 1, 1, 1, 1, 1, 2, 5],
            [1, 1, 1, 1, 1, 1, 1, 1, 3, 4],
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 11],
            [5, 4, 5, 5, 5, 5, 5, 5, 5, 5],
        ] {
            assert!(check(&levels).is_err(), "{levels:?}");
        }
        assert!(check(&MINIMUM).is_ok() && check(&FALLBACK).is_ok());
    }
}
