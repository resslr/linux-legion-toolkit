use super::*;

fn game(kind: &str) -> Value {
    json!({ "type": kind, "apps": ["game"] })
}

fn close() -> Value {
    json!({ "type": "close-app", "apps": ["game"] })
}

fn run(command: &[&str]) -> Value {
    json!({ "type": "program", "command": command })
}

fn named(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn launching(rules: Value) -> Test {
    let test = Test::new(rules);
    test.bench.launches.borrow_mut().running = named(&["game"]);
    test
}

impl Test {
    fn user_has_open(&mut self, apps: &[&str]) {
        self.bench.processes.borrow_mut().running = named(apps);
        self.pass(5);
    }

    fn count(&self, rule: &str, state: State) -> usize {
        let wanted = (rule.to_owned(), state);
        self.states().iter().filter(|seen| **seen == wanted).count()
    }
}

fn close_and_open(command: &[&str]) -> Value {
    json!([
        rule("Close", game("app-running"), json!([close()])),
        rule("Open", game("app-stopped"), json!([run(command)])),
    ])
}

#[test]
fn closing_and_starting_an_app_cannot_go_on_forever() {
    let mut test = launching(close_and_open(&["flatpak", "run", "org.example.Game"]));
    test.user_has_open(&["game"]);
    test.pass(600);
    assert_eq!(test.count("Close", State::Done), 1);
    assert_eq!(test.count("Open", State::Done), 1);
    assert_eq!(test.count("Close", State::Skipped), 1);
    test.user_has_open(&[]);
    assert_eq!(test.count("Open", State::Done), 2);
}

#[test]
fn an_app_started_by_a_script_is_known_by_its_unit() {
    let mut test = launching(close_and_open(&["/home/me/start.sh"]));
    test.bench.launches.borrow_mut().started_by_rules = named(&["game"]);
    test.user_has_open(&["game"]);
    test.pass(600);
    assert_eq!(test.count("Close", State::Done), 1);
    assert_eq!(test.count("Close", State::Skipped), 1);
}

#[test]
fn a_loop_nobody_can_explain_ends_in_a_pause() {
    let mut test = launching(close_and_open(&["/home/me/start.sh"]));
    test.user_has_open(&["game"]);
    test.pass(1100);
    assert_eq!(test.count("Close", State::Done), 20);
    assert_eq!(test.count("Close", State::Skipped), 1);
    let runs = test.bench.runs.borrow();
    let skipped = runs.iter().find(|run| run.state == State::Skipped);
    assert_eq!(
        skipped.unwrap().message.as_deref(),
        Some("It ran 20 times within 10 minutes, so it pauses for 10 minutes.")
    );
}

#[test]
fn a_rule_that_closes_its_own_app_still_finishes() {
    let restart = json!([rule(
        "Restart",
        game("app-running"),
        json!([close(), delay(10), note("after"), run(&["game"])])
    )]);
    for late in [false, true] {
        let mut test = launching(restart.clone());
        test.bench.closes_late.set(late);
        test.user_has_open(&["game"]);
        test.pass(4);
        test.bench.processes.borrow_mut().running.clear();
        test.pass(60);
        assert_eq!(test.notes(), ["after"]);
        assert_eq!(test.count("Restart", State::Done), 1);
        assert_eq!(test.count("Restart", State::Skipped), 1);
        test.user_has_open(&[]);
        test.user_has_open(&["game"]);
        assert_eq!(test.count("Restart", State::Running), 1);
    }
}

#[test]
fn an_app_opened_by_hand_after_a_failed_start_is_the_users_own() {
    let mut test = launching(close_and_open(&["game"]));
    let problem = "It was not found.".to_owned();
    test.bench
        .failing
        .borrow_mut()
        .insert("game".into(), problem);
    test.user_has_open(&["game"]);
    test.pass(5);
    assert_eq!(test.count("Open", State::Failed), 1);
    test.user_has_open(&["game"]);
    assert_eq!(test.count("Close", State::Done), 2);
}

#[test]
fn closing_and_starting_at_once_is_no_new_start() {
    let mut test = launching(json!([rule(
        "Restart",
        game("app-running"),
        json!([close(), run(&["game"])])
    )]));
    test.bench.launches.borrow_mut().running.clear();
    test.user_has_open(&["game"]);
    test.pass(5);
    test.user_has_open(&["game"]);
    test.pass(60);
    assert_eq!(test.count("Restart", State::Done), 1);
    assert_eq!(test.count("Restart", State::Skipped), 1);
}

#[test]
fn what_the_user_does_with_an_app_still_counts() {
    let mut test = Test::new(json!([rule(
        "Game",
        game("app-running"),
        json!([run(&["overlay", "--for", "game"]), delay(60), note("late")])
    )]));
    test.user_has_open(&["game"]);
    test.user_has_open(&[]);
    assert_eq!(test.count("Game", State::Stopped), 1);
    test.user_has_open(&["game"]);
    test.pass(60);
    assert_eq!(test.notes(), ["late"]);
    assert_eq!(test.count("Game", State::Done), 1);
}

#[test]
fn an_expected_change_counts_once_and_not_for_long() {
    let mut causes = Causes::default();
    let chain: Chain = named(&["Open"]);
    let close = Step::Desktop(DesktopStep::CloseApps(vec!["Game".into()]));
    let world = |running| World {
        apps: [("game".to_owned(), running)].into(),
        ..World::default()
    };
    let now = Duration::ZERO;
    causes.expect(&close, &world(false).apps, &chain, now);
    assert!(causes.take(&world(true), &world(false), now).is_empty());
    causes.expect(&close, &world(true).apps, &chain, now);
    assert!(causes.take(&world(false), &world(true), now).is_empty());
    for _ in 0..2 {
        causes.scanned(&BTreeSet::new());
    }
    assert_eq!(causes.take(&world(true), &world(false), now), chain);
    assert!(causes.take(&world(true), &world(false), now).is_empty());
    causes.expect(&close, &world(true).apps, &chain, now);
    for _ in 0..4 {
        causes.scanned(&BTreeSet::new());
    }
    assert!(causes.take(&world(true), &world(false), now).is_empty());
}

#[test]
fn slow_fights_over_the_wifi_end_in_a_pause() {
    let wifi = |value: &str| json!({ "type": "wifi", "value": value });
    let mut test = Test::new(json!([
        rule("Off", on("wifi-connected"), json!([wifi("off")])),
        rule("On", on("wifi-disconnected"), json!([wifi("on")])),
    ]));
    let networks = |names: &[&str]| {
        let names = named(names);
        Message::saw(move |world| world.wifi = Some(names))
    };
    test.send(networks(&[]));
    for _ in 0..40 {
        test.send(networks(&["Home"]));
        test.pass(1);
        test.send(networks(&[]));
        test.pass(12);
    }
    assert_eq!(test.count("Off", State::Done), 20);
    assert_eq!(test.count("Off", State::Skipped), 1);
}

#[test]
fn someone_at_the_laptop_does_not_reach_the_slow_limit() {
    let mut test = Test::new(json!([
        rule("Plug", on("charger-connected"), json!([note("in")])),
        rule(
            "Away",
            json!({ "type": "user-inactive", "after": 10 }),
            json!([note("away")])
        ),
    ]));
    for _ in 0..15 {
        test.charger(false);
        test.pass(20);
        test.charger(true);
        test.pass(20);
    }
    assert_eq!(test.notes().len(), 15);
    for _ in 0..40 {
        for idle in [true, false] {
            test.send(Message::saw(move |world| {
                world.idle.insert(10, idle);
            }));
            test.pass(10);
        }
    }
    assert_eq!(test.notes().len(), 55);
}
