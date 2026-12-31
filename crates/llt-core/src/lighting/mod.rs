mod backup;
mod device;
mod effect;
mod family;
mod hid;
mod protocol;
mod rgb;

use std::{ops::RangeInclusive, path::Path, thread::sleep, time::Duration};

use serde::{Deserialize, Serialize};

pub use effect::{Color, ColorMode, Effect, EffectKind, EffectRules};
pub use family::Family;
use protocol::{Command, HEADER_SIZE, Query, Transport, ask, discard_leftovers, tell};
pub use rgb::{RgbBrightness, RgbEffect, RgbKeyboard, RgbPreset, RgbSpeed};

use crate::{Error, Result, Sysfs, invalid, names};

const PROFILES: RangeInclusive<u8> = 1..=6;
const MAX_BRIGHTNESS: u8 = 9;
const SETTLE: Duration = Duration::from_millis(100);
const CHECKS: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lighting {
    pub brightness: u8,
    pub max_brightness: u8,
    pub profile: u8,
    pub profiles: Vec<u8>,
    pub logo: Option<bool>,
    pub columns: u8,
    pub rows: u8,
    pub layout: String,
    #[serde(default)]
    pub arrangement: String,
    pub keys: Vec<u16>,
    pub effects: Vec<Effect>,
    pub rules: Vec<EffectRules>,
    pub restorable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Backlight {
    Spectrum(Lighting),
    Rgb(RgbKeyboard),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Spectrum,
    Rgb,
}

#[derive(Debug, Clone)]
pub enum Change {
    Brightness(u8),
    Profile(u8),
    Logo(bool),
    Effects(u8, Vec<Effect>),
    Restore(u8),
    SelectRgbPreset(u8),
    EditRgbPreset(u8, RgbPreset),
}

impl Change {
    fn failure(&self) -> &'static str {
        match self {
            Self::Brightness(_) => "The brightness was not changed.",
            Self::Profile(_) => "The profile was not switched.",
            Self::Logo(_) => "The light on the lid was not changed.",
            Self::Effects(..) => "The effects were not changed.",
            Self::Restore(_) => "The profile was not restored.",
            Self::SelectRgbPreset(_) => "The preset was not switched.",
            Self::EditRgbPreset(..) => "The preset was not changed.",
        }
    }
}

pub fn kind(sys: &Sysfs) -> Option<Kind> {
    if device::supported(sys) {
        Some(Kind::Spectrum)
    } else if rgb::supported(sys) {
        Some(Kind::Rgb)
    } else {
        None
    }
}

pub fn read(sys: &Sysfs, state: &Path) -> Result<Backlight> {
    if kind(sys) == Some(Kind::Rgb) {
        return rgb::read(state).map(Backlight::Rgb);
    }
    describe(&device::open(sys)?, state).map(Backlight::Spectrum)
}

pub fn change(sys: &Sysfs, state: &Path, change: Change) -> Result<Backlight> {
    let failure = change.failure();
    let send = |report: &rgb::Report| rgb::send_to_device(sys, report);
    let changed = match (kind(sys), change) {
        (Some(Kind::Rgb), Change::SelectRgbPreset(preset)) => rgb::select(state, preset, send),
        (Some(Kind::Rgb), Change::EditRgbPreset(preset, contents)) => {
            rgb::edit(state, preset, contents, send)
        }
        (Some(Kind::Rgb), _) => Err(invalid(
            "This keyboard has presets instead of profiles and effects.",
        )),
        (_, Change::SelectRgbPreset(_) | Change::EditRgbPreset(..)) => {
            Err(invalid("This keyboard does not have these presets."))
        }
        (_, change) => {
            let device = device::open(sys).map_err(|e| e.explain(failure))?;
            return apply(&device, state, change).map(Backlight::Spectrum);
        }
    };
    changed.map(Backlight::Rgb).map_err(|e| match e {
        Error::Explained { .. } => e,
        e => e.explain(failure),
    })
}

pub fn send_again(sys: &Sysfs, state: &Path) -> Result<bool> {
    if kind(sys) != Some(Kind::Rgb) {
        return Ok(false);
    }
    rgb::send_again(state, |report| rgb::send_to_device(sys, report))
}

fn describe(device: &impl Transport, state: &Path) -> Result<Lighting> {
    let (columns, rows, keys) = protocol::key_map(device)?;
    let family = device.family();
    let keys = family.visible_keys(keys);
    let profile = value(device, Query::Profile)?;
    Ok(Lighting {
        brightness: value(device, Query::Brightness)?,
        max_brightness: MAX_BRIGHTNESS,
        profile,
        profiles: profiles_of(device).collect(),
        logo: family
            .has_logo(columns, rows)
            .then(|| value(device, Query::Logo).ok())
            .flatten()
            .map(|on| on == 1),
        columns,
        rows,
        layout: family.layout(&keys).to_owned(),
        arrangement: family.arrangement(columns, rows).to_owned(),
        keys,
        effects: protocol::effects(device, profile)?
            .into_iter()
            .map(Effect::without_marker)
            .collect(),
        rules: family.rules(),
        restorable: backup::exists(state),
    })
}

fn apply(device: &impl Transport, state: &Path, change: Change) -> Result<Lighting> {
    let failure = change.failure();
    write(device, state, change).map_err(|e| e.explain(failure))?;
    describe(device, state)
        .map_err(|e| e.explain("The keyboard accepted the change but cannot be read right now."))
}

fn write(device: &impl Transport, state: &Path, change: Change) -> Result<()> {
    match change {
        Change::Brightness(level) => {
            if level > MAX_BRIGHTNESS {
                return Err(invalid(format!(
                    "Choose a brightness between 0 and {MAX_BRIGHTNESS}."
                )));
            }
            tell(device, Command::SetBrightness, level)?;
            confirm(device, Query::Brightness, level)?;
        }
        Change::Profile(profile) => {
            check_profile(device, profile)?;
            tell(device, Command::SelectProfile, profile)?;
            confirm(device, Query::Profile, profile)?;
        }
        Change::Logo(on) => {
            let (columns, rows, _) = protocol::key_map(device)?;
            if !device.family().has_logo(columns, rows) {
                return Err(invalid("This laptop has no light on the lid."));
            }
            tell(device, Command::SetLogo, on.into())?;
            confirm(device, Query::Logo, on.into())?;
        }
        Change::Effects(profile, effects) => {
            check_profile(device, profile)?;
            let (.., keys) = protocol::key_map(device)?;
            let effects = prepare(device.family(), effects, keys)?;
            store(device, state, profile, &effects)?;
        }
        Change::Restore(profile) => {
            check_profile(device, profile)?;
            let effects = backup::original(state, profile)?;
            store(device, state, profile, &effects)?;
        }
        Change::SelectRgbPreset(_) | Change::EditRgbPreset(..) => {
            return Err(invalid("This keyboard does not have these presets."));
        }
    }
    Ok(())
}

fn prepare(family: Family, effects: Vec<Effect>, reported: Vec<u16>) -> Result<Vec<Effect>> {
    let rules = family.rules();
    for effect in &effects {
        match rules.iter().find(|rule| rule.kind == effect.kind) {
            Some(rule) if family == Family::OneZone && effect.colors.len() > rule.max_colors => {
                return Err(invalid("This keyboard shows one color at a time."));
            }
            None if effect::known(effect.kind) => {
                return Err(invalid(format!(
                    "This keyboard cannot show {}. Delete that effect from the profile first.",
                    names::effect(effect.kind)
                )));
            }
            _ => {}
        }
    }
    let mut effects = effect::prepare(effects, &family.keys(reported))?;
    if let Some(direction) = family.fixed_direction() {
        for effect in &mut effects {
            effect.direction = direction;
        }
    }
    Ok(effects)
}

fn store(device: &impl Transport, state: &Path, profile: u8, effects: &[Effect]) -> Result<()> {
    let report = protocol::encode(profile, effects)?;
    discard_leftovers(device)?;
    if protocol::effects(device, profile)? == effects {
        return Ok(());
    }
    backup::create_once(device, state)?;
    device.send(&report)?;
    for _ in 0..CHECKS {
        sleep(SETTLE);
        discard_leftovers(device)?;
        if protocol::effects(device, profile)? == effects {
            return Ok(());
        }
    }
    Err(invalid("The keyboard did not keep them. Try again."))
}

fn confirm(device: &impl Transport, query: Query, expected: u8) -> Result<()> {
    for _ in 0..CHECKS {
        sleep(SETTLE);
        discard_leftovers(device)?;
        if value(device, query)? == expected {
            return Ok(());
        }
    }
    Err(invalid("The keyboard kept its old setting. Try again."))
}

fn value(device: &impl Transport, query: Query) -> Result<u8> {
    Ok(ask(device, query, &[])?[HEADER_SIZE])
}

fn profiles_of(device: &impl Transport) -> RangeInclusive<u8> {
    *PROFILES.start()..=device.family().last_profile()
}

fn check_profile(device: &impl Transport, profile: u8) -> Result<()> {
    let profiles = profiles_of(device);
    if profiles.contains(&profile) {
        Ok(())
    } else {
        Err(invalid(format!(
            "Choose a profile between {} and {}.",
            profiles.start(),
            profiles.end()
        )))
    }
}

fn unexpected(message: impl std::fmt::Display) -> Error {
    Error::Keyboard(message.to_string())
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use tempfile::TempDir;

    use super::{protocol::*, *};

    struct Keyboard {
        last: Cell<Report>,
        profiles: RefCell<Vec<Vec<Effect>>>,
        profile: Cell<u8>,
        brightness: Cell<u8>,
        columns: u8,
        rows: u8,
        logo: Cell<u8>,
        stores: Cell<usize>,
        obeys: bool,
        leftovers: usize,
        pending: Cell<usize>,
        answered: Cell<Report>,
    }

    impl Keyboard {
        fn new() -> Self {
            Self {
                last: Cell::new([0; REPORT_SIZE]),
                profiles: RefCell::new((1..=6).map(|n| vec![solid(n, &[1])]).collect()),
                profile: Cell::new(3),
                brightness: Cell::new(9),
                columns: 2,
                rows: 1,
                logo: Cell::new(0),
                stores: Cell::new(0),
                obeys: true,
                leftovers: 0,
                pending: Cell::new(0),
                answered: Cell::new([0; REPORT_SIZE]),
            }
        }
    }

    impl Transport for Keyboard {
        fn send(&self, report: &Report) -> Result<()> {
            self.last.set(*report);
            self.pending.set(self.leftovers);
            if self.obeys {
                match report[1] {
                    0xCE => self.brightness.set(report[4]),
                    0xC8 => self.profile.set(report[4]),
                    0xA6 => self.logo.set(report[4]),
                    0xCB => {
                        self.stores.set(self.stores.get() + 1);
                        self.profiles.borrow_mut()[usize::from(report[4]) - 1] = decode(report)?;
                    }
                    _ => {}
                }
            }
            Ok(())
        }

        fn receive(&self) -> Result<Report> {
            if self.pending.get() > 0 {
                self.pending.set(self.pending.get() - 1);
                return Ok(self.answered.get());
            }
            let mut report = self.last.get();
            let body: Vec<u8> = match (report[1], report[4], report[5]) {
                (0xC4, ..) => vec![7, self.rows, self.columns],
                (0xC5, 7, row) if row > 0 => vec![7, row],
                (0xC5, 7, _) => vec![7, 0, 0, 0x01, 0x00, 1, 0xA8, 0x00],
                (0xC5, 8, 0) if self.columns > 2 => {
                    vec![8, 0, 0, 0xE9, 0x03, 1, 0xDD, 0x05]
                }
                (0xC5, 8, 0) => vec![8, 0, 0, 0xE9, 0x03, 1, 0, 0],
                (0xCA, ..) => vec![self.profile.get()],
                (0xCD, ..) => vec![self.brightness.get()],
                (0xA5, ..) => vec![self.logo.get()],
                (0xCC, profile, _) => {
                    let effects = &self.profiles.borrow()[usize::from(profile) - 1];
                    encode(profile, effects)?[HEADER_SIZE..].to_vec()
                }
                _ => vec![0],
            };
            report[HEADER_SIZE..HEADER_SIZE + body.len()].copy_from_slice(&body);
            self.answered.set(report);
            Ok(report)
        }
    }

    fn solid(red: u8, keys: &[u16]) -> Effect {
        Effect {
            kind: EffectKind::Always,
            speed: 0,
            direction: 0,
            rotation: 0,
            color_mode: ColorMode::Custom,
            colors: vec![Color([red, 0, 0])],
            keys: keys.to_vec(),
        }
    }

    #[test]
    fn describes_a_keyboard() {
        let state = TempDir::new().unwrap();
        let lighting = describe(&Keyboard::new(), state.path()).unwrap();
        assert_eq!((lighting.brightness, lighting.profile), (9, 3));
        assert_eq!(lighting.keys, [0x01, 0xA8, 0x3E9]);
        assert_eq!(lighting.layout, "ISO");
        assert_eq!(lighting.effects, [solid(3, &[1])]);
        assert!(!lighting.restorable);
    }

    #[test]
    fn edits_can_be_restored_to_the_first_state() {
        let state = TempDir::new().unwrap();
        let keyboard = Keyboard::new();
        for red in [100, 200] {
            let edit = Change::Effects(6, vec![solid(red, &[1, 0x3E9])]);
            assert!(apply(&keyboard, state.path(), edit).unwrap().restorable);
        }
        assert_eq!(keyboard.profiles.borrow()[5], [solid(200, &[1, 0x3E9])]);
        apply(&keyboard, state.path(), Change::Restore(6)).unwrap();
        assert_eq!(keyboard.profiles.borrow()[5], [solid(6, &[1])]);
        assert_eq!(keyboard.profile.get(), 3);
    }

    #[test]
    fn leftover_answers_never_reach_the_backup() {
        let state = TempDir::new().unwrap();
        let keyboard = Keyboard {
            leftovers: 2,
            ..Keyboard::new()
        };
        let edit = Change::Effects(6, vec![solid(100, &[1])]);
        let lighting = apply(&keyboard, state.path(), edit).unwrap();
        assert_eq!(lighting.keys, [0x01, 0xA8, 0x3E9]);
        for change in [Change::Brightness(2), Change::Profile(6)] {
            apply(&keyboard, state.path(), change).unwrap();
        }
        for profile in PROFILES {
            let saved = backup::original(state.path(), profile).unwrap();
            assert_eq!(saved, [solid(profile, &[1])], "profile {profile}");
        }
    }

    #[test]
    fn nothing_is_written_without_a_backup() {
        let keyboard = Keyboard::new();
        let edit = Change::Effects(6, vec![solid(100, &[1])]);
        assert!(apply(&keyboard, Path::new("/nonexistent"), edit.clone()).is_err());

        let state = TempDir::new().unwrap();
        std::fs::write(state.path().join("keyboard-lighting.json"), "broken").unwrap();
        assert!(apply(&keyboard, state.path(), edit).is_err());
        assert_eq!(keyboard.profiles.borrow()[5], [solid(6, &[1])]);
    }

    #[test]
    fn out_of_range_changes_are_refused() {
        let state = TempDir::new().unwrap();
        let keyboard = Keyboard::new();
        for change in [
            Change::Brightness(10),
            Change::Profile(0),
            Change::Profile(7),
            Change::Effects(0, vec![]),
            Change::Restore(1),
        ] {
            assert!(apply(&keyboard, state.path(), change).is_err());
        }
        assert_eq!((keyboard.brightness.get(), keyboard.profile.get()), (9, 3));
    }

    #[test]
    fn ignored_changes_are_reported() {
        let state = TempDir::new().unwrap();
        let keyboard = Keyboard {
            obeys: false,
            ..Keyboard::new()
        };
        for change in [
            Change::Brightness(1),
            Change::Profile(1),
            Change::Effects(6, vec![solid(100, &[1])]),
        ] {
            assert!(apply(&keyboard, state.path(), change).is_err());
        }
    }

    #[test]
    fn effects_that_are_already_there_are_not_written_again() {
        let state = TempDir::new().unwrap();
        let keyboard = Keyboard::new();
        let edit = Change::Effects(6, vec![solid(100, &[1])]);
        for _ in 0..3 {
            apply(&keyboard, state.path(), edit.clone()).unwrap();
        }
        assert_eq!(keyboard.stores.get(), 1);
    }

    #[test]
    fn only_a_keyboard_with_a_full_set_of_lights_has_a_logo() {
        let state = TempDir::new().unwrap();
        let small = Keyboard::new();
        assert_eq!(describe(&small, state.path()).unwrap().logo, None);
        assert!(apply(&small, state.path(), Change::Logo(true)).is_err());
        assert_eq!(small.logo.get(), 0);

        let full = |obeys| Keyboard {
            columns: 22,
            rows: 9,
            obeys,
            ..Keyboard::new()
        };
        let keyboard = full(true);
        assert_eq!(describe(&keyboard, state.path()).unwrap().logo, Some(false));
        for on in [true, false] {
            let lighting = apply(&keyboard, state.path(), Change::Logo(on)).unwrap();
            assert_eq!(lighting.logo, Some(on));
        }
        assert!(apply(&full(false), state.path(), Change::Logo(true)).is_err());
    }

    #[test]
    fn implausible_keyboards_are_refused() {
        let state = TempDir::new().unwrap();
        let keyboard = Keyboard {
            columns: 200,
            ..Keyboard::new()
        };
        assert!(describe(&keyboard, state.path()).is_err());
    }

    struct Of(Family, Keyboard);

    impl Transport for Of {
        fn send(&self, report: &Report) -> Result<()> {
            self.1.send(report)
        }

        fn receive(&self) -> Result<Report> {
            self.1.receive()
        }

        fn family(&self) -> Family {
            self.0
        }
    }

    #[test]
    fn audio_effects_are_stored_with_the_marker_for_all_lights() {
        let state = TempDir::new().unwrap();
        let keyboard = Keyboard::new();
        let audio = Effect {
            kind: EffectKind::AudioBounce,
            ..solid(1, &[])
        };
        let edit = Change::Effects(6, vec![solid(100, &[1]), audio]);
        apply(&keyboard, state.path(), edit).unwrap();
        let stored = keyboard.profiles.borrow()[5].clone();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].keys, [0x65]);
        let lighting = apply(&keyboard, state.path(), Change::Profile(6)).unwrap();
        assert_eq!(lighting.effects[0].kind, EffectKind::AudioBounce);
        assert!(lighting.effects[0].keys.is_empty());
        let same = Change::Effects(6, lighting.effects);
        apply(&keyboard, state.path(), same).unwrap();
        assert_eq!(keyboard.profiles.borrow()[5], stored);
    }

    #[test]
    fn a_keyboard_with_one_zone_shows_one_color_everywhere() {
        let state = TempDir::new().unwrap();
        let keyboard = Of(Family::OneZone, Keyboard::new());
        let lighting = describe(&keyboard, state.path()).unwrap();
        assert_eq!(lighting.profiles, [1, 2, 3]);
        assert_eq!(
            (lighting.layout.as_str(), &lighting.keys[..]),
            ("1-zone", &[1][..])
        );
        let pulse = Effect {
            kind: EffectKind::ColorPulse,
            speed: 2,
            ..solid(100, &[1])
        };
        apply(
            &keyboard,
            state.path(),
            Change::Effects(3, vec![pulse.clone()]),
        )
        .unwrap();
        let expected = Effect {
            direction: 4,
            ..pulse.clone()
        };
        assert_eq!(keyboard.1.profiles.borrow()[2], [expected]);
        let two_colors = Effect {
            colors: vec![Color([1, 2, 3]); 2],
            ..pulse.clone()
        };
        let smooth = Effect {
            kind: EffectKind::Smooth,
            ..pulse
        };
        for change in [
            Change::Profile(4),
            Change::Effects(4, vec![]),
            Change::Effects(1, vec![two_colors]),
            Change::Effects(1, vec![smooth]),
        ] {
            assert!(apply(&keyboard, state.path(), change).is_err());
        }
        assert_eq!(keyboard.1.profiles.borrow()[0], [solid(1, &[1])]);
    }

    #[test]
    fn a_logo_the_laptop_does_not_have_is_hidden_but_stays_in_old_effects() {
        let state = TempDir::new().unwrap();
        let full = || Keyboard {
            columns: 22,
            rows: 9,
            ..Keyboard::new()
        };
        let with = describe(&full(), state.path()).unwrap();
        assert!(with.keys.contains(&1501));

        let keyboard = Of(Family::PerKeyWithoutLogo, full());
        let lighting = describe(&keyboard, state.path()).unwrap();
        assert_eq!(
            (lighting.logo, lighting.arrangement.as_str()),
            (None, "full")
        );
        assert_eq!(lighting.keys, [0x01, 0xA8, 0x3E9]);
        assert!(apply(&keyboard, state.path(), Change::Logo(true)).is_err());
        assert_eq!(keyboard.1.logo.get(), 0);
        let old = Change::Effects(6, vec![solid(100, &[1, 1501])]);
        apply(&keyboard, state.path(), old).unwrap();
    }

    #[test]
    fn a_keyboard_with_24_zones_always_offers_all_of_them() {
        let state = TempDir::new().unwrap();
        let keyboard = Of(Family::TwentyFourZones, Keyboard::new());
        let lighting = describe(&keyboard, state.path()).unwrap();
        assert_eq!(lighting.keys, (1..=24).collect::<Vec<_>>());
        assert_eq!(lighting.layout, "24-zone");
        let edit = |keys: &[u16]| Change::Effects(1, vec![solid(100, keys)]);
        apply(&keyboard, state.path(), edit(&[1, 24])).unwrap();
        assert!(apply(&keyboard, state.path(), edit(&[25])).is_err());
        let raining = Effect {
            kind: EffectKind::Raining,
            speed: 1,
            ..solid(100, &[1])
        };
        let refused = apply(&keyboard, state.path(), Change::Effects(1, vec![raining]));
        assert!(refused.unwrap_err().to_string().contains("Raining"));
    }

    #[test]
    fn the_answer_says_which_kind_of_keyboard_it_is() {
        let state = TempDir::new().unwrap();
        let lighting = describe(&Keyboard::new(), state.path()).unwrap();
        for (backlight, kind) in [
            (Backlight::Spectrum(lighting), "spectrum"),
            (Backlight::Rgb(RgbKeyboard::default()), "rgb"),
        ] {
            let json = serde_json::to_value(&backlight).unwrap();
            assert_eq!(json["kind"], kind);
            assert_eq!(
                serde_json::from_value::<Backlight>(json).unwrap(),
                backlight
            );
        }
    }
}
