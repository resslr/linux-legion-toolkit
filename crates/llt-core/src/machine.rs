use regex::Regex;
use serde::Serialize;

use crate::{Result, Sysfs};

const LENOVO: &str = "LENOVO";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Machine {
    pub vendor: String,
    pub machine_type: String,
    pub model: String,
    pub bios: String,
    pub series: String,
    pub generation: u8,
}

impl Machine {
    pub fn read(sys: &Sysfs) -> Result<Self> {
        let dmi = |name: &str| sys.read(format!("class/dmi/id/{name}"));
        let machine_type = dmi("product_name")?;
        let model = dmi("product_version")?;
        Ok(Self {
            vendor: dmi("sys_vendor")?,
            bios: dmi("bios_version")?,
            series: series(&model, &machine_type).to_owned(),
            generation: generation(&model),
            machine_type,
            model,
        })
    }

    pub(crate) fn is_lenovo(&self) -> bool {
        self.vendor == LENOVO
    }
}

fn generation(model: &str) -> u8 {
    let capture = |pattern: &str| {
        Regex::new(pattern)
            .expect("valid pattern")
            .captures(model)
            .and_then(|c| c[1].parse().ok())
    };
    if let Some(generation) = capture(r"(?i)[A-Z]{3}(\d{1,2})").or_else(|| capture(r"(?i)g(\d+)")) {
        return generation;
    }
    model
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| (1..=2).contains(&s.len()))
        .filter_map(|s| s.parse().ok())
        .find(|n| !(14..=18).contains(n))
        .unwrap_or(0)
}

fn series(model: &str, machine_type: &str) -> &'static str {
    match machine_type {
        "83F0" | "83F1" | "83M0" | "83NX" | "83N2" | "83LY" | "83DG" | "83EW" | "83EG" | "83JJ"
        | "82RC" | "82RB" | "82TB" | "83EF" | "82RE" | "82RD" | "83Q7" | "83Q6" | "83RW"
        | "83VK" => return "Legion 5",
        "83DH" | "83EX" | "82Y5" | "82Y9" | "82YA" | "83D6" => return "Legion Slim 5",
        "83LT" | "83F3" | "83DF" | "83F2" | "83LU" | "82WM" | "83NN" | "82WK" | "82JQ" => {
            return "Legion Pro 5";
        }
        "83KY" | "83FD" | "82UH" | "82TD" | "82N6" | "83V9" => return "Legion 7",
        "83RU" | "83F5" | "83DE" | "82WR" | "82WQ" | "82WS" => return "Legion Pro 7",
        "83G0" | "83EY" => return "Legion 9",
        "83E1" => return "Legion Go",
        _ => {}
    }
    const KEYWORDS: [(&str, &str); 10] = [
        ("loq", "LOQ"),
        ("ideapad gaming", "IdeaPad Gaming"),
        ("ideapad", "IdeaPad"),
        ("xiaoxin", "IdeaPad"),
        ("yoga", "YOGA"),
        ("lenovo slim", "Lenovo Slim"),
        ("thinkbook", "ThinkBook"),
        ("legion", "Legion (legacy)"),
        ("motorola", "Motorola"),
        ("motobook", "Motorola"),
    ];
    let model = model.to_lowercase();
    KEYWORDS
        .iter()
        .find(|(keyword, _)| model.contains(keyword))
        .map_or("Unknown", |(_, series)| series)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generations() {
        for (model, expected) in [
            ("Legion 7 16IAX10", 10),
            ("Legion Pro 5 16IAX10H", 10),
            ("Legion 5 15ACH6H", 6),
            ("Legion Slim 5 G8", 8),
            ("Legion 7", 7),
            ("Something 16", 0),
        ] {
            assert_eq!(generation(model), expected, "{model}");
        }
    }

    #[test]
    fn machine_type_beats_keyword() {
        assert_eq!(series("Legion 7 16IAX10", "83KY"), "Legion 7");
        assert_eq!(series("Legion 7 16ABC1", "0000"), "Legion (legacy)");
        assert_eq!(series("LOQ 15IRX9", "0000"), "LOQ");
        assert_eq!(series("Other", "0000"), "Unknown");
    }
}
