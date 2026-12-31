use std::{fs, ops::RangeInclusive, path::PathBuf};

use serde::Serialize;

use crate::Sysfs;

const CPU_SENSORS: [(&str, &str); 2] = [("coretemp", "Package id 0"), ("k10temp", "Tctl")];
const MEMORY_SENSORS: [&str; 2] = ["spd5118", "jc42"];
const PLAUSIBLE_LIMITS: RangeInclusive<f64> = 50.0..=120.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fan {
    pub name: String,
    pub rpm: u32,
    pub max_rpm: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Temperature {
    pub name: String,
    pub celsius: Option<f64>,
    pub limit: Option<f64>,
}

pub fn fans(sys: &Sysfs) -> Vec<Fan> {
    let sensors = Hwmon::all(sys);
    let Some(Hwmon { dir, .. }) = sensors.iter().find(|s| s.driver == "lenovo_wmi_other") else {
        return Vec::new();
    };
    (1..=4)
        .filter_map(|n| {
            Some(Fan {
                name: format!("Fan {n}"),
                rpm: sys.parse(dir.join(format!("fan{n}_input"))).ok()?,
                max_rpm: sys.parse(dir.join(format!("fan{n}_max"))).ok(),
            })
        })
        .collect()
}

pub fn temperatures(sys: &Sysfs) -> Vec<Temperature> {
    let sensors = Hwmon::all(sys);
    cpu(sys, &sensors)
        .into_iter()
        .chain(memory(sys, &sensors))
        .chain(drives(sys, &sensors))
        .collect()
}

fn cpu(sys: &Sysfs, sensors: &[Hwmon]) -> Option<Temperature> {
    CPU_SENSORS.iter().find_map(|(driver, label)| {
        let sensor = sensors.iter().find(|sensor| sensor.driver == *driver)?;
        let number = (1..=4).find(|n| {
            sys.read(sensor.dir.join(format!("temp{n}_label")))
                .is_ok_and(|found| found == *label)
        })?;
        Some(sensor.temperature(sys, "CPU", number))
    })
}

fn memory(sys: &Sysfs, sensors: &[Hwmon]) -> Option<Temperature> {
    sensors
        .iter()
        .filter(|sensor| MEMORY_SENSORS.contains(&sensor.driver.as_str()))
        .map(|sensor| sensor.temperature(sys, "RAM", 1))
        .max_by(|a, b| {
            let celsius = |t: &Temperature| t.celsius.unwrap_or(f64::MIN);
            celsius(a).total_cmp(&celsius(b))
        })
}

fn drives(sys: &Sysfs, sensors: &[Hwmon]) -> Vec<Temperature> {
    let mut drives: Vec<_> = sensors
        .iter()
        .filter(|sensor| sensor.driver == "nvme")
        .map(|sensor| {
            (
                fs::canonicalize(sys.path(sensor.dir.join("device"))).ok(),
                sensor,
            )
        })
        .collect();
    drives.sort_by_key(|(device, _)| device.as_ref()?.file_name().map(ToOwned::to_owned));
    let only_one = drives.len() == 1;
    (1..)
        .zip(drives)
        .map(|(number, (_, sensor))| {
            let name = if only_one {
                "SSD".to_owned()
            } else {
                format!("SSD {number}")
            };
            sensor.temperature(sys, &name, 1)
        })
        .collect()
}

struct Hwmon {
    driver: String,
    dir: PathBuf,
}

impl Hwmon {
    fn all(sys: &Sysfs) -> Vec<Self> {
        sys.children("class/hwmon")
            .into_iter()
            .filter_map(|dir| {
                let driver = sys.read(dir.join("name")).ok()?;
                Some(Self { driver, dir })
            })
            .collect()
    }

    fn temperature(&self, sys: &Sysfs, name: &str, number: u8) -> Temperature {
        let celsius = |what: &str| {
            sys.parse::<f64>(self.dir.join(format!("temp{number}_{what}")))
                .ok()
                .map(|milli| milli / 1000.0)
        };
        Temperature {
            name: name.to_owned(),
            celsius: celsius("input"),
            limit: celsius("crit").filter(|limit| PLAUSIBLE_LIMITS.contains(limit)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use tempfile::TempDir;

    use super::*;

    fn cpu(files: &[(&str, &str)]) -> Vec<Option<f64>> {
        let root = TempDir::new().unwrap();
        let dir = root.path().join("class/hwmon/hwmon0");
        fs::create_dir_all(&dir).unwrap();
        for (file, text) in files {
            fs::write(dir.join(file), text).unwrap();
        }
        let found = temperatures(&Sysfs::new(root.path()));
        assert!(found.iter().all(|sensor| sensor.name == "CPU"));
        found.into_iter().map(|sensor| sensor.celsius).collect()
    }

    #[test]
    fn the_whole_cpu_is_measured() {
        let intel = [
            ("name", "coretemp"),
            ("temp1_label", "Core 0"),
            ("temp1_input", "61000"),
            ("temp2_label", "Package id 0"),
            ("temp2_input", "57000"),
        ];
        assert_eq!(cpu(&intel), [Some(57.0)]);
        assert_eq!(cpu(&intel[..4]), [None]);
        assert!(cpu(&intel[..3]).is_empty());
        let amd = [
            ("name", "k10temp"),
            ("temp1_label", "Tctl"),
            ("temp1_input", "48500"),
        ];
        assert_eq!(cpu(&amd), [Some(48.5)]);
    }

    fn chip(root: &TempDir, number: u8, files: &[(&str, &str)]) {
        let dir = root.path().join(format!("class/hwmon/hwmon{number}"));
        fs::create_dir_all(&dir).unwrap();
        for (file, text) in files {
            fs::write(dir.join(file), text).unwrap();
        }
    }

    #[test]
    fn the_warmest_memory_module_counts() {
        let root = TempDir::new().unwrap();
        for (number, celsius) in [(1, "44500"), (2, "46250"), (3, "broken")] {
            chip(
                &root,
                number,
                &[
                    ("name", "spd5118"),
                    ("temp1_input", celsius),
                    ("temp1_crit", "85000"),
                ],
            );
        }
        let expected = Temperature {
            name: "RAM".into(),
            celsius: Some(46.25),
            limit: Some(85.0),
        };
        assert_eq!(temperatures(&Sysfs::new(root.path())), [expected]);
    }

    #[test]
    fn drives_are_numbered_like_their_devices() {
        let root = TempDir::new().unwrap();
        let drive = |number: u8, device: &str, celsius: &str, limit: &str| {
            let files = [
                ("name", "nvme"),
                ("temp1_input", celsius),
                ("temp1_crit", limit),
            ];
            chip(&root, number, &files);
            let target = root.path().join("devices").join(device);
            fs::create_dir_all(&target).unwrap();
            let link = root
                .path()
                .join(format!("class/hwmon/hwmon{number}/device"));
            symlink(target, link).unwrap();
        };
        let found = || {
            temperatures(&Sysfs::new(root.path()))
                .into_iter()
                .map(|t| (t.name, t.celsius, t.limit))
                .collect::<Vec<_>>()
        };
        drive(2, "nvme1", "38850", "84850");
        assert_eq!(found(), [("SSD".into(), Some(38.85), Some(84.85))]);
        drive(3, "nvme0", "30850", "65261850");
        assert_eq!(
            found(),
            [
                ("SSD 1".into(), Some(30.85), None),
                ("SSD 2".into(), Some(38.85), Some(84.85)),
            ]
        );
    }
}
