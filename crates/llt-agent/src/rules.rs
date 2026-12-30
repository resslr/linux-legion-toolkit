use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    spec::{self, Item, Kind},
    step::{self, NamedStep, Step},
    trigger::{self, Happening, Moment, Trigger},
    world::World,
};

pub const VERSION: u64 = 1;
const MAX_SIZE: usize = 256 * 1024;
const MAX_RULES: usize = 100;
const MAX_TRIGGERS: usize = 10;
const MAX_STEPS: usize = 50;
const MAX_NAME: usize = 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub version: u64,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub rules: Vec<Rule>,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            version: VERSION,
            enabled: true,
            rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(rename = "match", default)]
    pub matching: Match,
    #[serde(default)]
    pub triggers: Vec<Item>,
    pub steps: Vec<Item>,
    #[serde(default = "yes")]
    pub exclusive: bool,
    #[serde(default)]
    pub run_on_startup: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Match {
    #[default]
    All,
    Any,
}

fn yes() -> bool {
    true
}

pub fn parse(text: &str) -> Result<Document, String> {
    if text.len() > MAX_SIZE {
        return Err(format!(
            "The actions need more than {} KB.",
            MAX_SIZE / 1024
        ));
    }
    let mut value: Value =
        serde_json::from_str(text).map_err(|e| format!("This is not valid JSON: {e}."))?;
    match value.get("version").and_then(Value::as_u64) {
        Some(VERSION) => {}
        Some(newer) if newer > VERSION => {
            return Err("These actions come from a newer version of the toolkit.".into());
        }
        _ => return Err(format!("\"version\" must be {VERSION}.")),
    }
    let raw_rules = match value.get_mut("rules").map(Value::take) {
        Some(Value::Array(rules)) => rules,
        _ => return Err("\"rules\" must be a list.".into()),
    };
    if raw_rules.len() > MAX_RULES {
        return Err(format!("There can be {MAX_RULES} actions at most."));
    }
    value["rules"] = Value::Array(Vec::new());
    let mut document: Document = from_value(value)?;
    for (number, raw) in (1..).zip(raw_rules) {
        let named = raw.get("name").and_then(Value::as_str).unwrap_or_default();
        let place = if named.trim().is_empty() {
            format!("Action number {number}")
        } else {
            format!("Action {:?}", named.trim())
        };
        let rule = parse_rule(raw).map_err(|problem| format!("{place}{problem}"))?;
        document.rules.push(rule);
    }
    Ok(document)
}

pub fn read(text: &str) -> Result<(Document, Program), String> {
    let document = parse(text)?;
    let program = compile(&document)?;
    Ok((document, program))
}

pub fn parse_draft(text: &str) -> Result<Rule, String> {
    if text.len() > MAX_SIZE {
        return Err(format!(
            "The action needs more than {} KB.",
            MAX_SIZE / 1024
        ));
    }
    let raw = serde_json::from_str(text).map_err(|e| format!("This is not valid JSON: {e}."))?;
    let rule = parse_rule(raw).map_err(|problem| format!("The action{problem}"))?;
    if rule.triggers.len() > MAX_TRIGGERS || rule.steps.len() > MAX_STEPS {
        return Err(format!(
            "There can be {MAX_TRIGGERS} triggers and {MAX_STEPS} steps at most."
        ));
    }
    Ok(rule)
}

pub fn parse_rule(mut raw: Value) -> Result<Rule, String> {
    let mut items = |field: &str, one: &str| -> Result<Vec<Item>, String> {
        let Some(list) = raw.get_mut(field) else {
            return Ok(Vec::new());
        };
        let Value::Array(list) = std::mem::replace(list, Value::Array(Vec::new())) else {
            return Err(format!(": {field:?} must be a list."));
        };
        (1..)
            .zip(list)
            .map(|(number, item)| {
                from_value(item).map_err(|problem| format!(", {one} {number}: {problem}"))
            })
            .collect()
    };
    let triggers = items("triggers", "trigger")?;
    let steps = items("steps", "step")?;
    let mut rule: Rule = from_value(raw).map_err(|problem| format!(": {problem}"))?;
    rule.name = rule.name.trim().to_owned();
    rule.triggers = triggers;
    rule.steps = steps;
    Ok(rule)
}

fn from_value<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| format!("The data is not valid: {e}."))
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReadyRule {
    pub name: String,
    pub enabled: bool,
    pub matching: Match,
    pub triggers: Vec<Trigger>,
    pub trigger_kinds: Vec<String>,
    pub steps: Vec<NamedStep>,
    pub exclusive: bool,
    pub run_on_startup: bool,
}

impl ReadyRule {
    pub fn matched_by(&self, before: &World, after: &World, happening: Happening) -> Option<usize> {
        let starting = happening == Happening::Moment(Moment::Startup);
        let settled = |trigger: &Trigger| trigger.holds(after) == Some(true);
        let fires = |trigger: &Trigger| {
            trigger.fires(before, after, happening)
                || (starting && self.run_on_startup && settled(trigger))
        };
        let fired = self.triggers.iter().position(fires)?;
        let complete = match self.matching {
            Match::Any => true,
            Match::All => self
                .triggers
                .iter()
                .enumerate()
                .all(|(index, trigger)| index == fired || settled(trigger)),
        };
        complete.then_some(fired)
    }

    pub fn outdated(&self, fired: usize, before: &World, after: &World) -> bool {
        match self.matching {
            Match::Any => self.triggers[fired].ended(before, after),
            Match::All => self.triggers.iter().any(|t| t.ended(before, after)),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Program {
    pub enabled: bool,
    pub rules: Vec<ReadyRule>,
}

impl Program {
    pub fn active_triggers(&self) -> impl Iterator<Item = &Trigger> {
        self.rules
            .iter()
            .filter(|rule| self.enabled && rule.enabled)
            .flat_map(|rule| &rule.triggers)
    }

    pub fn all_steps(&self, name: &str) -> Vec<NamedStep> {
        let Some(rule) = self.rules.iter().find(|rule| rule.name == name) else {
            return Vec::new();
        };
        rule.steps
            .iter()
            .flat_map(|named| match &named.step {
                Step::QuickAction(other) => self.all_steps(other),
                _ => vec![named.clone()],
            })
            .collect()
    }
}

pub fn compile(document: &Document) -> Result<Program, String> {
    let (trigger_kinds, step_kinds) = (trigger::kinds(), step::kinds());
    let mut names = BTreeSet::new();
    let mut rules = Vec::new();
    for rule in &document.rules {
        if !names.insert(&rule.name) {
            return Err(format!("There are two actions called {:?}.", rule.name));
        }
        let ready = compile_rule(rule, &trigger_kinds, &step_kinds)
            .map_err(|problem| format!("Action {:?}{problem}", rule.name))?;
        rules.push(ready);
    }
    let mut lengths = BTreeMap::new();
    for rule in &document.rules {
        count_steps(&document.rules, rule, &mut Vec::new(), &mut lengths)
            .map_err(|problem| format!("Action {:?}{problem}", rule.name))?;
    }
    Ok(Program {
        enabled: document.enabled,
        rules,
    })
}

fn compile_rule(
    rule: &Rule,
    trigger_kinds: &[Kind<Trigger>],
    step_kinds: &[Kind<Step>],
) -> Result<ReadyRule, String> {
    let length = rule.name.chars().count();
    if !(1..=MAX_NAME).contains(&length) || rule.name.chars().any(char::is_control) {
        return Err(format!(
            ": A name needs 1 to {MAX_NAME} ordinary characters."
        ));
    }
    if rule.triggers.len() > MAX_TRIGGERS {
        return Err(format!(": There can be {MAX_TRIGGERS} triggers at most."));
    }
    if !(1..=MAX_STEPS).contains(&rule.steps.len()) {
        return Err(format!(": It needs 1 to {MAX_STEPS} steps."));
    }
    let triggers = read_all(&rule.triggers, "trigger", |item| {
        spec::read(trigger_kinds, item)
    })?;
    let steps = read_all(&rule.steps, "step", |item| step::read(step_kinds, item))?;
    if triggers
        .iter()
        .any(|trigger| matches!(trigger, Trigger::TimeRange { from, to, .. } if from == to))
    {
        return Err(": The two times must differ.".into());
    }
    let moments = triggers.iter().filter(|t| t.is_moment()).count();
    if rule.matching == Match::All && moments > 1 {
        return Err(
            ": A time, sunrise, sunset, a period, startup, sleep and resume never happen together, so match any of them instead of all."
                .into(),
        );
    }
    Ok(ReadyRule {
        name: rule.name.clone(),
        enabled: rule.enabled,
        matching: rule.matching,
        triggers,
        trigger_kinds: rule.triggers.iter().map(|item| item.kind.clone()).collect(),
        steps,
        exclusive: rule.exclusive,
        run_on_startup: rule.run_on_startup,
    })
}

fn read_all<T>(
    items: &[Item],
    one: &str,
    read: impl Fn(&Item) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    (1..)
        .zip(items)
        .map(|(number, item)| read(item).map_err(|problem| format!(", {one} {number}{problem}")))
        .collect()
}

fn count_steps<'a>(
    rules: &'a [Rule],
    rule: &'a Rule,
    path: &mut Vec<&'a str>,
    lengths: &mut BTreeMap<&'a str, usize>,
) -> Result<usize, String> {
    if let Some(length) = lengths.get(rule.name.as_str()) {
        return Ok(*length);
    }
    if path.contains(&rule.name.as_str()) {
        return Err(format!(
            ": The quick action {:?} would run itself.",
            rule.name
        ));
    }
    path.push(&rule.name);
    let mut length = 0;
    for item in &rule.steps {
        if item.kind != "quick-action" {
            length += 1;
            continue;
        }
        let name = item.text("name");
        let Some(other) = rules.iter().find(|r| r.name == name) else {
            return Err(format!(": There is no quick action {name:?}."));
        };
        if !other.triggers.is_empty() {
            return Err(format!(
                ": {name:?} has triggers, so it is not a quick action."
            ));
        }
        length += count_steps(rules, other, path, lengths)?;
    }
    if length > MAX_STEPS {
        return Err(format!(
            ": With its quick actions it has more than {MAX_STEPS} steps."
        ));
    }
    path.pop();
    lengths.insert(&rule.name, length);
    Ok(length)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn problem(rules: Value) -> String {
        let text = json!({ "version": 1, "rules": rules }).to_string();
        parse(&text)
            .and_then(|document| compile(&document))
            .unwrap_err()
    }

    fn with_step(step: Value) -> String {
        problem(json!([{ "name": "Test", "steps": [step] }]))
    }

    #[test]
    fn a_full_rule_survives_a_round_trip() {
        let document = json!({
            "version": 1,
            "enabled": false,
            "rules": [
                {
                    "name": "Evening",
                    "enabled": true,
                    "match": "any",
                    "triggers": [
                        { "type": "time", "at": "21:30", "days": ["mon", "sun"] },
                        { "type": "app-running", "apps": ["mpv", "vlc"] }
                    ],
                    "steps": [
                        { "type": "power-mode", "value": "quiet" },
                        { "type": "delay", "seconds": 3 },
                        { "type": "program", "command": ["notify-send", "a b", "$HOME; rm"] },
                        { "type": "quick-action", "name": "Dim" }
                    ],
                    "exclusive": false,
                    "run_on_startup": true
                },
                {
                    "name": "Dim",
                    "enabled": true,
                    "match": "all",
                    "triggers": [],
                    "steps": [{ "type": "screen-brightness", "percent": 20 }],
                    "exclusive": true,
                    "run_on_startup": false
                }
            ]
        });
        let parsed = parse(&document.to_string()).unwrap();
        assert_eq!(serde_json::to_value(&parsed).unwrap(), document);
        let program = compile(&parsed).unwrap();
        assert_eq!(program.all_steps("Evening").len(), 4);
        assert_eq!(
            program.rules[0].triggers[0],
            Trigger::Time {
                at: 21 * 60 + 30,
                days: vec![0, 6]
            }
        );
        assert_eq!(program.rules[0].steps[0].summary, "power-mode quiet");
        assert_eq!(program.rules[0].steps[0].label, "Power Mode: Quiet");
    }

    #[test]
    fn problems_name_the_rule_and_the_place() {
        assert_eq!(
            with_step(json!({ "type": "power-mode", "value": "turbo" })),
            "Action \"Test\", step 1 (Power Mode): Value cannot be \"turbo\". \
             The possible values are: quiet, balance, performance, extreme, godmode."
        );
        assert_eq!(
            with_step(json!({ "type": "delay" })),
            "Action \"Test\", step 1 (Delay): Duration is missing."
        );
        assert_eq!(
            with_step(json!({ "type": "delay", "seconds": 3, "minutes": 1 })),
            "Action \"Test\", step 1 (Delay): \"minutes\" is not a known field."
        );
        assert_eq!(
            with_step(json!({ "type": "explode" })),
            "Action \"Test\", step 1: \"explode\" is not a known type."
        );
        assert!(
            with_step(json!({ "value": 1 }))
                .starts_with("Action \"Test\", step 1: The data is not valid: missing")
        );
        assert!(
            problem(json!([{ "steps": [] }]))
                .starts_with("Action number 1: The data is not valid: missing")
        );
        assert!(problem(json!([{ "name": "A", "steps": [] }])).contains("needs 1 to 50 steps"));
        assert!(problem(json!([{ "name": "A", "steps": [], "x": 1 }])).contains("unknown field"));
    }

    #[test]
    fn gpu_mode_is_never_automatic() {
        assert!(
            with_step(json!({ "type": "hybrid-mode", "value": "on" })).contains("needs a restart")
        );
    }

    #[test]
    fn a_program_is_a_list_and_never_a_shell_line() {
        for command in [
            json!("rm -rf /"),
            json!([]),
            json!([" "]),
            json!([1]),
            json!(["a\u{0}"]),
        ] {
            let problem = with_step(json!({ "type": "program", "command": command }));
            assert!(problem.contains("Program and arguments"), "{problem}");
        }
    }

    #[test]
    fn a_rule_cannot_close_the_desktop() {
        let close = |app: &str| with_step(json!({ "type": "close-app", "apps": ["mpv", app] }));
        assert_eq!(
            close("plasmashell"),
            "Action \"Test\", step 1: plasmashell belongs to the desktop or to this toolkit, \
             so an action cannot close it."
        );
        assert!(close("KWin_Wayland").contains("cannot close it"));
        assert!(close("llt-agent").contains("cannot close it"));
    }

    #[test]
    fn a_sound_needs_its_full_path() {
        for file in ["", "a.wav", "../a.wav", "/a\n.wav\u{1}"] {
            let problem = with_step(json!({ "type": "play-sound", "file": file }));
            assert!(problem.contains("full path"), "{problem}");
        }
    }

    #[test]
    fn numbers_and_times_are_checked() {
        for (step, part) in [
            (json!({ "type": "delay", "seconds": 0 }), "1 to 3600 whole"),
            (
                json!({ "type": "delay", "seconds": 1.5 }),
                "1 to 3600 whole",
            ),
            (
                json!({ "type": "screen-brightness", "percent": 0 }),
                "from 1 to 100",
            ),
            (
                json!({ "type": "keyboard-brightness", "level": -1 }),
                "from 0 to 9",
            ),
        ] {
            assert!(with_step(step).contains(part));
        }
        let trigger = |trigger: Value| {
            problem(json!([{
                "name": "T",
                "triggers": [trigger],
                "steps": [{ "type": "delay", "seconds": 1 }]
            }]))
        };
        for at in ["8:00", "24:00", "12:60", "+1:00", ""] {
            assert!(trigger(json!({ "type": "time", "at": at })).contains("such as 08:30"));
        }
        assert!(
            trigger(json!({ "type": "time", "at": "08:00", "days": ["monday"] })).contains("Days")
        );
        assert!(
            trigger(json!({ "type": "time-range", "from": "08:00", "to": "08:00" }))
                .contains("must differ")
        );
    }

    #[test]
    fn moments_cannot_all_happen_together() {
        let rules = |matching: &str| {
            json!([{
                "name": "T",
                "match": matching,
                "triggers": [{ "type": "startup" }, { "type": "resume" }],
                "steps": [{ "type": "delay", "seconds": 1 }]
            }])
        };
        assert!(problem(rules("all")).contains("never happen together"));
        let text = json!({ "version": 1, "rules": rules("any") }).to_string();
        assert!(compile(&parse(&text).unwrap()).is_ok());
    }

    #[test]
    fn quick_actions_must_exist_and_never_loop() {
        let action = |name: &str, target: &str| {
            json!({
                "name": name,
                "steps": [{ "type": "quick-action", "name": target }]
            })
        };
        assert!(problem(json!([action("A", "B")])).contains("no quick action \"B\""));
        assert!(problem(json!([action("A", "A")])).contains("would run itself"));
        assert!(problem(json!([action("A", "B"), action("B", "A")])).contains("would run itself"));
        assert!(
            problem(json!([
                action("A", "B"),
                {
                    "name": "B",
                    "triggers": [{ "type": "startup" }],
                    "steps": [{ "type": "delay", "seconds": 1 }]
                }
            ]))
            .contains("has triggers")
        );
        assert!(
            problem(json!([
                { "name": "A", "steps": [{ "type": "delay", "seconds": 1 }] },
                { "name": " A ", "steps": [{ "type": "delay", "seconds": 1 }] }
            ]))
            .contains("two actions called \"A\"")
        );
    }

    #[test]
    fn nested_quick_actions_cannot_multiply_without_limit() {
        let mut rules = vec![json!({
            "name": "0",
            "steps": vec![json!({ "type": "delay", "seconds": 1 }); 10]
        })];
        for number in 1..9 {
            rules.push(json!({
                "name": number.to_string(),
                "steps": vec![
                    json!({ "type": "quick-action", "name": (number - 1).to_string() });
                    10
                ]
            }));
        }
        assert!(problem(json!(rules)).contains("more than 50 steps"));
    }

    #[test]
    fn versions_and_sizes_are_checked() {
        assert!(parse("{").unwrap_err().contains("not valid JSON"));
        assert!(parse("[]").unwrap_err().contains("\"version\" must be 1"));
        assert!(
            parse(r#"{"version": 2, "rules": []}"#)
                .unwrap_err()
                .contains("newer version")
        );
        assert!(
            parse(r#"{"version": 1}"#)
                .unwrap_err()
                .contains("\"rules\"")
        );
        assert!(parse(&" ".repeat(MAX_SIZE + 1)).unwrap_err().contains("KB"));
    }
}
