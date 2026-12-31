use std::path::Path;

use llt_core::{
    Error, FeatureId, battery, custom::NO_CUSTOM_MODE, features, lighting, special_keys,
};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    advice::Warning,
    clock, connectors, desktop, desktop_step,
    host::Laptop,
    macros::Action,
    radios, retired,
    rules::Document,
    screens::BuiltIn,
    session::Support,
    spec::{self, Item, Kind},
    step, sun, trigger, usb, wifi,
};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Catalog {
    pub triggers: Vec<Entry>,
    pub steps: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub label: &'static str,
    pub unavailable: Option<String>,
    pub unsupported: bool,
    pub fields: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    pub reason: String,
    pub for_good: bool,
}

pub type Choices = Result<Option<Vec<Value>>, Missing>;

impl Missing {
    pub fn for_good(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            for_good: true,
        }
    }
}

impl From<String> for Missing {
    fn from(reason: String) -> Self {
        Self {
            reason,
            for_good: false,
        }
    }
}

impl From<&str> for Missing {
    fn from(reason: &str) -> Self {
        reason.to_owned().into()
    }
}

impl From<Error> for Missing {
    fn from(e: Error) -> Self {
        Self {
            reason: e.plain(),
            for_good: matches!(e.cause(), Error::Unsupported(_)),
        }
    }
}

impl Entry {
    fn new<T>(kind: &Kind<T>, found: Choices) -> Self {
        let mut fields: Vec<_> = kind.fields.iter().map(spec::Field::describe).collect();
        let (choices, missing) = match found {
            Ok(choices) => (choices, None),
            Err(missing) => (None, Some(missing)),
        };
        if let (Some(choices), Some(field)) = (choices, fields.first_mut()) {
            let name = match field["input"].as_str() {
                Some("list") => "suggested",
                Some("devices") => "choices",
                _ => {
                    field["input"] = json!("choice");
                    "choices"
                }
            };
            field[name] = Value::Array(choices);
        }
        Self {
            kind: kind.id,
            label: kind.label,
            unsupported: missing.as_ref().is_some_and(|missing| missing.for_good),
            unavailable: missing.map(|missing| missing.reason),
            fields,
        }
    }

    fn problem<T>(&self, kind: &Kind<T>, item: &Item) -> Option<String> {
        if let Some(reason) = &self.unavailable {
            return Some(format!("{}: {reason}", self.label));
        }
        self.fields.iter().find_map(|field| {
            let value = item.fields.get(field["id"].as_str()?)?;
            let choices = field["choices"].as_array()?;
            let missing = field["input"] == "choice"
                && !choices.is_empty()
                && choices.iter().all(|choice| choice["value"] != *value);
            let why = match self.kind {
                "macro" | "custom-preset" => "no longer exists",
                _ => "is not available on this laptop",
            };
            missing.then(|| format!("{} {why}.", kind.show(item)))
        })
    }
}

impl Catalog {
    pub async fn read(laptop: &Laptop) -> Self {
        let support = laptop.desktop_support().await;
        let mut triggers = Vec::new();
        for kind in trigger::kinds() {
            let choices = trigger_choices(laptop, &support, kind.id).await;
            triggers.push(Entry::new(&kind, choices));
        }
        let mut steps = Vec::new();
        for kind in step::kinds() {
            steps.push(Entry::new(&kind, step_choices(laptop, kind.id).await));
        }
        Self { triggers, steps }
    }

    pub fn warnings(&self, document: &Document) -> Vec<Warning> {
        let (triggers, steps) = (trigger::kinds(), step::kinds());
        document
            .rules
            .iter()
            .flat_map(|rule| {
                let mut found = problems(&self.triggers, &triggers, &rule.triggers);
                found.extend(problems(&self.steps, &steps, &rule.steps));
                found
                    .into_iter()
                    .map(|message| Warning::of(&rule.name, message, vec![]))
            })
            .collect()
    }
}

fn problems<T>(entries: &[Entry], kinds: &[Kind<T>], items: &[Item]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| {
            let entry = entries.iter().find(|entry| entry.kind == item.kind)?;
            let kind = kinds.iter().find(|kind| kind.id == item.kind)?;
            entry.problem(kind, item)
        })
        .collect()
}

async fn trigger_choices(
    laptop: &Laptop,
    support: &Result<Support, String>,
    kind: &str,
) -> Choices {
    let missing = |what: &str| Err(Missing::for_good(format!("This laptop has no {what}.")));
    let desktop = |part: fn(&Support) -> &Result<(), Missing>| {
        let support = support.as_ref().map_err(Clone::clone)?;
        part(support).clone().map(|()| None)
    };
    match kind {
        "power-mode" => always_possible(feature_choices(laptop, FeatureId::PowerMode)),
        "battery-below" | "battery-above" if battery::read(&laptop.sys).is_none() => {
            missing("battery")
        }
        "charger-connected" | "charger-disconnected"
            if battery::adapter_connected(&laptop.sys).is_none() =>
        {
            missing("power adapter")
        }
        "display-connected" | "display-disconnected"
            if connectors::external_display(&laptop.sys).is_none() =>
        {
            missing("display connector")
        }
        "custom-preset" => always_possible(preset_choices(laptop).await),
        "special-key" => key_choices(laptop),
        kind if retired::contains(kind) => Err(Missing::for_good(retired::REASON)),
        "user-inactive" | "user-active" => desktop(|support| &support.idle),
        "displays-on" | "displays-off" => desktop(|support| &support.displays),
        "hdr-on" | "hdr-off" => desktop(|support| &support.hdr),
        "sunrise" | "sunset" | "daylight" | "night" if place().is_none() => {
            Err("The time zone names no place, so sunrise and sunset are not known.".into())
        }
        "wifi-connected" | "wifi-disconnected" => network_choices(laptop, kind).await,
        "device-connected" | "device-disconnected" => Ok(Some(usb::choices(&laptop.sys))),
        _ => Ok(None),
    }
}

async fn step_choices(laptop: &Laptop, kind: &str) -> Choices {
    match kind {
        "custom-preset" => preset_choices(laptop).await,
        "cycle-custom-preset" => preset_choices(laptop).await.map(|_| None),
        "keyboard-brightness" | "lighting-profile" | "import-lighting-profile" => {
            keyboard_choices(laptop, lighting::Kind::Spectrum)
        }
        "panel-logo-backlight" => logo_choices(laptop).await,
        "rgb-keyboard-preset" => keyboard_choices(laptop, lighting::Kind::Rgb),
        "screen-brightness" => match desktop::backlight(&laptop.sys) {
            Some(_) => Ok(None),
            None => Err(Missing::for_good(
                "No display with adjustable brightness was found.",
            )),
        },
        "refresh-rate" => {
            let rates = laptop.built_in_display(BuiltIn::refresh_rates).await?;
            Ok(Some(
                rates
                    .into_iter()
                    .map(|hertz| choice(hertz, format!("{hertz} Hz"), None))
                    .collect(),
            ))
        }
        "cycle-refresh-rate" => {
            laptop.built_in_display(BuiltIn::refresh_rates).await?;
            Ok(None)
        }
        "macro" => Ok(Some(macro_choices(laptop))),
        id if retired::contains(id) => Err(Missing::for_good(retired::REASON)),
        id => match id.parse() {
            Ok(feature) => feature_choices(laptop, feature),
            Err(_) => desktop_step::choices(laptop, id).await,
        },
    }
}

fn keyboard_choices(laptop: &Laptop, needed: lighting::Kind) -> Choices {
    if lighting::kind(&laptop.sys) == Some(needed) {
        Ok(None)
    } else {
        Err(Missing::for_good("No compatible keyboards found."))
    }
}

async fn logo_choices(laptop: &Laptop) -> Choices {
    let found = lighting::kind(&laptop.sys) == Some(lighting::Kind::Spectrum)
        && laptop.has_panel_logo().await?;
    if found {
        Ok(None)
    } else {
        Err(Missing::for_good("This laptop has no light on the lid."))
    }
}

fn key_choices(laptop: &Laptop) -> Choices {
    let keys = special_keys::offered(&laptop.sys);
    if keys.is_empty() {
        return Err(Missing::for_good("No special keys were found."));
    }
    let shown = keys
        .iter()
        .map(|key| choice(key.id, key.label.into(), None));
    Ok(Some(shown.collect()))
}

fn place() -> Option<sun::Place> {
    sun::Place::of_zone(Path::new(sun::ZONES), &clock::zone()?)
}

fn always_possible(choices: Choices) -> Choices {
    let mut choices = choices?;
    for choice in choices.iter_mut().flatten() {
        choice["blocked"] = Value::Null;
    }
    Ok(choices)
}

async fn network_choices(laptop: &Laptop, kind: &str) -> Choices {
    let networks = wifi::networks(&laptop.system)
        .await
        .map_err(|e| desktop::explain(e, "The Wi-Fi service"))?;
    let Some(networks) = networks else {
        return Err(match radios::check(&laptop.system, &laptop.rfkill).await {
            Err(missing) if missing.for_good => missing,
            _ => "No Wi-Fi managed by NetworkManager or iwd was found.".into(),
        });
    };
    Ok((kind == "wifi-connected").then(|| networks.into_iter().map(Value::String).collect()))
}

async fn preset_choices(laptop: &Laptop) -> Choices {
    feature_choices(laptop, FeatureId::PowerMode)?;
    let custom = laptop.custom_mode().await?;
    if custom.blocked.as_deref() == Some(NO_CUSTOM_MODE) {
        return Err(Missing::for_good(format!("{NO_CUSTOM_MODE}.")));
    }
    Ok(Some(
        custom
            .presets
            .presets
            .into_iter()
            .map(|preset| choice(&preset.name, preset.name.clone(), custom.blocked.clone()))
            .collect(),
    ))
}

fn macro_choices(laptop: &Laptop) -> Vec<Value> {
    let recorded = laptop.macros.recorded();
    Action::names()
        .into_iter()
        .filter(|(id, _)| match Action::read(id) {
            Action::Play(number) => recorded.contains(&number),
            _ => true,
        })
        .map(|(id, label)| choice(id, label.to_owned(), None))
        .collect()
}

fn feature_choices(laptop: &Laptop, id: FeatureId) -> Choices {
    let feature = features::read(&laptop.sys, id)?;
    Ok(Some(
        feature
            .choices
            .into_iter()
            .map(|found| {
                let label = llt_core::names::value(id, &found.value).to_owned();
                choice(found.value, label, found.blocked)
            })
            .collect(),
    ))
}

pub fn choice(value: impl Serialize, label: String, blocked: Option<String>) -> Value {
    json!({ "value": value, "label": label, "blocked": blocked })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::Input;

    #[test]
    fn every_kind_can_be_shown_and_filled_in() {
        check_all(&trigger::kinds());
        check_all(&step::kinds());
    }

    fn check_all<T>(kinds: &[Kind<T>]) {
        for kind in kinds {
            assert!(!kind.label.is_empty());
            let entry = Entry::new(kind, Ok(None));
            for (field, described) in kind.fields.iter().zip(&entry.fields) {
                assert_eq!(described["id"], field.id);
                assert!(described["input"].is_string());
                if matches!(field.input, Input::Number { .. }) {
                    assert!(described["default"].is_number());
                }
            }
        }
    }

    #[test]
    fn values_this_laptop_lacks_are_pointed_out() {
        let steps = step::kinds();
        let kind = steps.iter().find(|kind| kind.id == "refresh-rate").unwrap();
        let item = |hertz: u32| Item {
            kind: "refresh-rate".into(),
            fields: serde_json::from_value(json!({ "hertz": hertz })).unwrap(),
        };
        let entry = Entry::new(kind, Ok(Some(vec![choice(60, "60 Hz".into(), None)])));
        assert_eq!(entry.fields[0]["input"], "choice");
        assert_eq!(entry.problem(kind, &item(60)), None);
        assert_eq!(
            entry.problem(kind, &item(144)).unwrap(),
            "Refresh rate: 144 Hz is not available on this laptop."
        );
        let kind = steps.iter().find(|kind| kind.id == "macro").unwrap();
        let entry = Entry::new(kind, Ok(Some(vec![choice("on", "On".into(), None)])));
        let deleted = Item {
            kind: "macro".into(),
            fields: serde_json::from_value(json!({ "action": "play-9" })).unwrap(),
        };
        assert_eq!(
            entry.problem(kind, &deleted).unwrap(),
            "Macro: Play macro 9 no longer exists."
        );
    }

    #[test]
    fn a_missing_program_is_named() {
        let steps = step::kinds();
        let kind = steps.iter().find(|kind| kind.id == "refresh-rate").unwrap();
        let item = |hertz: u32| Item {
            kind: "refresh-rate".into(),
            fields: serde_json::from_value(json!({ "hertz": hertz })).unwrap(),
        };
        let gone = Entry::new(kind, Err("No KDE.".into()));
        assert_eq!(
            gone.problem(kind, &item(60)).unwrap(),
            "Refresh rate: No KDE."
        );
    }

    #[test]
    fn what_a_laptop_can_never_have_differs_from_what_is_missing_now() {
        let steps = step::kinds();
        let entry = |found: Choices| Entry::new(&steps[0], found);
        assert!(!entry(Ok(None)).unsupported);
        let now = entry(Err("NetworkManager is not running.".into()));
        assert!(now.unavailable.is_some() && !now.unsupported);
        let never = entry(Err(Error::Unsupported(FeatureId::FnLock).into()));
        assert!(never.unavailable.is_some() && never.unsupported);
        let broken = Error::Message("The driver is confused.".into());
        assert!(!entry(Err(broken.into())).unsupported);
    }
}
