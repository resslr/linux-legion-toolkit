use std::path::{Path, PathBuf};

use crate::{
    Error, FeatureId, Result, Sysfs,
    features::{IDEAPAD, LEGION, State},
    lighting,
};

const NAME: &str = "platform::kbd_backlight";
const ONE_LEVEL: [&str; 2] = ["off", "on"];
const TWO_LEVELS: [&str; 3] = ["off", "low", "high"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub light: String,
    pub level: u8,
}

pub(crate) fn read(sys: &Sysfs) -> Result<State> {
    let Some(light) = light(sys) else {
        return Ok(None);
    };
    let values = values(sys, &light)?;
    let path = light.join("brightness");
    let level: usize = sys.parse(&path)?;
    let value = values
        .get(level)
        .ok_or_else(|| sys.bad_value(path, level.to_string()))?;
    Ok(Some((value, values)))
}

pub(crate) fn write(sys: &Sysfs, value: &str, ask_desktop: impl FnOnce(&Request)) -> Result<()> {
    let light = light(sys).ok_or(Error::Unsupported(FeatureId::WhiteKeyboardBacklight))?;
    let level = match value {
        "off" => 0,
        "high" => 2,
        _ => 1,
    };
    let name = light.file_name().unwrap_or_default().to_string_lossy();
    ask_desktop(&Request {
        light: name.into_owned(),
        level,
    });
    if read(sys)?.is_some_and(|(now, _)| now == value) {
        return Ok(());
    }
    sys.write(light.join("brightness"), &level.to_string())
}

fn light(sys: &Sysfs) -> Option<PathBuf> {
    if lighting::kind(sys).is_some() {
        return None;
    }
    [IDEAPAD, LEGION]
        .iter()
        .flat_map(|driver| sys.children(format!("{driver}/leds")))
        .find(|dir| {
            dir.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(NAME))
        })
}

fn values(sys: &Sysfs, light: &Path) -> Result<Vec<&'static str>> {
    let path = light.join("max_brightness");
    match sys.parse::<u8>(&path)? {
        1 => Ok(ONE_LEVEL.to_vec()),
        2 => Ok(TWO_LEVELS.to_vec()),
        n => Err(sys.bad_value(path, n.to_string())),
    }
}
