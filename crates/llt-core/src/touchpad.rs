use std::path::{Path, PathBuf};

use crate::{
    Result, Sysfs,
    features::{OFF_ON, State},
};

const INPUTS: &str = "class/input";
const SWITCH: &str = "inhibited";
const I8042: u16 = 0x11;
const I2C: u16 = 0x18;
const HOST: u16 = 0x19;
const SPI: u16 = 0x1c;
const RMI: u16 = 0x1d;
const INTERNAL_BUSES: [u16; 5] = [I8042, I2C, HOST, SPI, RMI];
const TOUCHES_THE_PICTURE: usize = 1;
const X: usize = 0;
const Y: usize = 1;
const PEN: usize = 0x140;
const FINGER: usize = 0x145;

pub(crate) fn read(sys: &Sysfs) -> Result<State> {
    let touchpads = built_in(sys);
    if touchpads.is_empty() {
        return Ok(None);
    }
    let mut locked = true;
    for touchpad in touchpads {
        locked &= sys.is_on(touchpad.join(SWITCH))?;
    }
    Ok(Some((OFF_ON[usize::from(locked)], OFF_ON.to_vec())))
}

pub(crate) fn write(sys: &Sysfs, value: &str) -> Result<()> {
    let results: Vec<_> = built_in(sys)
        .into_iter()
        .map(|touchpad| sys.turn(touchpad.join(SWITCH), value == "on"))
        .collect();
    results.into_iter().collect()
}

fn built_in(sys: &Sysfs) -> Vec<PathBuf> {
    let mut found = sys.children(INPUTS);
    found.retain(|dir| sys.exists(dir.join(SWITCH)) && is_internal(sys, dir) && senses(sys, dir));
    found
}

fn is_internal(sys: &Sysfs, dir: &Path) -> bool {
    sys.read(dir.join("id/bustype"))
        .ok()
        .and_then(|bus| u16::from_str_radix(&bus, 16).ok())
        .is_some_and(|bus| INTERNAL_BUSES.contains(&bus))
}

fn senses(sys: &Sysfs, dir: &Path) -> bool {
    let has = |file: &str, bit: usize| {
        sys.read(dir.join(file))
            .is_ok_and(|words| is_set(&words, bit))
    };
    has("capabilities/abs", X)
        && has("capabilities/abs", Y)
        && has("capabilities/key", FINGER)
        && !has("capabilities/key", PEN)
        && !has("properties", TOUCHES_THE_PICTURE)
}

fn is_set(words: &str, bit: usize) -> bool {
    words
        .split_whitespace()
        .rev()
        .nth(bit / 64)
        .and_then(|word| u64::from_str_radix(word, 16).ok())
        .is_some_and(|word| word >> (bit % 64) & 1 == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_word_holds_the_lowest_bits() {
        let keys = "e520 10000 0 0 0 0";
        assert!(is_set(keys, FINGER));
        assert!(is_set(keys, 0x110));
        assert!(!is_set(keys, PEN));
        assert!(!is_set(keys, 1000));
        assert!(!is_set("", X) && !is_set("nonsense", X));
    }
}
