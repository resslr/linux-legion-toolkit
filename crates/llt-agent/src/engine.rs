use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::Duration,
};

use llt_core::charger;

use crate::{
    causes::{Causes, Chain},
    clock::{Clock, LocalTime, PassedMinutes},
    journal::{Reporter, Run, State, StepResult},
    macros::Action,
    pace::Pace,
    processes::Processes,
    rules::{Program, ReadyRule},
    step::{NamedStep, Step},
    sun::Place,
    trigger::{Happening, Moment, Trigger},
    watching::{SHORTEST_IDLE, Seen, Wanted},
    world::{Hardware, World},
};

const PROCESS_INTERVAL: Duration = Duration::from_secs(5);
const BATTERY_INTERVAL: Duration = Duration::from_secs(60);
const CHARGER_INTERVAL: Duration = Duration::from_secs(30);
const RESUME_SETTLE: Duration = Duration::from_secs(4);
const CUSTOM_MODE: &str = "godmode";
const LONGEST_CATCH_UP: i64 = 5;
const NOT_ON_STARTUP: &str = "For safety, one step was skipped on startup.";

pub type Outcome = Result<Option<String>, String>;

pub trait Host {
    fn hardware(&self) -> Hardware;
    fn low_wattage_charger(&self) -> Option<bool>;
    fn processes(&self, names: &BTreeSet<String>) -> Processes;
    fn perform(&self, step: &Step) -> Outcome;
    fn hold_sleep(&self, hold: bool);
    fn play_macro(&self, playing: Playing) -> Result<(), String>;
    fn stop_macro(&self, number: u8);
    fn follow_desktop(&self, wanted: &Wanted) -> Seen;
    fn usb_devices(&self) -> BTreeSet<String>;
    fn active_preset(&self) -> Option<String>;
    fn gpu_modes(&self) -> GpuModes;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Playing {
    pub run: u64,
    pub step: usize,
    pub number: u8,
}

#[derive(Debug, Clone, Default)]
pub struct GpuModes {
    pub before: Option<String>,
    pub now: Option<String>,
}

pub enum Message {
    HardwareChanged,
    DevicesChanged,
    PresetChanged(String),
    Saw(Box<dyn FnOnce(&mut World) + Send>),
    Sleep,
    Resume,
    Ready { startup: bool },
    Rules(Program),
    Run { id: u64, rule: String },
    Stop(String),
    MacroEnded(Playing, Outcome),
}

impl Message {
    pub fn saw(change: impl FnOnce(&mut World) + Send + 'static) -> Self {
        Self::Saw(Box::new(change))
    }
}

#[derive(Debug, Default)]
struct Needs {
    apps: BTreeSet<String>,
    games: bool,
    lock: bool,
    battery: bool,
    charger_wattage: bool,
    time: bool,
    sleep: bool,
    sun: bool,
    periods: BTreeSet<u32>,
    preset: bool,
    usb: bool,
    desktop: Wanted,
}

impl Needs {
    fn of(program: &Program) -> Self {
        let mut needs = Self::default();
        for trigger in program.active_triggers() {
            match trigger {
                Trigger::Apps { names, .. } => needs.apps.extend(names.iter().cloned()),
                Trigger::Game(_) => needs.games = true,
                Trigger::Locked(_) => needs.lock = true,
                Trigger::BatteryBelow(_) | Trigger::BatteryAbove(_) => needs.battery = true,
                Trigger::LowWattageCharger => needs.charger_wattage = true,
                Trigger::Time { .. } | Trigger::TimeRange { .. } => needs.time = true,
                Trigger::Moment(Moment::Sleep) => needs.sleep = true,
                Trigger::Moment(Moment::Sunrise | Moment::Sunset) | Trigger::Daylight(_) => {
                    needs.time = true;
                    needs.sun = true;
                }
                Trigger::Periodic(period) => {
                    needs.periods.insert(*period);
                }
                Trigger::PresetInUse(_) => needs.preset = true,
                Trigger::Usb { .. } => needs.usb = true,
                Trigger::Inactive(seconds) => {
                    needs.desktop.idle.insert(*seconds);
                }
                Trigger::Active => {
                    needs.desktop.idle.insert(SHORTEST_IDLE);
                }
                Trigger::DisplaysOn(_) => needs.desktop.displays = true,
                Trigger::Hdr(_) => needs.desktop.hdr = true,
                _ => {}
            }
        }
        needs
    }

    fn processes(&self) -> bool {
        self.games || self.lock || !self.apps.is_empty()
    }
}

#[derive(Default)]
struct Origin {
    fired: Option<usize>,
    moment: Option<Moment>,
    after: Option<u64>,
    chain: Chain,
}

impl Origin {
    fn name(&self, rule: &ReadyRule) -> String {
        match (self.moment, self.fired) {
            (Some(Moment::Startup), _) => "startup".into(),
            (_, Some(fired)) => rule.trigger_kinds[fired].clone(),
            (_, None) => "manual".into(),
        }
    }
}

struct Active {
    run: Run,
    rule: ReadyRule,
    origin: Origin,
    steps: VecDeque<NamedStep>,
    wake: Duration,
    playing: Option<Playing>,
}

pub struct Engine<H, C, R> {
    host: H,
    clock: C,
    reporter: R,
    ids: Arc<AtomicU64>,
    program: Program,
    needs: Needs,
    world: World,
    charger: charger::Watch,
    ready: bool,
    sleeping: bool,
    active: Vec<Active>,
    pace: BTreeMap<String, Pace>,
    next_processes: Duration,
    next_battery: Duration,
    next_charger: Duration,
    next_minute: Duration,
    next_periods: BTreeMap<u32, Duration>,
    causes: Causes,
    last_minute: Option<i64>,
    passed_minutes: PassedMinutes,
}

impl<H: Host, C: Clock, R: Reporter> Engine<H, C, R> {
    pub fn new(host: H, clock: C, reporter: R, ids: Arc<AtomicU64>) -> Self {
        Self {
            host,
            clock,
            reporter,
            ids,
            program: Program::default(),
            needs: Needs::default(),
            world: World::default(),
            charger: charger::Watch::default(),
            ready: false,
            sleeping: false,
            active: Vec::new(),
            pace: BTreeMap::new(),
            next_processes: Duration::ZERO,
            next_battery: Duration::ZERO,
            next_charger: Duration::ZERO,
            next_minute: Duration::ZERO,
            next_periods: BTreeMap::new(),
            causes: Causes::default(),
            last_minute: None,
            passed_minutes: PassedMinutes::default(),
        }
    }

    pub fn work(mut self, messages: &Receiver<Message>) {
        loop {
            let message = match self.idle_time() {
                Some(time) => messages.recv_timeout(time),
                None => messages.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match message {
                Ok(message) => self.handle_all(message, messages),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.look_around();
            self.advance();
        }
    }

    fn handle_all(&mut self, first: Message, messages: &Receiver<Message>) {
        let mut hardware_changed = false;
        for message in std::iter::once(first).chain(messages.try_iter()) {
            if matches!(message, Message::HardwareChanged) {
                hardware_changed = true;
            } else {
                self.handle(message);
            }
        }
        if hardware_changed {
            self.handle(Message::HardwareChanged);
        }
    }

    pub fn handle(&mut self, message: Message) {
        match message {
            Message::HardwareChanged => self.look_at_hardware(),
            Message::DevicesChanged => self.look_at_devices(),
            Message::PresetChanged(name) => self.look_at_preset(name),
            Message::Saw(change) => self.change(change),
            Message::Sleep => self.fall_asleep(),
            Message::Resume => self.wake_up(),
            Message::Ready { startup } => {
                self.look_at_hardware();
                self.look_at_processes();
                self.look_at_clock();
                let gpu = self.host.gpu_modes();
                self.world.gpu_mode = gpu.now;
                self.plan_periods();
                self.ready = true;
                if startup {
                    let mut before = self.world.clone();
                    before.gpu_mode = gpu.before;
                    self.fire_since(&before, Happening::Moment(Moment::Startup));
                }
            }
            Message::Rules(program) => self.replace_rules(program),
            Message::Run { id, rule } => self.run_now(id, &rule),
            Message::Stop(rule) => self.stop(|active| active.rule.name == rule, "You stopped it."),
            Message::MacroEnded(playing, outcome) => self.macro_ended(playing, outcome),
        }
    }

    pub fn idle_time(&self) -> Option<Duration> {
        let now = self.clock.now();
        let mut wakes: Vec<Duration> = self
            .active
            .iter()
            .filter(|active| self.may_run(active))
            .map(|active| active.wake)
            .collect();
        if self.ready {
            if self.needs.processes() {
                wakes.push(self.next_processes);
            }
            if self.needs.battery {
                wakes.push(self.next_battery);
            }
            if self.watches_charger() {
                wakes.push(self.next_charger);
            }
            if self.needs.time {
                wakes.push(self.next_minute);
            }
            wakes.extend(self.next_periods.values());
        }
        wakes.into_iter().min().map(|wake| wake.saturating_sub(now))
    }

    pub fn look_around(&mut self) {
        if !self.ready {
            return;
        }
        let now = self.clock.now();
        if self.needs.time && now >= self.next_minute {
            self.look_at_clock();
        }
        self.look_at_periods();
        if self.needs.processes() && now >= self.next_processes {
            self.look_at_processes();
        }
        if self.needs.battery && now >= self.next_battery
            || self.watches_charger() && now >= self.next_charger
        {
            self.look_at_hardware();
        }
    }

    fn look_at_hardware(&mut self) {
        self.look_at_hardware_after(&Chain::new());
    }

    fn look_at_hardware_after(&mut self, chain: &Chain) {
        self.next_battery = self.clock.now() + BATTERY_INTERVAL;
        let mut seen = self.host.hardware();
        let low_wattage = self.look_at_charger(seen.charger);
        let enters_custom_mode = seen.power_mode.as_deref() == Some(CUSTOM_MODE)
            && self.world.power_mode != seen.power_mode;
        let outdated =
            !chain.is_empty() || enters_custom_mode || self.world.active_preset.is_none();
        let preset = (self.needs.preset && outdated)
            .then(|| self.host.active_preset())
            .flatten();
        if self.needs.preset && enters_custom_mode {
            seen = self.host.hardware();
        }
        self.change_caused_by(chain, |world| {
            world.see(seen);
            world.low_wattage = low_wattage.or(world.low_wattage);
            world.active_preset = preset.or_else(|| world.active_preset.take());
        });
    }

    fn look_at_preset(&mut self, announced: String) {
        if self.needs.preset {
            let active = self.host.active_preset().unwrap_or(announced);
            self.change(|world| world.active_preset = Some(active));
        }
    }

    fn look_at_devices(&mut self) {
        if self.needs.usb {
            let seen = self.host.usb_devices();
            self.change(|world| world.usb = Some(seen));
        }
    }

    fn watches_charger(&self) -> bool {
        self.needs.charger_wattage && (self.charger.settling() || self.world.charger == Some(true))
    }

    fn look_at_charger(&mut self, connected: Option<bool>) -> Option<bool> {
        if !self.needs.charger_wattage {
            return None;
        }
        let now = self.clock.now();
        let low_wattage = self.charger.see(self.host.low_wattage_charger(), now);
        if self.charger.settling() || connected != self.world.charger {
            self.next_charger = now + charger::SETTLE;
        } else if self.next_charger <= now {
            self.next_charger = now + CHARGER_INTERVAL;
        }
        low_wattage
    }

    fn look_at_processes(&mut self) {
        if !self.needs.processes() {
            return;
        }
        self.next_processes = self.clock.now() + PROCESS_INTERVAL;
        let seen = self.host.processes(&self.needs.apps);
        let apps: BTreeMap<_, _> = self
            .needs
            .apps
            .iter()
            .map(|name| (name.clone(), seen.running.contains(name)))
            .collect();
        let (games, lock) = (self.needs.games, self.needs.lock);
        self.causes.scanned(&seen.started_by_rules);
        self.change(|world| {
            world.apps = apps;
            if games {
                world.steam_game = Some(seen.steam_game);
            }
            if lock {
                world.locker = Some(seen.locker);
            }
        });
    }

    fn look_at_clock(&mut self) {
        self.next_minute = self.clock.now() + self.clock.until_next(60);
        let now = self.clock.minute();
        let last = self.last_minute.replace(now).unwrap_or(now - 1);
        let first = match now - last {
            0 => return,
            1..=LONGEST_CATCH_UP => last + 1,
            _ => now,
        };
        for minute in first..=now {
            let previous = self.clock.local(minute - 1);
            let time = self.clock.local(minute);
            let earlier = self.sun_is_up(now - minute + 1);
            let daylight = self.sun_is_up(now - minute);
            self.change(|world| {
                world.time = Some(time);
                world.daylight = daylight;
            });
            for skipped in previous.0 + 1..time.0 {
                self.fire(Happening::Minute(LocalTime(skipped)));
            }
            if !self.passed_minutes.is_repeat(time, minute) {
                self.fire(Happening::Minute(time));
            }
            match (earlier, daylight) {
                (Some(false), Some(true)) => self.fire(Happening::Moment(Moment::Sunrise)),
                (Some(true), Some(false)) => self.fire(Happening::Moment(Moment::Sunset)),
                _ => {}
            }
        }
    }

    fn sun_is_up(&self, minutes_ago: i64) -> Option<bool> {
        let place: Place = self.needs.sun.then(|| self.clock.place())??;
        let minute = self.clock.minute() - minutes_ago;
        Some(place.sun_is_up(minute * 60))
    }

    fn plan_periods(&mut self) {
        let now = self.clock.now();
        self.next_periods = self
            .needs
            .periods
            .iter()
            .map(|period| (*period, now + self.clock.until_next(*period)))
            .collect();
    }

    fn look_at_periods(&mut self) {
        let now = self.clock.now();
        let passed: Vec<_> = self
            .next_periods
            .iter()
            .filter(|(_, next)| **next <= now)
            .map(|(period, _)| *period)
            .collect();
        for period in passed {
            let next = now + self.clock.until_next(period);
            self.next_periods.insert(period, next);
            self.fire(Happening::Period(period));
        }
    }

    fn change(&mut self, edit: impl FnOnce(&mut World)) {
        self.change_caused_by(&Chain::new(), edit);
    }

    fn change_caused_by(&mut self, chain: &Chain, edit: impl FnOnce(&mut World)) {
        let before = self.world.clone();
        edit(&mut self.world);
        if !self.ready || before == self.world {
            return;
        }
        let after = self.world.clone();
        let mut handled = BTreeSet::new();
        for without in after.without_each_change(&before) {
            let caused = without.power_mode != after.power_mode
                || without.active_preset != after.active_preset;
            let chain = if caused {
                chain.clone()
            } else {
                self.causes.take(&without, &after, self.clock.now())
            };
            self.stop(
                |active| {
                    !chain.contains(&active.rule.name)
                        && !handled.contains(&active.rule.name)
                        && active.origin.fired.is_some_and(|fired| {
                            active.rule.outdated(fired, &before, &after)
                                && active.rule.outdated(fired, &without, &after)
                        })
                },
                "Its triggers no longer apply.",
            );
            let matching = self
                .matching(&without, Happening::Change)
                .into_iter()
                .filter(|(rule, fired)| {
                    rule.triggers[*fired].fires(&before, &after, Happening::Change)
                        && handled.insert(rule.name.clone())
                })
                .collect();
            self.start_all(matching, Happening::Change, &chain);
        }
    }

    fn fire(&mut self, happening: Happening) {
        self.fire_since(&self.world.clone(), happening);
    }

    fn fire_since(&mut self, before: &World, happening: Happening) {
        if self.ready {
            let matching = self.matching(before, happening);
            self.start_all(matching, happening, &Chain::new());
        }
    }

    fn matching(&self, before: &World, happening: Happening) -> Vec<(ReadyRule, usize)> {
        if !self.program.enabled {
            return Vec::new();
        }
        self.program
            .rules
            .iter()
            .filter(|rule| rule.enabled)
            .filter_map(|rule| {
                let fired = rule.matched_by(before, &self.world, happening)?;
                Some((rule.clone(), fired))
            })
            .collect()
    }

    fn start_all(
        &mut self,
        matching: Vec<(ReadyRule, usize)>,
        happening: Happening,
        chain: &Chain,
    ) {
        let moment = match happening {
            Happening::Moment(moment) => Some(moment),
            _ => None,
        };
        let mut previous = None;
        let mut winner: Option<String> = None;
        for (rule, fired) in matching {
            let origin = Origin {
                fired: Some(fired),
                moment,
                after: previous,
                chain: chain.clone(),
            };
            let cause = origin.name(&rule);
            let allowed = if let Some(winner) = &winner {
                Err(format!("The action {winner:?} ran instead."))
            } else if chain.contains(&rule.name) {
                Err("It caused this change itself, so it did not run again.".into())
            } else {
                let pace = self.pace.entry(rule.name.clone()).or_default();
                pace.may_start(self.clock.now(), rule.triggers[fired].repeats_by_design())
            };
            match allowed {
                Ok(true) => {}
                Ok(false) => continue,
                Err(problem) => {
                    self.skip(&rule.name, cause, problem);
                    continue;
                }
            }
            if rule.exclusive {
                winner = Some(rule.name.clone());
            }
            let id = self.new_id();
            self.start(id, rule, origin);
            previous = Some(id);
        }
    }

    fn new_id(&self) -> u64 {
        self.ids.fetch_add(1, Ordering::Relaxed)
    }

    fn new_run(&self, id: u64, rule: &str, cause: String, state: State) -> Run {
        Run {
            id,
            rule: rule.to_owned(),
            cause,
            state,
            message: None,
            started: self.clock.unix(),
            steps: Vec::new(),
        }
    }

    fn skip(&self, rule: &str, cause: String, message: String) {
        let mut run = self.new_run(self.new_id(), rule, cause, State::Skipped);
        run.message = Some(message);
        self.reporter.report(&run);
    }

    fn run_now(&mut self, id: u64, name: &str) {
        let Some(rule) = self.program.rules.iter().find(|rule| rule.name == name) else {
            let mut run = self.new_run(id, name, "manual".into(), State::Failed);
            run.message = Some("This action no longer exists.".into());
            self.reporter.report(&run);
            return;
        };
        let rule = rule.clone();
        self.start(id, rule, Origin::default());
    }

    fn start(&mut self, id: u64, rule: ReadyRule, mut origin: Origin) {
        self.stop(|active| active.rule.name == rule.name, "It started again.");
        let steps: VecDeque<_> = self.program.all_steps(&rule.name).into();
        let run = self.new_run(id, &rule.name, origin.name(&rule), State::Running);
        self.reporter.report(&run);
        let settle = match origin.moment {
            Some(Moment::Resume) => RESUME_SETTLE,
            _ => Duration::ZERO,
        };
        origin.chain.insert(rule.name.clone());
        self.active.push(Active {
            run,
            rule,
            origin,
            steps,
            wake: self.clock.now() + settle,
            playing: None,
        });
    }

    fn stop(&mut self, which: impl Fn(&Active) -> bool, why: &str) {
        let (stopped, kept) = self.active.drain(..).partition(|active| which(active));
        self.active = kept;
        for active in stopped {
            if let Some(playing) = active.playing {
                self.host.stop_macro(playing.number);
            }
            self.finish(active, State::Stopped, Some(why.to_owned()));
        }
    }

    fn finish(&self, mut active: Active, state: State, message: Option<String>) {
        active.run.state = state;
        active.run.message = message;
        self.reporter.report(&active.run);
    }

    fn may_run(&self, active: &Active) -> bool {
        let after = active.origin.after;
        active.playing.is_none()
            && after.is_none_or(|id| self.active.iter().all(|other| other.run.id != id))
    }

    fn macro_ended(&mut self, playing: Playing, outcome: Outcome) {
        let mut runs = self.active.iter_mut();
        let Some(active) = runs.find(|active| active.playing == Some(playing)) else {
            return;
        };
        active.playing = None;
        if let Some(step) = active.run.steps.last_mut() {
            match outcome {
                Ok(result) => step.result = result,
                Err(problem) => step.error = Some(problem),
            }
        }
        self.reporter.report(&active.run);
    }

    pub fn advance(&mut self) {
        let now = self.clock.now();
        let next = self
            .active
            .iter()
            .position(|active| active.wake <= now && self.may_run(active));
        if let Some(index) = next {
            self.advance_run(index);
        }
        if self.sleeping
            && !self
                .active
                .iter()
                .any(|active| active.origin.moment == Some(Moment::Sleep))
        {
            self.sleeping = false;
            self.host.hold_sleep(false);
        }
    }

    fn advance_run(&mut self, index: usize) {
        let active = &mut self.active[index];
        let id = active.run.id;
        if let Some(named) = active.steps.pop_front() {
            let starting = active.origin.moment == Some(Moment::Startup);
            let skipped = starting && named.step.is_skipped_on_startup();
            let outcome = match &named.step {
                Step::Delay(time) => {
                    active.wake = self.clock.now() + *time;
                    Ok(None)
                }
                Step::Macro(Action::Play(number)) => {
                    let playing = Playing {
                        run: id,
                        step: active.run.steps.len(),
                        number: *number,
                    };
                    self.host.play_macro(playing).map(|()| {
                        active.playing = Some(playing);
                        None
                    })
                }
                _ if skipped => Ok(Some(NOT_ON_STARTUP.into())),
                step => self.host.perform(step),
            };
            let (result, error) = match outcome {
                Ok(result) => (result, None),
                Err(problem) => (None, Some(problem)),
            };
            let took_effect = match &named.step {
                Step::Program(_) => error.is_none(),
                _ => !skipped,
            };
            let plays_macro = active.playing.is_some();
            active.run.steps.push(StepResult {
                step: named.summary,
                result,
                error,
            });
            self.reporter.report(&active.run);
            if took_effect {
                let (apps, chain) = (&self.world.apps, &active.origin.chain);
                self.causes
                    .expect(&named.step, apps, chain, self.clock.now());
            }
            if named.step.changes_power_mode() {
                let chain = active.origin.chain.clone();
                self.look_at_hardware_after(&chain);
            } else if matches!(named.step, Step::Delay(_)) || plays_macro {
                return;
            }
        }
        let finished = |active: &Active| active.run.id == id && active.steps.is_empty();
        if let Some(index) = self.active.iter().position(finished) {
            let active = self.active.remove(index);
            let failed = active.run.steps.iter().any(|step| step.error.is_some());
            let state = if failed { State::Failed } else { State::Done };
            self.finish(active, state, None);
        }
    }

    fn fall_asleep(&mut self) {
        self.sleeping = true;
        self.stop(
            |active| active.origin.moment == Some(Moment::Resume),
            "The laptop went back to sleep.",
        );
        self.look_at_hardware();
        self.fire(Happening::Moment(Moment::Sleep));
    }

    fn wake_up(&mut self) {
        self.sleeping = false;
        self.stop(
            |active| active.origin.moment == Some(Moment::Sleep),
            "The laptop woke up before it finished.",
        );
        self.host.hold_sleep(self.needs.sleep);
        self.look_at_hardware();
        self.look_at_devices();
        self.look_at_clock();
        self.plan_periods();
        self.fire(Happening::Moment(Moment::Resume));
    }

    fn replace_rules(&mut self, program: Program) {
        self.look_at_hardware();
        self.look_at_processes();
        self.look_at_clock();
        self.stop(
            |active| {
                let kept = |rule: &ReadyRule| {
                    rule.name == active.rule.name && rule.enabled && program.enabled
                };
                active.origin.fired.is_some() && !program.rules.iter().any(kept)
            },
            "The action was turned off or removed.",
        );
        let needs = Needs::of(&program);
        if needs.desktop != self.needs.desktop {
            let seen = self.host.follow_desktop(&needs.desktop);
            self.world.idle = seen.idle;
            self.world.displays_on = seen.displays_on;
            self.world.hdr = seen.hdr;
        }
        if !needs.usb {
            self.world.usb = None;
        } else if !self.needs.usb {
            self.world.usb = Some(self.host.usb_devices());
        }
        if needs.preset && !self.needs.preset {
            self.world.active_preset = self.host.active_preset();
        }
        self.needs = needs;
        self.world.daylight = self.sun_is_up(0);
        self.plan_periods();
        self.world
            .apps
            .retain(|name, _| self.needs.apps.contains(name));
        if !self.needs.games {
            self.world.steam_game = None;
        }
        if !self.needs.lock {
            self.world.locker = None;
        }
        if !self.needs.charger_wattage {
            self.charger = charger::Watch::default();
            self.world.low_wattage = None;
        }
        self.program = program;
        self.pace.clear();
        self.host.hold_sleep(self.needs.sleep);
        if self.needs.charger_wattage {
            self.look_at_hardware();
        }
        self.look_at_processes();
    }
}

#[cfg(test)]
mod tests;
