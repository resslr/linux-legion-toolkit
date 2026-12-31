use llt_core::{FeatureId, names};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::usb;

const MAX_CHOICE: usize = 60;
const MAX_PATH: usize = 4000;
const DAYS: [(&str, &str); 7] = [
    ("mon", "Monday"),
    ("tue", "Tuesday"),
    ("wed", "Wednesday"),
    ("thu", "Thursday"),
    ("fri", "Friday"),
    ("sat", "Saturday"),
    ("sun", "Sunday"),
];
const POWER_MODES: [&str; 5] = ["quiet", "balance", "performance", "extreme", "godmode"];
const BATTERY_MODES: [&str; 3] = ["conservation", "normal", "rapidcharge"];
const GPU_MODES: [&str; 4] = ["on", "onigpuonly", "onauto", "off"];
const INSTANT_BOOT: [&str; 4] = [
    "off",
    "acadapter",
    "usbpowerdelivery",
    "acadapterandusbpowerdelivery",
];
const OFF_ON: [&str; 2] = ["off", "on"];
const MAX_DEVICES: usize = 20;
const MAX_DEVICE: usize = 300;
const WHITE_LEVELS: [&str; 4] = ["off", "on", "low", "high"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(flatten)]
    pub fields: Map<String, Value>,
}

impl Item {
    pub fn text(&self, field: &str) -> String {
        self.fields
            .get(field)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    pub fn number(&self, field: &str) -> u32 {
        self.fields
            .get(field)
            .and_then(Value::as_u64)
            .and_then(|n| n.try_into().ok())
            .unwrap_or_default()
    }

    pub fn list(&self, field: &str) -> Vec<String> {
        self.fields
            .get(field)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    }

    pub fn minute(&self, field: &str) -> u16 {
        parse_time(&self.text(field)).unwrap_or_default()
    }

    pub fn days(&self, field: &str) -> Vec<u8> {
        let picked = self.list(field);
        (0..)
            .zip(DAYS)
            .filter(|(_, (id, _))| picked.is_empty() || picked.iter().any(|day| day == id))
            .map(|(number, _)| number)
            .collect()
    }

    pub fn summary(&self) -> String {
        let values = self.fields.values().map(|value| match value {
            Value::String(text) => text.clone(),
            Value::Array(items) => items
                .iter()
                .map(|item| item.as_str().unwrap_or_default())
                .collect::<Vec<_>>()
                .join(" "),
            other => other.to_string(),
        });
        std::iter::once(self.kind.clone())
            .chain(values)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

pub struct Kind<T> {
    pub id: &'static str,
    pub label: &'static str,
    pub fields: Vec<Field>,
    make: Box<dyn Fn(&Item) -> T + Send + Sync>,
}

impl<T> Kind<T> {
    pub fn new(
        id: &'static str,
        label: &'static str,
        fields: Vec<Field>,
        make: impl Fn(&Item) -> T + Send + Sync + 'static,
    ) -> Self {
        Self {
            id,
            label,
            fields,
            make: Box::new(make),
        }
    }

    pub fn show(&self, item: &Item) -> String {
        let shown: Vec<_> = self
            .fields
            .iter()
            .filter_map(|field| Some(field.show(item.fields.get(field.id)?)))
            .filter(|text| !text.is_empty())
            .collect();
        match shown.is_empty() {
            true => self.label.to_owned(),
            false => format!("{}: {}", self.label, shown.join(" ")),
        }
    }

    pub fn read(&self, item: &Item) -> Result<T, String> {
        self.check(item)
            .map_err(|problem| format!(" ({}): {problem}", self.label))?;
        Ok((self.make)(item))
    }

    fn check(&self, item: &Item) -> Result<(), String> {
        for field in &self.fields {
            match item.fields.get(field.id) {
                Some(value) => field.check(value)?,
                None if matches!(field.input, Input::Days | Input::OptionalList { .. }) => {}
                None => return Err(format!("{} is missing.", field.label)),
            }
        }
        let unknown = |name: &&String| self.fields.iter().all(|field| field.id != *name);
        match item.fields.keys().find(unknown) {
            Some(name) => Err(format!("{name:?} is not a known field.")),
            None => Ok(()),
        }
    }
}

pub struct Field {
    pub id: &'static str,
    pub label: &'static str,
    pub input: Input,
}

#[derive(PartialEq)]
pub enum Input {
    Choice {
        known: Vec<(&'static str, &'static str)>,
    },
    Number {
        min: u32,
        max: u32,
        unit: &'static str,
        initial: u32,
    },
    Text {
        max_length: usize,
    },
    List {
        max_items: usize,
        max_length: usize,
    },
    OptionalList {
        max_items: usize,
        max_length: usize,
        hint: &'static str,
    },
    Duration {
        min: u32,
        max: u32,
        initial: u32,
    },
    Devices,
    Time {
        initial: &'static str,
    },
    Days,
    QuickAction,
    File,
}

impl Field {
    pub fn new(id: &'static str, label: &'static str, input: Input) -> Self {
        Self { id, label, input }
    }

    fn check(&self, value: &Value) -> Result<(), String> {
        let label = self.label;
        match &self.input {
            Input::Choice { known } => {
                let text = short_text(value, MAX_CHOICE)
                    .ok_or_else(|| format!("{label} needs one of the listed values."))?;
                if known.is_empty() || known.iter().any(|(id, _)| *id == text) {
                    return Ok(());
                }
                let ids: Vec<_> = known.iter().map(|(id, _)| *id).collect();
                Err(format!(
                    "{label} cannot be {text:?}. The possible values are: {}.",
                    ids.join(", ")
                ))
            }
            Input::Number { min, max, .. } => value
                .as_u64()
                .filter(|n| (u64::from(*min)..=u64::from(*max)).contains(n))
                .map(|_| ())
                .ok_or_else(|| format!("{label} must be a whole number from {min} to {max}.")),
            Input::Text { max_length } => short_text(value, *max_length)
                .map(|_| ())
                .ok_or_else(|| format!("{label} needs 1 to {max_length} ordinary characters.")),
            Input::List {
                max_items,
                max_length,
            } => {
                if value.as_array().is_some_and(Vec::is_empty) {
                    return Err(format!("{label} is still empty."));
                }
                let items = value
                    .as_array()
                    .filter(|items| (1..=*max_items).contains(&items.len()))
                    .ok_or_else(|| {
                        format!("{label} must be a list with 1 to {max_items} entries.")
                    })?;
                let fits = |item: &Value| {
                    item.as_str()
                        .is_some_and(|text| text.len() <= *max_length && !text.contains('\0'))
                };
                if !items.iter().all(fits) {
                    return Err(format!(
                        "{label} can only hold texts of up to {max_length} characters."
                    ));
                }
                if items[0].as_str().is_none_or(|text| text.trim().is_empty()) {
                    return Err(format!("{label} starts with an empty entry."));
                }
                Ok(())
            }
            Input::OptionalList {
                max_items,
                max_length,
                ..
            } => value
                .as_array()
                .filter(|items| items.len() <= *max_items)
                .filter(|items| {
                    items
                        .iter()
                        .all(|item| short_text(item, *max_length).is_some())
                })
                .map(|_| ())
                .ok_or_else(|| {
                    format!(
                        "{label} must be a list of up to {max_items} texts \
                         with 1 to {max_length} ordinary characters."
                    )
                }),
            Input::Duration { min, max, .. } => value
                .as_u64()
                .filter(|n| (u64::from(*min)..=u64::from(*max)).contains(n))
                .map(|_| ())
                .ok_or_else(|| format!("{label} must be {min} to {max} whole seconds.")),
            Input::Devices => {
                let known = |entry: &Value| {
                    short_text(entry, MAX_DEVICE).is_some_and(|text| usb::id_of(text).is_some())
                };
                match value.as_array() {
                    Some(entries) if entries.is_empty() => Err(format!("{label} is still empty.")),
                    Some(entries) if entries.len() <= MAX_DEVICES && entries.iter().all(known) => {
                        Ok(())
                    }
                    _ => Err(format!(
                        "{label} must be a list of 1 to {MAX_DEVICES} USB numbers such as 046d:c52b."
                    )),
                }
            }
            Input::Time { .. } => value
                .as_str()
                .and_then(parse_time)
                .map(|_| ())
                .ok_or_else(|| format!("{label} must be a time such as 08:30.")),
            Input::Days => {
                let known = |day: &Value| DAYS.iter().any(|(id, _)| day.as_str() == Some(id));
                match value.as_array() {
                    Some(days) if days.len() <= DAYS.len() && days.iter().all(known) => Ok(()),
                    _ => Err(format!(
                        "{label} must be a list of mon, tue, wed, thu, fri, sat, sun."
                    )),
                }
            }
            Input::File => short_text(value, MAX_PATH)
                .filter(|path| path.starts_with('/') || path.starts_with("~/"))
                .map(|_| ())
                .ok_or_else(|| format!("{label} needs the full path of a file.")),
            Input::QuickAction => short_text(value, MAX_CHOICE)
                .map(|_| ())
                .ok_or_else(|| format!("{label} is missing.")),
        }
    }

    fn show(&self, value: &Value) -> String {
        let plain = |value: &Value| {
            value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned)
        };
        let label = |known: &[(&str, &str)], value: &Value| {
            let named = known.iter().find(|(id, _)| value.as_str() == Some(id));
            named.map_or_else(|| plain(value), |(_, label)| (*label).to_owned())
        };
        let entries = || value.as_array().into_iter().flatten();
        let joined = |texts: Vec<String>| texts.join(", ");
        match &self.input {
            Input::Choice { known } => label(known, value),
            Input::Number { unit, .. } => match *unit {
                "" | "%" => format!("{}{unit}", plain(value)),
                unit => format!("{} {unit}", plain(value)),
            },
            Input::Duration { .. } => match value.as_u64() {
                Some(seconds) if seconds % 60 == 0 => format!("{} min", seconds / 60),
                _ => format!("{} s", plain(value)),
            },
            Input::Devices => joined(entries().map(|entry| usb::name_of(&plain(entry))).collect()),
            Input::Days if entries().count() % DAYS.len() == 0 => String::new(),
            Input::Days => {
                let short = |day| label(&DAYS, day).chars().take(3).collect();
                format!("({})", joined(entries().map(short).collect()))
            }
            Input::List { .. } | Input::OptionalList { .. } => {
                joined(entries().map(plain).collect())
            }
            Input::Time { .. } | Input::Text { .. } | Input::QuickAction | Input::File => {
                plain(value)
            }
        }
    }

    pub fn describe(&self) -> Value {
        let (input, details) = match &self.input {
            Input::Choice { known } => ("choice", json!({ "choices": choices(known) })),
            Input::Number {
                min,
                max,
                unit,
                initial,
            } => (
                "number",
                json!({ "min": min, "max": max, "unit": unit, "default": initial }),
            ),
            Input::Text { max_length } => ("text", json!({ "max_length": max_length })),
            Input::List { .. } => ("list", json!({})),
            Input::OptionalList { hint, .. } => ("list", json!({ "optional": true, "hint": hint })),
            Input::Duration { min, max, initial } => (
                "duration",
                json!({ "min": min, "max": max, "default": initial }),
            ),
            Input::Devices => ("devices", json!({ "choices": [], "default": [] })),
            Input::Time { initial } => ("time", json!({ "default": initial })),
            Input::Days => ("days", json!({ "choices": choices(&DAYS), "default": [] })),
            Input::QuickAction => ("quick-action", json!({})),
            Input::File => ("file", json!({ "max_length": MAX_PATH })),
        };
        let mut field = json!({
            "id": self.id,
            "label": self.label,
            "input": input,
        });
        if let (Some(field), Value::Object(details)) = (field.as_object_mut(), details) {
            field.extend(details);
        }
        field
    }
}

fn choices(known: &[(&str, &str)]) -> Vec<Value> {
    known
        .iter()
        .map(|(value, label)| json!({ "value": value, "label": label, "blocked": null }))
        .collect()
}

fn short_text(value: &Value, max: usize) -> Option<&str> {
    value.as_str().filter(|text| {
        !text.trim().is_empty()
            && text.chars().count() <= max
            && !text.chars().any(|c| c.is_control() && c != '\n')
    })
}

pub fn parse_time(text: &str) -> Option<u16> {
    let (hours, minutes) = text.split_once(':')?;
    let digits = |part: &str| {
        (part.len() == 2 && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse::<u16>().ok())
            .flatten()
    };
    let (hours, minutes) = (digits(hours)?, digits(minutes)?);
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

impl Input {
    pub fn value_of(id: FeatureId) -> Self {
        let values: &[&'static str] = match id {
            FeatureId::PowerMode => &POWER_MODES,
            FeatureId::Battery => &BATTERY_MODES,
            FeatureId::InstantBoot => &INSTANT_BOOT,
            FeatureId::AlwaysOnUsb
            | FeatureId::FlipToStart
            | FeatureId::OverDrive
            | FeatureId::FnLock
            | FeatureId::WinKey
            | FeatureId::TouchpadLock
            | FeatureId::Camera
            | FeatureId::PanelLogoBacklight
            | FeatureId::PortsBacklight => &OFF_ON,
            FeatureId::HybridMode => &GPU_MODES,
            FeatureId::WhiteKeyboardBacklight => &WHITE_LEVELS,
        };
        let known = values
            .iter()
            .map(|value| (*value, names::value(id, value)))
            .collect();
        Self::Choice { known }
    }
}

pub fn find<'a, T>(kinds: &'a [Kind<T>], item: &Item) -> Result<&'a Kind<T>, String> {
    kinds
        .iter()
        .find(|kind| kind.id == item.kind)
        .ok_or_else(|| format!(": {:?} is not a known type.", item.kind))
}

pub fn read<T>(kinds: &[Kind<T>], item: &Item) -> Result<T, String> {
    find(kinds, item)?.read(item)
}
