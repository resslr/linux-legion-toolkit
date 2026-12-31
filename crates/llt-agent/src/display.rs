use std::collections::BTreeSet;

use serde::Serialize;
use serde_json::Value;

use crate::{
    catalog::choice,
    host::Laptop,
    screens::{BuiltIn, Hdr, Screen, Size},
};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shown {
    pub features: Vec<Feature>,
    pub turns_off: bool,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Feature {
    id: &'static str,
    value: String,
    choices: Vec<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Setting {
    RefreshRate(u32),
    Resolution(Size),
    Scale(u32),
    Hdr(bool),
}

impl Setting {
    pub fn parse(name: &str, value: &str) -> Result<Self, String> {
        let number = || {
            let number = value.parse();
            number.map_err(|_| format!("{value:?} is not a whole number."))
        };
        match (name, value) {
            ("refresh-rate", _) => number().map(Self::RefreshRate),
            ("resolution", _) => value.parse().map(Self::Resolution),
            ("dpi", _) => number().map(Self::Scale),
            ("hdr", "on") => Ok(Self::Hdr(true)),
            ("hdr", "off") => Ok(Self::Hdr(false)),
            ("hdr", _) => Err("HDR can be on or off.".into()),
            _ => Err(format!("The display has no setting {name:?}.")),
        }
    }
}

impl BuiltIn {
    pub fn set(&self, setting: Setting) -> Result<(), String> {
        match setting {
            Setting::RefreshRate(hertz) => self.set_refresh_rate(hertz),
            Setting::Resolution(size) => self.set_resolution(&size.to_string()).map(drop),
            Setting::Scale(percent) => self.set_scale(percent).map(drop),
            Setting::Hdr(on) => self.set_hdr(on).map(drop),
        }
    }
}

pub async fn read(laptop: &Laptop) -> Shown {
    let screen = laptop.built_in_display(BuiltIn::read).await;
    let support = laptop.desktop_support().await;
    let turns_off = support.is_ok_and(|support| support.turning_off.is_ok());
    match screen {
        Ok(screen) => Shown {
            features: features(&screen),
            turns_off,
            problem: None,
        },
        Err(problem) => Shown {
            features: vec![],
            turns_off,
            problem: Some(problem),
        },
    }
}

fn features(screen: &Screen) -> Vec<Feature> {
    let number = |id, now: Option<u32>, offered: BTreeSet<u32>, unit: &str| {
        let label = |number: &u32| (number.to_string(), format!("{number}{unit}"));
        feature(id, now?.to_string(), offered.iter().map(label))
    };
    let size = screen.size().and_then(|now| {
        let sizes = screen.sizes().into_iter().chain([now]);
        let sizes: BTreeSet<_> = sizes.collect();
        let label = |size: Size| (size.to_string(), size.label());
        feature(
            "resolution",
            now.to_string(),
            sizes.into_iter().rev().map(label),
        )
    });
    let percent = screen.percent();
    let scales = screen.scales().chain(percent).collect();
    let hdr = match screen.hdr {
        Hdr::Is(on) => feature(
            "hdr",
            if on { "on" } else { "off" }.into(),
            [("off", "Off"), ("on", "On")]
                .into_iter()
                .map(|(value, label)| (value.into(), label.into())),
        ),
        Hdr::Missing | Hdr::Unknown => None,
    };
    [
        number("refresh-rate", screen.hertz(), screen.rates(), " Hz"),
        size,
        number("dpi", percent, scales, "%"),
        hdr,
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn feature(
    id: &'static str,
    value: String,
    choices: impl Iterator<Item = (String, String)>,
) -> Option<Feature> {
    let choices: Vec<_> = choices
        .map(|(value, label)| choice(value, label, None))
        .collect();
    (choices.len() > 1).then_some(Feature { id, value, choices })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::Mode;

    fn screen(scale: Option<f64>, hdr: Hdr) -> Screen {
        let mode = |id: &str, (width, height), hertz| Mode {
            id: id.into(),
            size: Size { width, height },
            hertz,
            scales: None,
            variable: false,
        };
        Screen {
            modes: vec![
                mode("a", (2560, 1600), 239.99),
                mode("b", (2560, 1600), 60.0),
                mode("c", (1920, 1200), 60.0),
            ],
            current: Some(0),
            scale,
            hdr,
        }
    }

    fn shown(screen: &Screen) -> Vec<(&'static str, String, Vec<String>)> {
        let values = |feature: &Feature| {
            let texts = feature.choices.iter().map(|c| c["value"].as_str().unwrap());
            texts.map(str::to_owned).collect()
        };
        features(screen)
            .iter()
            .map(|feature| (feature.id, feature.value.clone(), values(feature)))
            .collect()
    }

    #[test]
    fn everything_that_can_be_chosen_is_shown_with_what_is_set() {
        let found = shown(&screen(Some(1.25), Hdr::Is(true)));
        let names: Vec<_> = found.iter().map(|(id, value, _)| (*id, &**value)).collect();
        let expected = [
            ("refresh-rate", "240"),
            ("resolution", "2560x1600"),
            ("dpi", "125"),
            ("hdr", "on"),
        ];
        assert_eq!(names, expected);
        assert_eq!(found[0].2, ["60", "240"]);
        assert_eq!(found[1].2, ["2560x1600", "1920x1200"]);
    }

    #[test]
    fn a_scale_of_the_users_own_is_kept_among_the_choices() {
        let found = shown(&screen(Some(1.2), Hdr::Unknown));
        let (id, value, choices) = &found[2];
        assert_eq!((*id, value.as_str()), ("dpi", "120"));
        assert_eq!(choices[..3], ["100", "120", "125"]);
        assert_eq!(found.len(), 3);
    }

    #[test]
    fn nothing_is_shown_where_there_is_no_choice() {
        let mut only = screen(None, Hdr::Missing);
        only.modes.truncate(1);
        assert!(shown(&only).is_empty());
        only.current = None;
        assert!(shown(&only).is_empty());
    }

    #[test]
    fn settings_are_checked_before_the_desktop_is_asked() {
        assert_eq!(
            Setting::parse("resolution", "1920x1200"),
            Ok(Setting::Resolution(Size {
                width: 1920,
                height: 1200
            }))
        );
        assert_eq!(Setting::parse("hdr", "off"), Ok(Setting::Hdr(false)));
        for (name, value) in [("refresh-rate", "fast"), ("hdr", "1"), ("gamma", "2")] {
            assert!(Setting::parse(name, value).is_err());
        }
    }
}
