use std::{collections::BTreeMap, path::Path};

use serde::{Deserialize, Serialize};

use super::{
    effect::Effect,
    profiles_of,
    protocol::{Transport, effects},
};
use crate::{Result, invalid, store};

const FILE: &str = "keyboard-lighting.json";

#[derive(Serialize, Deserialize)]
struct Backup {
    profiles: BTreeMap<u8, Vec<Effect>>,
}

pub fn exists(state: &Path) -> bool {
    state.join(FILE).exists()
}

pub fn create_once(device: &impl Transport, state: &Path) -> Result<()> {
    if load(state)?.is_some() {
        return Ok(());
    }
    let profiles = profiles_of(device)
        .map(|profile| Ok((profile, effects(device, profile)?)))
        .collect::<Result<_>>()?;
    store::save(&state.join(FILE), &Backup { profiles })
        .map_err(|e| invalid(format!("The original effects could not be backed up: {e}.")))
}

pub fn original(state: &Path, profile: u8) -> Result<Vec<Effect>> {
    load(state)?
        .ok_or_else(|| invalid("No effects have been changed with this toolkit yet."))?
        .profiles
        .remove(&profile)
        .ok_or_else(|| invalid(format!("The backup has no profile {profile}.")))
}

fn load(state: &Path) -> Result<Option<Backup>> {
    let file = state.join(FILE);
    store::load(&file).map_err(|e| invalid(store::unreadable(&file, &e)))
}
