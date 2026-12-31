use std::{
    fmt,
    path::PathBuf,
    str::FromStr,
    thread::sleep,
    time::{Duration, Instant},
};

use serde::Serialize;

use crate::{
    Error, Result, Sysfs, battery, camera, gpu, instant_boot,
    lights::{PANEL_LOGO, PORTS},
    white_backlight,
};

pub(crate) const LEGION: &str = "bus/platform/drivers/legion/legion";
pub(crate) const IDEAPAD: &str = "bus/platform/drivers/ideapad_acpi/VPC2004:00";
const OFF_ON: [&str; 2] = ["off", "on"];
const ALWAYS_ON_USB: Flag = Flag::new(IDEAPAD, "usb_charging", false);
const FN_LOCK: Flag = Flag::new(IDEAPAD, "fn_lock", false);
const WIN_KEY: Flag = Flag::new(LEGION, "winkey", true);
const TOUCHPAD_LOCK: Flag = Flag::new(LEGION, "touchpad", true);
const FLIP_TO_START: Flag = Flag::new(LEGION, "flip_to_start", false);
const OVER_DRIVE: Flag = Flag::new(LEGION, "overdrive", false);
const PROFILE: &str = "firmware/acpi/platform_profile";

pub(crate) const POWER_MODES: [(&str, &str); 5] = [
    ("low-power", "quiet"),
    ("balanced", "balance"),
    ("performance", "performance"),
    ("max-power", "extreme"),
    ("custom", "godmode"),
];

const CHARGE_TYPES: [(&str, &str); 3] = [
    ("Long_Life", "conservation"),
    ("Standard", "normal"),
    ("Fast", "rapidcharge"),
];

const SETTLE: Duration = Duration::from_millis(500);
const APPLY_TIMEOUT: Duration = Duration::from_secs(2);

pub(crate) fn to_llt(table: &[(&str, &'static str)], kernel: &str) -> Option<&'static str> {
    table.iter().find(|(k, _)| *k == kernel).map(|(_, v)| *v)
}

fn to_kernel(table: &[(&'static str, &str)], value: &str) -> Option<&'static str> {
    table.iter().find(|(_, v)| *v == value).map(|(k, _)| *k)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FeatureId {
    PowerMode,
    Battery,
    HybridMode,
    AlwaysOnUsb,
    InstantBoot,
    FlipToStart,
    OverDrive,
    FnLock,
    WinKey,
    TouchpadLock,
    Camera,
    PanelLogoBacklight,
    PortsBacklight,
    WhiteKeyboardBacklight,
}

impl FeatureId {
    pub const ALL: [Self; 14] = [
        Self::PowerMode,
        Self::Battery,
        Self::HybridMode,
        Self::AlwaysOnUsb,
        Self::InstantBoot,
        Self::FlipToStart,
        Self::OverDrive,
        Self::FnLock,
        Self::WinKey,
        Self::TouchpadLock,
        Self::Camera,
        Self::PanelLogoBacklight,
        Self::PortsBacklight,
        Self::WhiteKeyboardBacklight,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::PowerMode => "power-mode",
            Self::Battery => "battery",
            Self::HybridMode => "hybrid-mode",
            Self::AlwaysOnUsb => "always-on-usb",
            Self::InstantBoot => "instant-boot",
            Self::FlipToStart => "flip-to-start",
            Self::OverDrive => "over-drive",
            Self::FnLock => "fn-lock",
            Self::WinKey => "win-key",
            Self::TouchpadLock => "touchpad-lock",
            Self::Camera => "camera",
            Self::PanelLogoBacklight => "panel-logo-backlight",
            Self::PortsBacklight => "ports-backlight",
            Self::WhiteKeyboardBacklight => "white-keyboard-backlight",
        }
    }
}

impl fmt::Display for FeatureId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.name())
    }
}

impl FromStr for FeatureId {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|id| id.name() == s)
            .ok_or_else(|| {
                format!("there is no feature {s:?}, run `llt feature list` to see them all")
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Feature {
    pub id: FeatureId,
    pub value: String,
    pub choices: Vec<Choice>,
    pub requested: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Choice {
    pub value: String,
    pub blocked: Option<String>,
}

impl Feature {
    pub fn values(&self) -> Vec<String> {
        self.choices.iter().map(|c| c.value.clone()).collect()
    }
}

pub fn read(sys: &Sysfs, id: FeatureId) -> Result<Feature> {
    let state = match id {
        FeatureId::PowerMode => power_mode(sys)?,
        FeatureId::Battery => charge_type(sys)?,
        FeatureId::HybridMode => hybrid_mode(sys)?,
        FeatureId::AlwaysOnUsb => ALWAYS_ON_USB.read(sys)?,
        FeatureId::InstantBoot => instant_boot::read(sys)?,
        FeatureId::FlipToStart => FLIP_TO_START.read(sys)?,
        FeatureId::OverDrive => OVER_DRIVE.read(sys)?,
        FeatureId::FnLock => FN_LOCK.read(sys)?,
        FeatureId::WinKey => WIN_KEY.read(sys)?,
        FeatureId::TouchpadLock => TOUCHPAD_LOCK.read(sys)?,
        FeatureId::Camera => camera::read(sys)?,
        FeatureId::PanelLogoBacklight => PANEL_LOGO.read(sys)?,
        FeatureId::PortsBacklight => PORTS.read(sys)?,
        FeatureId::WhiteKeyboardBacklight => white_backlight::read(sys)?,
    };
    let (value, values) = state.ok_or(Error::Unsupported(id))?;
    Ok(Feature {
        id,
        value: value.to_owned(),
        choices: values
            .into_iter()
            .map(|value| Choice {
                value: value.to_owned(),
                blocked: blocked(sys, id, value).map(str::to_owned),
            })
            .collect(),
        requested: None,
    })
}

pub fn set(sys: &Sysfs, id: FeatureId, value: &str) -> Result<()> {
    set_through(sys, id, value, |_| {}, |_| {})
}

pub fn set_through(
    sys: &Sysfs,
    id: FeatureId,
    value: &str,
    ask_power_service: impl FnOnce(&str),
    ask_desktop: impl FnOnce(&white_backlight::Request),
) -> Result<()> {
    let current = read(sys, id)?;
    let Some(choice) = current.choices.iter().find(|c| c.value == value) else {
        return Err(Error::InvalidValue {
            value: value.to_owned(),
            values: current.values(),
        });
    };
    if let Some(reason) = &choice.blocked {
        return Err(Error::NotAllowed(reason.clone()));
    }
    match id {
        FeatureId::PowerMode => {
            set_power_mode(sys, &current.value, value, ask_power_service)?;
        }
        FeatureId::Battery => {
            let kernel = to_kernel(&CHARGE_TYPES, value).expect("value was validated");
            let dir = battery::first(sys).ok_or(Error::Unsupported(id))?;
            sys.write(dir.join("charge_types"), kernel)?;
        }
        FeatureId::AlwaysOnUsb => ALWAYS_ON_USB.write(sys, value)?,
        FeatureId::InstantBoot => instant_boot::write(sys, value)?,
        FeatureId::FlipToStart => FLIP_TO_START.write(sys, value)?,
        FeatureId::OverDrive => OVER_DRIVE.write(sys, value)?,
        FeatureId::FnLock => FN_LOCK.write(sys, value)?,
        FeatureId::WinKey => WIN_KEY.write(sys, value)?,
        FeatureId::TouchpadLock => TOUCHPAD_LOCK.write(sys, value)?,
        FeatureId::Camera => camera::write(sys, value)?,
        FeatureId::PanelLogoBacklight => PANEL_LOGO.write(sys, value)?,
        FeatureId::PortsBacklight => PORTS.write(sys, value)?,
        FeatureId::WhiteKeyboardBacklight => white_backlight::write(sys, value, ask_desktop)?,
        FeatureId::HybridMode => return set_hybrid_mode(sys, value),
    }
    confirm(sys, id, value)
}

fn confirm(sys: &Sysfs, id: FeatureId, value: &str) -> Result<()> {
    let deadline = Instant::now() + APPLY_TIMEOUT;
    loop {
        let actual = read(sys, id)?.value;
        if actual == value {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(Error::NotApplied {
                id,
                expected: value.to_owned(),
                actual,
            });
        }
        sleep(Duration::from_millis(100));
    }
}

fn set_power_mode(
    sys: &Sysfs,
    from: &str,
    to: &str,
    ask_power_service: impl FnOnce(&str),
) -> Result<()> {
    let bios = sys.read("class/dmi/id/bios_version")?;
    if let Some(step) = intermediate_mode(&bios, from, to) {
        write_power_mode(sys, step)?;
        sleep(SETTLE);
    }
    ask_power_service(to);
    if power_mode(sys)?.is_some_and(|(now, _)| now == to) {
        return Ok(());
    }
    write_power_mode(sys, to)
}

fn blocked(sys: &Sysfs, id: FeatureId, value: &str) -> Option<&'static str> {
    match (id, value) {
        (FeatureId::PowerMode, "godmode") if custom_profile(sys).is_none() => {
            Some("Needs a newer kernel")
        }
        (FeatureId::PowerMode, "performance" | "extreme" | "godmode")
            if battery::adapter_connected(sys) == Some(false) =>
        {
            Some("Needs the power adapter")
        }
        (FeatureId::HybridMode, "onigpuonly" | "onauto") => {
            Some("Unplugs the NVIDIA GPU while in use, which can freeze Linux")
        }
        (FeatureId::HybridMode, "off") if !nvidia_driver_loaded(sys) => {
            Some("Needs a driver for the NVIDIA GPU, or the screen stays black")
        }
        _ => None,
    }
}

fn write_power_mode(sys: &Sysfs, mode: &str) -> Result<()> {
    let kernel = to_kernel(&POWER_MODES, mode).expect("value was validated");
    match custom_profile(sys) {
        Some(path) if mode == "godmode" => sys.write(path, kernel),
        _ => sys.write(PROFILE, kernel),
    }
}

fn custom_profile(sys: &Sysfs) -> Option<PathBuf> {
    sys.children("class/platform-profile")
        .into_iter()
        .find(|dir| {
            sys.read(dir.join("choices"))
                .is_ok_and(|choices| choices.split_whitespace().any(|c| c == "custom"))
        })
        .map(|dir| dir.join("profile"))
}

fn intermediate_mode(bios: &str, from: &str, to: &str) -> Option<&'static str> {
    match (bios.get(..4)?, from, to) {
        ("J2CN", "quiet", "performance") => Some("balance"),
        ("K1CN", "godmode", "quiet") => Some("performance"),
        ("K1CN", "godmode", "balance") => Some("quiet"),
        ("K1CN", "godmode", "performance") => Some("balance"),
        _ => None,
    }
}

pub(crate) type State = Option<(&'static str, Vec<&'static str>)>;

pub(crate) struct Flag {
    dir: &'static str,
    attr: &'static str,
    inverted: bool,
}

impl Flag {
    pub(crate) const fn new(dir: &'static str, attr: &'static str, inverted: bool) -> Self {
        Self {
            dir,
            attr,
            inverted,
        }
    }

    fn path(&self) -> String {
        format!("{}/{}", self.dir, self.attr)
    }

    pub(crate) fn exists(&self, sys: &Sysfs) -> bool {
        sys.exists(self.path())
    }

    pub(crate) fn is_on(&self, sys: &Sysfs) -> Result<bool> {
        let path = self.path();
        match sys.parse::<u8>(&path)? {
            0 => Ok(self.inverted),
            1 => Ok(!self.inverted),
            n => Err(sys.bad_value(path, n.to_string())),
        }
    }

    pub(crate) fn turn(&self, sys: &Sysfs, on: bool) -> Result<()> {
        let raw = on != self.inverted;
        sys.write(self.path(), if raw { "1" } else { "0" })
    }

    fn read(&self, sys: &Sysfs) -> Result<State> {
        if !self.exists(sys) {
            return Ok(None);
        }
        let on = self.is_on(sys)?;
        Ok(Some((OFF_ON[usize::from(on)], OFF_ON.to_vec())))
    }

    fn write(&self, sys: &Sysfs, value: &str) -> Result<()> {
        self.turn(sys, value == "on")
    }
}

fn power_mode(sys: &Sysfs) -> Result<State> {
    if !sys.exists(PROFILE) {
        return Ok(None);
    }
    let raw = sys.read(PROFILE)?;
    let value = to_llt(&POWER_MODES, &raw).ok_or_else(|| sys.bad_value(PROFILE, raw))?;
    let choices = sys.read(format!("{PROFILE}_choices"))?;
    Ok(Some((
        value,
        choices
            .split_whitespace()
            .filter_map(|p| to_llt(&POWER_MODES, p))
            .collect(),
    )))
}

fn charge_type(sys: &Sysfs) -> Result<State> {
    let Some(path) = battery::first(sys).map(|dir| dir.join("charge_types")) else {
        return Ok(None);
    };
    if !sys.exists(&path) {
        return Ok(None);
    }
    let raw = sys.read(&path)?;
    let mut current = None;
    let mut values = Vec::new();
    for word in raw.split_whitespace() {
        let name = word.trim_matches(['[', ']']);
        let Some(value) = to_llt(&CHARGE_TYPES, name) else {
            continue;
        };
        values.push(value);
        if name != word {
            current = Some(value);
        }
    }
    match current {
        Some(value) => Ok(Some((value, values))),
        None => Err(sys.bad_value(path, raw)),
    }
}

fn set_hybrid_mode(sys: &Sysfs, value: &str) -> Result<()> {
    let igpu_mode = format!("{LEGION}/igpumode");
    if sys.exists(&igpu_mode) && sys.read(&igpu_mode)? != "0" {
        sys.write(&igpu_mode, "0")?;
    }
    let mux = format!("{LEGION}/gsync");
    if !sys.exists(&mux) {
        return Ok(());
    }
    sys.write(&mux, if value == "off" { "0" } else { "1" })
}

fn nvidia_driver_loaded(sys: &Sysfs) -> bool {
    gpu::nvidia_devices(sys).any(|dir| sys.exists(dir.join("driver")))
}

fn hybrid_mode(sys: &Sysfs) -> Result<State> {
    let supported = |attr: &str| {
        sys.parse::<u32>(format!("{LEGION}/{attr}"))
            .is_ok_and(|n| n > 0)
    };
    let has_mux = supported("issupportgsync");
    let has_igpu_mode = supported("issupportigpumode");
    if !has_mux && !has_igpu_mode {
        return Ok(None);
    }

    let mut values = vec!["on"];
    if has_igpu_mode {
        values.extend(["onigpuonly", "onauto"]);
    }
    if has_mux {
        values.push("off");
        if sys.parse::<u8>(format!("{LEGION}/gsync"))? == 0 {
            return Ok(Some(("off", values)));
        }
    }
    let value = if has_igpu_mode {
        let path = format!("{LEGION}/igpumode");
        match sys.parse::<u8>(&path)? {
            0 => "on",
            1 => "onigpuonly",
            2 => "onauto",
            n => return Err(sys.bad_value(path, n.to_string())),
        }
    } else {
        "on"
    };
    Ok(Some((value, values)))
}

#[cfg(test)]
mod tests {
    use super::intermediate_mode;

    #[test]
    fn only_affected_bios_families_take_a_detour() {
        let detour = |bios| intermediate_mode(bios, "quiet", "performance");
        assert_eq!(detour("J2CN45WW"), Some("balance"));
        assert_eq!(detour("RXCN79WW"), None);
        assert_eq!(detour(""), None);
        assert_eq!(
            intermediate_mode("K1CN20WW", "godmode", "quiet"),
            Some("performance")
        );
    }
}
