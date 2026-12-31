use std::{thread::sleep, time::Duration};

use super::{
    Family,
    effect::{Color, ColorMode, Effect, EffectKind},
    unexpected,
};
use crate::{Result, invalid};

pub const REPORT_SIZE: usize = 960;
pub const REPORT_ID: u8 = 7;
pub const HEADER_SIZE: usize = 4;
const MAX_KEYS_PER_ROW: usize = 32;
const MAX_ROWS: u8 = 32;
const RETRY_DELAY: Duration = Duration::from_millis(20);
const ATTEMPTS: usize = 10;

pub type Report = [u8; REPORT_SIZE];

pub trait Transport {
    fn send(&self, report: &Report) -> Result<()>;
    fn receive(&self) -> Result<Report>;

    fn family(&self) -> Family {
        Family::default()
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Query {
    Compatibility = 0xD1,
    KeyCount = 0xC4,
    KeyPage = 0xC5,
    Profile = 0xCA,
    Effects = 0xCC,
    Brightness = 0xCD,
    Logo = 0xA5,
}

#[derive(Debug, Clone, Copy)]
pub enum Command {
    SelectProfile = 0xC8,
    SetEffects = 0xCB,
    SetBrightness = 0xCE,
    SetLogo = 0xA6,
}

pub fn ask(device: &impl Transport, query: Query, arguments: &[u8]) -> Result<Report> {
    let belongs = |answer: &Report| {
        answer[..2] == [REPORT_ID, query as u8] && answer[HEADER_SIZE..].starts_with(arguments)
    };
    device.send(&request(query as u8, arguments))?;
    let mut answer = device.receive()?;
    for _ in 1..ATTEMPTS {
        if belongs(&answer) {
            break;
        }
        sleep(RETRY_DELAY);
        answer = device.receive()?;
    }
    if belongs(&answer) {
        Ok(answer)
    } else {
        Err(unexpected(format!(
            "unexpected answer to {query:?} {arguments:?}: {:02x?}",
            &answer[..16]
        )))
    }
}

pub fn discard_leftovers(device: &impl Transport) -> Result<()> {
    ask(device, Query::Compatibility, &[]).map(drop)
}

pub fn tell(device: &impl Transport, command: Command, argument: u8) -> Result<()> {
    device.send(&request(command as u8, &[argument]))
}

fn request(operation: u8, arguments: &[u8]) -> Report {
    let mut report = [0; REPORT_SIZE];
    report[..HEADER_SIZE].copy_from_slice(&[REPORT_ID, operation, 0xC0, 3]);
    report[HEADER_SIZE..HEADER_SIZE + arguments.len()].copy_from_slice(arguments);
    report
}

pub fn key_map(device: &impl Transport) -> Result<(u8, u8, Vec<u16>)> {
    const MAIN: u8 = 7;
    const EXTRA: u8 = 8;
    let count = ask(device, Query::KeyCount, &[MAIN])?;
    let (rows, columns) = (count[5], count[6]);
    if rows > MAX_ROWS || usize::from(columns) > MAX_KEYS_PER_ROW {
        return Err(unexpected(format!(
            "implausible key map of {columns}x{rows}"
        )));
    }

    let mut keys = Vec::new();
    let pages = (0..rows).map(|row| [MAIN, row]).chain([[EXTRA, 0]]);
    for page in pages {
        let answer = ask(device, Query::KeyPage, &page)?;
        keys.extend(
            answer[6..]
                .as_chunks::<3>()
                .0
                .iter()
                .take(usize::from(columns))
                .map(|item| u16::from_le_bytes([item[1], item[2]]))
                .filter(|key| *key > 0),
        );
    }
    keys.sort_unstable();
    keys.dedup();
    Ok((columns, rows, keys))
}

pub fn effects(device: &impl Transport, profile: u8) -> Result<Vec<Effect>> {
    decode(&ask(device, Query::Effects, &[profile])?)
}

pub fn encode(profile: u8, effects: &[Effect]) -> Result<Report> {
    let mut bytes = vec![REPORT_ID, Command::SetEffects as u8, 0, 0, profile, 1, 1];
    for (index, effect) in effects.iter().enumerate() {
        let color_mode = match effect.color_mode {
            ColorMode::None => 0,
            ColorMode::Random => 1,
            ColorMode::Custom => 2,
        };
        bytes.push(length(index + 1)?);
        bytes.extend([
            6,
            1,
            effect.kind.code(),
            2,
            effect.speed,
            3,
            effect.rotation,
            4,
            effect.direction,
            5,
            color_mode,
            6,
            0,
        ]);
        bytes.push(length(effect.colors.len())?);
        bytes.extend(effect.colors.iter().flat_map(|color| color.0));
        bytes.push(length(effect.keys.len())?);
        bytes.extend(effect.keys.iter().flat_map(|key| key.to_le_bytes()));
    }
    let size = u16::try_from(bytes.len() - HEADER_SIZE)
        .ok()
        .filter(|_| bytes.len() <= REPORT_SIZE)
        .ok_or_else(|| invalid("The profile has too many effects. Delete one first."))?;
    bytes[2..4].copy_from_slice(&size.to_le_bytes());
    bytes.resize(REPORT_SIZE, 0);
    bytes
        .try_into()
        .map_err(|_| invalid("The profile has too many effects. Delete one first."))
}

fn length(count: usize) -> Result<u8> {
    u8::try_from(count).map_err(|_| invalid("The profile has too many effects. Delete one first."))
}

pub fn decode(report: &Report) -> Result<Vec<Effect>> {
    let mut reader = Reader(&report[HEADER_SIZE + 3..]);
    let mut effects = Vec::new();
    let mut last_number = 1;
    while let Some(&number) = reader.0.first() {
        if number < last_number {
            break;
        }
        last_number = number;
        effects.push(decode_effect(&mut reader)?);
    }
    Ok(effects)
}

fn decode_effect(reader: &mut Reader) -> Result<Effect> {
    let header = reader.take(14)?;
    let color_mode = match header[11] {
        0 => ColorMode::None,
        1 => ColorMode::Random,
        2 => ColorMode::Custom,
        n => return Err(unexpected(format!("unknown color mode {n}"))),
    };
    let color_count = usize::from(reader.take(1)?[0]);
    let colors = reader.take(color_count * 3)?.as_chunks::<3>().0;
    let key_count = usize::from(reader.take(1)?[0]);
    let keys = reader.take(key_count * 2)?.as_chunks::<2>().0;
    Ok(Effect {
        kind: EffectKind::from_code(header[3]),
        speed: header[5],
        rotation: header[7],
        direction: header[9],
        color_mode,
        colors: colors.iter().copied().map(Color).collect(),
        keys: keys.iter().map(|k| u16::from_le_bytes(*k)).collect(),
    })
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (head, tail) = self
            .0
            .split_at_checked(count)
            .ok_or_else(|| unexpected("effect data is cut off"))?;
        self.0 = tail;
        Ok(head)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(keys: Vec<u16>) -> Effect {
        Effect {
            kind: EffectKind::ColorWave,
            speed: 2,
            direction: 4,
            rotation: 0,
            color_mode: ColorMode::Custom,
            colors: vec![Color([1, 2, 3]), Color([4, 5, 6])],
            keys,
        }
    }

    #[test]
    fn encoding_matches_the_windows_version() {
        let report = encode(6, &[wave(vec![0x01, 0x3E9])]).unwrap();
        let expected = [
            7, 0xCB, 29, 0, 6, 1, 1, 1, 6, 1, 5, 2, 2, 3, 0, 4, 4, 5, 2, 6, 0, 2, 1, 2, 3, 4, 5, 6,
            2, 0x01, 0x00, 0xE9, 0x03, 0,
        ];
        assert_eq!(report[..expected.len()], expected);
        assert!(report[expected.len()..].iter().all(|b| *b == 0));
    }

    #[test]
    fn audio_effects_match_the_windows_version() {
        for (kind, code) in [(EffectKind::AudioBounce, 10), (EffectKind::AudioRipple, 9)] {
            let effect = Effect {
                kind,
                speed: 0,
                direction: 0,
                rotation: 0,
                color_mode: ColorMode::None,
                colors: vec![],
                keys: vec![0x65],
            };
            let report = encode(2, &[effect]).unwrap();
            let expected = [
                7, 0xCB, 21, 0, 2, 1, 1, 1, 6, 1, code, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0, 0, 1, 0x65, 0,
            ];
            assert_eq!(report[..expected.len()], expected);
            assert!(report[expected.len()..].iter().all(|b| *b == 0));
        }
    }

    #[test]
    fn effects_survive_a_round_trip() {
        let unknown = Effect {
            kind: EffectKind::Other(99),
            ..wave(vec![7])
        };
        let effects = vec![wave((1..=101).collect()), unknown];
        assert_eq!(decode(&encode(1, &effects).unwrap()).unwrap(), effects);
        assert!(decode(&encode(1, &[]).unwrap()).unwrap().is_empty());
    }

    #[test]
    fn oversized_profiles_are_refused() {
        let effects = vec![wave((1..=200).collect()); 3];
        assert!(encode(1, &effects).is_err());
        assert!(encode(1, &[wave((1..=300).collect())]).is_err());
    }

    #[test]
    fn hostile_reports_are_errors() {
        assert!(decode(&[0xFF; REPORT_SIZE]).is_err());
        assert!(decode(&[0; REPORT_SIZE]).unwrap().is_empty());
    }
}
