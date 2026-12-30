use std::path::Path;

use serde::Deserialize;
use serde_json::{Map, Value};

use super::{Device, Kind, is_real};
use crate::tool;

const FULL: f64 = 65536.0;

#[derive(Debug, Deserialize)]
struct Listed {
    name: String,
    mute: bool,
    channel_map: String,
    #[serde(default)]
    volume: Map<String, Value>,
    #[serde(default)]
    properties: Map<String, Value>,
}

impl Listed {
    fn channels(&self) -> Vec<f64> {
        self.channel_map
            .split(',')
            .filter_map(|channel| self.volume.get(channel)?.get("value")?.as_f64())
            .map(|value| value / FULL)
            .collect()
    }
}

fn run(pactl: &Path, arguments: &[&str]) -> Result<String, String> {
    tool::run(pactl, "the sound system", arguments)
}

fn id(kind: Kind) -> &'static str {
    match kind {
        Kind::Speaker => "sink",
        Kind::Microphone => "source",
    }
}

pub fn reaches_pulseaudio(pactl: &Path) -> bool {
    run(pactl, &["info"]).is_ok_and(|info| !info.contains("PipeWire"))
}

pub fn devices(pactl: &Path, kind: Kind) -> Result<Vec<Device>, String> {
    let list = format!("{}s", id(kind));
    let text = run(pactl, &["-f", "json", "list", &list])?;
    let listed: Vec<Listed> =
        serde_json::from_str(&text).map_err(|e| format!("pactl gave an unknown answer: {e}."))?;
    let devices = listed
        .into_iter()
        .filter(|device| is_real(&device.properties));
    Ok(devices
        .map(|device| Device {
            channels: device.channels(),
            id: device.name,
            mute: device.mute,
        })
        .collect())
}

pub fn mute(pactl: &Path, kind: Kind, device: &Device, mute: bool) -> Result<(), String> {
    let command = format!("set-{}-mute", id(kind));
    run(pactl, &[&command, &device.id, if mute { "1" } else { "0" }]).map(|_| ())
}

pub fn set_volume(pactl: &Path, device: &Device, percent: u32) -> Result<(), String> {
    let volumes: Vec<_> = match device.balanced(percent) {
        Some(channels) => channels
            .iter()
            .map(|channel| format!("{:.0}", channel * FULL))
            .collect(),
        None => vec![format!("{percent}%")],
    };
    let mut arguments = vec!["set-sink-volume", device.id.as_str()];
    arguments.extend(volumes.iter().map(String::as_str));
    run(pactl, &arguments).map(|_| ())
}
