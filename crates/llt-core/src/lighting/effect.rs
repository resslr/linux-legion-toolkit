use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{Result, invalid, names};

const FIRST_CASE_LIGHT: u16 = 0x1F5;
const ALL_LIGHTS: [u16; 1] = [0x65];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EffectKind {
    SpiralRainbow,
    RainbowWave,
    ColorChange,
    ColorPulse,
    ColorWave,
    Smooth,
    Raining,
    Ripples,
    AudioRipple,
    AudioBounce,
    Always,
    Lighting,
    AuroraSync,
    HorseRaceLamp,
    Breath,
    Wave,
    #[serde(untagged)]
    Other(u8),
}

const CODES: [(EffectKind, u8); 16] = [
    (EffectKind::Always, 11),
    (EffectKind::SpiralRainbow, 1),
    (EffectKind::RainbowWave, 2),
    (EffectKind::ColorChange, 3),
    (EffectKind::ColorWave, 5),
    (EffectKind::ColorPulse, 4),
    (EffectKind::Smooth, 6),
    (EffectKind::Raining, 7),
    (EffectKind::Ripples, 8),
    (EffectKind::Lighting, 12),
    (EffectKind::HorseRaceLamp, 20),
    (EffectKind::Breath, 21),
    (EffectKind::Wave, 22),
    (EffectKind::AudioBounce, 10),
    (EffectKind::AudioRipple, 9),
    (EffectKind::AuroraSync, 13),
];

impl EffectKind {
    pub(super) fn from_code(code: u8) -> Self {
        CODES
            .iter()
            .find(|(_, c)| *c == code)
            .map_or(Self::Other(code), |(kind, _)| *kind)
    }

    pub(super) fn code(self) -> u8 {
        match self {
            Self::Other(code) => code,
            kind => CODES
                .iter()
                .find(|(k, _)| *k == kind)
                .map_or(0, |(_, code)| *code),
        }
    }

    fn needs_host(self) -> bool {
        matches!(self, Self::AuroraSync | Self::Other(_))
    }

    fn lights_everything(self) -> bool {
        matches!(self, Self::AudioBounce | Self::AudioRipple)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectRules {
    pub kind: EffectKind,
    pub speed: bool,
    pub direction: bool,
    pub rotation: bool,
    pub max_colors: usize,
    pub whole_keyboard: bool,
    #[serde(default)]
    pub all_lights: bool,
}

impl EffectRules {
    pub(super) fn all() -> Vec<Self> {
        CODES
            .iter()
            .map(|(kind, _)| *kind)
            .filter(|kind| !kind.needs_host())
            .map(Self::of)
            .collect()
    }

    fn of(kind: EffectKind) -> Self {
        use EffectKind::*;
        Self {
            kind,
            speed: !matches!(kind, Always | AudioBounce | AudioRipple),
            direction: matches!(kind, ColorWave | RainbowWave),
            rotation: kind == SpiralRainbow,
            max_colors: match kind {
                Always => 1,
                SpiralRainbow | RainbowWave | Wave | AudioBounce | AudioRipple => 0,
                _ => 3,
            },
            whole_keyboard: matches!(kind, Ripples | Lighting),
            all_lights: kind.lights_everything(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ColorMode {
    None,
    Random,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Color(pub [u8; 3]);

impl TryFrom<String> for Color {
    type Error = String;

    fn try_from(text: String) -> std::result::Result<Self, String> {
        let error = || format!("{text:?} is not a #rrggbb color");
        let digits = text
            .strip_prefix('#')
            .filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(error)?;
        let value = u32::from_str_radix(digits, 16).map_err(|_| error())?;
        let [_, r, g, b] = value.to_be_bytes();
        Ok(Self([r, g, b]))
    }
}

impl From<Color> for String {
    fn from(Color([r, g, b]): Color) -> Self {
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effect {
    pub kind: EffectKind,
    pub speed: u8,
    pub direction: u8,
    pub rotation: u8,
    pub color_mode: ColorMode,
    pub colors: Vec<Color>,
    pub keys: Vec<u16>,
}

impl Effect {
    pub(super) fn without_marker(mut self) -> Self {
        if self.kind.lights_everything() && self.keys == ALL_LIGHTS {
            self.keys.clear();
        }
        self
    }
}

pub(super) fn known(kind: EffectKind) -> bool {
    !kind.needs_host()
}

pub fn prepare(effects: Vec<Effect>, available: &[u16]) -> Result<Vec<Effect>> {
    let effects = effects
        .into_iter()
        .map(|effect| check(effect, available))
        .collect::<Result<Vec<_>>>()?;
    Ok(remove_overlaps(effects))
}

fn check(effect: Effect, available: &[u16]) -> Result<Effect> {
    if effect.kind.needs_host() {
        return Err(invalid(format!(
            "{} is not supported on Linux yet. Delete that effect from the profile first.",
            names::effect(effect.kind)
        )));
    }
    let rules = EffectRules::of(effect.kind);
    let option = |used: bool, value: u8, max: u8, name: &str| match (used, value) {
        (false, _) => Ok(0),
        (true, value) if (1..=max).contains(&value) => Ok(value),
        _ => Err(invalid(format!("The {name} must be between 1 and {max}."))),
    };
    let (color_mode, colors) = match (rules.max_colors, effect.color_mode) {
        (0, _) => (ColorMode::None, Vec::new()),
        (_, ColorMode::Random) => (ColorMode::Random, Vec::new()),
        (max, _) if (1..=max).contains(&effect.colors.len()) => (ColorMode::Custom, effect.colors),
        (max, _) => return Err(invalid(format!("Choose 1 to {max} colors."))),
    };
    let keys: BTreeSet<u16> = if rules.all_lights {
        ALL_LIGHTS.into()
    } else if rules.whole_keyboard {
        available
            .iter()
            .copied()
            .filter(|key| *key < FIRST_CASE_LIGHT)
            .collect()
    } else {
        effect.keys.into_iter().collect()
    };
    if keys.is_empty() {
        return Err(invalid("Select at least one zone."));
    }
    if !rules.all_lights
        && let Some(key) = keys.iter().find(|key| !available.contains(key))
    {
        return Err(invalid(format!("This keyboard has no zone {key}.")));
    }
    Ok(Effect {
        kind: effect.kind,
        speed: option(rules.speed, effect.speed, 3, "speed")?,
        direction: option(rules.direction, effect.direction, 4, "direction")?,
        rotation: option(rules.rotation, effect.rotation, 2, "rotation")?,
        color_mode,
        colors,
        keys: keys.into_iter().collect(),
    })
}

fn remove_overlaps(effects: Vec<Effect>) -> Vec<Effect> {
    let covers_all = |effect: &&Effect| effect.kind.lights_everything();
    if let Some(last) = effects.iter().rev().find(covers_all) {
        return vec![last.clone()];
    }
    let mut used = BTreeSet::new();
    let mut kept = Vec::new();
    for mut effect in effects.into_iter().rev() {
        let overlaps = effect.keys.iter().any(|key| used.contains(key));
        if overlaps && EffectRules::of(effect.kind).whole_keyboard {
            continue;
        }
        effect.keys.retain(|key| !used.contains(key));
        if effect.keys.is_empty() {
            continue;
        }
        used.extend(effect.keys.iter().copied());
        kept.push(effect);
    }
    kept.reverse();
    kept
}

#[cfg(test)]
mod tests {
    use std::slice;

    use super::*;

    const KEYS: [u16; 4] = [1, 2, 3, 0x3E9];

    fn solid(color: &str, keys: &[u16]) -> Effect {
        Effect {
            kind: EffectKind::Always,
            speed: 0,
            direction: 0,
            rotation: 0,
            color_mode: ColorMode::Custom,
            colors: vec![color.to_owned().try_into().unwrap()],
            keys: keys.to_vec(),
        }
    }

    #[test]
    fn later_effects_win_shared_keys() {
        let effects = vec![solid("#ff0000", &[1, 2, 3]), solid("#00ff00", &[2])];
        let prepared = prepare(effects, &KEYS).unwrap();
        assert_eq!(prepared[0].keys, [1, 3]);
        assert_eq!(prepared[1].keys, [2]);

        let covered = vec![solid("#ff0000", &[1]), solid("#00ff00", &[1, 2])];
        assert_eq!(prepare(covered, &KEYS).unwrap().len(), 1);
    }

    #[test]
    fn whole_keyboard_effects_skip_case_lights() {
        let ripples = Effect {
            kind: EffectKind::Ripples,
            speed: 2,
            ..solid("#ff0000", &[])
        };
        let prepared = prepare(vec![ripples.clone()], &KEYS).unwrap();
        assert_eq!(prepared[0].keys, [1, 2, 3]);

        let covered = vec![ripples, solid("#00ff00", &[1])];
        let prepared = prepare(covered, &KEYS).unwrap();
        assert_eq!(prepared.len(), 1);
        assert_eq!(prepared[0].kind, EffectKind::Always);
    }

    #[test]
    fn audio_effects_replace_all_others_like_in_llt() {
        let bounce = Effect {
            kind: EffectKind::AudioBounce,
            speed: 3,
            direction: 2,
            ..solid("#ff0000", &[])
        };
        let ripple = Effect {
            kind: EffectKind::AudioRipple,
            ..bounce.clone()
        };
        let effects = vec![bounce, ripple, solid("#00ff00", &[1])];
        let prepared = prepare(effects, &KEYS).unwrap();
        let expected = Effect {
            kind: EffectKind::AudioRipple,
            speed: 0,
            direction: 0,
            rotation: 0,
            color_mode: ColorMode::None,
            colors: vec![],
            keys: vec![0x65],
        };
        assert_eq!(prepared, slice::from_ref(&expected));
        assert!(expected.without_marker().keys.is_empty());
        assert_eq!(solid("#00ff00", &[0x65]).without_marker().keys, [0x65]);
    }

    #[test]
    fn invalid_effects_are_refused() {
        let good = solid("#ff0000", &[1]);
        let bad = [
            Effect {
                keys: vec![],
                ..good.clone()
            },
            Effect {
                keys: vec![999],
                ..good.clone()
            },
            Effect {
                colors: vec![],
                ..good.clone()
            },
            Effect {
                kind: EffectKind::Breath,
                speed: 4,
                ..good.clone()
            },
            Effect {
                kind: EffectKind::RainbowWave,
                speed: 1,
                ..good.clone()
            },
            Effect {
                kind: EffectKind::AuroraSync,
                ..good.clone()
            },
            Effect {
                kind: EffectKind::Other(99),
                ..good.clone()
            },
        ];
        for effect in bad {
            assert!(prepare(vec![effect.clone()], &KEYS).is_err(), "{effect:?}");
        }
        assert!(prepare(vec![good], &KEYS).is_ok());
    }

    #[test]
    fn colors_are_strict() {
        for text in [
            "", "#fff", "ff0000", "#gg0000", "#+f0000", "#ff00000", "#é0000",
        ] {
            assert!(Color::try_from(text.to_owned()).is_err(), "{text}");
        }
        let color = Color::try_from("#A900ff".to_owned()).unwrap();
        assert_eq!(String::from(color), "#a900ff");
    }
}
