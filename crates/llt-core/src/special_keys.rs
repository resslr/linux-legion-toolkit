use std::path::PathBuf;

use crate::{Sysfs, sysfs::is_set};

pub const DEVICE: &str = "Ideapad extra buttons";
const INPUTS: &str = "class/input";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpecialKey {
    pub code: u16,
    pub id: &'static str,
    pub label: &'static str,
}

const fn key(code: u16, id: &'static str, label: &'static str) -> SpecialKey {
    SpecialKey { code, id, label }
}

pub const KEYS: [SpecialKey; 12] = [
    key(0x16c, "star", "Star key"),
    key(0x232, "refresh-rate", "Refresh rate key"),
    key(0x27a, "screenshot", "Screenshot key"),
    key(0x8a, "support", "Support key"),
    key(0x94, "extra-1", "Extra key 1"),
    key(0x95, "extra-2", "Extra key 2"),
    key(0xca, "extra-3", "Extra key 3"),
    key(0xcb, "extra-4", "Extra key 4"),
    key(0x1bd, "answer-call", "Answer call key"),
    key(0x1be, "end-call", "End call key"),
    key(0x1bf, "phone", "Phone key"),
    key(0x26a, "menu", "Menu key"),
];

pub fn with_code(code: u16) -> Option<SpecialKey> {
    KEYS.into_iter().find(|key| key.code == code)
}

pub fn with_id(id: &str) -> Option<SpecialKey> {
    KEYS.into_iter().find(|key| key.id == id)
}

pub fn offered(sys: &Sysfs) -> Vec<SpecialKey> {
    let bits = device(sys).and_then(|dir| sys.read(dir.join("capabilities/key")).ok());
    let bits = bits.unwrap_or_default();
    let has = |key: &SpecialKey| is_set(&bits, key.code.into());
    KEYS.into_iter().filter(has).collect()
}

pub fn node(sys: &Sysfs) -> Option<String> {
    sys.children(device(sys)?)
        .into_iter()
        .filter_map(|child| child.file_name()?.to_str().map(str::to_owned))
        .find(|name| name.starts_with("event"))
}

fn device(sys: &Sysfs) -> Option<PathBuf> {
    let named = |dir: &PathBuf| sys.read(dir.join("name")).is_ok_and(|name| name == DEVICE);
    sys.children(INPUTS).into_iter().find(named)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn only_the_keys_of_the_laptop_are_offered_and_never_those_of_the_keyboard() {
        let root = TempDir::new().unwrap();
        let sys = Sysfs::new(root.path());
        assert!(offered(&sys).is_empty() && node(&sys).is_none());
        let add = |input: &str, event: &str, name: &str, keys: &str| {
            let dir = root.path().join(INPUTS).join(input);
            fs::create_dir_all(dir.join(event)).unwrap();
            fs::create_dir_all(dir.join("capabilities")).unwrap();
            fs::write(dir.join("name"), name).unwrap();
            fs::write(dir.join("capabilities/key"), keys).unwrap();
        };
        let every_key = ["ffffffffffffffff"; 12].join(" ");
        add(
            "input3",
            "event3",
            "AT Translated Set 2 keyboard",
            &every_key,
        );
        assert!(offered(&sys).is_empty() && node(&sys).is_none());
        let keys = "400040000000000 40000001c0000 0 6000000000000000 100000000000 0 \
                    181000800100c00 400000000300400 0 2";
        add("input23", "event19", DEVICE, keys);
        assert_eq!(node(&sys).as_deref(), Some("event19"));
        let ids: Vec<_> = offered(&sys).iter().map(|key| key.id).collect();
        assert_eq!(ids.len(), 11);
        assert!(ids.contains(&"star") && ids.contains(&"refresh-rate"));
        assert!(!ids.contains(&"phone"));
    }

    #[test]
    fn keys_are_found_by_code_and_by_id() {
        for key in KEYS {
            assert_eq!(with_code(key.code), Some(key));
            assert_eq!(with_id(key.id), Some(key));
        }
        assert_eq!(with_code(30), None);
    }
}
