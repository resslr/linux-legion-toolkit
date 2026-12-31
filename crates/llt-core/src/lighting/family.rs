use super::effect::{EffectKind, EffectRules};
use crate::{Result, machine::Machine};

const WITH_24_ZONES: [&str; 20] = [
    "83F2", "83LT", "83F3", "83F0", "83LY", "83M0", "83F1", "83NX", "83N2", "83LU", "83NN", "83JE",
    "83JF", "83JG", "83JH", "83Q1", "83Q6", "83Q8", "83RW", "83VK",
];
const PER_KEY: [&str; 7] = ["83F5", "83LV", "83F6", "83F4", "83RU", "83RV", "83EY"];
const WITHOUT_LOGO: [&str; 1] = ["83KY"];
const WITH_REAR_STRIP: [&str; 2] = ["83G0", "83AG"];
const FIRST_GENERATION_WITH_ONE_ZONE: u8 = 10;
const ZONES: u16 = 24;
pub const ONLY_ZONE: u16 = 1;
const LOGO: u16 = 1501;
const LEFT_TO_RIGHT: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Family {
    #[default]
    PerKey,
    PerKeyWithoutLogo,
    PerKeyWithRearStrip,
    TwentyFourZones,
    OneZone,
}

impl Family {
    pub fn of(machine: &Machine, reported: impl FnOnce() -> Result<Vec<u16>>) -> Result<Self> {
        let listed = |types: &[&str]| types.contains(&machine.machine_type.as_str());
        let family = if listed(&WITH_24_ZONES) {
            Self::TwentyFourZones
        } else if listed(&WITH_REAR_STRIP) {
            Self::PerKeyWithRearStrip
        } else if listed(&WITHOUT_LOGO) {
            Self::PerKeyWithoutLogo
        } else if !listed(&PER_KEY)
            && machine.generation >= FIRST_GENERATION_WITH_ONE_ZONE
            && reported()?.iter().all(|key| *key == ONLY_ZONE)
        {
            Self::OneZone
        } else {
            Self::PerKey
        };
        Ok(family)
    }

    pub fn last_profile(self) -> u8 {
        if self == Self::OneZone { 3 } else { 6 }
    }

    pub fn keys(self, reported: Vec<u16>) -> Vec<u16> {
        match self {
            Self::TwentyFourZones => (1..=ZONES).collect(),
            Self::OneZone => vec![ONLY_ZONE],
            Self::PerKey | Self::PerKeyWithoutLogo | Self::PerKeyWithRearStrip => reported,
        }
    }

    pub fn visible_keys(self, reported: Vec<u16>) -> Vec<u16> {
        let mut keys = self.keys(reported);
        if self == Self::PerKeyWithoutLogo {
            keys.retain(|key| *key != LOGO);
        }
        keys
    }

    pub fn arrangement(self, columns: u8, rows: u8) -> &'static str {
        match (self, columns, rows) {
            (Self::TwentyFourZones | Self::OneZone, ..) => "keyboard-only",
            (Self::PerKeyWithRearStrip, 22, 9) => "full-alternative",
            (_, 22, 9) => "full",
            (_, 20, 8) => "keyboard-and-front",
            _ => "keyboard-only",
        }
    }

    pub fn has_logo(self, columns: u8, rows: u8) -> bool {
        self != Self::PerKeyWithoutLogo && self.arrangement(columns, rows) == "full"
    }

    pub fn layout(self, keys: &[u16]) -> &'static str {
        const JIS_KEY: u16 = 0xA9;
        const ISO_KEY: u16 = 0xA8;
        match self {
            Self::TwentyFourZones => "24-zone",
            Self::OneZone => "1-zone",
            _ if keys.contains(&JIS_KEY) => "JIS",
            _ if keys.contains(&ISO_KEY) => "ISO",
            _ => "ANSI",
        }
    }

    pub fn rules(self) -> Vec<EffectRules> {
        let mut rules = EffectRules::all();
        rules.retain(|rule| self.plays(rule.kind));
        if self == Self::OneZone {
            for rule in &mut rules {
                rule.max_colors = 1;
            }
        }
        rules
    }

    fn plays(self, kind: EffectKind) -> bool {
        match self {
            Self::PerKey | Self::PerKeyWithoutLogo | Self::PerKeyWithRearStrip => true,
            Self::TwentyFourZones => !matches!(
                kind,
                EffectKind::Lighting | EffectKind::Raining | EffectKind::Ripples
            ),
            Self::OneZone => matches!(kind, EffectKind::Always | EffectKind::ColorPulse),
        }
    }

    pub fn fixed_direction(self) -> Option<u8> {
        (self == Self::OneZone).then_some(LEFT_TO_RIGHT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine(machine_type: &str, generation: u8) -> Machine {
        Machine {
            vendor: "LENOVO".into(),
            machine_type: machine_type.into(),
            model: String::new(),
            bios: String::new(),
            series: String::new(),
            generation,
        }
    }

    #[test]
    fn models_are_told_apart_like_in_llt() {
        let many: Vec<u16> = (1..=100).collect();
        for (machine_type, generation, keys, expected) in [
            ("83KY", 10, &many[..], Family::PerKeyWithoutLogo),
            ("83KY", 10, &[], Family::PerKeyWithoutLogo),
            ("83F5", 10, &[], Family::PerKey),
            ("83F2", 10, &many, Family::TwentyFourZones),
            ("83F2", 10, &[], Family::TwentyFourZones),
            ("83G0", 9, &many, Family::PerKeyWithRearStrip),
            ("83AG", 8, &many, Family::PerKeyWithRearStrip),
            ("82WR", 8, &many, Family::PerKey),
            ("82WR", 8, &[1], Family::PerKey),
            ("83ZZ", 10, &[1], Family::OneZone),
            ("83ZZ", 10, &[], Family::OneZone),
        ] {
            let found = Family::of(&machine(machine_type, generation), || Ok(keys.to_vec()));
            assert_eq!(found.unwrap(), expected, "{machine_type} {}", keys.len());
        }
    }

    #[test]
    fn a_keyboard_that_reports_many_keys_is_never_treated_as_one_zone() {
        let found = Family::of(&machine("83ZZ", 11), || Ok((1..=100).collect()));
        assert_eq!(found.unwrap(), Family::PerKey);
    }

    #[test]
    fn known_models_are_not_asked_for_their_keys() {
        for machine_type in ["83KY", "83F2", "83G0"] {
            let asked = || panic!("asked the keyboard of {machine_type}");
            Family::of(&machine(machine_type, 10), asked).unwrap();
        }
    }

    #[test]
    fn the_case_lights_follow_the_size_of_the_key_map() {
        assert_eq!(Family::PerKey.arrangement(22, 9), "full");
        assert_eq!(Family::PerKey.arrangement(20, 8), "keyboard-and-front");
        assert_eq!(Family::PerKey.arrangement(18, 6), "keyboard-only");
        let rear = Family::PerKeyWithRearStrip;
        assert_eq!(rear.arrangement(22, 9), "full-alternative");
        assert_eq!(rear.arrangement(20, 8), "keyboard-and-front");
        assert_eq!(Family::TwentyFourZones.arrangement(22, 9), "keyboard-only");
        assert!(Family::PerKey.has_logo(22, 9));
        assert!(!Family::PerKey.has_logo(20, 8));
        assert!(!rear.has_logo(22, 9));
        assert_eq!(Family::PerKeyWithoutLogo.arrangement(22, 9), "full");
        assert!(!Family::PerKeyWithoutLogo.has_logo(22, 9));
    }

    #[test]
    fn each_family_offers_the_effects_llt_offers() {
        let kinds = |family: Family| -> Vec<EffectKind> {
            family.rules().iter().map(|rule| rule.kind).collect()
        };
        let per_key = kinds(Family::PerKey);
        assert_eq!(per_key.len(), 15);
        assert!(per_key.contains(&EffectKind::AudioBounce));
        assert!(per_key.contains(&EffectKind::AudioRipple));
        assert!(!per_key.contains(&EffectKind::AuroraSync));
        let zones = kinds(Family::TwentyFourZones);
        assert_eq!(zones.len(), 12);
        assert!(!zones.contains(&EffectKind::Ripples));
        assert!(zones.contains(&EffectKind::AudioRipple));
        assert_eq!(
            kinds(Family::OneZone),
            [EffectKind::Always, EffectKind::ColorPulse]
        );
        assert!(Family::OneZone.rules().iter().all(|r| r.max_colors == 1));
    }
}
