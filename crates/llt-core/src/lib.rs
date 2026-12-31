pub mod battery;
mod camera;
pub mod charger;
pub mod custom;
mod driver;
mod fan_curve;
mod fan_temps;
pub mod features;
pub mod gpu;
pub mod gpu_clocks;
pub mod gpu_mode;
mod instant_boot;
pub mod lighting;
mod lights;
mod machine;
pub mod macros;
pub mod names;
mod sensors;
mod status;
pub mod store;
mod sysfs;
mod tuning;
pub mod white_backlight;

pub use driver::Driver;
pub use features::{Feature, FeatureId};
pub use status::Status;
pub use sysfs::Sysfs;

pub const BUS_NAME: &str = "io.github.LinuxLegionToolkit";
pub const OBJECT_PATH: &str = "/io/github/LinuxLegionToolkit";

const SEE_LOG: &str = "For details, run: journalctl -u lltd";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("{path}: unexpected value {value:?}")]
    Parse { path: String, value: String },
    #[error("{} is not available on this laptop.", names::feature(*.0))]
    Unsupported(FeatureId),
    #[error("{value:?} is not one of the possible values: {}.", values.join(", "))]
    InvalidValue { value: String, values: Vec<String> },
    #[error("{0}.")]
    NotAllowed(String),
    #[error("{0}")]
    Message(String),
    #[error("NVIDIA driver: {0}")]
    GpuDriver(String),
    #[error("keyboard: {0}")]
    Keyboard(String),
    #[error(
        "The laptop kept it at {} instead of {}. Try again.",
        names::value(*id, actual),
        names::value(*id, expected)
    )]
    NotApplied {
        id: FeatureId,
        expected: String,
        actual: String,
    },
    #[error("{summary} {cause}")]
    Explained { summary: String, cause: Box<Error> },
    #[error("{cause} {outcome}")]
    Undone { cause: Box<Error>, outcome: String },
}

impl Error {
    pub fn explain(self, summary: impl Into<String>) -> Self {
        let cause = match self {
            Self::Explained { cause, .. } => cause,
            error => Box::new(error),
        };
        Self::Explained {
            summary: summary.into(),
            cause,
        }
    }

    pub fn unchanged(self, id: FeatureId) -> Self {
        self.explain(format!("{} was not changed.", names::feature(id)))
    }

    pub fn cause(&self) -> &Self {
        match self {
            Self::Explained { cause, .. } => cause.cause(),
            error => error,
        }
    }

    pub fn plain(&self) -> String {
        match self {
            Self::Io { .. } => format!("The driver reported an error. {SEE_LOG}"),
            Self::Parse { .. } => format!("The driver reported an unknown value. {SEE_LOG}"),
            Self::GpuDriver(_) => {
                format!("The NVIDIA driver did not answer as expected. Try again. {SEE_LOG}")
            }
            Self::Keyboard(_) => {
                format!("The keyboard did not answer as expected. Try again. {SEE_LOG}")
            }
            Self::Explained { summary, cause } => format!("{summary} {}", cause.plain()),
            Self::Undone { cause, outcome } => format!("{} {outcome}", cause.plain()),
            error => error.to_string(),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

fn invalid(message: impl Into<String>) -> Error {
    Error::Message(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_messages_hide_technical_details() {
        let error = Error::Parse {
            path: "/sys/class/secret".into(),
            value: "7".into(),
        };
        let error = Error::Undone {
            cause: Box::new(error.unchanged(FeatureId::Battery)),
            outcome: "Done.".into(),
        }
        .explain("The preset was not applied.");
        assert!(error.to_string().contains("/sys/class/secret"));
        let plain = error.plain();
        assert!(plain.starts_with("The preset was not applied. Battery Mode was not changed."));
        assert!(plain.ends_with("Done.") && !plain.contains("/sys"));
    }

    #[test]
    fn a_new_explanation_replaces_the_old_one() {
        let error = Error::Unsupported(FeatureId::FnLock)
            .explain("First.")
            .explain("Second.");
        assert_eq!(
            error.to_string(),
            "Second. Fn Lock is not available on this laptop."
        );
        assert!(matches!(error.cause(), Error::Unsupported(_)));
    }
}
