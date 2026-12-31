use crate::{
    spec::{Field, Input, Kind},
    step::Step,
    trigger::Trigger,
};

pub const REASON: &str = "The toolkit no longer supports this.";

const TRIGGERS: [(&str, &str, Option<&str>); 2] = [
    (
        "low-wattage-charger-connected",
        "When low wattage AC power adapter is connected",
        None,
    ),
    ("gpu-mode", "When GPU Working Mode is changed", Some("mode")),
];

const STEPS: [(&str, &str); 7] = [
    ("instant-boot", "Instant Boot"),
    ("flip-to-start", "Flip To Start"),
    ("over-drive", "Over Drive"),
    ("win-key", "Windows Key Lock"),
    ("touchpad-lock", "Touchpad Lock"),
    ("panel-logo-backlight", "Panel logo backlight"),
    ("ports-backlight", "Ports backlight"),
];

pub fn contains(kind: &str) -> bool {
    TRIGGERS.iter().any(|(id, ..)| *id == kind) || STEPS.iter().any(|(id, _)| *id == kind)
}

pub fn triggers() -> impl Iterator<Item = Kind<Trigger>> {
    TRIGGERS.into_iter().map(|(id, label, field)| {
        let fields = field.map(any_value).into_iter().collect();
        Kind::new(id, label, fields, |_| Trigger::Retired)
    })
}

pub fn steps() -> impl Iterator<Item = Kind<Step>> {
    STEPS
        .into_iter()
        .map(|(id, label)| Kind::new(id, label, vec![any_value("value")], |_| Step::Retired))
}

fn any_value(id: &'static str) -> Field {
    Field::new(id, "Value", Input::Choice { known: vec![] })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{rules, world::World};

    #[test]
    fn old_actions_still_load_but_never_start_by_themselves() {
        let steps: Vec<_> = STEPS
            .iter()
            .map(|(kind, _)| json!({ "type": kind, "value": "on" }))
            .collect();
        let text = json!({ "version": 1, "rules": [{
            "name": "Old",
            "triggers": [
                { "type": "low-wattage-charger-connected" },
                { "type": "gpu-mode", "mode": "off" }
            ],
            "steps": steps
        }]});
        let (document, program) = rules::read(&text.to_string()).unwrap();
        assert_eq!(document.rules[0].steps.len(), STEPS.len());
        let rule = &program.rules[0];
        assert!(rule.steps.iter().all(|named| named.step == Step::Retired));
        let world = World::default();
        assert!(rule.triggers.iter().all(|t| t.holds(&world).is_none()));
    }
}
