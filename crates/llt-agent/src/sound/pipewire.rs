use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Map, Value};

use super::{Device, Kind, is_real};
use crate::tool;

#[derive(Debug, Clone)]
pub struct PipeWire {
    pub dump: PathBuf,
    pub control: PathBuf,
}

#[derive(Deserialize)]
struct Object {
    id: u32,
    #[serde(default)]
    info: Option<Info>,
}

#[derive(Deserialize)]
struct Info {
    #[serde(default)]
    props: Map<String, Value>,
    #[serde(default)]
    params: Map<String, Value>,
}

fn class(kind: Kind) -> &'static str {
    match kind {
        Kind::Speaker => "Audio/Sink",
        Kind::Microphone => "Audio/Source",
    }
}

fn run(tool: &Path, arguments: &[&str]) -> Result<String, String> {
    tool::run(tool, "the sound system", arguments)
}

fn device(object: Object, kind: Kind) -> Option<Device> {
    let info = object.info?;
    if info.props.get("media.class")?.as_str()? != class(kind) || !is_real(&info.props) {
        return None;
    }
    let states = info.params.get("Props")?.as_array()?;
    let state = states
        .iter()
        .find(|state| state["channelVolumes"].is_array())?;
    let volumes = state["channelVolumes"].as_array()?;
    Some(Device {
        id: object.id.to_string(),
        mute: state["mute"].as_bool()?,
        channels: volumes
            .iter()
            .filter_map(|volume| Some(volume.as_f64()?.cbrt()))
            .collect(),
    })
}

impl PipeWire {
    pub fn devices(&self, kind: Kind) -> Result<Vec<Device>, String> {
        let text = run(&self.dump, &[])?;
        let objects: Vec<Object> = serde_json::from_str(&text)
            .map_err(|e| format!("pw-dump gave an unknown answer: {e}."))?;
        let devices = objects
            .into_iter()
            .filter_map(|object| device(object, kind));
        Ok(devices.collect())
    }

    pub fn mute(&self, device: &Device, mute: bool) -> Result<(), String> {
        let value = if mute { "1" } else { "0" };
        run(&self.control, &["set-mute", &device.id, value]).map(|_| ())
    }

    pub fn set_volume(&self, device: &Device, percent: u32) -> Result<(), String> {
        let value = format!("{percent}%");
        run(&self.control, &["set-volume", &device.id, &value]).map(|_| ())
    }
}
