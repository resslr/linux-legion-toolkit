use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc::sync_channel,
};

use llt_core::macros::{Input, NUMBER_PAD, parse};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;
use crate::{board::Device, player::Keys};

const A: u16 = 30;
const SHIFT: u16 = 42;
const LETTER_Q: u16 = 16;
const ME: &str = ":1.7";
const HERE: Presence = Presence {
    active: true,
    locked: false,
};

#[derive(Default)]
struct Plastic {
    keymap: RefCell<Vec<u16>>,
    heard: RefCell<Vec<u16>>,
    queue: RefCell<Vec<u16>>,
    occupied: Cell<bool>,
    narrow: Cell<bool>,
    unplugged: Cell<bool>,
}

impl Plastic {
    fn with(keymap: &[u16]) -> Rc<Self> {
        let plastic = Self::default();
        *plastic.keymap.borrow_mut() = keymap.to_vec();
        Rc::new(plastic)
    }

    fn press(&self, place: usize) {
        let code = self.keymap.borrow()[place];
        if self.heard.borrow().contains(&code) {
            self.queue.borrow_mut().push(code);
        }
    }
}

#[derive(Clone)]
struct Handle(Rc<Plastic>);

impl Device for Handle {
    fn name(&self) -> &str {
        "Plastic"
    }

    fn has(&self, code: u16) -> bool {
        self.0.keymap.borrow().contains(&code)
    }

    fn is_occupied(&mut self) -> bool {
        self.0.occupied.get()
    }

    fn code_at(&self, index: u16) -> Option<u32> {
        let keymap = self.0.keymap.borrow();
        keymap.get(usize::from(index)).map(|code| (*code).into())
    }

    fn set_code(&self, index: u16, code: u16) -> io::Result<()> {
        if self.0.narrow.get() && code > 255 {
            return Err(io::Error::other("too large"));
        }
        self.0.keymap.borrow_mut()[usize::from(index)] = code;
        Ok(())
    }

    fn listen(&mut self, codes: &[u16]) -> io::Result<()> {
        *self.0.heard.borrow_mut() = codes.to_vec();
        Ok(())
    }

    fn pressed(&mut self) -> io::Result<Vec<u16>> {
        if self.0.unplugged.get() {
            return Err(io::Error::other("unplugged"));
        }
        Ok(self.0.queue.take())
    }
}

#[derive(Clone, Default)]
struct Desk {
    plugged: Rc<RefCell<BTreeMap<String, Rc<Plastic>>>>,
    typed: Rc<RefCell<Vec<Input>>>,
    broken: Rc<Cell<bool>>,
}

impl Keys for Desk {
    fn send(&mut self, inputs: &[Input]) -> Result<(), String> {
        if self.broken.get() {
            return Err("No.".into());
        }
        self.typed.borrow_mut().extend(inputs);
        Ok(())
    }
}

impl Devices for Desk {
    type Device = Handle;
    type Typist = Self;

    fn find(&self) -> BTreeMap<String, PathBuf> {
        let plugged = self.plugged.borrow();
        plugged.keys().map(|id| (id.clone(), id.into())).collect()
    }

    fn open(&self, node: &Path) -> io::Result<Handle> {
        let plugged = self.plugged.borrow();
        Ok(Handle(Rc::clone(&plugged[node.to_str().unwrap()])))
    }

    fn typist(&self, _mouse: bool) -> io::Result<Self> {
        Ok(self.clone())
    }
}

type Told = Rc<RefCell<Vec<(String, News)>>>;

struct Bench {
    desk: Desk,
    folder: TempDir,
    told: Told,
}

impl Bench {
    fn new(keyboards: &[(&str, &Rc<Plastic>)]) -> Self {
        let bench = Self {
            desk: Desk::default(),
            folder: TempDir::new().unwrap(),
            told: Told::default(),
        };
        for (id, keyboard) in keyboards {
            bench.plug(id, keyboard);
        }
        bench
    }

    fn plug(&self, id: &str, keyboard: &Rc<Plastic>) {
        let mut plugged = self.desk.plugged.borrow_mut();
        plugged.insert(id.to_owned(), Rc::clone(keyboard));
    }

    fn record(&self) -> PathBuf {
        self.folder.path().join("changed-keys.json")
    }

    fn control(&self) -> Control<Desk, impl Fn(&str, News) + use<>> {
        let told = Rc::clone(&self.told);
        let mut board = Board::new(self.desk.clone(), self.record()).unwrap();
        board.repair().unwrap();
        Control::new(board, move |client, news| {
            told.borrow_mut().push((client.to_owned(), news));
        })
    }

    fn typed(&self) -> Vec<(u16, bool)> {
        let typed = self.desk.typed.take();
        typed
            .into_iter()
            .filter_map(|input| match input {
                Input::Key { code, pressed } => Some((code, pressed)),
                _ => None,
            })
            .collect()
    }

    fn ends(&self) -> Vec<(u32, End)> {
        let told = self.told.take();
        told.into_iter()
            .filter_map(|(_, news)| match news {
                News::Ended { run, how } => Some((run, how)),
                News::Progress(_) => None,
            })
            .collect()
    }

    fn progress(&self) -> Progress {
        let told = self.told.borrow();
        let mut found = told.iter().rev().filter_map(|(_, news)| match news {
            News::Progress(progress) => Some(progress.clone()),
            News::Ended { .. } => None,
        });
        found.next().unwrap()
    }
}

fn at(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

fn number_pad() -> Rc<Plastic> {
    let mut keymap = vec![LETTER_Q, A, SHIFT];
    keymap.extend(NUMBER_PAD);
    Plastic::with(&keymap)
}

fn place(number: usize) -> usize {
    3 + number
}

fn key(code: u16, pressed: bool, delay: u32) -> Value {
    json!({ "type": "key", "code": code, "pressed": pressed, "delay": delay })
}

fn document() -> Document {
    let slow = [
        key(SHIFT, true, 0),
        key(A, true, 0),
        key(A, false, 30000),
        key(SHIFT, false, 0),
    ];
    let quick = [key(A, true, 0), key(A, false, 5)];
    let macros = json!({ "1": { "events": slow }, "7": { "events": quick } });
    parse(&json!({ "version": 1, "enabled": true, "macros": macros }).to_string()).unwrap()
}

impl<A: Fn(&str, News)> Control<Desk, A> {
    fn claim_for(&mut self, client: &str, now: Duration) -> Result<(), String> {
        let (answer, answered) = sync_channel(1);
        let client = client.to_owned();
        self.handle(
            Order::Claim {
                client,
                session: 1,
                answer,
            },
            now,
        );
        answered.recv().unwrap()
    }

    fn start_for(&mut self, client: &str, paused: bool, now: Duration) -> Result<(), String> {
        self.claim_for(client, now)?;
        let (answer, answered) = sync_channel(1);
        let request = Request {
            client: client.to_owned(),
            session: 1,
            document: document(),
            paused,
            present: HERE,
            watch: Box::new(()),
        };
        self.handle(Order::Start(Box::new(request), answer), now);
        answered.recv().unwrap()
    }

    fn sleep(&mut self, asleep: bool, now: Duration) {
        let (done, _wait) = sync_channel(1);
        self.handle(Order::Asleep(asleep, done), now);
    }

    fn run_until(&mut self, from: u64, to: u64) {
        (from..=to).for_each(|now| self.go_on(at(now)));
    }
}

#[test]
fn only_keys_with_a_macro_are_changed_and_come_back() {
    let keyboard = number_pad();
    let before = keyboard.keymap.borrow().clone();
    let bench = Bench::new(&[("input3", &keyboard)]);
    let mut control = bench.control();
    control.start_for(ME, false, at(0)).unwrap();
    let changed: Vec<_> = (0..before.len())
        .filter(|index| keyboard.keymap.borrow()[*index] != before[*index])
        .collect();
    assert_eq!(changed, [place(1), place(7)]);
    let codes: Vec<_> = changed
        .iter()
        .map(|index| keyboard.keymap.borrow()[*index])
        .collect();
    let mut heard = keyboard.heard.borrow().clone();
    heard.sort_unstable_by(|a, b| b.cmp(a));
    assert_eq!(codes, heard);
    assert!(codes.iter().all(|code| (0x290..=0x2ad).contains(code)));
    assert!(bench.record().exists());
    assert_eq!(bench.progress().keyboards, 1);
    control.handle(Order::End(ME.into(), 1), at(1));
    assert_eq!(*keyboard.keymap.borrow(), before);
    assert!(!bench.record().exists());
}

#[test]
fn a_desktop_that_opens_the_keyboard_meanwhile_still_finds_the_digits() {
    let keyboard = number_pad();
    keyboard.keymap.borrow_mut().extend([240, 0, 0]);
    let before = keyboard.keymap.borrow().clone();
    let bench = Bench::new(&[("input3", &keyboard)]);
    let mut control = bench.control();
    control.start_for(ME, false, at(0)).unwrap();
    let digits = [NUMBER_PAD[1], NUMBER_PAD[7]];
    assert!(
        digits
            .iter()
            .all(|code| Handle(Rc::clone(&keyboard)).has(*code))
    );
    let heard = keyboard.heard.borrow().clone();
    assert!(digits.iter().all(|code| !heard.contains(code)));
    drop(control);
    bench.control();
    assert_eq!(*keyboard.keymap.borrow(), before);
}

#[test]
fn a_key_plays_its_macro_and_any_macro_key_stops_it() {
    let keyboard = number_pad();
    let bench = Bench::new(&[("input3", &keyboard)]);
    let mut control = bench.control();
    control.start_for(ME, false, at(0)).unwrap();
    keyboard.press(place(7));
    control.run_until(1000, 1020);
    assert_eq!(bench.typed(), [(A, true), (A, false)]);
    assert_eq!(bench.ends(), [(0, End::Played)]);

    keyboard.press(place(7));
    control.run_until(1100, 1120);
    assert!(bench.typed().is_empty());

    keyboard.press(place(1));
    control.run_until(1500, 1520);
    assert_eq!(bench.typed(), [(SHIFT, true), (A, true)]);
    assert_eq!(bench.progress().playing, Some(1));
    keyboard.press(place(7));
    control.run_until(1600, 1610);
    assert_eq!(bench.typed(), [(A, false), (SHIFT, false)]);
    assert_eq!(bench.ends(), [(0, End::Stopped)]);
}

#[test]
fn a_key_that_was_held_while_it_was_changed_plays_nothing() {
    let keyboard = number_pad();
    let bench = Bench::new(&[("input3", &keyboard)]);
    let mut control = bench.control();
    control.start_for(ME, false, at(0)).unwrap();
    keyboard.press(place(7));
    control.run_until(200, 300);
    assert!(bench.typed().is_empty());
}

#[test]
fn whatever_takes_the_user_away_stops_and_restores() {
    let keyboard = number_pad();
    let before = keyboard.keymap.borrow().clone();
    let bench = Bench::new(&[("input3", &keyboard)]);
    let mut control = bench.control();
    control.start_for(ME, false, at(0)).unwrap();
    let away = Presence {
        active: false,
        locked: false,
    };
    let locked = Presence {
        active: true,
        locked: true,
    };
    let me = || ME.to_owned();
    let mut now = 1000;
    for (stop, resume) in [
        (Order::Presence(me(), locked), Order::Presence(me(), HERE)),
        (Order::Presence(me(), away), Order::Presence(me(), HERE)),
        (Order::Pause(me(), true), Order::Pause(me(), false)),
    ] {
        keyboard.press(place(1));
        control.run_until(now, now + 10);
        assert_eq!(bench.typed().len(), 2);
        control.handle(stop, at(now + 20));
        assert_eq!(bench.typed(), [(A, false), (SHIFT, false)]);
        assert_eq!(*keyboard.keymap.borrow(), before);
        assert!(!bench.progress().listening);
        control.handle(resume, at(now + 30));
        assert_ne!(*keyboard.keymap.borrow(), before);
        now += 1000;
    }
    control.sleep(true, at(now));
    assert_eq!(*keyboard.keymap.borrow(), before);
    control.handle(Order::Pause(me(), false), at(now));
    assert_eq!(*keyboard.keymap.borrow(), before);
    control.sleep(false, at(now));
    assert_ne!(*keyboard.keymap.borrow(), before);
    drop(control);
}

#[test]
fn keys_left_behind_by_a_crash_are_restored() {
    let keyboard = number_pad();
    let before = keyboard.keymap.borrow().clone();
    let bench = Bench::new(&[("input3", &keyboard)]);
    let mut control = bench.control();
    control.start_for(ME, false, at(0)).unwrap();
    drop(control);
    assert_ne!(*keyboard.keymap.borrow(), before);
    drop(bench.control());
    assert_eq!(*keyboard.keymap.borrow(), before);
    assert!(!bench.record().exists());
}

#[test]
fn a_key_someone_else_changed_meanwhile_is_left_alone() {
    let keyboard = number_pad();
    let bench = Bench::new(&[("input3", &keyboard)]);
    let mut control = bench.control();
    control.start_for(ME, false, at(0)).unwrap();
    keyboard.keymap.borrow_mut()[place(7)] = 99;
    control.handle(Order::End(ME.into(), 1), at(1));
    assert_eq!(keyboard.keymap.borrow()[place(7)], 99);
    assert_eq!(keyboard.keymap.borrow()[place(1)], NUMBER_PAD[1]);
}

#[test]
fn keyboards_come_and_go() {
    let (first, second) = (number_pad(), number_pad());
    let bench = Bench::new(&[("input3", &first)]);
    let mut control = bench.control();
    control.start_for(ME, false, at(0)).unwrap();
    bench.plug("input9", &second);
    control.plugged(at(1000));
    control.go_on(at(1900));
    assert_eq!(bench.progress().keyboards, 1);
    control.go_on(at(2000));
    assert_eq!(bench.progress().keyboards, 2);
    second.press(place(7));
    control.run_until(3000, 3010);
    assert_eq!(bench.typed().len(), 2);

    first.unplugged.set(true);
    bench.desk.plugged.borrow_mut().remove("input3");
    control.go_on(at(3100));
    assert_eq!(bench.progress().keyboards, 1);
    control.plugged(at(3100));
    control.go_on(at(4200));
    let record: Value = serde_json::from_str(&fs::read_to_string(bench.record()).unwrap()).unwrap();
    assert_eq!(
        record.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["input9"]
    );
}

#[test]
fn a_keyboard_with_macro_keys_of_its_own_keeps_them() {
    let mut keymap: Vec<u16> = (0x290..=0x2ac).collect();
    keymap.extend([0; 3]);
    keymap.push(NUMBER_PAD[7]);
    let keyboard = Plastic::with(&keymap);
    let bench = Bench::new(&[("input3", &keyboard)]);
    let mut control = bench.control();
    control.start_for(ME, false, at(0)).unwrap();
    assert_eq!(keyboard.keymap.borrow()[32], 0x2ad);
    keyboard.press(0);
    control.run_until(1000, 1010);
    assert!(bench.typed().is_empty());
    keyboard.press(32);
    control.run_until(1100, 1110);
    assert_eq!(bench.typed().len(), 2);
}

#[test]
fn keyboards_that_cannot_be_used_are_counted_and_unchanged() {
    let (taken, narrow, mouse) = (number_pad(), number_pad(), Plastic::with(&[0x110, 0x111]));
    taken.occupied.set(true);
    narrow.narrow.set(true);
    let before = taken.keymap.borrow().clone();
    let bench = Bench::new(&[("a", &taken), ("b", &narrow), ("c", &mouse)]);
    let mut control = bench.control();
    control.start_for(ME, false, at(0)).unwrap();
    let progress = bench.progress();
    assert_eq!(
        (progress.keyboards, progress.occupied, progress.unusable),
        (0, 1, 1)
    );
    assert_eq!(*taken.keymap.borrow(), before);
    assert_eq!(*narrow.keymap.borrow(), before);

    taken.occupied.set(false);
    control.plugged(at(0));
    control.go_on(at(1000));
    assert_eq!(bench.progress().keyboards, 1);
    taken.occupied.set(true);
    control.plugged(at(1000));
    control.go_on(at(2000));
    assert_eq!(bench.progress().occupied, 1);
    assert_eq!(*taken.keymap.borrow(), before);
}

#[test]
fn only_the_client_plays_and_only_a_number() {
    let bench = Bench::new(&[]);
    let mut control = bench.control();
    control.start_for(ME, false, at(0)).unwrap();
    let play = |client: &str, number, run| Order::Play {
        client: client.to_owned(),
        number,
        run,
    };
    control.handle(play(ME, 7, 5), at(1));
    control.handle(play(ME, 1, 6), at(1));
    control.run_until(1, 20);
    control.handle(play(":1.8", 7, 1), at(20));
    control.handle(play(ME, 3, 7), at(20));
    control.handle(Order::Pause(ME.into(), true), at(20));
    control.handle(play(ME, 7, 8), at(20));
    let failed = |problem: &str| End::Failed(problem.into());
    assert_eq!(
        bench.ends(),
        [
            (6, failed(STILL_PLAYING)),
            (5, End::Played),
            (1, failed(NOT_ON)),
            (7, failed("There is no macro on number pad 3.")),
            (8, failed(PAUSED)),
        ]
    );
    assert_eq!(bench.typed().len(), 2);
}

#[test]
fn another_user_waits_until_the_first_one_is_away() {
    let keyboard = number_pad();
    let bench = Bench::new(&[("input3", &keyboard)]);
    let mut control = bench.control();
    control.start_for(ME, false, at(0)).unwrap();
    assert_eq!(control.start_for(":1.9", false, at(1)), Err(IN_USE.into()));
    assert!(bench.progress().listening);
    control.handle(Order::Presence(ME.into(), Presence::default()), at(2));
    control.start_for(":1.9", false, at(3)).unwrap();
    control.handle(Order::Presence(ME.into(), HERE), at(4));
    control.handle(Order::End(ME.into(), 1), at(5));
    assert!(control.is_client(":1.9"));
}

#[test]
fn a_question_that_was_given_up_starts_nothing() {
    let keyboard = number_pad();
    let bench = Bench::new(&[("input3", &keyboard)]);
    let mut control = bench.control();
    control.claim_for(ME, at(0)).unwrap();
    assert!(!control.is_unused(at(60_000)));
    control.handle(Order::End(ME.into(), 1), at(60_000));
    let (answer, answered) = sync_channel(1);
    let request = Request {
        client: ME.into(),
        session: 1,
        document: document(),
        paused: false,
        present: HERE,
        watch: Box::new(()),
    };
    control.handle(Order::Start(Box::new(request), answer), at(60_000));
    assert_eq!(answered.recv().unwrap(), Err(NO_LONGER.into()));
    assert!(!control.is_unused(at(69_000)));
    assert!(control.is_unused(at(70_000)));
}

#[test]
fn typing_that_fails_is_reported() {
    let bench = Bench::new(&[]);
    let mut control = bench.control();
    control.start_for(ME, false, at(0)).unwrap();
    bench.desk.broken.set(true);
    let play = Order::Play {
        client: ME.into(),
        number: 7,
        run: 4,
    };
    control.handle(play, at(1));
    control.go_on(at(2));
    assert_eq!(bench.ends(), [(4, End::Failed("No.".into()))]);
}
