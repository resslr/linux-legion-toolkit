mod kscreen;

use std::{collections::BTreeSet, fmt, str::FromStr};

use serde::Deserialize;

pub use kscreen::Doctor;

const SCALES: [u32; 12] = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];
const SMALLEST_LONG_SIDE: u32 = 1000;
const SMALLEST_SCALED_SIDE: u32 = 600;
const EXACT: f64 = 0.005;
const CLOSE: f64 = 0.03;

pub const IS_OFF: &str = "The built-in display is off.";
pub const NO_HDR: &str = "The built-in display has no HDR.";
const NO_HDR_SWITCH: &str = "This desktop does not let apps turn HDR on or off.";
const NO_SCALE: &str =
    "This desktop scales everything at once, so apps cannot scale the built-in display.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mode {
    pub id: String,
    pub size: Size,
    pub hertz: f64,
    pub scales: Option<Vec<f64>>,
    pub variable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hdr {
    Unknown,
    Missing,
    Is(bool),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub modes: Vec<Mode>,
    pub current: Option<usize>,
    pub scale: Option<f64>,
    pub hdr: Hdr,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Change {
    pub mode: Option<String>,
    pub scale: Option<f64>,
    pub hdr: Option<bool>,
}

pub trait Display: Send {
    fn read(&self) -> Result<Screen, String>;
    fn change(&self, change: &Change) -> Result<(), String>;
}

pub fn is_built_in(connector: &str) -> bool {
    #[cfg(test)]
    if std::env::var("LLT_TEST_BUILT_IN").is_ok_and(|name| name == connector) {
        return true;
    }
    ["eDP", "LVDS", "DSI"]
        .iter()
        .any(|kind| connector.starts_with(kind))
}

impl Size {
    fn is_usable(self) -> bool {
        self.width.max(self.height) >= SMALLEST_LONG_SIDE
    }

    fn scales(self) -> impl DoubleEndedIterator<Item = u32> {
        let side = self.width.min(self.height);
        SCALES
            .into_iter()
            .filter(move |scale| *scale == 100 || side * 100 / scale >= SMALLEST_SCALED_SIDE)
    }

    pub fn label(self) -> String {
        format!("{} × {}", self.width, self.height)
    }
}

impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

impl FromStr for Size {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let number = |part: &str| part.parse().ok();
        text.split_once('x')
            .and_then(|(width, height)| Some((number(width)?, number(height)?)))
            .map(|(width, height)| Self { width, height })
            .ok_or_else(|| format!("{text:?} is not a resolution such as 1920x1080."))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    pub fn of((x, y): (i32, i32), size: Size, turned: bool, scale: f64) -> Self {
        let length = |pixels: u32| (f64::from(pixels) / scale.max(0.1)).round() as i32;
        let (width, height) = (length(size.width), length(size.height));
        let (width, height) = if turned {
            (height, width)
        } else {
            (width, height)
        };
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

pub fn make_room(areas: &mut [Area], changed: usize, wanted: Area) {
    let Some(before) = areas.get(changed).copied() else {
        return;
    };
    for area in areas.iter_mut() {
        if area.x >= before.x + before.width {
            area.x += wanted.width - before.width;
        }
        if area.y >= before.y + before.height {
            area.y += wanted.height - before.height;
        }
    }
    areas[changed] = wanted;
}

impl Mode {
    fn distance(&self, hertz: u32) -> f64 {
        (self.hertz - f64::from(hertz)).abs()
    }

    fn runs_at(&self, hertz: u32) -> bool {
        self.distance(hertz) <= 0.5
    }

    fn closest_scale(&self, wanted: f64) -> f64 {
        let offered = self.scales.iter().flatten().copied();
        offered
            .min_by(|a, b| (a - wanted).abs().total_cmp(&(b - wanted).abs()))
            .unwrap_or(wanted)
    }

    fn tolerance(&self) -> f64 {
        if self.scales.is_some() { CLOSE } else { EXACT }
    }

    fn scale_of(&self, percent: u32) -> Option<f64> {
        let wanted = f64::from(percent) / 100.0;
        let scale = self.closest_scale(wanted);
        let fits = self.size.scales().any(|offered| offered == percent);
        (fits && (scale - wanted).abs() <= self.tolerance()).then_some(scale)
    }

    fn largest_scale(&self) -> u32 {
        let mut offered = self.size.scales().rev();
        offered
            .find(|percent| self.scale_of(*percent).is_some())
            .unwrap_or(100)
    }

    fn scale_instead_of(&self, now: f64) -> Option<f64> {
        let scale = self.closest_scale(now);
        ((scale - now).abs() > EXACT).then_some(scale)
    }

    fn smaller_scale_than(&self, now: f64) -> Option<f64> {
        let largest = f64::from(self.largest_scale()) / 100.0;
        let scale = self.closest_scale(now.min(largest));
        ((scale - now).abs() > EXACT).then_some(scale)
    }
}

impl Screen {
    fn current(&self) -> Option<&Mode> {
        self.modes.get(self.current?)
    }

    fn closest(&self, hertz: f64, fits: impl Fn(&Mode) -> bool) -> Option<&Mode> {
        let variable = self.current().is_some_and(|mode| mode.variable);
        let distance = |mode: &Mode| (mode.hertz - hertz).abs();
        self.modes.iter().filter(|mode| fits(mode)).min_by(|a, b| {
            let other_kind = |mode: &Mode| mode.variable != variable;
            other_kind(a)
                .cmp(&other_kind(b))
                .then(distance(a).total_cmp(&distance(b)))
        })
    }

    fn same_size(&self) -> impl Iterator<Item = &Mode> {
        let size = self.current().map(|mode| mode.size);
        self.modes
            .iter()
            .filter(move |mode| Some(mode.size) == size)
    }

    fn mode_at(&self, hertz: u32) -> Option<&Mode> {
        let size = self.current()?.size;
        let fits = |mode: &Mode| mode.size == size && mode.runs_at(hertz);
        self.closest(f64::from(hertz), fits)
    }

    pub fn hertz(&self) -> Option<u32> {
        self.current().map(|mode| mode.hertz.round() as u32)
    }

    pub fn size(&self) -> Option<Size> {
        self.current().map(|mode| mode.size)
    }

    pub fn percent(&self) -> Option<u32> {
        let scale = self.scale?;
        SCALES
            .into_iter()
            .find(|percent| self.is_scaled_to(*percent))
            .or(Some((scale * 100.0).round() as u32))
    }

    pub fn rates(&self) -> BTreeSet<u32> {
        self.same_size()
            .map(|mode| mode.hertz.round() as u32)
            .filter(|hertz| *hertz > 0)
            .collect()
    }

    pub fn sizes(&self) -> BTreeSet<Size> {
        self.modes
            .iter()
            .map(|mode| mode.size)
            .filter(|size| size.is_usable())
            .collect()
    }

    fn mode_with(&self, size: Size) -> Option<&Mode> {
        let hertz = self.current().map_or(0.0, |mode| mode.hertz);
        self.closest(hertz, |mode| mode.size == size && size.is_usable())
    }

    pub fn scales(&self) -> impl Iterator<Item = u32> {
        let mode = self.current();
        SCALES
            .into_iter()
            .filter(move |percent| mode.is_some_and(|mode| mode.scale_of(*percent).is_some()))
    }

    fn scale(&self) -> Result<f64, String> {
        self.scale.ok_or_else(|| NO_SCALE.into())
    }

    fn is_scaled_to(&self, percent: u32) -> bool {
        let wanted = f64::from(percent) / 100.0;
        let tolerance = self.current().map_or(EXACT, Mode::tolerance);
        self.scale
            .is_some_and(|scale| (scale - wanted).abs() <= tolerance)
    }

    fn hdr(&self) -> Result<bool, &'static str> {
        match self.hdr {
            Hdr::Is(on) => Ok(on),
            Hdr::Missing => Err(NO_HDR),
            Hdr::Unknown => Err(NO_HDR_SWITCH),
        }
    }
}

pub struct BuiltIn(pub Box<dyn Display>);

impl BuiltIn {
    pub fn read(&self) -> Result<Screen, String> {
        self.0.read()
    }

    pub fn refresh_rates(&self) -> Result<BTreeSet<u32>, String> {
        Ok(self.read()?.rates())
    }

    pub fn set_refresh_rate(&self, hertz: u32) -> Result<(), String> {
        let screen = self.read()?;
        if screen.current().is_some_and(|mode| mode.runs_at(hertz)) {
            return Ok(());
        }
        let mode = screen
            .mode_at(hertz)
            .ok_or_else(|| format!("The built-in display cannot run at {hertz} Hz."))?;
        self.0.change(&Change {
            mode: Some(mode.id.clone()),
            scale: screen.scale.and_then(|now| mode.scale_instead_of(now)),
            hdr: None,
        })?;
        let now = self.read()?;
        if now.current().is_some_and(|mode| mode.runs_at(hertz)) {
            Ok(())
        } else {
            Err(format!(
                "The built-in display did not switch to {hertz} Hz."
            ))
        }
    }

    pub fn cycle_refresh_rate(&self) -> Result<String, String> {
        let screen = self.read()?;
        let (rates, now) = (screen.rates(), screen.hertz());
        if rates.len() < 2 {
            return Ok("The built-in display has only one refresh rate.".into());
        }
        let higher = rates.iter().find(|hertz| Some(**hertz) > now);
        let next = *higher.or(rates.first()).ok_or(IS_OFF)?;
        self.set_refresh_rate(next)?;
        Ok(format!("The built-in display runs at {next} Hz."))
    }

    pub fn resolutions(&self) -> Result<Vec<Size>, String> {
        Ok(self.read()?.sizes().into_iter().rev().collect())
    }

    pub fn set_resolution(&self, wanted: &str) -> Result<String, String> {
        let size: Size = wanted.parse()?;
        let screen = self.read()?;
        if screen.current().is_none_or(|mode| mode.size != size) {
            let mode = screen.mode_with(size).ok_or_else(|| {
                format!(
                    "The built-in display does not offer {}. Nothing was changed.",
                    size.label()
                )
            })?;
            self.0.change(&Change {
                mode: Some(mode.id.clone()),
                scale: screen.scale.and_then(|now| mode.smaller_scale_than(now)),
                hdr: None,
            })?;
        }
        match self.read()?.current() {
            Some(now) if now.size == size => Ok(format!(
                "The built-in display runs at {}, {:.0} Hz.",
                size.label(),
                now.hertz
            )),
            _ => Err(format!(
                "The built-in display did not switch to {}.",
                size.label()
            )),
        }
    }

    pub fn scales(&self) -> Result<Vec<u32>, String> {
        let screen = self.read()?;
        screen.scale()?;
        Ok(screen.scales().collect())
    }

    pub fn set_scale(&self, percent: u32) -> Result<String, String> {
        let screen = self.read()?;
        screen.scale()?;
        if !screen.is_scaled_to(percent) {
            let scale = screen
                .current()
                .and_then(|mode| mode.scale_of(percent))
                .ok_or_else(|| {
                    format!("The built-in display cannot use {percent}% at this resolution. Nothing was changed.")
                })?;
            self.0.change(&Change {
                scale: Some(scale),
                ..Change::default()
            })?;
        }
        let now = self.read()?;
        if now.is_scaled_to(percent) {
            Ok(format!("The built-in display is scaled to {percent}%."))
        } else {
            Err(format!(
                "The built-in display is scaled to {:.0}% instead of {percent}%.",
                now.scale()? * 100.0
            ))
        }
    }

    pub fn check_hdr(&self) -> Result<Result<(), &'static str>, String> {
        Ok(self.read()?.hdr().map(|_| ()))
    }

    pub fn set_hdr(&self, on: bool) -> Result<String, String> {
        if self.read()?.hdr()? != on {
            self.0.change(&Change {
                hdr: Some(on),
                ..Change::default()
            })?;
        }
        let word = if on { "on" } else { "off" };
        if self.read()?.hdr == Hdr::Is(on) {
            Ok(format!("HDR is {word}."))
        } else {
            Err(format!("HDR did not turn {word}."))
        }
    }
}

#[cfg(test)]
mod tests;
