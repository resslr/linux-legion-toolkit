use serde::Serialize;

use crate::Sysfs;

const CPU_SENSORS: [(&str, &str); 2] = [("coretemp", "Package id 0"), ("k10temp", "Tctl")];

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
}

pub fn fans(sys: &Sysfs) -> Vec<Fan> {
    let Some(dir) = hwmon(sys, "lenovo_wmi_other") else {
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
    CPU_SENSORS
        .iter()
        .find_map(|(driver, label)| {
            let dir = hwmon(sys, driver)?;
            let sensor = (1..=4).find(|n| {
                sys.read(dir.join(format!("temp{n}_label")))
                    .is_ok_and(|found| found == *label)
            })?;
            Some(Temperature {
                name: "CPU".to_owned(),
                celsius: sys
                    .parse::<f64>(dir.join(format!("temp{sensor}_input")))
                    .ok()
                    .map(|milli| milli / 1000.0),
            })
        })
        .into_iter()
        .collect()
}

fn hwmon(sys: &Sysfs, name: &str) -> Option<std::path::PathBuf> {
    sys.children("class/hwmon")
        .into_iter()
        .find(|dir| sys.read(dir.join("name")).is_ok_and(|n| n == name))
}

#[cfg(test)]
mod tests {
    use std::fs;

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
}
