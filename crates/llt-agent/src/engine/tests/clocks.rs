use super::*;

const TWO: i64 = MONDAY + 2 * 60;
const THREE: i64 = MONDAY + 3 * 60;

fn starting_at(minute: i64, rules: Value) -> Test {
    let mut test = Test::prepare(json!([]));
    test.bench.minute.set(minute);
    test.send(Message::Ready { startup: false });
    test.send(Message::Rules(program(rules)));
    test
}

fn at(name: &str, time: &str) -> Value {
    json!({
        "name": name, "exclusive": false, "steps": [note(name)],
        "triggers": [{ "type": "time", "at": time, "days": ["mon"] }]
    })
}

fn within(name: &str, from: &str, to: &str) -> Value {
    json!({
        "name": name, "exclusive": false,
        "triggers": [{ "type": "time-range", "from": from, "to": to }],
        "steps": [delay(30), note(name)]
    })
}

impl Test {
    fn runs_at(&self) -> Vec<(String, i64)> {
        let runs = self.bench.runs.borrow();
        let time = |run: &Run| run.started / 60 - MONDAY;
        runs.iter()
            .map(|run| (run.rule.clone(), time(run)))
            .collect()
    }
}

fn expected(runs: &[(&str, i64)]) -> Vec<(String, i64)> {
    let named = |(name, minute): &(&str, i64)| ((*name).to_owned(), *minute);
    runs.iter().map(named).collect()
}

#[test]
fn times_run_once_when_the_clock_is_set_back() {
    let rules = json!([
        at("before", "01:30"),
        at("twice", "02:30"),
        at("after", "03:00")
    ]);
    let mut test = starting_at(TWO - 60, rules);
    test.bench.clock_change.set(Some((THREE, -60)));
    test.pass(4 * 3600);
    let once = [("before", 90), ("twice", 150), ("after", 240)];
    assert_eq!(test.runs_at(), expected(&once));
}

#[test]
fn a_time_that_was_slept_through_runs_when_it_comes_again() {
    let mut test = starting_at(TWO - 60, json!([at("twice", "02:30")]));
    test.bench.clock_change.set(Some((THREE, -60)));
    test.pass(600);
    test.send(Message::Sleep);
    test.bench.minute.set(THREE + 10);
    test.send(Message::Resume);
    test.pass(3600);
    assert_eq!(test.runs_at(), expected(&[("twice", 210)]));
}

#[test]
fn skipped_times_run_once_when_the_clock_is_set_forward() {
    let rules = json!([
        at("before", "01:59"),
        at("first", "02:00"),
        at("skipped", "02:30"),
        at("after", "03:00"),
        at("later", "03:30")
    ]);
    let mut test = starting_at(TWO - 60, rules);
    test.bench.clock_change.set(Some((TWO, 60)));
    test.pass(4 * 3600);
    let once = [
        ("before", 119),
        ("first", 120),
        ("skipped", 120),
        ("after", 120),
        ("later", 150),
    ];
    assert_eq!(test.runs_at(), expected(&once));
}

#[test]
fn time_ranges_follow_the_clock_on_the_wall() {
    let rules = || {
        json!([
            within("inside", "02:10", "02:40"),
            within("until", "22:00", "02:30"),
            within("across", "01:30", "03:30"),
            within("from", "02:30", "05:00")
        ])
    };
    let mut spring = starting_at(TWO - 60, rules());
    spring.bench.clock_change.set(Some((TWO, 60)));
    spring.pass(3 * 3600);
    let once = [("across", 90), ("from", 120)];
    assert_eq!(spring.runs_at(), expected(&once));
    assert_eq!(spring.notes(), ["across", "from"]);

    let mut autumn = starting_at(TWO - 60, rules());
    autumn.bench.clock_change.set(Some((THREE, -60)));
    autumn.pass(5 * 3600);
    let held = [
        ("across", 90),
        ("inside", 130),
        ("from", 150),
        ("until", 180),
        ("inside", 190),
        ("from", 210),
    ];
    assert_eq!(autumn.runs_at(), expected(&held));
}
