use std::{
    path::PathBuf,
    thread::sleep,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::{Result, Sysfs, invalid, names};

const APPLY_TIMEOUT: Duration = Duration::from_secs(2);
const CHECK_DELAY: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limit {
    pub id: String,
    pub description: String,
    pub value: i32,
    pub default: Option<i32>,
    pub range: Option<Range>,
    #[serde(skip)]
    path: PathBuf,
}

impl Limit {
    pub(crate) fn check(&self, value: i32) -> Result<()> {
        match self.range {
            Some(r) if (r.min..=r.max).contains(&value) && (value - r.min) % r.step == 0 => Ok(()),
            Some(r) => Err(invalid(format!(
                "{} must be between {} and {}{} in steps of {}.",
                self.name(),
                r.min,
                r.max,
                names::unit(&self.id),
                r.step
            ))),
            None => Err(invalid(format!(
                "{} is fixed by Lenovo's firmware.",
                self.name()
            ))),
        }
    }

    pub fn name(&self) -> &str {
        names::limit(&self.id, &self.description)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    pub min: i32,
    pub max: i32,
    pub step: i32,
}

pub fn limits(sys: &Sysfs) -> Vec<Limit> {
    sys.children("class/firmware-attributes")
        .into_iter()
        .filter(|dir| {
            dir.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("lenovo-wmi-other"))
        })
        .flat_map(|dir| sys.children(dir.join("attributes")))
        .filter_map(|dir| {
            let number = |name: &str| sys.parse::<i32>(dir.join(name)).ok();
            let range = match (number("min_value"), number("max_value")) {
                (Some(min), Some(max)) if min < max => Some(Range {
                    min,
                    max,
                    step: number("scalar_increment").filter(|s| *s > 0).unwrap_or(1),
                }),
                _ => None,
            };
            Some(Limit {
                id: dir.file_name()?.to_string_lossy().into_owned(),
                description: sys.read(dir.join("display_name")).unwrap_or_default(),
                value: number("current_value")?,
                default: number("default_value"),
                range,
                path: dir.join("current_value"),
            })
        })
        .collect()
}

pub(crate) fn set(sys: &Sysfs, limit: &Limit, value: i32) -> Result<()> {
    limit.check(value)?;
    if sys.parse::<i32>(&limit.path)? == value {
        return Ok(());
    }
    sys.write(&limit.path, &value.to_string())?;
    let deadline = Instant::now() + APPLY_TIMEOUT;
    loop {
        let actual: i32 = sys.parse(&limit.path)?;
        if actual == value {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(invalid(format!(
                "The laptop kept {} at {actual}{unit} instead of {value}{unit}.",
                limit.name(),
                unit = names::unit(&limit.id)
            )));
        }
        sleep(CHECK_DELAY);
    }
}
