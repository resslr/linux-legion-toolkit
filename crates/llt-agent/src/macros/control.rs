use std::{
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

use futures_util::StreamExt;
use llt_core::macros::{Document, Progress};
use serde::Serialize;
use zbus::{
    Connection,
    fdo::DBusProxy,
    names::{OwnedUniqueName, UniqueName},
};

use super::{
    helper::{self, Helper},
    retries::Retries,
};
use crate::engine::Outcome;

const STOPPED: &str = "The macro was stopped before its end.";
const SILENT: &str = "The macro did not start in time.";
const UNKNOWN_LOCK: &str =
    "Macros do not play, because it is unknown whether the screen is locked.";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    #[default]
    Off,
    Empty,
    Starting,
    Asking,
    Ready,
    NotAllowed,
    Interrupted,
    Failed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Status {
    pub state: State,
    pub message: Option<String>,
    #[serde(flatten)]
    pub progress: Progress,
}

#[derive(Debug)]
pub struct Trouble {
    pub state: State,
    pub message: String,
}

type Answer = SyncSender<Result<(), String>>;
type Report = Box<dyn FnOnce(Outcome) + Send>;

struct End(Option<Report>);

impl End {
    fn tell(mut self, outcome: Outcome) {
        if let Some(report) = self.0.take() {
            report(outcome);
        }
    }
}

impl Drop for End {
    fn drop(&mut self) {
        if let Some(report) = self.0.take() {
            report(Err("The macros service stopped.".into()));
        }
    }
}

pub enum Order {
    Use {
        document: Arc<Document>,
        ask: bool,
    },
    Allow,
    Opened {
        link: u32,
        result: Result<(), Trouble>,
    },
    Progress(Progress),
    Ended {
        run: u32,
        stopped: bool,
        problem: String,
    },
    Lost,
    Locked(bool),
    Foreground(bool),
    Asleep(bool),
    Recording(Option<OwnedUniqueName>),
    RecorderGone(OwnedUniqueName),
    Play {
        number: u8,
        answer: Answer,
        ended: Report,
    },
    Stop(Option<u8>),
}

struct Link {
    id: u32,
    opened: bool,
    paused: bool,
}

struct Run {
    id: u32,
    number: u8,
    end: End,
    starts_by: Option<Duration>,
}

pub struct Control<A> {
    helper: Helper,
    session: Connection,
    orders: Sender<Order>,
    announce: A,
    document: Arc<Document>,
    status: Status,
    link: Option<Link>,
    links: u32,
    run: Option<Run>,
    runs: u32,
    locked: Option<bool>,
    foreground: bool,
    asleep: bool,
    recorder: Option<OwnedUniqueName>,
    retry: Option<Duration>,
    retries: Retries,
    start: Instant,
}

impl<A: Fn(&Status)> Control<A> {
    pub fn new(helper: Helper, session: Connection, orders: Sender<Order>, announce: A) -> Self {
        let retries = Retries::new(helper.pace.retry, helper.pace.stable);
        Self {
            helper,
            session,
            orders,
            announce,
            document: Arc::default(),
            status: Status::default(),
            link: None,
            links: 0,
            run: None,
            runs: 0,
            locked: None,
            foreground: true,
            asleep: false,
            recorder: None,
            retry: None,
            retries,
            start: Instant::now(),
        }
    }

    pub fn work(mut self, orders: &Receiver<Order>) {
        self.listen();
        loop {
            let now = self.start.elapsed();
            let starts_by = self.run.as_ref().and_then(|run| run.starts_by);
            let next = starts_by.into_iter().chain(self.retry).min();
            let order = match next {
                Some(time) => orders.recv_timeout(time.saturating_sub(now)),
                None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match order {
                Ok(order) => self.handle(order),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return self.close(),
            }
            self.go_on();
        }
    }

    fn listen(&self) {
        match zbus::block_on(self.helper.events()) {
            Ok(mut events) => {
                let orders = self.orders.clone();
                thread::spawn(move || {
                    while let Some(order) = zbus::block_on(events.next()) {
                        if orders.send(order).is_err() {
                            return;
                        }
                    }
                });
            }
            Err(e) => eprintln!("nothing is heard from the service for macro keys: {e}"),
        }
    }

    fn show(&mut self, change: impl FnOnce(&mut Status)) {
        let before = self.status.clone();
        change(&mut self.status);
        if self.status != before {
            (self.announce)(&self.status);
        }
    }

    fn show_state(&mut self, state: State, message: Option<String>) {
        self.show(|status| {
            status.state = state;
            status.message = message;
            if state != State::Ready {
                status.progress = Progress::default();
            }
        });
    }

    fn handle(&mut self, order: Order) {
        match order {
            Order::Use { document, ask } => self.replace(document, ask),
            Order::Allow => {
                if self.link.is_none() {
                    self.retries.reset();
                    self.open(true);
                }
            }
            Order::Opened { link, result } => {
                if self.link.as_ref().is_some_and(|open| open.id == link) {
                    self.opened(result);
                }
            }
            Order::Progress(progress) => {
                if let Some(run) = &mut self.run
                    && progress.playing == Some(run.number)
                {
                    run.starts_by = None;
                }
                if self.link.is_some() {
                    self.show(|status| {
                        if progress.playing.is_some() {
                            status.message = None;
                        }
                        status.progress = progress;
                    });
                }
            }
            Order::Ended {
                run,
                stopped,
                problem,
            } => self.ended(run, stopped, problem),
            Order::Lost => {
                if self.link.take().is_some() {
                    self.fail(helper::lost());
                }
            }
            Order::Locked(locked) => {
                self.locked = Some(locked);
                self.pause_or_go_on();
            }
            Order::Asleep(asleep) => {
                self.asleep = asleep;
                self.pause_or_go_on();
            }
            Order::Foreground(foreground) => {
                if self.foreground != foreground {
                    self.foreground = foreground;
                    self.close();
                    self.open(false);
                }
            }
            Order::Recording(recorder) => {
                if let Some(name) = &recorder {
                    self.watch_recorder(name.clone());
                }
                self.recorder = recorder;
                self.pause_or_go_on();
            }
            Order::RecorderGone(name) => {
                self.recorder.take_if(|recorder| *recorder == name);
                self.pause_or_go_on();
            }
            Order::Play {
                number,
                answer,
                ended,
            } => {
                let allowed = self.may_play(number);
                let plays = allowed.is_ok();
                if answer.send(allowed).is_ok() && plays {
                    self.play(number, ended);
                }
            }
            Order::Stop(number) => {
                let playing = self.run.as_ref().map(|run| run.number);
                if number.is_none() || number == playing.or(self.status.progress.playing) {
                    self.tell(Helper::stop);
                }
            }
        }
    }

    fn watch_recorder(&self, name: OwnedUniqueName) {
        let (session, orders) = (self.session.clone(), self.orders.clone());
        thread::spawn(move || {
            if let Err(e) = zbus::block_on(until_gone(&session, &name)) {
                eprintln!("the end of a recording may go unnoticed: {e}");
            }
            let _ = orders.send(Order::RecorderGone(name));
        });
    }

    fn replace(&mut self, document: Arc<Document>, ask: bool) {
        if ask {
            self.retries.reset();
        }
        let same = document == self.document && self.link.is_some();
        self.document = document;
        if !same {
            self.close();
            self.open(ask);
        }
    }

    fn open(&mut self, ask: bool) {
        self.retry = None;
        if !self.document.enabled {
            return self.show_state(State::Off, None);
        }
        if self.document.macros.is_empty() {
            return self.show_state(State::Empty, None);
        }
        self.show_state(if ask { State::Asking } else { State::Starting }, None);
        if !self.foreground {
            return;
        }
        self.links += 1;
        let paused = self.obstacle().is_some();
        self.link = Some(Link {
            id: self.links,
            opened: false,
            paused,
        });
        let orders = self.orders.clone();
        self.helper
            .start(self.links, &self.document, ask, paused, orders);
    }

    fn opened(&mut self, result: Result<(), Trouble>) {
        match result {
            Ok(()) => {
                if let Some(link) = &mut self.link {
                    link.opened = true;
                }
                self.retries.opened(self.start.elapsed());
                self.show(|status| status.state = State::Ready);
                self.pause_or_go_on();
            }
            Err(trouble) => {
                self.link = None;
                self.fail(trouble);
            }
        }
    }

    fn fail(&mut self, trouble: Trouble) {
        self.finish(Err(trouble.message.clone()));
        if trouble.state == State::Interrupted {
            self.retry = self.retries.next(self.start.elapsed());
        }
        self.show_state(trouble.state, Some(trouble.message));
    }

    fn close(&mut self) {
        self.retry = None;
        self.finish(Ok(Some(STOPPED.into())));
        if let Some(link) = self.link.take()
            && let Err(trouble) = self.helper.end(link.id)
        {
            eprintln!("macros were not ended: {}", trouble.message);
        }
    }

    fn tell(&mut self, call: impl FnOnce(&Helper) -> Result<(), Trouble>) {
        if self.link.as_ref().is_none_or(|link| !link.opened) {
            return;
        }
        if let Err(trouble) = call(&self.helper) {
            self.link = None;
            self.fail(trouble);
        }
    }

    fn pause_or_go_on(&mut self) {
        let obstacle = self.obstacle();
        let paused = obstacle.is_some();
        let Some(link) = self.link.as_mut().filter(|link| link.opened) else {
            return;
        };
        if link.paused != paused {
            link.paused = paused;
            self.tell(|helper| helper.pause(paused));
        }
        let unknown = obstacle.filter(|_| self.locked.is_none());
        if self.link.is_some() {
            self.show(|status| status.message = unknown.map(str::to_owned));
        }
    }

    fn obstacle(&self) -> Option<&'static str> {
        match self.locked {
            None => return Some(UNKNOWN_LOCK),
            Some(true) => {
                return Some("Macros do not play while the screen is locked.");
            }
            Some(false) => {}
        }
        if self.asleep {
            return Some("Macros do not play while the laptop goes to sleep.");
        }
        if !self.foreground {
            return Some("Another user is using the laptop.");
        }
        self.recorder.as_ref().map(|_| "A macro is being recorded.")
    }

    fn may_play(&self, number: u8) -> Result<(), String> {
        if !self.document.enabled {
            return Err("Macros are turned off.".into());
        }
        if !self.document.macros.contains_key(&number) {
            return Err(format!("There is no macro on number pad {number}."));
        }
        if let Some(obstacle) = self.obstacle() {
            return Err(obstacle.into());
        }
        if self.link.as_ref().is_none_or(|link| !link.opened) {
            return Err(self.status.message.clone().unwrap_or_else(|| {
                "Macros are not ready yet. Open the Macro page to see why.".into()
            }));
        }
        if self.run.is_some() || self.status.progress.playing.is_some() {
            return Err("Another macro is still playing.".into());
        }
        Ok(())
    }

    fn play(&mut self, number: u8, ended: Report) {
        self.runs += 1;
        let id = self.runs;
        self.run = Some(Run {
            id,
            number,
            end: End(Some(ended)),
            starts_by: Some(self.start.elapsed() + self.helper.pace.answer),
        });
        self.tell(|helper| helper.play(number, id));
    }

    fn ended(&mut self, run: u32, stopped: bool, problem: String) {
        let ours = self.run.as_ref().is_some_and(|ours| ours.id == run);
        if ours {
            self.finish(match (stopped, problem.is_empty()) {
                (true, _) => Ok(Some(STOPPED.into())),
                (false, true) => Ok(None),
                (false, false) => Err(problem),
            });
        } else if !problem.is_empty() && self.link.is_some() {
            self.show(|status| status.message = Some(problem));
        }
    }

    fn finish(&mut self, outcome: Outcome) {
        if let Some(run) = self.run.take() {
            run.end.tell(outcome);
        }
    }

    fn go_on(&mut self) {
        let now = self.start.elapsed();
        if self.retry.is_some_and(|retry| retry <= now) {
            self.open(false);
        }
        let starts_by = self.run.as_ref().and_then(|run| run.starts_by);
        if starts_by.is_some_and(|time| time <= now) {
            self.finish(Err(SILENT.into()));
        }
    }
}

async fn until_gone(session: &Connection, name: &UniqueName<'_>) -> zbus::Result<()> {
    let bus = DBusProxy::new(session).await?;
    let mut owners = bus
        .receive_name_owner_changed_with_args(&[(0, name.as_str())])
        .await?;
    if !bus.name_has_owner(name.clone().into()).await? {
        return Ok(());
    }
    while let Some(change) = owners.next().await {
        if change.args()?.new_owner().is_none() {
            break;
        }
    }
    Ok(())
}
