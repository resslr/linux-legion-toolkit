mod pactl;
mod pipewire;
mod player;

use std::{
    path::{Path, PathBuf},
    thread::sleep,
    time::Duration,
};

use serde_json::{Map, Value};

use pipewire::PipeWire;
pub use player::Player;

const ROUNDING: u32 = 1;
const TRIES: u32 = 10;
const PAUSE: Duration = Duration::from_millis(100);
const NO_MIXER: &str = "The volume can be changed with pactl, or with pw-dump and wpctl of PipeWire. They are not installed.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Speaker,
    Microphone,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Speaker => "speaker",
            Self::Microphone => "microphone",
        }
    }
}

#[derive(Debug)]
struct Device {
    id: String,
    mute: bool,
    channels: Vec<f64>,
}

fn is_real(properties: &Map<String, Value>) -> bool {
    let is = |property: &str, value: &str| match properties.get(property) {
        Some(Value::Bool(now)) => now.to_string() == value,
        now => now.and_then(Value::as_str) == Some(value),
    };
    !is("node.virtual", "true")
        && ["monitor", "abstract", "filter"]
            .iter()
            .all(|class| !is("device.class", class))
}

impl Device {
    fn loudest(&self) -> f64 {
        self.channels.iter().copied().fold(0.0, f64::max)
    }

    fn percent(&self) -> u32 {
        (self.loudest() * 100.0).round() as u32
    }

    fn balanced(&self, percent: u32) -> Option<Vec<f64>> {
        let loudest = self.loudest();
        let factor = f64::from(percent) / 100.0 / loudest;
        let channels = self.channels.iter().map(|channel| channel * factor);
        (percent > 0 && loudest > 0.0).then(|| channels.collect())
    }

    fn is_at(&self, percent: u32) -> bool {
        self.percent().abs_diff(percent) <= ROUNDING
    }
}

#[derive(Debug, Clone)]
pub struct Tools {
    pactl: Option<PathBuf>,
    pipewire: Option<PipeWire>,
    paplay: Option<PathBuf>,
    pw_play: Option<PathBuf>,
}

enum Mixer<'a> {
    Pactl(&'a Path),
    PipeWire(&'a PipeWire),
}

impl Tools {
    pub fn find(find: impl Fn(&str) -> Option<PathBuf>) -> Self {
        let (dump, control) = (find("pw-dump"), find("wpctl"));
        Self {
            pactl: find("pactl"),
            pipewire: dump
                .zip(control)
                .map(|(dump, control)| PipeWire { dump, control }),
            paplay: find("paplay"),
            pw_play: find("pw-play"),
        }
    }

    pub fn player(&self) -> Result<&Path, String> {
        let pactl = self.pactl.as_deref();
        let only_pulseaudio = pactl.is_some_and(pactl::reaches_pulseaudio);
        let (first, second) = if only_pulseaudio {
            (&self.paplay, &self.pw_play)
        } else {
            (&self.pw_play, &self.paplay)
        };
        first
            .as_deref()
            .or(second.as_deref())
            .ok_or_else(|| "Sounds need pw-play or paplay, and neither is installed.".to_owned())
    }

    fn mixer(&self) -> Result<Mixer<'_>, String> {
        let pactl = self.pactl.as_deref().map(Mixer::Pactl);
        let pipewire = self.pipewire.as_ref().map(Mixer::PipeWire);
        match (pactl, pipewire) {
            (Some(pactl), Some(pipewire)) => {
                let answers = pactl.devices(Kind::Speaker).is_ok();
                Ok(if answers { pactl } else { pipewire })
            }
            (Some(only), None) | (None, Some(only)) => Ok(only),
            (None, None) => Err(NO_MIXER.into()),
        }
    }

    pub fn check(&self, kind: Kind) -> Result<(), String> {
        self.mixer()?.present(kind).map(|_| ())
    }

    pub fn set_mute(&self, kind: Kind, mute: bool) -> Result<String, String> {
        self.mixer()?.set_mute(kind, mute)
    }

    pub fn set_volume(&self, percent: u32) -> Result<String, String> {
        self.mixer()?.set_volume(percent)
    }
}

impl Mixer<'_> {
    fn devices(&self, kind: Kind) -> Result<Vec<Device>, String> {
        match self {
            Self::Pactl(tool) => pactl::devices(tool, kind),
            Self::PipeWire(tools) => tools.devices(kind),
        }
    }

    fn present(&self, kind: Kind) -> Result<Vec<Device>, String> {
        let devices = self.devices(kind)?;
        if devices.is_empty() {
            return Err(format!("No {} was found.", kind.name()));
        }
        Ok(devices)
    }

    fn settled(&self, kind: Kind, done: impl Fn(&Device) -> bool) -> Result<Vec<Device>, String> {
        let mut now = self.present(kind)?;
        for _ in 1..TRIES {
            if now.iter().all(&done) {
                break;
            }
            sleep(PAUSE);
            now = self.present(kind)?;
        }
        Ok(now)
    }

    fn set_mute(&self, kind: Kind, mute: bool) -> Result<String, String> {
        for device in self.present(kind)? {
            if device.mute != mute {
                match self {
                    Self::Pactl(tool) => pactl::mute(tool, kind, &device, mute)?,
                    Self::PipeWire(tools) => tools.mute(&device, mute)?,
                }
            }
        }
        let now = self.settled(kind, |device| device.mute == mute)?;
        let wrong = now.iter().filter(|device| device.mute != mute).count();
        let (name, wanted) = (kind.name(), if mute { "muted" } else { "on" });
        match wrong {
            0 => Ok(format!("The {name} is {wanted}.")),
            _ if mute => Err(format!("The {name} was not muted and is still on.")),
            _ => Err(format!("The {name} is still muted.")),
        }
    }

    fn set_volume(&self, percent: u32) -> Result<String, String> {
        let kind = Kind::Speaker;
        for device in self.present(kind)? {
            match self {
                Self::Pactl(tool) => pactl::set_volume(tool, &device, percent)?,
                Self::PipeWire(tools) => tools.set_volume(&device, percent)?,
            }
        }
        let now = self.settled(kind, |device| device.is_at(percent))?;
        match now.iter().find(|device| !device.is_at(percent)) {
            None => Ok(format!("The speaker volume is {percent}%.")),
            Some(device) => Err(format!(
                "The speaker volume is {}% instead of {percent}%.",
                device.percent()
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tempfile::TempDir;

    use std::fs;

    use super::*;
    use crate::stand_in;

    const PACTL: &str = r#"
case "$*" in
    "-f json list sinks") cat sinks.json ;;
    "-f json list sources") cat sources.json ;;
    *)
        echo "$*" >> calls
        [ ! -e next.json ] || mv next.json "$(cat next)"
        ;;
esac
"#;

    struct Desk {
        folder: TempDir,
        tools: Tools,
    }

    fn device(name: &str, mute: bool, volumes: [u32; 2], virtually: bool) -> Value {
        json!({
            "name": name, "mute": mute, "channel_map": "front-left,front-right",
            "volume": {
                "front-left": { "value": volumes[0], "value_percent": "x" },
                "front-right": { "value": volumes[1], "value_percent": "x" }
            },
            "properties": if virtually { json!({ "node.virtual": "true" }) } else { json!({}) }
        })
    }

    impl Desk {
        fn new() -> Self {
            let folder = TempDir::new().unwrap();
            let pactl = stand_in::tool(folder.path(), "pactl", PACTL);
            let tools = Tools::find(|tool| (tool == "pactl").then(|| pactl.clone()));
            let desk = Self { folder, tools };
            desk.write("sinks.json", &speakers(false, [65536, 32768]));
            let mut monitor = device("speakers.monitor", false, [1, 1], false);
            monitor["properties"] = json!({ "device.class": "monitor" });
            let sources = json!([monitor, device("mic", false, [1, 1], false)]);
            desk.write("sources.json", &sources);
            desk
        }

        fn write(&self, file: &str, value: &Value) {
            fs::write(self.folder.path().join(file), value.to_string()).unwrap();
        }

        fn then(&self, file: &str, value: &Value) {
            self.write("next.json", value);
            fs::write(self.folder.path().join("next"), file).unwrap();
        }

        fn calls(&self) -> Vec<String> {
            stand_in::calls(self.folder.path())
        }
    }

    fn speakers(mute: bool, volumes: [u32; 2]) -> Value {
        json!([
            device("effects", false, [65536, 65536], true),
            device("speakers", mute, volumes, false)
        ])
    }

    #[test]
    fn muting_is_read_back() {
        let desk = Desk::new();
        let mute = |mute| desk.tools.set_mute(Kind::Speaker, mute);
        assert_eq!(mute(false).unwrap(), "The speaker is on.");
        assert!(desk.calls().is_empty());
        assert_eq!(
            mute(true).unwrap_err(),
            "The speaker was not muted and is still on."
        );
        desk.then("sinks.json", &speakers(true, [1, 1]));
        assert_eq!(mute(true).unwrap(), "The speaker is muted.");
        assert_eq!(desk.calls(), ["set-sink-mute speakers 1"; 2]);
    }

    #[test]
    fn only_microphones_are_muted_and_not_recordings_of_the_speaker() {
        let desk = Desk::new();
        desk.then("sources.json", &json!([device("mic", true, [1, 1], false)]));
        assert_eq!(
            desk.tools.set_mute(Kind::Microphone, true).unwrap(),
            "The microphone is muted."
        );
        assert_eq!(desk.calls(), ["set-source-mute mic 1"]);
        desk.write("sources.json", &json!([]));
        assert_eq!(
            desk.tools.check(Kind::Microphone).unwrap_err(),
            "No microphone was found."
        );
    }

    #[test]
    fn the_volume_keeps_the_balance_and_is_read_back() {
        let desk = Desk::new();
        desk.then("sinks.json", &speakers(false, [32768, 16384]));
        assert_eq!(
            desk.tools.set_volume(50).unwrap(),
            "The speaker volume is 50%."
        );
        assert_eq!(desk.calls(), ["set-sink-volume speakers 32768 16384"]);
        assert_eq!(
            desk.tools.set_volume(0).unwrap_err(),
            "The speaker volume is 50% instead of 0%."
        );
        assert_eq!(desk.calls(), ["set-sink-volume speakers 0%"]);
        desk.write("sinks.json", &speakers(false, [0, 0]));
        assert!(desk.tools.set_volume(30).is_err());
        assert_eq!(desk.calls(), ["set-sink-volume speakers 30%"]);
    }

    const DUMP: &str = r#"
[ ! -e calls ] || state=changed.json
cat "${state:-nodes.json}"
"#;
    const CONTROL: &str = r#"echo "$*" >> calls"#;

    fn node(id: u32, class: &str, virtually: bool, mute: bool, volume: f64) -> Value {
        json!({
            "id": id, "type": "PipeWire:Interface:Node",
            "info": {
                "props": { "media.class": class, "node.virtual": virtually },
                "params": { "Props": [
                    { "params": [] },
                    { "mute": mute, "channelVolumes": [volume, volume] }
                ] }
            }
        })
    }

    #[test]
    fn pipewire_is_used_directly_when_pactl_is_missing_or_reaches_nothing() {
        let folder = TempDir::new().unwrap();
        let tool = |name: &str, script: &str| stand_in::tool(folder.path(), name, script);
        let tools = [
            tool("pactl", "exit 1"),
            tool("pw-dump", DUMP),
            tool("wpctl", CONTROL),
        ];
        let write = |file: &str, mute: bool, volume: f64| {
            let nodes = json!([
                { "id": 1, "type": "PipeWire:Interface:Core", "info": null },
                node(40, "Audio/Sink", true, false, 1.0),
                node(41, "Audio/Sink", false, mute, volume),
                node(42, "Stream/Output/Audio", false, false, 1.0)
            ]);
            fs::write(folder.path().join(file), nodes.to_string()).unwrap();
        };
        write("nodes.json", false, 1.0);
        let find = |name: &str| tools.iter().find(|tool| tool.ends_with(name)).cloned();
        for found in [
            Tools::find(find),
            Tools::find(|name| find(name).filter(|_| name != "pactl")),
        ] {
            write("changed.json", false, 0.125);
            let said = found.set_volume(50).unwrap();
            assert_eq!(said, "The speaker volume is 50%.");
            assert_eq!(stand_in::calls(folder.path()), ["set-volume 41 50%"]);
            write("changed.json", true, 1.0);
            found.set_mute(Kind::Speaker, true).unwrap();
            assert_eq!(stand_in::calls(folder.path()), ["set-mute 41 1"]);
            let problem = found.check(Kind::Microphone).unwrap_err();
            assert_eq!(problem, "No microphone was found.");
        }
        let nothing = Tools::find(|_| None);
        assert_eq!(nothing.check(Kind::Speaker).unwrap_err(), NO_MIXER);
        assert!(nothing.player().is_err());
    }

    #[test]
    fn the_player_belongs_to_the_sound_server() {
        for (server, player) in [
            ("PulseAudio (on PipeWire 1.6.12)", "pw-play"),
            ("pulseaudio", "paplay"),
        ] {
            let folder = TempDir::new().unwrap();
            let script = format!("echo 'Server Name: {server}'");
            let pactl = stand_in::tool(folder.path(), "pactl", &script);
            let find = |name: &str| match name {
                "pactl" => Some(pactl.clone()),
                name => Some(name.into()),
            };
            assert_eq!(Tools::find(find).player().unwrap(), Path::new(player));
        }
    }
}
