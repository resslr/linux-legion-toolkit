use serde::Serialize;

use crate::{Sysfs, features::LEGION};

const MODULE: &str = "module/legion_laptop";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Driver {
    Ready,
    Missing,
    UnknownLaptop,
    Outdated,
}

impl Driver {
    pub(crate) fn read(sys: &Sysfs) -> Self {
        if !sys.exists(LEGION) {
            return if sys.exists(MODULE) {
                Self::UnknownLaptop
            } else {
                Self::Missing
            };
        }
        let has_fan_curve = sys
            .children(format!("{LEGION}/hwmon"))
            .iter()
            .any(|hwmon| sys.exists(hwmon.join("pwm1_auto_point1_pwm")));
        if has_fan_curve && !sys.exists(format!("{LEGION}/fancurve_speed_unit")) {
            Self::Outdated
        } else {
            Self::Ready
        }
    }

    pub fn advice(self) -> Option<&'static str> {
        match self {
            Self::Ready => None,
            Self::Missing => Some(
                "The driver legion_laptop is not running. GPU Working Mode, Windows Key Lock, \
                 Touchpad Lock, temperatures and the fan curve need it. The installation guide \
                 tells how to install it.",
            ),
            Self::UnknownLaptop => Some(
                "The driver legion_laptop does not know this laptop, so some settings are missing.",
            ),
            Self::Outdated => Some(
                "The driver legion_laptop is too old for the fan curve. The installation guide \
                 tells how to install the current version.",
            ),
        }
    }
}
