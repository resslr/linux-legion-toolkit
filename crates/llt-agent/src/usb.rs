use std::collections::BTreeSet;

use llt_core::Sysfs;
use serde_json::{Value, json};

const FOLDER: &str = "bus/usb/devices";
const HUB: &str = "09";
const ID_LENGTH: usize = 9;

struct Device {
    id: String,
    name: String,
    removable: bool,
}

pub fn id_of(entry: &str) -> Option<&str> {
    let id = entry.get(..ID_LENGTH)?;
    let (vendor, product) = id.split_once(':')?;
    let hex = |part: &str| {
        part.len() == 4
            && part
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    let ends = entry[ID_LENGTH..].chars().next().is_none_or(|c| c == ' ');
    (hex(vendor) && hex(product) && ends).then_some(id)
}

pub fn name_of(entry: &str) -> String {
    match entry.split_once(' ') {
        Some((_, name)) => name.to_owned(),
        None => format!("Unnamed device ({entry})"),
    }
}

fn devices(sys: &Sysfs) -> Vec<Device> {
    sys.children(FOLDER)
        .into_iter()
        .filter_map(|dir| {
            let read = |name: &str| sys.read(dir.join(name)).ok();
            let id = format!("{}:{}", read("idVendor")?, read("idProduct")?);
            let named = [read("manufacturer"), read("product")];
            let [maker, product] = named.map(|text| plain(&text.unwrap_or_default()));
            let name = if product.starts_with(&maker) {
                product
            } else {
                format!("{maker} {product}").trim().to_owned()
            };
            let hub = read("bDeviceClass").is_some_and(|class| class == HUB);
            let fixed = read("removable").is_some_and(|kind| kind == "fixed");
            Some(Device {
                id,
                name,
                removable: !hub && !fixed,
            })
        })
        .collect()
}

fn plain(text: &str) -> String {
    let words = text.replace(|c: char| c.is_control(), " ");
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn connected(sys: &Sysfs) -> BTreeSet<String> {
    devices(sys).into_iter().map(|device| device.id).collect()
}

pub fn choices(sys: &Sysfs) -> Vec<Value> {
    let found: BTreeSet<_> = devices(sys)
        .into_iter()
        .filter(|device| device.removable)
        .map(|device| (device.name, device.id))
        .collect();
    found
        .into_iter()
        .map(|(name, id)| {
            let value = format!("{id} {name}");
            let value = value.trim_end();
            json!({ "value": value, "label": name_of(value), "blocked": null })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn devices_are_named_and_built_in_ones_are_not_offered() {
        let root = TempDir::new().unwrap();
        for (device, files) in [
            (
                "1-2",
                vec![
                    ("idVendor", "046d"),
                    ("idProduct", "c52b"),
                    ("manufacturer", "Logitech"),
                    ("product", "USB \u{7}Receiver"),
                    ("removable", "removable"),
                ],
            ),
            (
                "1-3",
                vec![
                    ("idVendor", "0781"),
                    ("idProduct", "5581"),
                    ("removable", "unknown"),
                ],
            ),
            (
                "3-4",
                vec![
                    ("idVendor", "048d"),
                    ("idProduct", "c197"),
                    ("product", "Keyboard"),
                    ("removable", "fixed"),
                ],
            ),
            (
                "usb1",
                vec![
                    ("idVendor", "1d6b"),
                    ("idProduct", "0002"),
                    ("bDeviceClass", "09"),
                ],
            ),
            ("1-2:1.0", vec![("bInterfaceClass", "03")]),
        ] {
            let folder = root.path().join(FOLDER).join(device);
            fs::create_dir_all(&folder).unwrap();
            for (name, text) in files {
                fs::write(folder.join(name), text).unwrap();
            }
        }
        let sys = Sysfs::new(root.path());
        let all = ["046d:c52b", "048d:c197", "0781:5581", "1d6b:0002"];
        assert!(connected(&sys).iter().eq(all.iter()));
        let choices: Vec<_> = choices(&sys)
            .into_iter()
            .map(|choice| (choice["value"].clone(), choice["label"].clone()))
            .collect();
        assert_eq!(
            choices,
            [
                (json!("0781:5581"), json!("Unnamed device (0781:5581)")),
                (
                    json!("046d:c52b Logitech USB Receiver"),
                    json!("Logitech USB Receiver")
                )
            ]
        );
    }

    #[test]
    fn an_entry_starts_with_the_number_of_the_device() {
        assert_eq!(id_of("046d:c52b Logitech Receiver"), Some("046d:c52b"));
        assert_eq!(id_of("046d:c52b"), Some("046d:c52b"));
        for wrong in [
            "",
            "046d",
            "046D:C52B",
            "046d:c52bx",
            "Receiver",
            "046d-c52b",
            "ääääää",
        ] {
            assert_eq!(id_of(wrong), None, "{wrong}");
        }
    }
}
