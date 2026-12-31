use std::path::PathBuf;

use crate::{Result, Sysfs, features::State, machine::Machine};

const DEVICES: &str = "bus/usb/devices";
const INTERFACE_DESCRIPTOR: u8 = 4;
const INTERFACE_LENGTH: usize = 9;
const VIDEO_CLASS: u8 = 0x0e;

pub(crate) fn read(sys: &Sysfs) -> Result<State> {
    let cameras = built_in(sys);
    if cameras.is_empty() || !Machine::read(sys)?.is_lenovo() {
        return Ok(None);
    }
    let mut on = false;
    for camera in cameras {
        let path = camera.join("authorized");
        on |= match sys.parse::<u8>(&path)? {
            0 => false,
            1 => true,
            n => return Err(sys.bad_value(path, n.to_string())),
        };
    }
    Ok(Some((if on { "on" } else { "off" }, vec!["off", "on"])))
}

pub(crate) fn write(sys: &Sysfs, value: &str) -> Result<()> {
    let wanted = if value == "on" { "1" } else { "0" };
    let results: Vec<_> = built_in(sys)
        .into_iter()
        .map(|camera| sys.write(camera.join("authorized"), wanted))
        .collect();
    results.into_iter().collect()
}

fn built_in(sys: &Sysfs) -> Vec<PathBuf> {
    sys.children(DEVICES)
        .into_iter()
        .filter(|dir| {
            sys.read(dir.join("removable")).is_ok_and(|r| r == "fixed")
                && sys.exists(dir.join("authorized"))
                && sys
                    .read_bytes(dir.join("descriptors"))
                    .is_ok_and(|descriptors| shows_video(&descriptors))
        })
        .collect()
}

fn shows_video(mut descriptors: &[u8]) -> bool {
    while let [length, kind, ..] = *descriptors {
        let length = usize::from(length);
        if length < 2 || length > descriptors.len() {
            return false;
        }
        let (descriptor, rest) = descriptors.split_at(length);
        if kind == INTERFACE_DESCRIPTOR
            && length >= INTERFACE_LENGTH
            && descriptor[5] == VIDEO_CLASS
        {
            return true;
        }
        descriptors = rest;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::shows_video;

    const DEVICE: [u8; 4] = [4, 1, 0x0e, 0x0e];
    const VIDEO: [u8; 9] = [9, 4, 0, 0, 1, 0x0e, 1, 0, 0];
    const KEYS: [u8; 9] = [9, 4, 0, 0, 1, 0x03, 1, 0, 0];

    #[test]
    fn only_a_video_interface_makes_a_camera() {
        assert!(shows_video(&[&DEVICE[..], &KEYS, &VIDEO].concat()));
        assert!(!shows_video(&[&DEVICE[..], &KEYS].concat()));
    }

    #[test]
    fn broken_descriptors_end_the_search() {
        assert!(!shows_video(&[]));
        assert!(!shows_video(&[&[0, 4][..], &VIDEO].concat()));
        assert!(!shows_video(&VIDEO[..6]));
        assert!(!shows_video(&[&[6, 4, 0, 0, 1, 0x0e][..], &KEYS].concat()));
    }
}
