use std::{collections::BTreeMap, path::Path, thread::sleep, time::Duration};

use serde::{Deserialize, Serialize};

use crate::{
    Error, FeatureId, Result, Sysfs,
    fan_curve::{self, FanCurve, Levels},
    features::{self, LEGION, POWER_MODES, to_llt},
    invalid, names, store,
    tuning::{self, Limit},
};

const FILE: &str = "custom-mode.json";
const MAX_PRESETS: usize = 20;
const MAX_NAME: usize = 40;
const FALLBACK_MODE: &str = "balance";
const PLACEHOLDER_CURVE_MODE: &str = "extreme";
const SETTLE: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub name: String,
    pub limits: BTreeMap<String, i32>,
    pub fan_curve: Option<Levels>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presets {
    pub active: String,
    pub presets: Vec<Preset>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomMode {
    pub on: bool,
    pub blocked: Option<String>,
    #[serde(flatten)]
    pub presets: Presets,
    pub limits: Vec<Limit>,
    pub fan_curve: Option<FanCurve>,
    pub power_modes: BTreeMap<String, BTreeMap<String, i32>>,
}

pub fn configured(state: &Path) -> bool {
    state.join(FILE).exists()
}

pub fn active(sys: &Sysfs, state: &Path) -> Option<String> {
    load(sys, state).ok().map(|stored| stored.active)
}

pub const NO_CUSTOM_MODE: &str = "This laptop has no Custom Mode";

pub fn read(sys: &Sysfs, state: &Path) -> Result<CustomMode> {
    let power = features::read(sys, FeatureId::PowerMode)?;
    let blocked = match power.choices.iter().find(|c| c.value == "godmode") {
        Some(choice) => choice.blocked.clone(),
        None => Some(NO_CUSTOM_MODE.to_owned()),
    };
    Ok(CustomMode {
        on: power.value == "godmode",
        blocked,
        presets: load(sys, state)?,
        limits: adjustable(sys),
        fan_curve: fan_curve::read(sys, state)?,
        power_modes: power_modes(sys),
    })
}

pub fn save(sys: &Sysfs, state: &Path, original: &str, preset: Preset) -> Result<()> {
    with_preset(sys, state, original, preset)
        .and_then(|stored| write(state, &stored))
        .map_err(|e| e.explain("The preset was not saved."))
}

pub fn save_in_use(sys: &Sysfs, state: &Path, original: &str, preset: Preset) -> Result<Presets> {
    let name = preset.name.trim().to_owned();
    let mut stored = with_preset(sys, state, original, preset)
        .map_err(|e| e.explain("The preset was not saved."))?;
    stored.active = name;
    apply(sys, state, &stored)
        .map_err(|e| e.explain("The preset was not applied and not saved."))?;
    Ok(stored)
}

fn with_preset(sys: &Sysfs, state: &Path, original: &str, mut preset: Preset) -> Result<Presets> {
    preset.name = preset.name.trim().to_owned();
    check(sys, &preset)?;
    let mut stored = load(sys, state)?;
    let taken = |name: &str| stored.presets.iter().any(|p| p.name == name);
    if preset.name != original && taken(&preset.name) {
        return Err(invalid(format!(
            "There already is a preset named {:?}. Choose another name.",
            preset.name
        )));
    }
    if original.is_empty() {
        if stored.presets.len() >= MAX_PRESETS {
            return Err(invalid(format!(
                "There can be {MAX_PRESETS} presets at most. Delete one first."
            )));
        }
        stored.presets.push(preset);
    } else {
        if stored.active == original {
            stored.active.clone_from(&preset.name);
        }
        *find(&mut stored.presets, original)? = preset;
    }
    Ok(stored)
}

pub fn delete(sys: &Sysfs, state: &Path, name: &str) -> Result<()> {
    remove_preset(sys, state, name).map_err(|e| e.explain("The preset was not deleted."))
}

fn remove_preset(sys: &Sysfs, state: &Path, name: &str) -> Result<()> {
    let mut stored = load(sys, state)?;
    find(&mut stored.presets, name)?;
    if stored.active == name {
        return Err(invalid(
            "It is the one Custom Mode uses. Apply another preset first.",
        ));
    }
    stored.presets.retain(|p| p.name != name);
    write(state, &stored)
}

pub fn activate(sys: &Sysfs, state: &Path, name: Option<&str>) -> Result<Presets> {
    choose(sys, state, name)
        .and_then(|stored| apply(sys, state, &stored).map(|()| stored))
        .map_err(|e| e.explain("The preset was not applied."))
}

pub fn following(sys: &Sysfs, state: &Path) -> Result<Option<String>> {
    let Presets { active, presets } = load(sys, state)?;
    let position = presets.iter().position(|p| p.name == active).unwrap_or(0);
    Ok(presets
        .into_iter()
        .cycle()
        .nth(position + 1)
        .map(|preset| preset.name)
        .filter(|name| *name != active))
}

pub fn select(sys: &Sysfs, state: &Path, name: &str) -> Result<()> {
    choose(sys, state, Some(name))
        .and_then(|stored| write(state, &stored))
        .map_err(|e| e.explain("The preset was not changed."))
}

fn choose(sys: &Sysfs, state: &Path, name: Option<&str>) -> Result<Presets> {
    let mut stored = load(sys, state)?;
    if let Some(name) = name {
        find(&mut stored.presets, name)?;
        name.clone_into(&mut stored.active);
    }
    Ok(stored)
}

pub fn remember(state: &Path, stored: &Presets) -> Result<()> {
    write(state, stored).map_err(|e| {
        e.explain("The preset is applied, but the laptop will not remember this choice.")
    })
}

pub fn leave(sys: &Sysfs, state: &Path) -> Result<bool> {
    if !fan_curve::is_replaced(state)
        || features::read(sys, FeatureId::PowerMode)?.value == PLACEHOLDER_CURVE_MODE
    {
        return Ok(false);
    }
    fan_curve::restore_original(sys, state)?;
    Ok(true)
}

fn apply(sys: &Sysfs, state: &Path, stored: &Presets) -> Result<()> {
    let preset = stored
        .presets
        .iter()
        .find(|p| p.name == stored.active)
        .ok_or_else(|| invalid("The selected preset is missing."))?;
    check(sys, preset)?;
    let previous = features::read(sys, FeatureId::PowerMode)?.value;
    let result = switch_on(sys, &previous).and_then(|()| apply_values(sys, state, preset));
    result.map_err(|problem| {
        let safe = if previous == "godmode" {
            FALLBACK_MODE
        } else {
            &previous
        };
        let curve = match leave(sys, state) {
            Ok(_) => String::new(),
            Err(e) => format!(" Lenovo's fan curve was not restored. {}", e.plain()),
        };
        let mode = names::value(FeatureId::PowerMode, safe);
        let outcome = match features::set(sys, FeatureId::PowerMode, safe) {
            Ok(_) => format!("Power Mode went back to {mode}.{curve}"),
            Err(e) => format!(
                "Going back to {mode} failed too, so press Fn+Q to choose a power mode. {}{curve}",
                e.plain()
            ),
        };
        Error::Undone {
            cause: Box::new(problem),
            outcome,
        }
    })
}

fn switch_on(sys: &Sysfs, previous: &str) -> Result<()> {
    if previous != "godmode" {
        features::set(sys, FeatureId::PowerMode, "godmode")?;
        sleep(SETTLE);
    }
    Ok(())
}

fn apply_values(sys: &Sysfs, state: &Path, preset: &Preset) -> Result<()> {
    fan_curve::stop_full_speed(sys)?;
    fan_curve::remember_original(sys, state)?;
    for limit in adjustable(sys) {
        if let Some(value) = preset.limits.get(&limit.id).copied().or(limit.default) {
            tuning::set(sys, &limit, value)?;
        }
    }
    match (&preset.fan_curve, fan_curve::read(sys, state)?) {
        (Some(levels), _) => fan_curve::replace(sys, state, levels),
        (None, Some(curve)) => fan_curve::replace(sys, state, &curve.default),
        (None, None) => Ok(()),
    }
}

fn check(sys: &Sysfs, preset: &Preset) -> Result<()> {
    let length = preset.name.chars().count();
    if !(1..=MAX_NAME).contains(&length) || preset.name.chars().any(char::is_control) {
        return Err(invalid(format!(
            "A preset name needs 1 to {MAX_NAME} ordinary characters."
        )));
    }
    let limits = adjustable(sys);
    for (id, value) in &preset.limits {
        let limit = limits
            .iter()
            .find(|limit| limit.id == *id)
            .ok_or_else(|| invalid(format!("This laptop has no limit {id:?} to change.")))?;
        limit.check(*value)?;
    }
    match &preset.fan_curve {
        Some(levels) => fan_curve::check(levels),
        None => Ok(()),
    }
}

fn adjustable(sys: &Sysfs) -> Vec<Limit> {
    let mut limits = tuning::limits(sys);
    limits.retain(|limit| limit.range.is_some() && names::is_limit(&limit.id));
    limits
}

fn load(sys: &Sysfs, state: &Path) -> Result<Presets> {
    let file = state.join(FILE);
    let stored: Option<Presets> =
        store::load(&file).map_err(|e| invalid(store::unreadable(&file, &e)))?;
    match stored {
        Some(stored) if stored.presets.iter().any(|p| p.name == stored.active) => Ok(stored),
        Some(_) => Err(invalid(store::unreadable(
            &file,
            &"the selected preset is missing",
        ))),
        None => first_presets(sys, state),
    }
}

fn first_presets(sys: &Sysfs, state: &Path) -> Result<Presets> {
    let name = "Default";
    Ok(Presets {
        active: name.to_owned(),
        presets: vec![Preset {
            name: name.to_owned(),
            limits: adjustable(sys)
                .into_iter()
                .filter_map(|limit| Some((limit.id, limit.default?)))
                .collect(),
            fan_curve: fan_curve::read(sys, state)?.map(|curve| curve.default),
        }],
    })
}

fn write(state: &Path, presets: &Presets) -> Result<()> {
    store::save(&state.join(FILE), presets)
        .map_err(|e| invalid(format!("The presets could not be written to disk: {e}.")))
}

fn find<'a>(presets: &'a mut [Preset], name: &str) -> Result<&'a mut Preset> {
    presets
        .iter_mut()
        .find(|p| p.name == name)
        .ok_or_else(|| invalid(format!("There is no preset named {name:?}.")))
}

fn power_modes(sys: &Sysfs) -> BTreeMap<String, BTreeMap<String, i32>> {
    let limits = adjustable(sys);
    let mut modes: BTreeMap<String, BTreeMap<String, i32>> = BTreeMap::new();
    for (id, file) in [
        ("ppt_pl1_spl", "cpu_longterm_powerlimit_defaults"),
        ("ppt_pl2_sppt", "cpu_shortterm_powerlimit_defaults"),
    ] {
        let Some(limit) = limits.iter().find(|limit| limit.id == id) else {
            continue;
        };
        let text = sys.read(format!("{LEGION}/{file}")).unwrap_or_default();
        for entry in text.split_whitespace() {
            let Some((mode, watts)) = entry.split_once(':') else {
                continue;
            };
            let known = to_llt(&POWER_MODES, mode).filter(|mode| *mode != "godmode");
            if let (Some(mode), Ok(watts)) = (known, watts.parse())
                && limit.check(watts).is_ok()
            {
                modes
                    .entry(mode.to_owned())
                    .or_default()
                    .insert(id.to_owned(), watts);
            }
        }
    }
    modes
}
