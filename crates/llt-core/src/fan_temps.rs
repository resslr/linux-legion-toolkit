use serde::{Deserialize, Serialize};

use crate::{Sysfs, fan_curve::POINTS};

const TABLE: &str = "firmware/acpi/tables/DSDT";
const CUSTOM_MODE: u16 = 0xff;
const SENSORS: [(u32, &str); 2] = [(4, "CPU"), (5, "GPU")];
const PLAUSIBLE: std::ops::RangeInclusive<u16> = 20..=110;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepTemperatures {
    pub sensor: String,
    pub celsius: Vec<u16>,
}

pub fn read(sys: &Sysfs, speeds: &[Vec<u32>]) -> Vec<StepTemperatures> {
    let Ok(table) = sys.read_bytes(TABLE) else {
        return Vec::new();
    };
    SENSORS
        .iter()
        .filter_map(|(id, name)| {
            Some(StepTemperatures {
                sensor: (*name).to_owned(),
                celsius: find(&table, speeds, *id)?,
            })
        })
        .collect()
}

fn find(table: &[u8], speeds: &[Vec<u32>], sensor: u32) -> Option<Vec<u16>> {
    let mut found = (1..).zip(speeds).flat_map(|(fan, speeds)| {
        let start = row_start(fan, speeds, sensor).unwrap_or_default();
        rows(table, &start)
    });
    let first = found.next()?;
    let usable = first.is_sorted() && first.iter().all(|t| PLAUSIBLE.contains(t));
    (usable && found.all(|other| other == first)).then_some(first)
}

fn row_start(fan: u16, speeds: &[u32], sensor: u32) -> Option<Vec<u8>> {
    let count = u32::try_from(POINTS).ok()?.to_le_bytes();
    let mut start = [CUSTOM_MODE.to_le_bytes(), fan.to_le_bytes()].concat();
    start.extend(count);
    for speed in speeds {
        start.extend(u16::try_from(*speed).ok()?.to_le_bytes());
    }
    start.extend(sensor.to_le_bytes());
    start.extend(count);
    Some(start)
}

fn rows(table: &[u8], start: &[u8]) -> Vec<Vec<u16>> {
    if start.is_empty() {
        return Vec::new();
    }
    table
        .windows(start.len() + POINTS * 2)
        .filter_map(|row| row.strip_prefix(start))
        .map(|temps| {
            temps
                .as_chunks()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEEDS: [u32; POINTS] = [1700, 1900, 2000, 2300, 2500, 2900, 3500, 4000, 4900, 5700];
    const CPU: [u16; POINTS] = [58, 58, 58, 58, 61, 64, 68, 71, 76, 81];

    fn table(temps: &[u16]) -> Vec<u8> {
        let mut table = vec![0xff; 7];
        table.extend(row_start(1, &SPEEDS, 4).unwrap());
        table.extend(temps.iter().flat_map(|t| t.to_le_bytes()));
        table
    }

    #[test]
    fn temperatures_come_from_the_matching_row() {
        let speeds = [SPEEDS.to_vec()];
        assert_eq!(find(&table(&CPU), &speeds, 4), Some(CPU.to_vec()));
        assert_eq!(find(&table(&CPU), &speeds, 5), None);
        assert_eq!(find(&table(&CPU), &[vec![1000; POINTS]], 4), None);
        assert_eq!(find(&table(&CPU[..9]), &speeds, 4), None);
    }

    #[test]
    fn doubtful_temperatures_are_not_shown() {
        let speeds = [SPEEDS.to_vec()];
        let mut other = CPU;
        other[9] = 90;
        let conflicting = [table(&CPU), table(&other)].concat();
        assert_eq!(find(&conflicting, &speeds, 4), None);
        other[9] = 127;
        assert_eq!(find(&table(&other), &speeds, 4), None);
        other[9] = 30;
        assert_eq!(find(&table(&other), &speeds, 4), None);
    }
}
