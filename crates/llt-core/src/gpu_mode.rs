use std::{fs, path::Path};

use serde::{Deserialize, Serialize};

use crate::{Error, FeatureId, Result, Status, Sysfs, features, invalid, names, store};

const FILE: &str = "gpu-mode.json";
const BOOT_ID: &str = "/proc/sys/kernel/random/boot_id";

#[derive(Serialize, Deserialize)]
struct Request {
    boot: String,
    value: String,
}

pub fn request(sys: &Sysfs, state: &Path, value: &str) -> Result<()> {
    let id = FeatureId::HybridMode;
    features::set(sys, id, value).map_err(|e| e.unchanged(id))?;
    let request = Request {
        boot: boot_id()?,
        value: value.to_owned(),
    };
    store::save(&state.join(FILE), &request).map_err(|e| {
        invalid(format!(
            "GPU Working Mode changes to {} with the next restart, but the app cannot show that: {e}.",
            names::value(id, value)
        ))
    })
}

fn requested(state: &Path) -> Option<String> {
    let request: Request = store::load(&state.join(FILE)).ok()??;
    (boot_id().ok()? == request.boot).then_some(request.value)
}

pub fn show_requested(status: &mut Status, state: &Path) {
    let feature = status
        .features
        .iter_mut()
        .find(|f| f.id == FeatureId::HybridMode);
    if let Some(feature) = feature {
        feature.requested = requested(state).filter(|value| *value != feature.value);
    }
}

pub(crate) fn boot_id() -> Result<String> {
    fs::read_to_string(BOOT_ID)
        .map(|id| id.trim().to_owned())
        .map_err(|e| Error::Io {
            path: BOOT_ID.to_owned(),
            source: e,
        })
}
