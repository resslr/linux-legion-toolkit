use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const KEYS_NAME: &str = "io.github.LinuxLegionToolkit.Keys";
pub const KEYS_PATH: &str = "/io/github/LinuxLegionToolkit/Keys";
pub const NUMBER_PAD: [u16; 10] = [82, 79, 80, 81, 75, 76, 77, 71, 72, 73];
pub const VERSION: u64 = 1;
pub const MAX_SIZE: usize = 4 * 1024 * 1024;
pub const MAX_EVENTS: usize = 2000;
pub const MAX_REPEAT: u8 = 10;
pub const MAX_DELAY: u32 = 60_000;
pub const MAX_LENGTH: Duration = Duration::from_secs(300);
pub const KEYS: std::ops::RangeInclusive<u16> = 1..=248;
pub const BUTTONS: std::ops::RangeInclusive<u16> = 0x110..=0x117;
const MAX_STEPS: i32 = 100;
const MAX_MOVE: i32 = 20_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub listening: bool,
    pub keyboards: usize,
    pub occupied: usize,
    pub unusable: usize,
    pub playing: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub version: u64,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub macros: BTreeMap<u8, Macro>,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            version: VERSION,
            enabled: false,
            macros: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Macro {
    #[serde(default = "once")]
    pub repeat: u8,
    #[serde(default)]
    pub ignore_delays: bool,
    pub events: Vec<Event>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    #[serde(default)]
    pub delay: u32,
    #[serde(flatten)]
    pub input: Input,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Input {
    Key { code: u16, pressed: bool },
    Button { code: u16, pressed: bool },
    Wheel { axis: Axis, steps: i32 },
    Move { x: i32, y: i32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Axis {
    Vertical,
    Horizontal,
}

fn once() -> u8 {
    1
}

impl Input {
    pub fn held(self) -> Option<(Self, bool)> {
        match self {
            Self::Key { code, pressed } => Some((
                Self::Key {
                    code,
                    pressed: false,
                },
                pressed,
            )),
            Self::Button { code, pressed } => Some((
                Self::Button {
                    code,
                    pressed: false,
                },
                pressed,
            )),
            _ => None,
        }
    }

    fn check(self) -> Result<(), String> {
        let within = |value: i32, most: i32| (-most..=most).contains(&value);
        match self {
            Self::Key { code, .. } if NUMBER_PAD.contains(&code) => {
                Err("Number pad digits start macros, so a macro cannot press them.".into())
            }
            Self::Key { code, .. } if !KEYS.contains(&code) => {
                Err(format!("There is no key with the code {code}."))
            }
            Self::Button { code, .. } if !BUTTONS.contains(&code) => {
                Err(format!("There is no mouse button with the code {code}."))
            }
            Self::Wheel { steps, .. } if steps == 0 || !within(steps, MAX_STEPS) => Err(format!(
                "The wheel can turn 1 to {MAX_STEPS} steps at once."
            )),
            Self::Move { x, y } if !within(x, MAX_MOVE) || !within(y, MAX_MOVE) => Err(format!(
                "The pointer can move {MAX_MOVE} pixels at most at once."
            )),
            _ => Ok(()),
        }
    }
}

impl Macro {
    pub fn delay(&self, event: &Event) -> Duration {
        if self.ignore_delays {
            Duration::ZERO
        } else {
            Duration::from_millis(event.delay.into())
        }
    }

    pub fn uses_mouse(&self) -> bool {
        self.events
            .iter()
            .any(|event| !matches!(event.input, Input::Key { .. }))
    }

    fn check(&self) -> Result<(), String> {
        if !(1..=MAX_REPEAT).contains(&self.repeat) {
            return Err(format!("It can be repeated 1 to {MAX_REPEAT} times."));
        }
        if !(1..=MAX_EVENTS).contains(&self.events.len()) {
            return Err(format!("It needs 1 to {MAX_EVENTS} events."));
        }
        let mut down = Vec::new();
        for (number, event) in (1..).zip(&self.events) {
            let problem = |text: String| format!("Event {number}: {text}");
            event.input.check().map_err(problem)?;
            if event.delay > MAX_DELAY {
                return Err(problem(format!(
                    "The delay can be {} seconds at most.",
                    MAX_DELAY / 1000
                )));
            }
            match event.input.held() {
                Some((up, true)) if down.contains(&up) => {
                    return Err(problem("It is pressed already.".into()));
                }
                Some((up, true)) => down.push(up),
                Some((up, false)) => {
                    let place = down
                        .iter()
                        .position(|held| *held == up)
                        .ok_or_else(|| problem("It is released before it is pressed.".into()))?;
                    down.remove(place);
                }
                None => {}
            }
        }
        if !down.is_empty() {
            return Err("A key or button is pressed and never released.".into());
        }
        let once: u64 = self.events.iter().map(|event| u64::from(event.delay)).sum();
        if Duration::from_millis(once) > MAX_LENGTH {
            return Err(format!(
                "It can last {} minutes at most.",
                MAX_LENGTH.as_secs() / 60
            ));
        }
        Ok(())
    }
}

impl Document {
    pub fn numbers(&self) -> BTreeSet<u8> {
        self.macros.keys().copied().collect()
    }

    pub fn contents(&self) -> Vec<Vec<Event>> {
        let recorded = self.macros.values();
        recorded.map(|found| found.events.clone()).collect()
    }

    pub fn new_numbers(&self, allowed: &[Vec<Event>]) -> Vec<u8> {
        let recorded = self.macros.iter();
        recorded
            .filter(|(_, found)| !allowed.contains(&found.events))
            .map(|(number, _)| *number)
            .collect()
    }

    pub fn uses_mouse(&self) -> bool {
        self.macros.values().any(Macro::uses_mouse)
    }

    pub fn wanted(&self) -> bool {
        self.enabled && !self.macros.is_empty()
    }
}

pub fn parse(text: &str) -> Result<Document, String> {
    if text.len() > MAX_SIZE {
        return Err(format!(
            "The macros need more than {} MB.",
            MAX_SIZE / 1024 / 1024
        ));
    }
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("This is not valid JSON: {e}."))?;
    match value.get("version").and_then(Value::as_u64) {
        Some(VERSION) => {}
        Some(newer) if newer > VERSION => {
            return Err("These macros come from a newer version of the toolkit.".into());
        }
        _ => return Err(format!("\"version\" must be {VERSION}.")),
    }
    let document: Document =
        serde_json::from_value(value).map_err(|e| format!("The data is not valid: {e}."))?;
    for (number, recorded) in &document.macros {
        if *number > 9 {
            return Err(format!(
                "There is no key {number} on the number pad. Use 0 to 9."
            ));
        }
        recorded
            .check()
            .map_err(|problem| format!("Macro {number}: {problem}"))?;
    }
    Ok(document)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn with_events(events: &Value) -> Result<Document, String> {
        let text = json!({ "version": 1, "macros": { "1": { "events": events } } });
        parse(&text.to_string())
    }

    fn key(code: u16, pressed: bool) -> Value {
        json!({ "type": "key", "code": code, "pressed": pressed, "delay": 5 })
    }

    #[test]
    fn a_document_survives_saving() {
        let text = json!({
            "version": 1,
            "enabled": true,
            "macros": { "0": { "repeat": 2, "ignore_delays": true, "events": [
                { "type": "key", "code": 30, "pressed": true, "delay": 0 },
                { "type": "key", "code": 30, "pressed": false, "delay": 70 },
                { "type": "button", "code": 272, "pressed": true, "delay": 1 },
                { "type": "move", "x": -4, "y": 9, "delay": 8 },
                { "type": "button", "code": 272, "pressed": false, "delay": 1 },
                { "type": "wheel", "axis": "vertical", "steps": -1, "delay": 3 }
            ] } }
        });
        let document = parse(&text.to_string()).unwrap();
        assert_eq!(serde_json::to_value(&document).unwrap(), text);
        assert!(document.uses_mouse() && document.wanted());
        let recorded = &document.macros[&0];
        assert_eq!(recorded.delay(&recorded.events[1]), Duration::ZERO);
    }

    #[test]
    fn the_largest_file_can_be_read_again() {
        let event = |pressed| Event {
            delay: 150,
            input: Input::Button { code: 272, pressed },
        };
        let recorded = Macro {
            repeat: 10,
            ignore_delays: false,
            events: [event(true), event(false)].repeat(MAX_EVENTS / 2),
        };
        let document = Document {
            macros: (0..=9).map(|number| (number, recorded.clone())).collect(),
            ..Document::default()
        };
        let text = serde_json::to_string_pretty(&document).unwrap();
        assert_eq!(parse(&text).unwrap(), document);
    }

    #[test]
    fn what_goes_down_must_come_up() {
        assert!(with_events(&json!([key(30, true), key(30, false)])).is_ok());
        for (events, problem) in [
            (json!([]), "1 to 2000 events"),
            (json!([key(30, true)]), "never released"),
            (json!([key(30, false)]), "Event 1: It is released before"),
            (
                json!([key(30, true), key(30, true)]),
                "Event 2: It is pressed already",
            ),
            (json!([key(0, true)]), "no key with the code 0"),
            (json!([key(79, true)]), "Number pad digits"),
            (
                json!([{ "type": "button", "code": 30, "pressed": true }]),
                "no mouse button",
            ),
            (
                json!([{ "type": "wheel", "axis": "vertical", "steps": 0 }]),
                "The wheel",
            ),
            (
                json!([{ "type": "move", "x": 1, "y": 30000 }]),
                "20000 pixels",
            ),
            (
                json!([{ "type": "move", "x": 1, "y": 1, "delay": 60001 }]),
                "60 seconds",
            ),
            (json!([{ "type": "shell" }]), "not valid"),
        ] {
            let found = with_events(&events).unwrap_err();
            assert!(found.contains(problem), "{found}");
        }
    }

    #[test]
    fn a_macro_cannot_last_forever() {
        let events = vec![json!({ "type": "move", "x": 1, "y": 1, "delay": 60000 }); 6];
        assert!(
            with_events(&json!(events))
                .unwrap_err()
                .contains("5 minutes")
        );
        let text = |body: Value| body.to_string();
        assert!(
            parse(&text(json!({ "version": 2 })))
                .unwrap_err()
                .contains("newer")
        );
        assert!(parse("{").unwrap_err().contains("JSON"));
        let one = json!({ "repeat": 11, "events": [] });
        let many = parse(&text(json!({ "version": 1, "macros": { "1": one } }))).unwrap_err();
        assert!(many.contains("1 to 10 times"));
        let beyond = json!({ "events": [{ "type": "move", "x": 1, "y": 1 }] });
        let missing = parse(&text(json!({ "version": 1, "macros": { "10": beyond } })));
        assert!(missing.unwrap_err().contains("no key 10"));
    }
}
