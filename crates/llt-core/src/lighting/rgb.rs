use std::{ffi::CString, path::Path};

use hidapi::HidApi;
use serde::{Deserialize, Serialize};

use super::{effect::Color, hid, unexpected};
use crate::{Result, Sysfs, invalid, store};

const FILE: &str = "rgb-keyboard.json";
const PRODUCTS: u32 = 0xC900;
const PRODUCT_MASK: u32 = 0xFF00;
const REPORT_ID: u8 = 0xCC;
const COMMAND: u8 = 0x16;
pub const REPORT_SIZE: usize = 33;
const PRESETS: usize = 4;
const WHITE: Color = Color([255; 3]);

pub type Report = [u8; REPORT_SIZE];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RgbEffect {
    Static,
    Breath,
    Smooth,
    WaveRtl,
    WaveLtr,
}

impl RgbEffect {
    pub fn has_colors(self) -> bool {
        matches!(self, Self::Static | Self::Breath)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RgbSpeed {
    Slowest,
    Slow,
    Fast,
    Fastest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RgbBrightness {
    Low,
    High,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RgbPreset {
    pub effect: RgbEffect,
    pub speed: RgbSpeed,
    pub brightness: RgbBrightness,
    pub zones: [Color; 4],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RgbKeyboard {
    pub selected: u8,
    pub presets: [RgbPreset; PRESETS],
    #[serde(default)]
    pub sent: bool,
}

impl Default for RgbKeyboard {
    fn default() -> Self {
        let preset = |effect, zones| RgbPreset {
            effect,
            speed: RgbSpeed::Slowest,
            brightness: RgbBrightness::Low,
            zones,
        };
        let green = Color([142, 255, 0]);
        let teal = Color([0, 212, 255]);
        let purple = Color([101, 0, 255]);
        let pink = Color([186, 0, 255]);
        Self {
            selected: 0,
            presets: [
                preset(RgbEffect::Static, [green, teal, purple, pink]),
                preset(RgbEffect::Static, [Color([255, 0, 0]); 4]),
                preset(RgbEffect::Breath, [WHITE; 4]),
                preset(RgbEffect::Smooth, [WHITE; 4]),
            ],
            sent: false,
        }
    }
}

pub fn supported(sys: &Sysfs) -> bool {
    device_name(sys).is_some()
}

fn device_name(sys: &Sysfs) -> Option<String> {
    hid::interfaces(sys)
        .into_iter()
        .find(|interface| {
            interface.product & PRODUCT_MASK == PRODUCTS
                && interface.has_feature_report(REPORT_ID, REPORT_SIZE)
        })
        .map(|interface| interface.name)
}

pub fn send_to_device(sys: &Sysfs, report: &Report) -> Result<()> {
    let name = device_name(sys).ok_or_else(|| invalid("No compatible keyboards found."))?;
    let path = CString::new(format!("/dev/{name}")).map_err(unexpected)?;
    HidApi::new()
        .and_then(|api| api.open_path(&path))
        .and_then(|device| device.send_feature_report(report))
        .map_err(unexpected)
}

pub fn read(state: &Path) -> Result<RgbKeyboard> {
    let file = state.join(FILE);
    let known: RgbKeyboard = store::load(&file)
        .map_err(|e| invalid(store::unreadable(&file, &e)))?
        .unwrap_or_default();
    check(known.selected)?;
    Ok(known)
}

pub fn select(
    state: &Path,
    preset: u8,
    send: impl FnOnce(&Report) -> Result<()>,
) -> Result<RgbKeyboard> {
    check(preset)?;
    let mut keyboard = read(state)?;
    keyboard.selected = preset;
    show(state, keyboard, send)
}

pub fn edit(
    state: &Path,
    preset: u8,
    contents: RgbPreset,
    send: impl FnOnce(&Report) -> Result<()>,
) -> Result<RgbKeyboard> {
    check(preset)?;
    let mut keyboard = read(state)?;
    let place = usize::from(preset)
        .checked_sub(1)
        .and_then(|index| keyboard.presets.get_mut(index))
        .ok_or_else(|| invalid("Off has no settings to change."))?;
    *place = contents;
    keyboard.selected = preset;
    show(state, keyboard, send)
}

pub fn send_again(state: &Path, send: impl FnOnce(&Report) -> Result<()>) -> Result<bool> {
    let keyboard = read(state)?;
    if keyboard.sent {
        send(&report(&keyboard))?;
    }
    Ok(keyboard.sent)
}

fn show(
    state: &Path,
    mut keyboard: RgbKeyboard,
    send: impl FnOnce(&Report) -> Result<()>,
) -> Result<RgbKeyboard> {
    send(&report(&keyboard))?;
    keyboard.sent = true;
    store::save(&state.join(FILE), &keyboard).map_err(|e| {
        invalid(format!("It could not be saved: {e}."))
            .explain("The lighting was sent to the keyboard, but will be forgotten.")
    })?;
    Ok(keyboard)
}

fn check(preset: u8) -> Result<()> {
    if usize::from(preset) <= PRESETS {
        Ok(())
    } else {
        Err(invalid(format!(
            "Choose Off or a preset between 1 and {PRESETS}."
        )))
    }
}

fn report(keyboard: &RgbKeyboard) -> Report {
    let mut report = [0; REPORT_SIZE];
    report[..2].copy_from_slice(&[REPORT_ID, COMMAND]);
    let chosen = usize::from(keyboard.selected)
        .checked_sub(1)
        .and_then(|index| keyboard.presets.get(index));
    if let Some(preset) = chosen {
        describe(preset, &mut report);
    }
    report
}

fn describe(preset: &RgbPreset, report: &mut Report) {
    let effect = preset.effect;
    report[2] = match effect {
        RgbEffect::Static => 1,
        RgbEffect::Breath => 3,
        RgbEffect::WaveRtl | RgbEffect::WaveLtr => 4,
        RgbEffect::Smooth => 6,
    };
    if effect != RgbEffect::Static {
        report[3] = match preset.speed {
            RgbSpeed::Slowest => 1,
            RgbSpeed::Slow => 2,
            RgbSpeed::Fast => 3,
            RgbSpeed::Fastest => 4,
        };
    }
    report[4] = match preset.brightness {
        RgbBrightness::Low => 1,
        RgbBrightness::High => 2,
    };
    let zones = if effect.has_colors() {
        preset.zones
    } else {
        [WHITE; 4]
    };
    for (place, color) in report[5..17].iter_mut().zip(zones.iter().flat_map(|c| c.0)) {
        *place = color;
    }
    report[18] = u8::from(effect == RgbEffect::WaveLtr);
    report[19] = u8::from(effect == RgbEffect::WaveRtl);
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, fs};

    use tempfile::TempDir;

    use super::{super::hid::tests::*, *};

    struct Device {
        state: TempDir,
        reports: RefCell<Vec<Report>>,
    }

    impl Device {
        fn new() -> Self {
            Self {
                state: TempDir::new().unwrap(),
                reports: RefCell::default(),
            }
        }

        fn receive(&self, report: &Report) -> Result<()> {
            self.reports.borrow_mut().push(*report);
            Ok(())
        }

        fn select(&self, preset: u8) -> Result<RgbKeyboard> {
            select(self.state.path(), preset, |report| self.receive(report))
        }

        fn edit(&self, preset: u8, contents: RgbPreset) -> Result<RgbKeyboard> {
            edit(self.state.path(), preset, contents, |report| {
                self.receive(report)
            })
        }

        fn last(&self) -> Report {
            *self.reports.borrow().last().unwrap()
        }
    }

    fn preset(effect: RgbEffect) -> RgbPreset {
        RgbPreset {
            effect,
            speed: RgbSpeed::Fast,
            brightness: RgbBrightness::High,
            zones: [
                Color([1, 2, 3]),
                Color([4, 5, 6]),
                Color([7, 8, 9]),
                Color([10, 11, 12]),
            ],
        }
    }

    fn padded(start: &[u8]) -> Report {
        let mut report = [0; REPORT_SIZE];
        report[..start.len()].copy_from_slice(start);
        report
    }

    #[test]
    fn reports_match_the_struct_of_the_windows_version() {
        let device = Device::new();
        let colors = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let white = [255; 12];
        for (effect, start, colors, end) in [
            (RgbEffect::Static, [1, 0, 2], colors, [0, 0, 0]),
            (RgbEffect::Breath, [3, 3, 2], colors, [0, 0, 0]),
            (RgbEffect::Smooth, [6, 3, 2], white, [0, 0, 0]),
            (RgbEffect::WaveLtr, [4, 3, 2], white, [0, 1, 0]),
            (RgbEffect::WaveRtl, [4, 3, 2], white, [0, 0, 1]),
        ] {
            device.edit(2, preset(effect)).unwrap();
            let expected = [&[0xCC, 0x16][..], &start, &colors, &end].concat();
            assert_eq!(device.last(), padded(&expected), "{effect:?}");
        }
        device.select(0).unwrap();
        assert_eq!(device.last(), padded(&[0xCC, 0x16]));
    }

    #[test]
    fn the_first_presets_are_those_of_the_windows_version() {
        let device = Device::new();
        assert!(!read(device.state.path()).unwrap().sent);
        let keyboard = device.select(1).unwrap();
        assert!(keyboard.sent);
        let expected = [
            0xCC, 0x16, 1, 0, 1, 142, 255, 0, 0, 212, 255, 101, 0, 255, 186, 0, 255,
        ];
        assert_eq!(device.last(), padded(&expected));
    }

    #[test]
    fn what_was_sent_is_remembered_and_sent_again() {
        let device = Device::new();
        let state = device.state.path();
        let again = || send_again(state, |report| device.receive(report)).unwrap();
        assert!(!again());
        assert!(device.reports.borrow().is_empty());
        device.edit(3, preset(RgbEffect::Breath)).unwrap();
        let sent = device.last();
        let known = read(state).unwrap();
        assert_eq!((known.selected, known.sent), (3, true));
        assert_eq!(known.presets[2], preset(RgbEffect::Breath));
        assert!(again());
        assert_eq!((device.reports.borrow().len(), device.last()), (2, sent));
    }

    #[test]
    fn nothing_is_remembered_that_was_not_sent() {
        let device = Device::new();
        let refused = select(device.state.path(), 2, |_| Err(invalid("No.")));
        assert!(refused.is_err());
        assert_eq!(read(device.state.path()).unwrap(), RgbKeyboard::default());
    }

    #[test]
    fn wrong_presets_and_files_send_nothing() {
        let device = Device::new();
        assert!(device.select(5).is_err());
        assert!(device.edit(0, preset(RgbEffect::Static)).is_err());
        assert!(device.edit(5, preset(RgbEffect::Static)).is_err());
        let file = device.state.path().join(FILE);
        fs::write(&file, "broken").unwrap();
        assert!(device.select(1).is_err());
        let hostile = RgbKeyboard {
            selected: 9,
            ..RgbKeyboard::default()
        };
        fs::write(&file, serde_json::to_string(&hostile).unwrap()).unwrap();
        assert!(device.select(1).is_err());
        assert!(device.reports.borrow().is_empty());
        for text in [
            r##"{"effect":"static","speed":"slow","brightness":"low","zones":["#ffffff"]}"##,
            r##"{"effect":"disco","speed":"slow","brightness":"low","zones":["#ffffff","#ffffff","#ffffff","#ffffff"]}"##,
            r##"{"effect":"static","speed":"slow","brightness":"low","zones":["#ffffff","#ffffff","#ffffff","red"]}"##,
        ] {
            assert!(serde_json::from_str::<RgbPreset>(text).is_err(), "{text}");
        }
    }

    #[test]
    fn devices_are_recognized_by_ids_and_report_size() {
        let recognized = |id: &str, descriptor: &[u8]| {
            let root = TempDir::new().unwrap();
            let device = root.path().join("class/hidraw/hidraw4/device");
            fs::create_dir_all(&device).unwrap();
            fs::write(device.join("uevent"), format!("DRIVER=x\nHID_ID={id}\n")).unwrap();
            fs::write(device.join("report_descriptor"), descriptor).unwrap();
            supported(&Sysfs::new(root.path()))
        };
        assert!(recognized("0003:0000048D:0000C985", &FOUR_ZONES));
        assert!(!recognized("0003:0000048D:0000C197", &FOUR_ZONES));
        assert!(!recognized("0003:000017EF:0000C985", &FOUR_ZONES));
        assert!(!recognized("0003:0000048D:0000C985", &PER_KEY));
        assert!(!recognized("0003:0000048D:0000C197", &PER_KEY));
        assert!(!recognized("", &FOUR_ZONES));
    }
}
