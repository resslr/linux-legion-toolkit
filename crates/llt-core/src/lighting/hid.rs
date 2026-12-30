use std::collections::BTreeMap;

use crate::Sysfs;

const VENDOR: u32 = 0x048D;
const LONG_ITEM: u8 = 0xFE;
const COLLECTION: u8 = 0xA0;
const END_COLLECTION: u8 = 0xC0;
const FEATURE: u8 = 0xB0;
const REPORT_SIZE: u8 = 0x74;
const REPORT_ID: u8 = 0x84;
const REPORT_COUNT: u8 = 0x94;
const PUSH: u8 = 0xA4;
const POP: u8 = 0xB4;

pub struct Interface {
    pub name: String,
    pub product: u32,
    descriptor: Vec<u8>,
}

impl Interface {
    pub fn has_feature_report(&self, id: u8, bytes_with_id: usize) -> bool {
        feature_reports(&self.descriptor).iter().any(|reports| {
            reports.contains_key(&id)
                && reports.values().max().map(|bits| bits.div_ceil(8) + 1) == Some(bytes_with_id)
        })
    }
}

pub fn interfaces(sys: &Sysfs) -> Vec<Interface> {
    sys.children("class/hidraw")
        .into_iter()
        .filter_map(|dir| {
            let uevent = sys.read(dir.join("device/uevent")).ok()?;
            let id = uevent
                .lines()
                .find_map(|line| line.strip_prefix("HID_ID="))?;
            let mut numbers = id
                .split(':')
                .map(|part| u32::from_str_radix(part, 16).unwrap_or_default());
            let (_, vendor, product) = (numbers.next()?, numbers.next()?, numbers.next()?);
            (vendor == VENDOR).then_some(())?;
            Some(Interface {
                name: dir.file_name()?.to_str()?.to_owned(),
                product,
                descriptor: sys.read_bytes(dir.join("device/report_descriptor")).ok()?,
            })
        })
        .collect()
}

#[derive(Clone, Copy, Default)]
struct Globals {
    size: usize,
    count: usize,
    id: u8,
}

fn feature_reports(descriptor: &[u8]) -> Vec<BTreeMap<u8, usize>> {
    let mut collections = Vec::new();
    let mut depth = 0_usize;
    let mut globals = Globals::default();
    let mut saved = Vec::new();
    let mut rest = descriptor;
    while let Some((&prefix, tail)) = rest.split_first() {
        if prefix == LONG_ITEM {
            let length = tail.first().map_or(0, |size| usize::from(*size) + 2);
            rest = tail.get(length..).unwrap_or_default();
            continue;
        }
        let length = [0, 1, 2, 4][usize::from(prefix & 3)];
        let Some((data, tail)) = tail.split_at_checked(length) else {
            break;
        };
        rest = tail;
        let value = data
            .iter()
            .rev()
            .fold(0_usize, |value, byte| value << 8 | usize::from(*byte));
        match prefix & !3 {
            COLLECTION => {
                if depth == 0 {
                    collections.push(BTreeMap::new());
                }
                depth += 1;
            }
            END_COLLECTION => depth = depth.saturating_sub(1),
            REPORT_SIZE => globals.size = value,
            REPORT_COUNT => globals.count = value,
            REPORT_ID => globals.id = data.first().copied().unwrap_or_default(),
            PUSH => saved.push(globals),
            POP => globals = saved.pop().unwrap_or_default(),
            FEATURE => {
                if let Some(reports) = collections.last_mut().filter(|_| depth > 0) {
                    let bits: &mut usize = reports.entry(globals.id).or_default();
                    *bits = bits.saturating_add(globals.size.saturating_mul(globals.count));
                }
            }
            _ => {}
        }
    }
    collections
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub const FOUR_ZONES: [u8; 25] = [
        0x06, 0x89, 0xff, 0x09, 0xcc, 0xa1, 0x01, 0x85, 0xcc, 0x09, 0x01, 0x15, 0x00, 0x26, 0xff,
        0x00, 0x75, 0x08, 0x95, 0x20, 0xb1, 0x00, 0xc0, 0x05, 0x01,
    ];
    pub const PER_KEY: [u8; 72] = [
        0x06, 0x89, 0xff, 0x09, 0x10, 0xa1, 0x01, 0x85, 0x5a, 0x09, 0x01, 0x15, 0x00, 0x26, 0xff,
        0x00, 0x75, 0x08, 0x95, 0x10, 0xb1, 0x00, 0xc0, 0x06, 0x89, 0xff, 0x09, 0x07, 0xa1, 0x01,
        0x85, 0x07, 0x09, 0x01, 0x15, 0x00, 0x26, 0xff, 0x00, 0x75, 0x08, 0x96, 0xbf, 0x03, 0xb1,
        0x00, 0xc0, 0x06, 0x89, 0xff, 0x09, 0xcc, 0xa1, 0x01, 0x85, 0xcc, 0x09, 0x01, 0x15, 0x00,
        0x26, 0xff, 0x00, 0x75, 0x03, 0x95, 0x20, 0xb1, 0x00, 0xc0, 0x05, 0x01,
    ];

    fn interface(descriptor: &[u8]) -> Interface {
        Interface {
            name: String::new(),
            product: 0,
            descriptor: descriptor.to_vec(),
        }
    }

    #[test]
    fn only_the_exact_report_size_counts() {
        assert!(interface(&FOUR_ZONES).has_feature_report(0xCC, 33));
        assert!(!interface(&FOUR_ZONES).has_feature_report(0xCC, 32));
        assert!(!interface(&FOUR_ZONES).has_feature_report(0x07, 33));
        assert!(!interface(&PER_KEY).has_feature_report(0xCC, 33));
        assert!(interface(&PER_KEY).has_feature_report(0x07, 960));
    }

    #[test]
    fn damaged_descriptors_are_harmless() {
        for end in 0..PER_KEY.len() {
            feature_reports(&PER_KEY[..end]);
        }
        feature_reports(&[0xFF; 64]);
        feature_reports(&[0xFE; 7]);
        feature_reports(&[0xB4, 0xB4, 0xC0, 0xC0, 0xB1, 0x00]);
        let huge = [
            0xA1, 1, 0x77, 0xFF, 0xFF, 0xFF, 0xFF, 0x97, 0xFF, 0xFF, 0xFF, 0xFF, 0xB1, 0, 0xB1, 0,
        ];
        assert!(!interface(&huge).has_feature_report(0, 33));
    }
}
