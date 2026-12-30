use std::{collections::BTreeSet, time::Duration};

use serde::Serialize;

use crate::{
    desktop_step::DesktopStep,
    rules::{Document, Match, Program, Rule},
    spec::{self, Kind},
    step::{self, NamedStep, Step},
    trigger::{self, Moment, Trigger},
};

const SLEEP_LIMIT: Duration = Duration::from_secs(5);
const SLEEP_IS_NEAR: &str = "The laptop goes to sleep after 5 seconds, even if steps are left.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Warning {
    pub rule: String,
    pub message: String,
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Note {
    pub part: Part,
    pub place: usize,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Steps,
    Match,
}

impl Warning {
    pub fn of(rule: &str, message: String, notes: Vec<Note>) -> Self {
        Self {
            rule: rule.to_owned(),
            message,
            notes,
        }
    }
}

struct Readable<'a> {
    rule: &'a Rule,
    triggers: Vec<(String, Trigger)>,
    steps: Vec<(usize, NamedStep)>,
}

pub struct Adviser<'a> {
    program: &'a Program,
    triggers: Vec<Kind<Trigger>>,
    steps: Vec<Kind<Step>>,
}

impl<'a> Adviser<'a> {
    pub fn new(program: &'a Program) -> Self {
        Self {
            program,
            triggers: trigger::kinds(),
            steps: step::kinds(),
        }
    }

    pub fn all(&self, document: &Document) -> Vec<Warning> {
        document
            .rules
            .iter()
            .flat_map(|rule| self.one(rule))
            .collect()
    }

    pub fn one(&self, rule: &Rule) -> Vec<Warning> {
        let known = self.readable(rule);
        [
            never_together(&known),
            power_mode_too_late(&known),
            resolution_too_late(&known),
            skipped_on_startup(&known),
            too_slow_for_sleep(&known),
        ]
        .into_iter()
        .flatten()
        .map(|(message, notes)| Warning::of(&rule.name, message, notes))
        .collect()
    }

    fn readable<'r>(&self, rule: &'r Rule) -> Readable<'r> {
        let triggers = rule.triggers.iter().filter_map(|item| {
            let kind = spec::find(&self.triggers, item).ok()?;
            Some((kind.show(item), kind.read(item).ok()?))
        });
        let steps = rule.steps.iter().enumerate().flat_map(|(place, item)| {
            let own = step::read(&self.steps, item).ok();
            let parts = match own {
                Some(NamedStep {
                    step: Step::QuickAction(name),
                    ..
                }) => self.program.all_steps(&name),
                own => own.into_iter().collect(),
            };
            parts.into_iter().map(move |step| (place, step))
        });
        Readable {
            rule,
            triggers: triggers.collect(),
            steps: steps.collect(),
        }
    }
}

type Advice = Option<(String, Vec<Note>)>;

fn beside_steps(places: impl IntoIterator<Item = usize>, text: &str) -> Vec<Note> {
    let places: BTreeSet<_> = places.into_iter().collect();
    places
        .into_iter()
        .map(|place| Note {
            part: Part::Steps,
            place,
            text: text.to_owned(),
        })
        .collect()
}

fn never_together(known: &Readable) -> Advice {
    if known.rule.matching != Match::All {
        return None;
    }
    let pairs = known
        .triggers
        .iter()
        .enumerate()
        .flat_map(|(index, first)| known.triggers[index + 1..].iter().map(move |b| (first, b)));
    let mut opposite = pairs.filter(|(first, second)| first.1.excludes(&second.1));
    let ((first, _), (second, _)) = opposite.next()?;
    let text = if first == second {
        format!("\"{first}\" cannot apply twice at once, so this action never runs by itself.")
    } else {
        format!(
            "\"{first}\" and \"{second}\" never apply at the same time, \
             so this action never runs by itself."
        )
    };
    let note = Note {
        part: Part::Match,
        place: 0,
        text: text.clone(),
    };
    Some((text, vec![note]))
}

fn before_the_last(
    known: &Readable,
    early: impl Fn(&Step) -> bool,
    late: impl Fn(&Step) -> bool,
) -> Option<Vec<usize>> {
    let last = known.steps.iter().rposition(|(_, s)| late(&s.step))?;
    let places: Vec<_> = known.steps[..last]
        .iter()
        .filter(|(_, s)| early(&s.step))
        .map(|(place, _)| *place)
        .collect();
    (!places.is_empty()).then_some(places)
}

fn power_mode_too_late(known: &Readable) -> Advice {
    let places = before_the_last(
        known,
        |step| matches!(step, Step::ScreenBrightness(_) | Step::RefreshRate(_)),
        Step::changes_power_mode,
    )?;
    Some((
        "Changing the power mode can change the display too, so put it before the display steps."
            .into(),
        beside_steps(
            places,
            "A later step changes the power mode, which can undo this. Move that step up.",
        ),
    ))
}

fn resolution_too_late(known: &Readable) -> Advice {
    let places = before_the_last(
        known,
        |step| matches!(step, Step::RefreshRate(_)),
        |step| matches!(step, Step::Desktop(DesktopStep::Resolution(_))),
    )?;
    Some((
        "Changing the resolution can change the refresh rate, so put it before that step.".into(),
        beside_steps(
            places,
            "A later step changes the resolution, which can undo this. Move that step up.",
        ),
    ))
}

fn skipped_on_startup(known: &Readable) -> Advice {
    let startup = Trigger::Moment(Moment::Startup);
    if !known.rule.run_on_startup && known.triggers.iter().all(|(_, t)| *t != startup) {
        return None;
    }
    let skipped: Vec<_> = known
        .steps
        .iter()
        .filter(|(_, s)| s.step.is_skipped_on_startup())
        .collect();
    let mut labels: Vec<_> = skipped.iter().map(|(_, s)| s.label.as_str()).collect();
    labels.dedup();
    let message = match labels.len() {
        0 => return None,
        1 => format!(
            "For safety, this step is skipped on startup: {}.",
            labels[0]
        ),
        _ => format!(
            "For safety, these steps are skipped on startup: {}.",
            labels.join(", ")
        ),
    };
    let notes = skipped.iter().flat_map(|(place, step)| {
        let whole = known.rule.steps[*place].kind != "quick-action";
        let text = match whole {
            true => "For safety, this step is skipped on startup.".to_owned(),
            false => format!("For safety, {} is skipped on startup.", step.label),
        };
        beside_steps([*place], &text)
    });
    Some((message, notes.collect()))
}

fn too_slow_for_sleep(known: &Readable) -> Advice {
    let sleep = Trigger::Moment(Moment::Sleep);
    if known.triggers.iter().all(|(_, t)| *t != sleep) {
        return None;
    }
    let mut waiting = Duration::ZERO;
    let (place, _) = known.steps.iter().find(|(_, s)| {
        if let Step::Delay(time) = s.step {
            waiting += time;
        }
        waiting >= SLEEP_LIMIT
    })?;
    Some((SLEEP_IS_NEAR.into(), beside_steps([*place], SLEEP_IS_NEAR)))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::rules;

    fn advice(rule: Value) -> Vec<Warning> {
        let dim = json!({ "name": "Off", "steps": [{ "type": "wifi", "value": "off" }] });
        let saved = json!({ "version": 1, "rules": [dim] }).to_string();
        let (_, program) = rules::read(&saved).unwrap();
        Adviser::new(&program).one(&rules::parse_rule(rule).unwrap())
    }

    fn notes(warning: &Warning) -> Vec<(Part, usize)> {
        warning.notes.iter().map(|n| (n.part, n.place)).collect()
    }

    #[test]
    fn steps_in_a_bad_order_are_pointed_out() {
        let found = advice(json!({ "name": "T", "steps": [
            { "type": "delay", "seconds": 1 },
            { "type": "refresh-rate", "hertz": 60 },
            { "type": "resolution", "size": "1920x1200" },
            { "type": "screen-brightness", "percent": 50 },
            { "type": "power-mode", "value": "quiet" }
        ]}));
        assert_eq!(found.len(), 2);
        assert!(found[0].message.contains("power mode"));
        assert_eq!(notes(&found[0]), [(Part::Steps, 1), (Part::Steps, 3)]);
        assert!(found[1].message.contains("resolution"));
        assert_eq!(notes(&found[1]), [(Part::Steps, 1)]);
    }

    #[test]
    fn steps_skipped_on_startup_are_named_as_people_see_them() {
        let steps = json!([
            { "type": "wifi", "value": "off" },
            { "type": "delay", "seconds": 0 },
            { "type": "close-app", "apps": ["mpv", "a b"] },
            { "type": "quick-action", "name": "Off" }
        ]);
        let quiet = advice(json!({ "name": "T", "steps": steps }));
        assert!(quiet.is_empty());
        let found = advice(json!({ "name": "T", "run_on_startup": true, "steps": steps }));
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].message,
            "For safety, these steps are skipped on startup: \
             Wi-Fi: Off, Close App: mpv, a b, Wi-Fi: Off."
        );
        let places: Vec<_> = found[0].notes.iter().map(|note| note.place).collect();
        assert_eq!(places, [0, 2, 3]);
        assert_eq!(
            found[0].notes[2].text,
            "For safety, Wi-Fi: Off is skipped on startup."
        );
    }

    #[test]
    fn a_long_wait_before_sleep_is_pointed_out_where_it_gets_too_long() {
        let found = advice(json!({
            "name": "T",
            "triggers": [{ "type": "sleep" }],
            "steps": [
                { "type": "delay", "seconds": 3 },
                { "type": "delay", "seconds": 2 },
                { "type": "delay", "seconds": 2 }
            ]
        }));
        assert_eq!(notes(&found[0]), [(Part::Steps, 1)]);
    }

    #[test]
    fn triggers_that_exclude_each_other_are_pointed_out() {
        let rule = |matching: &str, triggers: Value| json!({ "name": "", "match": matching, "triggers": triggers, "steps": [] });
        let opposite = json!([
            { "type": "time", "at": "" },
            { "type": "battery-below", "percent": 50 },
            { "type": "charger-connected" },
            { "type": "charger-disconnected" }
        ]);
        let found = advice(rule("all", opposite.clone()));
        assert_eq!(
            found[0].message,
            "\"When AC power adapter is connected\" and \"When AC power adapter is disconnected\" \
             never apply at the same time, so this action never runs by itself."
        );
        assert_eq!(notes(&found[0]), [(Part::Match, 0)]);
        assert!(advice(rule("any", opposite)).is_empty());
        let modes = json!([
            { "type": "power-mode", "mode": "quiet" },
            { "type": "power-mode", "mode": "balance" }
        ]);
        let found = advice(rule("all", modes));
        assert!(found[0].message.contains("changed: Quiet\" and"));
    }

    #[test]
    fn rules_that_cannot_run_are_still_accepted() {
        let text = json!({ "version": 1, "rules": [{
            "name": "T",
            "triggers": [{ "type": "lid-opened" }, { "type": "lid-closed" }],
            "steps": [{ "type": "delay", "seconds": 1 }]
        }]});
        let (document, program) = rules::read(&text.to_string()).unwrap();
        assert_eq!(Adviser::new(&program).all(&document).len(), 1);
    }
}
