use std::time::Duration;

use llt_core::{FeatureId, names};

use crate::{
    closing,
    desktop_step::{self, DesktopStep},
    macros::Action,
    retired,
    spec::{self, Field, Input, Item, Kind},
};

const RGB_PRESETS: [(&str, &str); 5] = [
    ("off", "Off"),
    ("1", "Preset 1"),
    ("2", "Preset 2"),
    ("3", "Preset 3"),
    ("4", "Preset 4"),
];

const OFF_ON: [(&str, &str); 2] = [("off", "Off"), ("on", "On")];

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Feature(FeatureId, String),
    Preset(String),
    CyclePreset,
    KeyboardBrightness(u32),
    LightingProfile(u32),
    ImportLighting { profile: u32, file: String },
    PanelLogo(bool),
    RgbPreset(u32),
    ScreenBrightness(u32),
    RefreshRate(u32),
    CycleRefreshRate,
    Desktop(DesktopStep),
    Notification(String),
    Delay(Duration),
    Program(Vec<String>),
    QuickAction(String),
    Macro(Action),
    Retired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LateEffect {
    Wifi,
    Hdr,
    Displays,
}

impl Step {
    pub fn late_effect(&self) -> Option<LateEffect> {
        match self {
            Self::Desktop(DesktopStep::Wifi(_) | DesktopStep::AirplaneMode(_)) => {
                Some(LateEffect::Wifi)
            }
            Self::Desktop(DesktopStep::Hdr(_)) => Some(LateEffect::Hdr),
            Self::Desktop(DesktopStep::TurnOffDisplays) => Some(LateEffect::Displays),
            _ => None,
        }
    }

    pub fn changes_power_mode(&self) -> bool {
        matches!(
            self,
            Self::Feature(FeatureId::PowerMode, _) | Self::Preset(_) | Self::CyclePreset
        )
    }

    pub fn is_skipped_on_startup(&self) -> bool {
        matches!(self, Self::Desktop(step) if step.is_dangerous_on_startup())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NamedStep {
    pub summary: String,
    pub label: String,
    pub step: Step,
}

pub fn read(kinds: &[Kind<Step>], item: &Item) -> Result<NamedStep, String> {
    let kind = spec::find(kinds, item)?;
    let step = kind.read(item)?;
    if let Step::Desktop(DesktopStep::CloseApps(names)) = &step
        && let Some(name) = names.iter().find(|name| closing::is_protected(name))
    {
        return Err(format!(
            ": {name} belongs to the desktop or to this toolkit, so an action cannot close it."
        ));
    }
    Ok(NamedStep {
        summary: item.summary(),
        label: kind.show(item),
        step,
    })
}

fn rgb_preset(value: &str) -> u32 {
    value.parse().unwrap_or(0)
}

pub fn kinds() -> Vec<Kind<Step>> {
    let number = |id, label, min, max, unit, initial| {
        vec![Field::new(
            id,
            label,
            Input::Number {
                min,
                max,
                unit,
                initial,
            },
        )]
    };
    let mut kinds: Vec<_> = FeatureId::ALL
        .into_iter()
        .map(|id| {
            Kind::new(
                id.name(),
                names::feature(id),
                vec![Field::new("value", "Value", Input::value_of(id))],
                move |item| Step::Feature(id, item.text("value")),
            )
        })
        .collect();
    kinds.extend([
        Kind::new(
            "custom-preset",
            "Custom Mode preset",
            vec![Field::new(
                "preset",
                "Preset",
                Input::Choice { known: vec![] },
            )],
            |item| Step::Preset(item.text("preset")),
        ),
        Kind::new(
            "cycle-custom-preset",
            "Cycle Custom Mode preset",
            vec![],
            |_| Step::CyclePreset,
        ),
        Kind::new(
            "keyboard-brightness",
            "Keyboard backlight brightness",
            number("level", "Brightness", 0, 9, "", 5),
            |item| Step::KeyboardBrightness(item.number("level")),
        ),
        Kind::new(
            "lighting-profile",
            "Keyboard backlight profile",
            number("profile", "Profile", 1, 6, "", 1),
            |item| Step::LightingProfile(item.number("profile")),
        ),
        Kind::new(
            "import-lighting-profile",
            "Import keyboard backlight profile",
            [
                number("profile", "Profile", 1, 6, "", 1),
                vec![Field::new(
                    "file",
                    "Lighting file",
                    Input::File {
                        content: "lighting",
                    },
                )],
            ]
            .into_iter()
            .flatten()
            .collect(),
            |item| Step::ImportLighting {
                profile: item.number("profile"),
                file: item.text("file"),
            },
        ),
        Kind::new(
            "panel-logo-backlight",
            "Panel logo backlight",
            vec![Field::new(
                "value",
                "Value",
                Input::Choice {
                    known: OFF_ON.to_vec(),
                },
            )],
            |item| Step::PanelLogo(item.text("value") == "on"),
        ),
        Kind::new(
            "rgb-keyboard-preset",
            "Keyboard backlight",
            vec![Field::new(
                "preset",
                "Preset",
                Input::Choice {
                    known: RGB_PRESETS.to_vec(),
                },
            )],
            |item| Step::RgbPreset(rgb_preset(&item.text("preset"))),
        ),
        Kind::new(
            "screen-brightness",
            "Display brightness",
            number("percent", "Brightness", 1, 100, "%", 50),
            |item| Step::ScreenBrightness(item.number("percent")),
        ),
        Kind::new(
            "refresh-rate",
            "Refresh rate",
            number("hertz", "Refresh rate", 1, 1000, "Hz", 60),
            |item| Step::RefreshRate(item.number("hertz")),
        ),
        Kind::new("cycle-refresh-rate", "Cycle refresh rate", vec![], |_| {
            Step::CycleRefreshRate
        }),
    ]);
    kinds.extend(desktop_step::kinds());
    kinds.extend([
        Kind::new(
            "notification",
            "Show notification",
            vec![Field::new("text", "Text", Input::Text { max_length: 200 })],
            |item| Step::Notification(item.text("text")),
        ),
        Kind::new(
            "delay",
            "Delay",
            vec![Field::new(
                "seconds",
                "Duration",
                Input::Duration {
                    min: 1,
                    max: 3600,
                    initial: 5,
                },
            )],
            |item| Step::Delay(Duration::from_secs(item.number("seconds").into())),
        ),
        Kind::new(
            "program",
            "Run",
            vec![Field::new(
                "command",
                "Program and arguments",
                Input::List {
                    max_items: 50,
                    max_length: 1000,
                },
            )],
            |item| Step::Program(item.list("command")),
        ),
        Kind::new(
            "quick-action",
            "Quick Action",
            vec![Field::new("name", "Quick Action", Input::QuickAction)],
            |item| Step::QuickAction(item.text("name")),
        ),
        Kind::new(
            "macro",
            "Macro",
            vec![Field::new(
                "action",
                "Action",
                Input::Choice {
                    known: Action::names(),
                },
            )],
            |item| Step::Macro(Action::read(&item.text("action"))),
        ),
    ]);
    kinds.extend(retired::steps());
    kinds
}
