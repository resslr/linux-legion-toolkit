use super::*;

const LONDON: Place = Place {
    latitude: 51.5083,
    longitude: -0.1253,
};
const LONGYEARBYEN: Place = Place {
    latitude: 78.0,
    longitude: 16.0,
};

fn always(name: &str, trigger: Value) -> Value {
    json!({
        "name": name, "exclusive": false,
        "triggers": [trigger], "steps": [note(name)]
    })
}

fn sun_rules() -> Value {
    json!([
        always("rise", on("sunrise")),
        always("set", on("sunset")),
        always("day", on("daylight")),
        always("night", on("night")),
    ])
}

fn see(change: impl FnOnce(&mut World) + Send + 'static) -> Message {
    Message::saw(change)
}

#[test]
fn the_sun_sets_off_rules_at_its_minute() {
    let mut test = Test::prepare(json!([]));
    test.bench.place.set(Some(LONDON));
    test.bench.minute.set(MONDAY + 7 * 60 + 30);
    test.send(Message::Ready { startup: false });
    test.send(Message::Rules(program(sun_rules())));
    test.pass(20 * 60);
    assert!(test.notes().is_empty());
    test.pass(30 * 60);
    assert_eq!(test.notes(), ["day", "rise"]);
    test.pass(8 * 3600);
    assert_eq!(test.notes(), ["day", "rise", "night", "set"]);
    let sunset = test.last().started / 60 % 1440;
    assert!((16 * 60..16 * 60 + 15).contains(&sunset), "{sunset}");
}

#[test]
fn a_sunrise_during_sleep_is_over_but_the_day_is_noticed() {
    let mut test = Test::prepare(sun_rules());
    test.bench.place.set(Some(LONDON));
    test.bench.minute.set(MONDAY + 6 * 60);
    test.send(Message::Ready { startup: false });
    test.send(Message::Sleep);
    test.bench.minute.set(MONDAY + 12 * 60);
    test.send(Message::Resume);
    assert_eq!(test.notes(), ["day"]);
}

#[test]
fn the_sun_does_nothing_in_the_polar_night_or_without_a_place() {
    for place in [Some(LONGYEARBYEN), None] {
        let mut test = Test::prepare(sun_rules());
        test.bench.place.set(place);
        test.send(Message::Ready { startup: false });
        test.pass(24 * 3600);
        assert!(test.notes().is_empty());
    }
}

#[test]
fn periods_follow_the_clock_and_cost_nothing_when_unused() {
    let every = |seconds: u32| json!({ "type": "periodic", "period": seconds });
    let mut test = Test::new(json!([
        always("often", every(1800)),
        always("seldom", every(3600)),
    ]));
    assert!(test.notes().is_empty());
    test.pass(1799);
    assert!(test.notes().is_empty());
    test.pass(1);
    assert_eq!(test.notes(), ["often"]);
    assert_eq!(test.last().cause, "periodic");
    test.pass(1800);
    assert_eq!(test.notes(), ["often", "often", "seldom"]);
    test.pass(600);
    test.send(Message::Sleep);
    test.bench
        .minute
        .set((test.bench.minute.get() / 60 + 1) * 60 + 25);
    test.send(Message::Resume);
    test.pass(299);
    assert_eq!(test.notes().len(), 3);
    test.pass(1);
    assert_eq!(test.notes().len(), 4);
    test.send(Message::Rules(program(json!([]))));
    assert_eq!(test.engine.idle_time(), None);
}

#[test]
fn a_short_period_is_never_paused_as_a_fight() {
    let rules = json!([always("tick", json!({ "type": "periodic", "period": 10 }))]);
    let mut test = Test::new(rules);
    test.pass(600);
    assert_eq!(test.notes().len(), 60);
}

#[test]
fn idling_and_coming_back_are_two_changes() {
    let after = |seconds: u32| json!({ "type": "user-inactive", "after": seconds });
    let mut test = Test::new(json!([
        always("dim", after(60)),
        always("off", after(300)),
        always("back", on("user-active")),
    ]));
    let wanted = test.bench.wanted.borrow().clone();
    assert_eq!(wanted.len(), 1);
    assert!(wanted[0].idle.iter().eq(&[10, 60, 300]));
    let idle = |seconds: u32, idle: bool| {
        see(move |world| {
            world.idle.insert(seconds, idle);
        })
    };
    test.send(idle(10, true));
    assert!(test.notes().is_empty());
    test.send(idle(60, true));
    test.send(idle(300, true));
    assert_eq!(test.notes(), ["dim", "off"]);
    test.send(see(|world| {
        world.idle.values_mut().for_each(|idle| *idle = false);
    }));
    assert_eq!(test.notes(), ["dim", "off", "back"]);
}

#[test]
fn the_desktop_is_only_followed_while_a_rule_needs_it() {
    let mut test = Test::new(json!([always("plug", on("charger-connected"))]));
    assert!(test.bench.wanted.borrow().is_empty());
    let screens = || {
        json!([
            always("dark", on("displays-off")),
            always("light", on("displays-on")),
            always("vivid", on("hdr-on")),
            always("plain", on("hdr-off")),
        ])
    };
    test.send(Message::Rules(program(screens())));
    test.send(Message::Rules(program(screens())));
    let wanted = Wanted {
        displays: true,
        hdr: true,
        ..Wanted::default()
    };
    assert_eq!(*test.bench.wanted.borrow(), [wanted]);
    test.send(see(|world| world.displays_on = Some(false)));
    test.send(see(|world| world.displays_on = Some(true)));
    test.send(see(|world| world.hdr = Some(true)));
    test.send(see(|world| world.hdr = Some(false)));
    assert_eq!(test.notes(), ["dark", "light", "vivid", "plain"]);
    test.send(Message::Rules(program(json!([]))));
    assert_eq!(test.bench.wanted.borrow().last(), Some(&Wanted::default()));
}

#[test]
fn wifi_rules_know_the_network() {
    let named = |names: Value| json!({ "type": "wifi-connected", "networks": names });
    let mut test = Test::new(json!([
        always("any", on("wifi-connected")),
        always("empty", named(json!([]))),
        always("home", named(json!(["Home", "Home 5G"]))),
        always("none", on("wifi-disconnected")),
    ]));
    let networks = |names: &[&str]| {
        let names: BTreeSet<_> = names.iter().map(|name| (*name).to_owned()).collect();
        see(move |world| world.wifi = Some(names))
    };
    test.send(networks(&["Cafe"]));
    assert!(test.notes().is_empty());
    test.send(networks(&[]));
    assert_eq!(test.notes(), ["none"]);
    test.send(networks(&["Home"]));
    assert_eq!(test.notes(), ["none", "any", "empty", "home"]);
    test.send(networks(&["Cafe"]));
    test.send(networks(&["Home 5G"]));
    assert_eq!(test.notes()[4..], ["home"]);
}

#[test]
fn devices_are_read_when_one_comes_or_goes() {
    let mouse = |kind: &str| json!({ "type": kind, "devices": ["046d:c52b Receiver", "1:"] });
    assert!(
        crate::rules::read(
            &json!({ "version": 1, "rules": [always("x", mouse("device-connected"))] }).to_string()
        )
        .unwrap_err()
        .contains("USB numbers such as")
    );
    let mouse = |kind: &str| json!({ "type": kind, "devices": ["046d:c52b Receiver"] });
    let mut test = Test::new(json!([
        always("in", mouse("device-connected")),
        always("out", mouse("device-disconnected")),
    ]));
    let plug = |test: &mut Test, devices: &[&str]| {
        *test.bench.usb.borrow_mut() = devices.iter().map(|id| (*id).to_owned()).collect();
        test.send(Message::DevicesChanged);
    };
    plug(&mut test, &["0781:5581"]);
    assert!(test.notes().is_empty());
    plug(&mut test, &["0781:5581", "046d:c52b"]);
    plug(&mut test, &["046d:c52b"]);
    assert_eq!(test.notes(), ["in"]);
    plug(&mut test, &[]);
    assert_eq!(test.notes(), ["in", "out"]);
}

fn preset(name: &str) -> Value {
    json!({ "type": "custom-preset", "preset": name })
}

#[test]
fn a_preset_counts_while_custom_mode_uses_it() {
    let mut test = Test::prepare(json!([]));
    *test.bench.preset.borrow_mut() = Some("Game".into());
    test.send(Message::Ready { startup: false });
    assert_eq!(test.bench.preset_reads.get(), 0);
    test.send(Message::Rules(program(json!([
        always("game", preset("Game")),
        always("work", preset("Work")),
    ]))));
    assert_eq!(test.bench.preset_reads.get(), 1);
    test.power_mode("godmode");
    assert_eq!(test.notes(), ["game"]);
    test.choose_preset("Work");
    assert_eq!(test.notes(), ["game", "work"]);
    test.power_mode("quiet");
    test.power_mode("godmode");
    assert_eq!(test.notes(), ["game", "work", "work"]);
    let reads = test.bench.preset_reads.get();
    test.send(Message::HardwareChanged);
    test.power_mode("quiet");
    assert_eq!(test.bench.preset_reads.get(), reads);
}

impl Test {
    fn choose_preset(&mut self, name: &str) {
        *self.bench.preset.borrow_mut() = Some(name.into());
        self.send(Message::PresetChanged(name.into()));
    }
}

fn quiet_with_preset(name: &str) -> Test {
    let mut test = Test::prepare(json!([
        always("game", preset("Game")),
        always("work", preset("Work")),
        always("custom", json!({ "type": "power-mode", "mode": "godmode" })),
    ]));
    *test.bench.preset.borrow_mut() = Some(name.into());
    test.send(Message::Ready { startup: false });
    test
}

#[test]
fn applying_a_preset_only_runs_its_own_rule_in_any_order() {
    let mut mode_first = quiet_with_preset("Work");
    *mode_first.bench.preset.borrow_mut() = Some("Game".into());
    mode_first.power_mode("godmode");
    mode_first.choose_preset("Game");

    let mut preset_first = quiet_with_preset("Work");
    preset_first.choose_preset("Game");
    assert!(preset_first.notes().is_empty());
    preset_first.power_mode("godmode");

    for test in [mode_first, preset_first] {
        let mut notes = test.notes();
        notes.sort();
        assert_eq!(notes, ["custom", "game"]);
    }

    let mut same = quiet_with_preset("Work");
    same.power_mode("godmode");
    let mut notes = same.notes();
    notes.sort();
    assert_eq!(notes, ["custom", "work"]);
}

#[test]
fn a_late_announcement_does_not_bring_back_an_older_preset() {
    let mut test = quiet_with_preset("Work");
    test.power_mode("godmode");
    let before = test.notes().len();
    *test.bench.preset.borrow_mut() = Some("Game".into());
    for name in ["Other", "Work", "Game"] {
        test.send(Message::PresetChanged(name.into()));
    }
    assert_eq!(test.notes()[before..], ["game"]);
}

#[test]
fn a_preset_that_could_not_be_applied_runs_no_rule() {
    let mut test = quiet_with_preset("Work");
    let quiet = test.bench.hardware.borrow().clone();
    *test.bench.after_preset.borrow_mut() = Some(quiet);
    test.power_mode("godmode");
    assert!(test.notes().is_empty());
}

#[test]
fn a_rule_does_not_answer_to_the_preset_it_applied() {
    let mut test = Test::prepare(json!([
        {
            "name": "loop", "exclusive": false,
            "match": "any",
            "triggers": [preset("Work"), on("lid-closed")],
            "steps": [preset("Work"), note("done")]
        },
        always("other", preset("Work")),
    ]));
    *test.bench.preset.borrow_mut() = Some("Game".into());
    test.bench.hardware.borrow_mut().power_mode = Some("godmode".into());
    test.send(Message::Ready { startup: false });
    *test.bench.preset.borrow_mut() = Some("Work".into());
    test.send(lid(true));
    test.choose_preset("Work");
    assert_eq!(test.notes(), ["done", "other"]);
}

#[test]
fn a_rule_that_turns_off_its_own_wifi_still_finishes() {
    let wifi = |on: &str| json!({ "type": "wifi", "value": on });
    let networks = |names: &[&str]| {
        let names: BTreeSet<_> = names.iter().map(|name| (*name).to_owned()).collect();
        see(move |world| world.wifi = Some(names))
    };
    let mut test = Test::new(json!([
        rule(
            "Off",
            on("wifi-connected"),
            json!([wifi("off"), delay(3), note("saved")])
        ),
        rule(
            "On",
            on("wifi-disconnected"),
            json!([wifi("on"), note("back")])
        ),
    ]));
    test.send(networks(&[]));
    test.send(networks(&["Cafe"]));
    test.pass(1);
    test.send(networks(&[]));
    test.pass(1);
    assert_eq!(test.notes(), ["back"]);
    test.send(networks(&["Cafe"]));
    test.pass(5);
    assert_eq!(test.notes(), ["back", "saved"]);
    test.pass(20);
    test.send(networks(&[]));
    assert_eq!(test.notes(), ["back", "saved", "back"]);
}

#[test]
fn a_special_key_runs_its_own_rules_each_time_it_is_pressed() {
    let key = |id: &str| json!({ "type": "special-key", "key": id });
    let mut test = Test::new(json!([
        rule("Star", key("star"), json!([note("star")])),
        rule("Rate", key("refresh-rate"), json!([note("rate")])),
        {
            "name": "Plugged", "match": "all",
            "triggers": [key("star"), on("charger-disconnected")],
            "steps": [note("battery")]
        },
    ]));
    test.send(Message::KeyPressed("menu"));
    assert!(test.notes().is_empty());
    for _ in 0..30 {
        test.send(Message::KeyPressed("star"));
    }
    assert_eq!(test.notes(), vec!["star"; 30]);
    assert_eq!(test.last().cause, "special-key");
    test.send(Message::KeyPressed("refresh-rate"));
    assert_eq!(test.notes()[30], "rate");
}

#[test]
fn special_keys_do_nothing_while_the_screen_is_locked() {
    let key = json!({ "type": "special-key", "key": "star" });
    let mut test = Test::new(json!([rule("Star", key, json!([note("star")]))]));
    test.send(locked(true));
    test.send(Message::KeyPressed("star"));
    assert!(test.notes().is_empty());
    test.send(locked(false));
    test.send(Message::KeyPressed("star"));
    assert_eq!(test.notes(), ["star"]);
}
