use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashMap},
    rc::Rc,
};

use serde_json::{Value, json};

use super::*;
use crate::{
    desktop_step::DesktopStep,
    rules::{compile, parse},
};

mod causes;
mod clocks;
mod surroundings;

const MONDAY: i64 = 4 * 1440;

#[derive(Default)]
struct Bench {
    now: Cell<Duration>,
    slept: Cell<Duration>,
    minute: Cell<i64>,
    hardware: RefCell<Hardware>,
    low_wattage: Cell<Option<bool>>,
    wattage_looks: Cell<u32>,
    processes: RefCell<Processes>,
    scans: Cell<u32>,
    after_scan: RefCell<Option<Hardware>>,
    performed: RefCell<Vec<Step>>,
    launches: RefCell<Processes>,
    closes_late: Cell<bool>,
    clock_change: Cell<Option<(i64, i64)>>,
    after_preset: RefCell<Option<Hardware>>,
    failing: RefCell<HashMap<String, String>>,
    asleep_mode: RefCell<Option<String>>,
    holding: Cell<bool>,
    macros: RefCell<Vec<String>>,
    playing: Cell<Option<Playing>>,
    place: Cell<Option<Place>>,
    wanted: RefCell<Vec<Wanted>>,
    usb: RefCell<BTreeSet<String>>,
    preset: RefCell<Option<String>>,
    preset_reads: Cell<u32>,
    gpu_modes: RefCell<GpuModes>,
    runs: RefCell<Vec<Run>>,
}

impl Bench {
    fn wall_seconds(&self) -> u64 {
        (self.now.get() + self.slept.get()).as_secs()
    }
}

struct Shared(Rc<Bench>);

impl Host for Shared {
    fn hardware(&self) -> Hardware {
        self.0.hardware.borrow().clone()
    }

    fn low_wattage_charger(&self) -> Option<bool> {
        self.0.wattage_looks.set(self.0.wattage_looks.get() + 1);
        self.0.low_wattage.get()
    }

    fn processes(&self, names: &BTreeSet<String>) -> Processes {
        self.0.scans.set(self.0.scans.get() + 1);
        if let Some(changed) = self.0.after_scan.borrow_mut().take() {
            *self.0.hardware.borrow_mut() = changed;
        }
        let mut seen = self.0.processes.borrow().clone();
        seen.running.retain(|name| names.contains(name));
        seen
    }

    fn perform(&self, step: &Step) -> Outcome {
        self.0.performed.borrow_mut().push(step.clone());
        if let Step::Program(command) = step {
            if let Some(problem) = self.0.failing.borrow().get(&command[0]) {
                return Err(problem.clone());
            }
            let launched = self.0.launches.borrow().clone();
            let mut processes = self.0.processes.borrow_mut();
            processes.running.extend(launched.running);
            processes.started_by_rules.extend(launched.started_by_rules);
        }
        if let Step::Desktop(DesktopStep::CloseApps(names)) = step
            && !self.0.closes_late.get()
        {
            let mut processes = self.0.processes.borrow_mut();
            processes.running.retain(|name| !names.contains(name));
        }
        if let Step::Desktop(_) = step {
            return Ok(Some("It worked.".into()));
        }
        if let Step::Feature(id, value) = step {
            if let Some(problem) = self.0.failing.borrow().get(value) {
                return Err(problem.clone());
            }
            if id.name() == "power-mode" {
                let seen = self.0.asleep_mode.borrow_mut().take();
                self.0.hardware.borrow_mut().power_mode = seen.or(Some(value.clone()));
            }
        }
        Ok(None)
    }

    fn hold_sleep(&self, hold: bool) {
        self.0.holding.set(hold);
    }

    fn play_macro(&self, playing: Playing) -> Result<(), String> {
        let number = playing.number;
        self.0.macros.borrow_mut().push(format!("play {number}"));
        if number == 0 {
            return Err("There is no macro.".into());
        }
        self.0.playing.set(Some(playing));
        Ok(())
    }

    fn stop_macro(&self, number: u8) {
        self.0.macros.borrow_mut().push(format!("stop {number}"));
    }

    fn follow_desktop(&self, wanted: &Wanted) -> Seen {
        self.0.wanted.borrow_mut().push(wanted.clone());
        Seen {
            idle: wanted.idle.iter().map(|time| (*time, false)).collect(),
            displays_on: wanted.displays.then_some(true),
            hdr: wanted.hdr.then_some(false),
        }
    }

    fn usb_devices(&self) -> BTreeSet<String> {
        self.0.usb.borrow().clone()
    }

    fn active_preset(&self) -> Option<String> {
        self.0.preset_reads.set(self.0.preset_reads.get() + 1);
        if let Some(changed) = self.0.after_preset.borrow_mut().take() {
            *self.0.hardware.borrow_mut() = changed;
        }
        self.0.preset.borrow().clone()
    }

    fn gpu_modes(&self) -> GpuModes {
        self.0.gpu_modes.borrow().clone()
    }
}

impl Clock for Shared {
    fn now(&self) -> Duration {
        self.0.now.get()
    }

    fn local(&self, minute: i64) -> LocalTime {
        LocalTime(match self.0.clock_change.get() {
            Some((at, shift)) if minute >= at => minute + shift,
            _ => minute,
        })
    }

    fn second_of_day(&self) -> u32 {
        let minute = u32::from(self.local(self.0.minute.get()).minute_of_day());
        minute * 60 + u32::try_from(self.0.wall_seconds() % 60).unwrap()
    }

    fn unix(&self) -> i64 {
        self.0.minute.get() * 60 + i64::try_from(self.0.wall_seconds() % 60).unwrap()
    }

    fn place(&self) -> Option<Place> {
        self.0.place.get()
    }
}

impl Reporter for Shared {
    fn report(&self, run: &Run) {
        let mut runs = self.0.runs.borrow_mut();
        match runs.iter_mut().find(|known| known.id == run.id) {
            Some(known) => known.clone_from(run),
            None => runs.push(run.clone()),
        }
    }
}

struct Test {
    bench: Rc<Bench>,
    engine: Engine<Shared, Shared, Shared>,
}

fn program(rules: Value) -> Program {
    let text = json!({ "version": 1, "rules": rules }).to_string();
    compile(&parse(&text).unwrap()).unwrap()
}

fn rule(name: &str, trigger: Value, steps: Value) -> Value {
    json!({ "name": name, "triggers": [trigger], "steps": steps })
}

fn mode(value: &str) -> Value {
    json!({ "type": "power-mode", "value": value })
}

fn note(text: &str) -> Value {
    json!({ "type": "notification", "text": text })
}

fn delay(seconds: u32) -> Value {
    json!({ "type": "delay", "seconds": seconds })
}

fn on(kind: &str) -> Value {
    json!({ "type": kind })
}

fn lid(closed: bool) -> Message {
    Message::saw(move |world| world.lid_closed = Some(closed))
}

fn locked(locked: bool) -> Message {
    Message::saw(move |world| world.locked = Some(locked))
}

fn gamemode(on: bool) -> Message {
    Message::saw(move |world| world.gamemode = Some(on))
}

impl Test {
    fn prepare(rules: Value) -> Self {
        let bench = Rc::new(Bench::default());
        bench.minute.set(MONDAY + 12 * 60);
        *bench.hardware.borrow_mut() = Hardware {
            charger: Some(true),
            battery: Some(50),
            power_mode: Some("balance".into()),
            external_display: Some(false),
        };
        let shared = || Shared(Rc::clone(&bench));
        let mut engine = Engine::new(shared(), shared(), shared(), Arc::default());
        engine.handle(Message::Rules(program(rules)));
        engine.handle(lid(false));
        engine.handle(locked(false));
        engine.handle(gamemode(false));
        Self { bench, engine }
    }

    fn new(rules: Value) -> Self {
        let mut test = Self::prepare(rules);
        test.send(Message::Ready { startup: false });
        test
    }

    fn send(&mut self, message: Message) {
        self.engine.handle(message);
        self.settle();
    }

    fn settle(&mut self) {
        for _ in 0..1000 {
            self.engine.look_around();
            self.engine.advance();
            if self.engine.idle_time() != Some(Duration::ZERO) {
                return;
            }
        }
        panic!("the engine never came to rest");
    }

    fn pass(&mut self, seconds: u64) {
        for _ in 0..seconds {
            let now = self.bench.now.get() + Duration::from_secs(1);
            self.bench.now.set(now);
            if self.bench.wall_seconds().is_multiple_of(60) {
                self.bench.minute.set(self.bench.minute.get() + 1);
            }
            self.settle();
        }
    }

    fn hardware(&mut self, edit: impl FnOnce(&mut Hardware)) {
        edit(&mut self.bench.hardware.borrow_mut());
        self.send(Message::HardwareChanged);
    }

    fn charger(&mut self, on: bool) {
        self.hardware(|hardware| hardware.charger = Some(on));
    }

    fn power_mode(&mut self, mode: &str) {
        self.hardware(|hardware| hardware.power_mode = Some(mode.into()));
    }

    fn notes(&self) -> Vec<String> {
        let performed = self.bench.performed.borrow();
        performed
            .iter()
            .filter_map(|step| match step {
                Step::Notification(text) => Some(text.clone()),
                Step::Feature(_, value) => Some(format!("={value}")),
                _ => None,
            })
            .collect()
    }

    fn states(&self) -> Vec<(String, State)> {
        let runs = self.bench.runs.borrow();
        runs.iter().map(|r| (r.rule.clone(), r.state)).collect()
    }

    fn last(&self) -> Run {
        self.bench.runs.borrow().last().unwrap().clone()
    }
}

#[test]
fn a_change_fires_once_and_a_repeat_does_not() {
    let mut test = Test::new(json!([
        rule("Plug", on("charger-connected"), json!([note("in")])),
        rule("Unplug", on("charger-disconnected"), json!([note("out")])),
    ]));
    test.charger(true);
    assert!(test.notes().is_empty());
    test.charger(false);
    test.charger(false);
    test.send(Message::HardwareChanged);
    assert_eq!(test.notes(), ["out"]);
    test.charger(true);
    assert_eq!(test.notes(), ["out", "in"]);
    assert_eq!(test.last().cause, "charger-connected");
}

fn low_wattage_rule(run_on_startup: bool) -> Value {
    let mut rule = rule(
        "Weak",
        on("low-wattage-charger-connected"),
        json!([note("weak")]),
    );
    rule["run_on_startup"] = json!(run_on_startup);
    rule
}

impl Test {
    fn low_wattage(&mut self, low: bool) {
        self.bench.low_wattage.set(Some(low));
        self.send(Message::HardwareChanged);
    }
}

#[test]
fn a_low_wattage_charger_counts_once_it_stays_that_way() {
    let mut test = Test::new(json!([low_wattage_rule(false)]));
    test.low_wattage(false);
    test.low_wattage(true);
    test.pass(5);
    test.low_wattage(false);
    test.pass(30);
    assert!(test.notes().is_empty());
    test.low_wattage(true);
    test.pass(9);
    assert!(test.notes().is_empty());
    test.pass(1);
    assert_eq!(test.notes(), ["weak"]);
    test.bench.low_wattage.set(None);
    test.send(Message::HardwareChanged);
    test.low_wattage(true);
    test.pass(60);
    assert_eq!(test.notes(), ["weak"]);
}

#[test]
fn a_weak_charger_that_is_recognized_late_is_not_missed() {
    let start = || {
        let mut test = Test::new(json!([low_wattage_rule(false)]));
        test.bench.low_wattage.set(Some(false));
        test.charger(false);
        test.pass(300);
        test
    };
    let mut test = start();
    assert_eq!(test.engine.idle_time(), None);
    for first_answer in [None, Some(false)] {
        for (late, longest) in [(2, 20), (100, 140)] {
            test = start();
            test.bench.low_wattage.set(first_answer);
            test.charger(true);
            test.pass(late);
            test.bench.low_wattage.set(Some(true));
            test.pass(9);
            assert!(test.notes().is_empty());
            test.pass(longest - late - 9);
            assert_eq!(test.notes(), ["weak"]);
        }
    }
    test = start();
    test.charger(true);
    test.pass(3600);
    assert!(test.notes().is_empty());
}

#[test]
fn a_low_wattage_charger_that_was_there_before_only_counts_at_startup() {
    for (startup, expected) in [(false, vec![]), (true, vec!["weak"])] {
        let mut test = Test::prepare(json!([]));
        test.bench.low_wattage.set(Some(true));
        test.send(Message::Rules(program(json!([low_wattage_rule(true)]))));
        test.send(Message::Ready { startup });
        test.pass(60);
        assert_eq!(test.notes(), expected);
    }
}

#[test]
fn the_wattage_is_only_read_for_a_rule() {
    let mut test = Test::new(json!([rule(
        "Plug",
        on("charger-connected"),
        json!([note("in")])
    )]));
    test.charger(false);
    test.low_wattage(true);
    test.pass(60);
    assert_eq!(test.bench.wattage_looks.get(), 0);
    test.send(Message::Rules(program(json!([low_wattage_rule(false)]))));
    test.pass(60);
    assert!(test.bench.wattage_looks.get() > 0);
    assert!(test.notes().is_empty());
}

#[test]
fn an_unreadable_value_does_not_hide_a_change() {
    let mut test = Test::new(json!([rule(
        "Unplug",
        on("charger-disconnected"),
        json!([note("out")])
    )]));
    test.hardware(|hardware| hardware.charger = None);
    assert!(test.notes().is_empty());
    test.charger(false);
    assert_eq!(test.notes(), ["out"]);
}

#[test]
fn battery_levels_fire_when_crossed() {
    let mut test = Test::new(json!([
        rule(
            "Low",
            json!({ "type": "battery-below", "percent": 20 }),
            json!([note("low")])
        ),
        rule(
            "High",
            json!({ "type": "battery-above", "percent": 80 }),
            json!([note("high")])
        ),
    ]));
    for (percent, fired) in [(21, 0), (20, 0), (19, 1), (18, 1), (20, 1), (19, 2)] {
        test.hardware(|hardware| hardware.battery = Some(percent));
        assert_eq!(test.notes().len(), fired, "at {percent}%");
    }
    test.bench.hardware.borrow_mut().battery = Some(81);
    test.pass(61);
    assert_eq!(test.notes(), ["low", "low", "high"]);
}

#[test]
fn all_needs_every_trigger_and_any_needs_one() {
    let triggers = json!([on("charger-connected"), on("lid-closed")]);
    let mut test = Test::new(json!([
        {
            "name": "Both", "match": "all", "exclusive": false,
            "triggers": triggers, "steps": [note("both")]
        },
        {
            "name": "Either", "match": "any", "exclusive": false,
            "triggers": triggers, "steps": [note("either")]
        },
    ]));
    test.charger(false);
    test.send(lid(true));
    assert_eq!(test.notes(), ["either"]);
    test.charger(true);
    assert_eq!(test.notes(), ["either", "both", "either"]);
}

#[test]
fn rules_run_in_order_and_an_exclusive_one_ends_the_list() {
    let make = |name: &str, exclusive: bool| {
        json!({
            "name": name, "exclusive": exclusive,
            "triggers": [on("screen-locked")],
            "steps": [note(name), delay(5), note(&format!("{name}2"))]
        })
    };
    let mut test = Test::new(json!([make("A", false), make("B", true), make("C", true)]));
    test.send(locked(true));
    assert_eq!(test.notes(), ["A"]);
    test.pass(5);
    assert_eq!(test.notes(), ["A", "A2", "B"]);
    test.pass(5);
    assert_eq!(test.notes(), ["A", "A2", "B", "B2"]);
    let states = test.states();
    assert!(states.contains(&("C".into(), State::Skipped)));
    assert!(states.contains(&("B".into(), State::Done)));
}

#[test]
fn an_older_run_stops_when_its_trigger_no_longer_applies() {
    let mut test = Test::new(json!([
        rule(
            "Plug",
            on("charger-connected"),
            json!([note("in"), delay(30), mode("performance")])
        ),
        rule("Unplug", on("charger-disconnected"), json!([mode("quiet")])),
    ]));
    test.charger(false);
    test.charger(true);
    test.pass(10);
    test.charger(false);
    test.pass(60);
    assert_eq!(test.notes(), ["=quiet", "in", "=quiet"]);
    let stopped = test.bench.runs.borrow()[1].clone();
    assert_eq!(
        (stopped.rule.as_str(), stopped.state),
        ("Plug", State::Stopped)
    );
    assert!(stopped.message.unwrap().contains("no longer apply"));
}

#[test]
fn a_waiting_run_does_not_hold_up_others() {
    let mut test = Test::new(json!([
        rule(
            "Slow",
            on("screen-locked"),
            json!([delay(600), note("slow")])
        ),
        rule("Lid", on("lid-closed"), json!([note("lid")])),
    ]));
    test.send(locked(true));
    test.send(lid(true));
    assert_eq!(test.notes(), ["lid"]);
    test.pass(600);
    assert_eq!(test.notes(), ["lid", "slow"]);
}

#[test]
fn the_same_rule_replaces_its_older_run() {
    let mut test = Test::new(json!([{
        "name": "Later", "steps": [delay(10), note("later")]
    }]));
    for id in [100, 101] {
        test.send(Message::Run {
            id,
            rule: "Later".into(),
        });
        test.pass(5);
    }
    test.pass(20);
    assert_eq!(test.notes(), ["later"]);
    assert_eq!(
        test.states(),
        [
            ("Later".into(), State::Stopped),
            ("Later".into(), State::Done)
        ]
    );
}

#[test]
fn a_run_can_be_stopped_by_hand() {
    let mut test = Test::new(json!([{
        "name": "Later", "steps": [delay(10), note("later")]
    }]));
    test.send(Message::Run {
        id: 7,
        rule: "Later".into(),
    });
    test.send(Message::Stop("Later".into()));
    test.pass(20);
    assert!(test.notes().is_empty());
    assert_eq!(test.last().state, State::Stopped);
}

#[test]
fn power_mode_rules_cannot_chase_each_other() {
    let when = |value: &str| json!({ "type": "power-mode", "mode": value });
    let mut test = Test::new(json!([
        rule("A", when("quiet"), json!([mode("performance")])),
        rule("B", when("performance"), json!([mode("quiet")])),
    ]));
    test.power_mode("quiet");
    assert_eq!(test.notes(), ["=performance", "=quiet"]);
    assert_eq!(
        test.states(),
        [
            ("A".into(), State::Done),
            ("B".into(), State::Done),
            ("A".into(), State::Skipped)
        ]
    );
    test.send(Message::HardwareChanged);
    test.pass(120);
    assert_eq!(test.notes().len(), 2);
}

#[test]
fn a_rule_may_set_off_another_one() {
    let mut test = Test::new(json!([
        rule(
            "Plug",
            on("charger-connected"),
            json!([mode("performance"), delay(2), note("end")])
        ),
        rule(
            "Fast",
            json!({ "type": "power-mode", "mode": "performance" }),
            json!([note("fast")])
        ),
    ]));
    test.charger(false);
    test.charger(true);
    test.pass(3);
    assert_eq!(test.notes(), ["=performance", "fast", "end"]);
}

#[test]
fn a_rule_that_changes_its_own_condition_still_finishes() {
    let mut test = Test::new(json!([rule(
        "Fast",
        json!({ "type": "power-mode", "mode": "performance" }),
        json!([mode("quiet"), delay(5), note("end")])
    )]));
    test.power_mode("performance");
    test.pass(70);
    assert_eq!(test.notes(), ["=quiet", "end"]);
}

#[test]
fn a_fight_with_another_program_ends_in_a_pause() {
    let mut test = Test::new(json!([rule(
        "Quiet please",
        json!({ "type": "power-mode", "mode": "performance" }),
        json!([mode("quiet")])
    )]));
    for _ in 0..50 {
        test.power_mode("performance");
        test.pass(1);
    }
    assert_eq!(test.notes().len(), 10);
    let skipped = test.last();
    assert_eq!(skipped.state, State::Skipped);
    assert!(skipped.message.unwrap().contains("10 times"));
    assert_eq!(test.states().len(), 11);
    test.pass(600);
    test.power_mode("balance");
    test.power_mode("performance");
    assert_eq!(test.notes().len(), 11);
}

#[test]
fn the_mode_is_read_after_the_step_and_not_assumed() {
    let mut test = Test::new(json!([
        rule(
            "Plug",
            on("charger-connected"),
            json!([mode("performance")])
        ),
        rule(
            "Fast",
            json!({ "type": "power-mode", "mode": "performance" }),
            json!([note("fast")])
        ),
    ]));
    test.charger(false);
    *test.bench.asleep_mode.borrow_mut() = Some("balance".into());
    test.charger(true);
    assert_eq!(test.notes(), ["=performance"]);
}

#[test]
fn a_failed_step_is_reported_and_the_rest_still_runs() {
    let mut test = Test::new(json!([rule(
        "Unplug",
        on("charger-disconnected"),
        json!([mode("extreme"), note("after")])
    )]));
    test.bench
        .failing
        .borrow_mut()
        .insert("extreme".into(), "Needs the power adapter".into());
    test.charger(false);
    assert_eq!(test.notes(), ["=extreme", "after"]);
    let run = test.last();
    assert_eq!(run.state, State::Failed);
    assert_eq!(
        run.steps[0].error.as_deref(),
        Some("Needs the power adapter")
    );
    assert_eq!(run.steps.len(), 2);
    assert_eq!(run.steps[1].error, None);
}

#[test]
fn startup_runs_startup_rules_and_those_that_ask_for_it() {
    let make = |name: &str, kind: &str, run_on_startup: bool| {
        json!({
            "name": name, "exclusive": false, "run_on_startup": run_on_startup,
            "triggers": [on(kind)], "steps": [note(name)]
        })
    };
    let rules = json!([
        make("Startup", "startup", false),
        make("Plugged", "charger-connected", true),
        make("Unplugged", "charger-disconnected", true),
        make("Quiet", "charger-connected", false),
    ]);
    let mut test = Test::prepare(rules.clone());
    test.send(Message::Ready { startup: true });
    assert_eq!(test.notes(), ["Startup", "Plugged"]);
    assert!(
        test.bench
            .runs
            .borrow()
            .iter()
            .all(|r| r.cause == "startup")
    );
    let mut restarted = Test::prepare(rules);
    restarted.send(Message::Ready { startup: false });
    assert!(restarted.notes().is_empty());
}

#[test]
fn nothing_fires_before_everything_is_known() {
    let mut test = Test::prepare(json!([rule(
        "Lock",
        on("screen-locked"),
        json!([note("locked")])
    )]));
    test.send(locked(true));
    test.send(Message::Ready { startup: false });
    assert!(test.notes().is_empty());
}

#[test]
fn programs_and_games_are_polled_slowly_and_only_when_needed() {
    let app = |kind: &str| json!({ "type": kind, "apps": ["game.exe", "mpv"] });
    let mut test = Test::new(json!([
        rule("Start", app("app-running"), json!([note("start")])),
        rule("Stop", app("app-stopped"), json!([note("stop")])),
        rule("Game", on("game-running"), json!([note("game")])),
        rule("No game", on("game-stopped"), json!([note("no game")])),
    ]));
    let scans = test.bench.scans.get();
    test.pass(20);
    assert_eq!(test.bench.scans.get() - scans, 4);
    test.bench
        .processes
        .borrow_mut()
        .running
        .insert("mpv".into());
    test.pass(5);
    test.bench
        .processes
        .borrow_mut()
        .running
        .insert("game.exe".into());
    test.pass(5);
    test.bench.processes.borrow_mut().running.remove("mpv");
    test.pass(5);
    assert_eq!(test.notes(), ["start"]);
    test.bench.processes.borrow_mut().running.clear();
    test.bench.processes.borrow_mut().steam_game = true;
    test.pass(5);
    assert_eq!(test.notes(), ["start", "stop", "game"]);
    test.send(gamemode(true));
    test.bench.processes.borrow_mut().steam_game = false;
    test.pass(5);
    assert_eq!(test.notes().len(), 3);
    test.send(gamemode(false));
    assert_eq!(test.notes()[3], "no game");

    test.send(Message::Rules(program(json!([rule(
        "Lid",
        on("lid-closed"),
        json!([note("lid")])
    )]))));
    let scans = test.bench.scans.get();
    test.pass(60);
    assert_eq!(test.bench.scans.get(), scans);
    assert_eq!(test.engine.idle_time(), None);
}

#[test]
fn a_screen_locker_that_the_login_service_does_not_know_counts_as_locked() {
    let mut test = Test::new(json!([
        rule("Lock", on("screen-locked"), json!([note("locked")])),
        rule("Unlock", on("screen-unlocked"), json!([note("unlocked")])),
    ]));
    test.send(locked(false));
    test.bench.processes.borrow_mut().locker = true;
    test.pass(5);
    test.send(locked(true));
    test.send(locked(false));
    assert_eq!(test.notes(), ["locked"]);
    test.bench.processes.borrow_mut().locker = false;
    test.pass(5);
    assert_eq!(test.notes(), ["locked", "unlocked"]);
}

#[test]
fn saving_rules_does_not_fire_for_what_is_already_true() {
    let mut test = Test::new(json!([]));
    test.bench
        .processes
        .borrow_mut()
        .running
        .insert("mpv".into());
    test.send(Message::Rules(program(json!([
        rule(
            "Player",
            json!({ "type": "app-running", "apps": ["mpv"] }),
            json!([note("mpv")])
        ),
        rule("Plug", on("charger-connected"), json!([note("in")])),
    ]))));
    test.pass(20);
    assert!(test.notes().is_empty());
}

#[test]
fn times_fire_on_their_days_only() {
    let mut test = Test::new(json!([rule(
        "Lunch",
        json!({ "type": "time", "at": "12:02", "days": ["mon"] }),
        json!([note("lunch")])
    )]));
    test.pass(60);
    assert!(test.notes().is_empty());
    test.pass(180);
    assert_eq!(test.notes(), ["lunch"]);
    test.bench.minute.set(MONDAY + 1440 + 12 * 60);
    test.pass(300);
    assert_eq!(test.notes(), ["lunch"]);
    test.bench.minute.set(MONDAY + 7 * 1440 + 12 * 60);
    test.pass(300);
    assert_eq!(test.notes(), ["lunch", "lunch"]);
}

#[test]
fn a_time_is_not_missed_by_a_slow_step_but_is_after_a_long_sleep() {
    let rules = json!([rule(
        "Lunch",
        json!({ "type": "time", "at": "12:02" }),
        json!([note("lunch")])
    )]);
    let mut test = Test::new(rules.clone());
    test.bench.now.set(Duration::from_secs(185));
    test.bench.minute.set(MONDAY + 12 * 60 + 3);
    test.settle();
    assert_eq!(test.notes(), ["lunch"]);
    let mut test = Test::new(rules);
    test.bench.minute.set(MONDAY + 15 * 60);
    test.send(Message::Resume);
    test.pass(61);
    assert!(test.notes().is_empty());
}

#[test]
fn a_time_range_over_midnight_belongs_to_the_day_it_starts() {
    let range = json!({
        "type": "time-range", "from": "22:00", "to": "06:00", "days": ["mon"]
    });
    let mut test = Test::new(json!([
        {
            "name": "Night", "match": "all", "exclusive": false,
            "triggers": [range, on("lid-closed")], "steps": [note("night")]
        },
        rule("Start", range, json!([note("start")]))
    ]));
    let mut lid_at = |day: i64, minute: i64| {
        let before = test.notes().iter().filter(|n| *n == "night").count();
        test.send(lid(false));
        test.bench.minute.set(MONDAY + day * 1440 + minute);
        test.pass(60);
        test.send(lid(true));
        test.notes().iter().filter(|n| *n == "night").count() > before
    };
    assert!(!lid_at(0, 21 * 60));
    assert!(lid_at(0, 22 * 60));
    assert!(lid_at(1, 5 * 60));
    assert!(!lid_at(1, 7 * 60));
    assert!(!lid_at(1, 23 * 60));
    assert!(!lid_at(2, 60));
    assert_eq!(test.notes().iter().filter(|n| *n == "start").count(), 1);
}

#[test]
fn sleep_waits_for_its_rules_and_waking_up_settles_first() {
    let mut test = Test::new(json!([
        rule(
            "Night",
            on("sleep"),
            json!([note("night"), delay(2), note("done")])
        ),
        rule("Morning", on("resume"), json!([note("morning")])),
    ]));
    assert!(test.bench.holding.get());
    test.send(Message::Sleep);
    assert!(test.bench.holding.get());
    test.pass(2);
    assert!(!test.bench.holding.get());
    assert_eq!(test.notes(), ["night", "done"]);
    test.send(Message::Resume);
    assert!(test.bench.holding.get());
    test.pass(3);
    assert_eq!(test.notes().len(), 2);
    test.pass(1);
    assert_eq!(test.notes(), ["night", "done", "morning"]);
}

#[test]
fn an_unfinished_sleep_run_ends_when_the_laptop_wakes() {
    let mut test = Test::new(json!([rule(
        "Night",
        on("sleep"),
        json!([delay(60), note("late")])
    )]));
    test.send(Message::Sleep);
    test.send(Message::Resume);
    test.pass(70);
    assert!(test.notes().is_empty());
    assert_eq!(test.last().state, State::Stopped);
}

#[test]
fn resume_rules_see_the_time_and_the_charger_as_they_are_now() {
    let mut test = Test::new(json!([{
        "name": "Morning", "match": "all",
        "triggers": [
            on("resume"),
            on("charger-disconnected"),
            { "type": "time-range", "from": "07:00", "to": "09:00" }
        ],
        "steps": [note("morning")]
    }]));
    test.send(Message::Sleep);
    test.bench.minute.set(MONDAY + 1440 + 8 * 60);
    test.bench.hardware.borrow_mut().charger = Some(false);
    test.send(Message::Resume);
    test.pass(5);
    assert_eq!(test.notes(), ["morning"]);
}

#[test]
fn turned_off_rules_stay_quiet_but_can_be_run_by_hand() {
    let off = json!({
        "name": "Off", "enabled": false,
        "triggers": [on("charger-disconnected")], "steps": [note("off")]
    });
    let mut test = Test::new(json!([off]));
    test.charger(false);
    assert!(test.states().is_empty());
    test.send(Message::Run {
        id: 9,
        rule: "Off".into(),
    });
    assert_eq!(test.notes(), ["off"]);
    let mut paused = program(json!([rule(
        "On",
        on("charger-connected"),
        json!([note("on")])
    )]));
    paused.enabled = false;
    test.send(Message::Rules(paused));
    test.charger(true);
    assert_eq!(test.notes(), ["off"]);
}

#[test]
fn removing_a_rule_stops_it_and_leaves_manual_runs_alone() {
    let mut test = Test::new(json!([
        rule("Lock", on("screen-locked"), json!([delay(9), note("lock")])),
        { "name": "Hand", "steps": [delay(9), note("hand")] }
    ]));
    test.send(locked(true));
    test.send(Message::Run {
        id: 50,
        rule: "Hand".into(),
    });
    test.send(Message::Rules(Program::default()));
    test.pass(10);
    assert_eq!(test.notes(), ["hand"]);
    test.send(Message::Run {
        id: 51,
        rule: "Hand".into(),
    });
    assert_eq!(test.last().state, State::Failed);
}

#[test]
fn quick_actions_run_inside_other_rules() {
    let mut test = Test::new(json!([
        rule(
            "Lock",
            on("screen-locked"),
            json!([note("1"), { "type": "quick-action", "name": "Two" }, note("3")])
        ),
        { "name": "Two", "steps": [note("2")] }
    ]));
    test.send(locked(true));
    assert_eq!(test.notes(), ["1", "2", "3"]);
    assert_eq!(test.states().len(), 1);
}

#[test]
fn the_loop_works_through_messages_and_ends_with_its_senders() {
    let bench = Rc::new(Bench::default());
    let shared = || Shared(Rc::clone(&bench));
    let engine = Engine::new(shared(), shared(), shared(), Arc::default());
    let (sender, receiver) = std::sync::mpsc::channel();
    sender
        .send(Message::Rules(program(json!([
            rule("Start", on("startup"), json!([note("hello")])),
            { "name": "Hand", "steps": [note("hand")] }
        ]))))
        .unwrap();
    sender.send(Message::Ready { startup: true }).unwrap();
    sender
        .send(Message::Run {
            id: 1000,
            rule: "Hand".into(),
        })
        .unwrap();
    let ender = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        drop(sender);
    });
    engine.work(&receiver);
    ender.join().unwrap();
    assert_eq!(bench.performed.borrow().len(), 2);
}

#[test]
fn rules_only_see_the_whole_new_state() {
    let both = json!({
        "name": "Fast",
        "triggers": [on("charger-disconnected"), { "type": "power-mode", "mode": "performance" }],
        "steps": [note("fast")]
    });
    let mut test = Test::new(json!([
        both,
        rule(
            "Unplugged",
            on("charger-disconnected"),
            json!([note("unplugged")])
        ),
    ]));
    test.power_mode("performance");
    test.hardware(|hardware| {
        hardware.charger = Some(false);
        hardware.power_mode = Some("quiet".into());
    });
    assert_eq!(test.notes(), ["unplugged"]);
}

#[test]
fn changes_seen_together_each_run_their_own_rule_once() {
    let docked = json!({
        "name": "Docked", "exclusive": false,
        "triggers": [on("charger-connected"), on("display-connected")],
        "steps": [note("docked")]
    });
    let mut test = Test::new(json!([
        docked,
        rule("Plugged", on("charger-connected"), json!([note("plugged")])),
        rule("Screen", on("display-connected"), json!([note("screen")])),
    ]));
    test.charger(false);
    test.hardware(|hardware| {
        hardware.charger = Some(true);
        hardware.external_display = Some(true);
    });
    let mut notes = test.notes();
    notes.sort();
    assert_eq!(notes, ["docked", "plugged", "screen"]);
}

#[test]
fn switching_between_two_named_apps_changes_nothing() {
    let apps = json!({ "type": "app-running", "apps": ["steam", "mpv"] });
    let mut test = Test::new(json!([rule("Play", apps, json!([note("play")]))]));
    let run = |test: &mut Test, name: &str| {
        test.bench.processes.borrow_mut().running = [name.to_owned()].into();
        test.pass(6);
    };
    run(&mut test, "steam");
    run(&mut test, "mpv");
    assert_eq!(test.notes(), ["play"]);
}

#[test]
fn saving_rules_does_not_lose_a_change() {
    let unplugged = || {
        json!([rule(
            "Unplugged",
            on("charger-disconnected"),
            json!([note("unplugged")])
        )])
    };
    let mut test = Test::new(unplugged());
    test.bench.hardware.borrow_mut().charger = Some(false);
    test.send(Message::Rules(program(unplugged())));
    test.send(Message::HardwareChanged);
    assert_eq!(test.notes(), ["unplugged"]);
}

#[test]
fn a_change_while_rules_are_replaced_is_not_lost() {
    let rules = || {
        json!([
            rule(
                "Unplugged",
                on("charger-disconnected"),
                json!([note("unplugged")])
            ),
            rule(
                "Player",
                json!({ "type": "app-running", "apps": ["mpv"] }),
                json!([note("mpv")])
            ),
        ])
    };
    let mut test = Test::new(rules());
    let unplugged = Hardware {
        charger: Some(false),
        ..test.bench.hardware.borrow().clone()
    };
    *test.bench.after_scan.borrow_mut() = Some(unplugged);
    test.send(Message::Rules(program(rules())));
    test.send(Message::HardwareChanged);
    assert_eq!(test.notes(), ["unplugged"]);
}

#[test]
fn times_are_on_the_minute_again_after_sleep() {
    let mut test = Test::new(json!([rule(
        "Lunch",
        json!({ "type": "time", "at": "12:02" }),
        json!([note("lunch")])
    )]));
    test.pass(10);
    test.send(Message::Sleep);
    test.bench.slept.set(Duration::from_secs(90));
    test.bench.minute.set(MONDAY + 12 * 60 + 1);
    test.send(Message::Resume);
    test.pass(20);
    assert_eq!(test.notes(), ["lunch"]);
}

#[test]
fn sleep_rules_see_the_charger_as_it_is_now() {
    let mut test = Test::new(json!([{
        "name": "Night", "match": "all",
        "triggers": [on("sleep"), on("charger-disconnected")],
        "steps": [note("night")]
    }]));
    test.bench.hardware.borrow_mut().charger = Some(false);
    test.send(Message::Sleep);
    assert_eq!(test.notes(), ["night"]);
}

impl Test {
    fn macro_ends(&mut self, outcome: Outcome) {
        let playing = self.bench.playing.get().unwrap();
        self.send(Message::MacroEnded(playing, outcome));
    }
}

#[test]
fn a_run_waits_for_its_macro_and_takes_it_along_when_it_stops() {
    let play = |number: u8| json!({ "type": "macro", "action": format!("play-{number}") });
    let mut test = Test::new(json!([
        rule(
            "Plug",
            on("charger-connected"),
            json!([play(1), note("after")])
        ),
        rule(
            "Unplug",
            on("charger-disconnected"),
            json!([play(0), note("on")])
        ),
    ]));
    test.charger(false);
    assert_eq!(test.notes(), ["on"]);
    assert_eq!(test.last().state, State::Failed);
    test.charger(true);
    test.pass(600);
    assert_eq!(test.notes(), ["on"]);
    let first = test.bench.playing.get().unwrap();
    test.macro_ends(Ok(None));
    assert_eq!(test.notes(), ["on", "after"]);
    assert_eq!(test.last().state, State::Done);

    test.charger(false);
    test.charger(true);
    test.send(Message::MacroEnded(first, Ok(None)));
    assert_eq!(test.last().state, State::Running);
    test.charger(false);
    {
        let calls = test.bench.macros.borrow();
        assert_eq!(calls[calls.len() - 3..], ["play 1", "stop 1", "play 0"]);
    }

    test.charger(true);
    test.macro_ends(Err("Typing failed.".into()));
    let run = test.last();
    assert_eq!(run.state, State::Failed);
    assert_eq!(run.steps[0].error.as_deref(), Some("Typing failed."));
    assert_eq!(test.notes().last().unwrap(), "after");
}

#[test]
fn dangerous_steps_are_skipped_on_startup_only() {
    let steps = json!([
        { "type": "wifi", "value": "off" },
        { "type": "speaker", "value": "mute" }
    ]);
    let mut test = Test::prepare(json!([
        {
            "name": "Any", "match": "any", "steps": steps,
            "triggers": [on("startup"), on("lid-closed")]
        }
    ]));
    test.send(Message::Ready { startup: true });
    assert_eq!(test.bench.performed.borrow().len(), 1);
    let run = test.last();
    assert_eq!(run.state, State::Done);
    assert_eq!(run.steps[0].result.as_deref(), Some(NOT_ON_STARTUP));
    assert_eq!(run.steps[1].result.as_deref(), Some("It worked."));
    test.send(lid(true));
    assert_eq!(test.bench.performed.borrow().len(), 3);
}
