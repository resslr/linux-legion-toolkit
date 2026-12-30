use serde::Serialize;

use crate::Sysfs;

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
    let Some(dir) = hwmon(sys, "lenovo_wmi_other").or_else(|| hwmon(sys, "legion_hwmon")) else {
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
    let Some(dir) = hwmon(sys, "legion_hwmon") else {
        return Vec::new();
    };
    (1..=4)
        .filter_map(|n| {
            let label = sys.read(dir.join(format!("temp{n}_label"))).ok()?;
            Some(Temperature {
                name: label.trim_end_matches(" Temperature").to_owned(),
                celsius: sys
                    .parse::<f64>(dir.join(format!("temp{n}_input")))
                    .ok()
                    .map(|milli| milli / 1000.0),
            })
        })
        .collect()
}

pub(crate) fn hwmon(sys: &Sysfs, name: &str) -> Option<std::path::PathBuf> {
    sys.children("class/hwmon")
        .into_iter()
        .find(|dir| sys.read(dir.join("name")).is_ok_and(|n| n == name))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn sleeping_sensors_stay_listed() {
        let root = TempDir::new().unwrap();
        let dir = root.path().join("class/hwmon/hwmon0");
        fs::create_dir_all(&dir).unwrap();
        for (file, text) in [
            ("name", "legion_hwmon"),
            ("temp1_label", "CPU Temperature"),
            ("temp1_input", "50000"),
            ("temp2_label", "GPU Temperature"),
        ] {
            fs::write(dir.join(file), text).unwrap();
        }
        let readings: Vec<_> = temperatures(&Sysfs::new(root.path()))
            .into_iter()
            .map(|t| (t.name, t.celsius))
            .collect();
        assert_eq!(readings, [("CPU".into(), Some(50.0)), ("GPU".into(), None)]);
    }
}
