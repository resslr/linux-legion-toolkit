use std::ffi::CString;

use hidapi::{HidApi, HidDevice};

use super::{
    Family,
    protocol::{HEADER_SIZE, Query, REPORT_ID, REPORT_SIZE, Report, Transport, ask, key_map},
    unexpected,
};
use crate::{Result, Sysfs, invalid, machine::Machine};

const VENDOR: &str = ":0000048D:";
const REPORT_DECLARATION: [u8; 2] = [0x85, REPORT_ID];
const REPORT_COUNT: [u8; 3] = [0x96, 0xBF, 0x03];

pub struct Keyboard {
    device: HidDevice,
    family: Family,
}

impl Transport for Keyboard {
    fn send(&self, report: &Report) -> Result<()> {
        self.device.send(report)
    }

    fn receive(&self) -> Result<Report> {
        self.device.receive()
    }

    fn family(&self) -> Family {
        self.family
    }
}

impl Transport for HidDevice {
    fn send(&self, report: &Report) -> Result<()> {
        self.send_feature_report(report).map_err(unexpected)
    }

    fn receive(&self) -> Result<Report> {
        let mut report = [0; REPORT_SIZE];
        report[0] = REPORT_ID;
        self.get_feature_report(&mut report).map_err(unexpected)?;
        Ok(report)
    }
}

pub fn open(sys: &Sysfs) -> Result<Keyboard> {
    let api = HidApi::new().map_err(unexpected)?;
    let mut problem = invalid("No compatible keyboards found.");
    for name in candidates(sys) {
        let path = CString::new(format!("/dev/{name}")).map_err(unexpected)?;
        let attempt = api.open_path(&path).map_err(unexpected).and_then(|device| {
            if ask(&device, Query::Compatibility, &[])?[HEADER_SIZE] == 0 {
                Ok(device)
            } else {
                Err(invalid("The keyboard's lighting is not compatible."))
            }
        });
        match attempt {
            Ok(device) => {
                let family = family(sys, &device)?;
                return Ok(Keyboard { device, family });
            }
            Err(e) => problem = e,
        }
    }
    Err(problem)
}

fn family(sys: &Sysfs, device: &HidDevice) -> Result<Family> {
    match Machine::read(sys) {
        Ok(machine) => Family::of(&machine, || Ok(key_map(device)?.2)),
        Err(_) => Ok(Family::default()),
    }
}

pub fn supported(sys: &Sysfs) -> bool {
    !candidates(sys).is_empty()
}

fn candidates(sys: &Sysfs) -> Vec<String> {
    sys.children("class/hidraw")
        .into_iter()
        .filter(|dir| {
            sys.read(dir.join("device/uevent"))
                .is_ok_and(|uevent| uevent.contains(VENDOR))
                && sys
                    .read_bytes(dir.join("device/report_descriptor"))
                    .is_ok_and(|descriptor| declares_lighting_report(&descriptor))
        })
        .filter_map(|dir| Some(dir.file_name()?.to_str()?.to_owned()))
        .collect()
}

fn declares_lighting_report(descriptor: &[u8]) -> bool {
    descriptor
        .windows(REPORT_DECLARATION.len())
        .position(|w| w == REPORT_DECLARATION)
        .is_some_and(|start| {
            let end = descriptor.len().min(start + 16);
            descriptor[start..end]
                .windows(REPORT_COUNT.len())
                .any(|w| w == REPORT_COUNT)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_lighting_interface_matches() {
        let lighting = [
            0x06, 0x89, 0xff, 0x09, 0x07, 0xa1, 0x01, 0x85, 0x07, 0x09, 0x01, 0x15, 0x00, 0x26,
            0xff, 0x00, 0x75, 0x08, 0x96, 0xbf, 0x03, 0xb1, 0x00, 0xc0,
        ];
        assert!(declares_lighting_report(&lighting));
        assert!(!declares_lighting_report(&lighting[..12]));
        assert!(!declares_lighting_report(&[
            0x05, 0x59, 0x09, 0x01, 0x85, 0x01
        ]));
    }
}
