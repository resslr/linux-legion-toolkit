use std::path::PathBuf;

use serde::Deserialize;

use super::{Change, Display, Hdr, IS_OFF, Mode, Screen, Size, is_built_in};
use crate::tool;

pub struct Doctor(pub PathBuf);

#[derive(Debug, Deserialize)]
struct Screens {
    outputs: Vec<Output>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Output {
    name: String,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    current_mode_id: String,
    #[serde(default)]
    modes: Vec<OutputMode>,
    #[serde(default)]
    scale: f64,
    hdr: Option<bool>,
    wcg: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OutputMode {
    id: String,
    refresh_rate: f64,
    size: Size,
}

fn built_in(text: &str) -> Result<Output, String> {
    let screens: Screens = serde_json::from_str(text)
        .map_err(|e| format!("kscreen-doctor gave an unknown answer: {e}."))?;
    screens
        .outputs
        .into_iter()
        .find(|output| output.enabled && is_built_in(&output.name))
        .ok_or_else(|| IS_OFF.to_owned())
}

impl From<Output> for Screen {
    fn from(output: Output) -> Self {
        let current = |mode: &OutputMode| mode.id == output.current_mode_id;
        Self {
            current: output.modes.iter().position(current),
            modes: output
                .modes
                .into_iter()
                .map(|mode| Mode {
                    id: mode.id,
                    size: mode.size,
                    hertz: mode.refresh_rate,
                    scales: None,
                    variable: false,
                })
                .collect(),
            scale: Some(output.scale),
            hdr: output.hdr.map_or(Hdr::Missing, Hdr::Is),
        }
    }
}

impl Doctor {
    fn run(&self, arguments: &[&str]) -> Result<String, String> {
        tool::run(&self.0, "the display settings", arguments)
    }

    fn output(&self) -> Result<Output, String> {
        built_in(&self.run(&["-j"])?)
    }
}

impl Display for Doctor {
    fn read(&self) -> Result<Screen, String> {
        self.output().map(Screen::from)
    }

    fn change(&self, change: &Change) -> Result<(), String> {
        let output = self.output()?;
        let mut settings = Vec::new();
        if let Some(mode) = &change.mode {
            settings.push(format!("mode.{mode}"));
        }
        if let Some(scale) = change.scale {
            settings.push(format!("scale.{scale}"));
        }
        if let Some(on) = change.hdr {
            let action = if on { "enable" } else { "disable" };
            settings.push(format!("hdr.{action}"));
            if output.wcg.is_some() {
                settings.push(format!("wcg.{action}"));
            }
        }
        let settings: Vec<_> = settings
            .iter()
            .map(|setting| format!("output.{}.{setting}", output.name))
            .collect();
        let settings: Vec<_> = settings.iter().map(String::as_str).collect();
        self.run(&settings).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::*;
    use crate::{screens::BuiltIn, stand_in};

    const DOCTOR: &str = r#"
if [ "$1" = -j ]; then cat now.json; exit; fi
echo "$*" >> calls
[ ! -e next.json ] || mv next.json now.json
"#;

    struct Desk {
        folder: TempDir,
        display: BuiltIn,
    }

    impl Desk {
        fn new() -> Self {
            let folder = TempDir::new().unwrap();
            let tool = stand_in::tool(folder.path(), "kscreen-doctor", DOCTOR);
            let display = BuiltIn(Box::new(Doctor(tool)));
            let desk = Self { folder, display };
            desk.show("now", "1", 1.25, Some(false));
            desk
        }

        fn show(&self, file: &str, mode: &str, scale: f64, hdr: Option<bool>) {
            let mut screens: Value = serde_json::from_str(&screens()).unwrap();
            let output = &mut screens["outputs"][1];
            output["currentModeId"] = json!(mode);
            output["scale"] = json!(scale);
            if let Some(on) = hdr {
                output["hdr"] = json!(on);
                output["wcg"] = json!(on);
            }
            let file = self.folder.path().join(format!("{file}.json"));
            fs::write(file, screens.to_string()).unwrap();
        }

        fn calls(&self) -> Vec<String> {
            stand_in::calls(self.folder.path())
        }
    }

    fn screens() -> String {
        let mode = |id: &str, width: u32, rate: f64| {
            json!({
                "id": id, "name": "x", "refreshRate": rate,
                "size": { "width": width, "height": 1600 }
            })
        };
        json!({ "outputs": [
            { "name": "HDMI-A-1", "enabled": true, "currentModeId": "1", "modes": [] },
            {
                "name": "eDP-1", "enabled": true, "currentModeId": "1",
                "modes": [
                    mode("1", 2560, 240.0),
                    mode("2", 2560, 59.99),
                    mode("3", 2560, 165.002),
                    mode("4", 1920, 120.0),
                    mode("5", 1920, 239.9)
                ]
            }
        ]})
        .to_string()
    }

    #[test]
    fn rates_keep_the_resolution() {
        let output = Screen::from(built_in(&screens()).unwrap());
        assert!(output.rates().into_iter().eq([60, 165, 240]));
        assert_eq!(output.mode_at(60).unwrap().id, "2");
        assert!(output.mode_at(120).is_none());
        assert!(output.current().unwrap().runs_at(240));
    }

    #[test]
    fn a_closed_lid_is_explained() {
        let text = json!({ "outputs": [
            { "name": "eDP-1", "enabled": false },
            { "name": "DP-1", "enabled": true }
        ]});
        assert!(built_in(&text.to_string()).unwrap_err().contains("is off"));
        assert!(built_in("no").is_err());
    }

    #[test]
    fn a_resolution_is_one_the_display_offers_at_a_similar_rate() {
        let desk = Desk::new();
        let offered: Vec<_> = desk
            .display
            .resolutions()
            .unwrap()
            .into_iter()
            .map(|size| (size.to_string(), size.label()))
            .collect();
        let expected = [("2560x1600", "2560 × 1600"), ("1920x1600", "1920 × 1600")];
        assert!(
            offered
                .iter()
                .map(|(a, b)| (a.as_str(), b.as_str()))
                .eq(expected)
        );

        let too_small: Size = "800x600".parse().unwrap();
        assert!(!too_small.is_usable());
        for wanted in ["800x600", "640x1600x1", "4000000000x4000000000", "big"] {
            assert!(desk.display.set_resolution(wanted).is_err());
        }
        assert!(desk.display.set_resolution("2560x1600").is_ok());
        assert!(desk.calls().is_empty());

        desk.show("next", "5", 1.25, None);
        assert_eq!(
            desk.display.set_resolution("1920x1600").unwrap(),
            "The built-in display runs at 1920 × 1600, 240 Hz."
        );
        assert_eq!(desk.calls(), ["output.eDP-1.mode.5"]);

        assert_eq!(
            desk.display.set_resolution("2560x1600").unwrap_err(),
            "The built-in display did not switch to 2560 × 1600."
        );
    }

    #[test]
    fn a_smaller_resolution_never_keeps_a_scale_that_hides_everything() {
        let desk = Desk::new();
        let mut screens: Value =
            serde_json::from_str(&fs::read_to_string(desk.folder.path().join("now.json")).unwrap())
                .unwrap();
        screens["outputs"][1]["scale"] = json!(2.5);
        screens["outputs"][1]["modes"][3]["size"] = json!({ "width": 1280, "height": 800 });
        fs::write(desk.folder.path().join("now.json"), screens.to_string()).unwrap();
        assert!(desk.display.set_resolution("1280x800").is_err());
        assert_eq!(
            desk.calls(),
            ["output.eDP-1.mode.4 output.eDP-1.scale.1.25"]
        );
    }

    #[test]
    fn a_scale_must_leave_room_on_the_display() {
        let desk = Desk::new();
        assert_eq!(
            desk.display.scales().unwrap(),
            [100, 125, 150, 175, 200, 225, 250]
        );
        assert!(desk.display.set_scale(125).is_ok());
        assert!(desk.display.set_scale(300).unwrap_err().contains("300%"));
        assert!(desk.display.set_scale(130).is_err());
        assert!(desk.calls().is_empty());
        desk.show("next", "1", 1.75, None);
        assert_eq!(
            desk.display.set_scale(175).unwrap(),
            "The built-in display is scaled to 175%."
        );
        assert!(desk.display.set_scale(100).is_err());
        assert_eq!(
            desk.calls(),
            ["output.eDP-1.scale.1.75", "output.eDP-1.scale.1"]
        );
    }

    #[test]
    fn hdr_is_only_changed_where_the_display_has_it() {
        let desk = Desk::new();
        assert!(desk.display.check_hdr().unwrap().is_ok());
        assert_eq!(desk.display.set_hdr(false).unwrap(), "HDR is off.");
        assert!(desk.calls().is_empty());
        assert_eq!(
            desk.display.set_hdr(true).unwrap_err(),
            "HDR did not turn on."
        );
        desk.show("next", "1", 1.25, Some(true));
        assert_eq!(desk.display.set_hdr(true).unwrap(), "HDR is on.");
        assert_eq!(
            desk.calls()[1],
            "output.eDP-1.hdr.enable output.eDP-1.wcg.enable"
        );
        desk.show("now", "1", 1.25, None);
        assert!(!desk.display.check_hdr().unwrap().is_ok());
        assert_eq!(
            desk.display.set_hdr(true).unwrap_err(),
            crate::screens::NO_HDR
        );
        assert!(desk.calls().is_empty());
    }
}
