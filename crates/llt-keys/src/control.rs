use std::{
    sync::{Arc, mpsc::SyncSender},
    time::Duration,
};

use llt_core::macros::{Document, Progress};

use crate::{
    board::{Board, Devices},
    player::Player,
};

const AFTER_PLAYING: Duration = Duration::from_millis(300);
const AFTER_PLUGGING: Duration = Duration::from_secs(1);
const UNUSED: Duration = Duration::from_secs(10);
const IN_USE: &str = "Another program or another user already uses macros.";
const NOT_ON: &str = "Macros are not on.";
const NO_LONGER: &str = "Macros were turned off meanwhile.";
const PAUSED: &str =
    "Macros do not play while the screen is locked, the laptop sleeps or another user is in front.";
const STILL_PLAYING: &str = "Another macro is still playing.";

pub type Answer = SyncSender<Result<(), String>>;

pub struct Request {
    pub client: String,
    pub session: u32,
    pub document: Document,
    pub paused: bool,
    pub present: Presence,
    pub watch: Box<dyn Send>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Presence {
    pub active: bool,
    pub locked: bool,
}

pub enum Order {
    Claim {
        client: String,
        session: u32,
        answer: Answer,
    },
    Start(Box<Request>, Answer),
    End(String, u32),
    Presence(String, Presence),
    Pause(String, bool),
    Play {
        client: String,
        number: u8,
        run: u32,
    },
    Stop(String),
    Asleep(bool, SyncSender<()>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    Progress(Progress),
    Ended { run: u32, how: End },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Played,
    Stopped,
    Failed(String),
}

struct Client<T> {
    name: String,
    session: u32,
    document: Arc<Document>,
    paused: bool,
    present: Presence,
    typist: T,
    _watch: Box<dyn Send>,
}

pub struct Control<D: Devices, A> {
    pub board: Board<D>,
    announce: A,
    client: Option<Client<D::Typist>>,
    claimed: Option<(String, u32)>,
    ended: Option<(String, u32)>,
    asleep: bool,
    playing: Option<(Player, u32)>,
    quiet_until: Duration,
    look_at: Option<Duration>,
    listening: bool,
    shown: Option<Progress>,
    used: Duration,
}

impl<D: Devices, A: Fn(&str, News)> Control<D, A> {
    pub fn new(board: Board<D>, announce: A) -> Self {
        Self {
            board,
            announce,
            client: None,
            claimed: None,
            ended: None,
            asleep: false,
            playing: None,
            quiet_until: Duration::ZERO,
            look_at: None,
            listening: false,
            shown: None,
            used: Duration::ZERO,
        }
    }

    pub fn wait(&self, now: Duration) -> Duration {
        let player = self.playing.as_ref().map(|(player, _)| player.wait(now));
        let look = self.look_at.map(|at| at.saturating_sub(now));
        player.into_iter().chain(look).fold(UNUSED, Duration::min)
    }

    pub fn is_unused(&self, now: Duration) -> bool {
        self.client.is_none() && self.claimed.is_none() && now.saturating_sub(self.used) >= UNUSED
    }

    pub fn plugged(&mut self, now: Duration) {
        self.look_at = Some(now + AFTER_PLUGGING);
    }

    fn is_client(&self, name: &str) -> bool {
        self.client
            .as_ref()
            .is_some_and(|client| client.name == name)
    }

    pub fn handle(&mut self, order: Order, now: Duration) {
        self.used = now;
        match order {
            Order::Claim {
                client,
                session,
                answer,
            } => {
                let _ = answer.send(self.claim(client, session, now));
            }
            Order::Start(request, answer) => {
                let _ = answer.send(self.start(*request, now));
            }
            Order::End(name, session) => {
                self.claimed
                    .take_if(|(claimed, number)| *claimed == name && *number <= session);
                let client = self.client.as_ref();
                if client.is_some_and(|client| client.name == name && client.session <= session) {
                    self.end(now);
                }
                self.ended = Some((name, session));
            }
            Order::Presence(name, present) => self.change(&name, now, |client| {
                client.present = present;
            }),
            Order::Pause(name, paused) => self.change(&name, now, |client| {
                client.paused = paused;
            }),
            Order::Play {
                client,
                number,
                run,
            } => {
                if let Err(problem) = self.play(&client, number, run, now) {
                    let how = End::Failed(problem);
                    (self.announce)(&client, News::Ended { run, how });
                }
            }
            Order::Stop(name) => {
                if self.is_client(&name) {
                    self.finish(End::Stopped, now);
                }
            }
            Order::Asleep(asleep, done) => {
                self.asleep = asleep;
                self.settle(now);
                let _ = done.send(());
            }
        }
    }

    fn claim(&mut self, name: String, session: u32, now: Duration) -> Result<(), String> {
        let ended = self.ended.as_ref();
        if ended.is_some_and(|(ended, last)| *ended == name && *last >= session) {
            return Err(NO_LONGER.into());
        }
        let other = self.client.as_ref().filter(|client| client.name != name);
        if other.is_some_and(|client| client.present.active) {
            return Err(IN_USE.into());
        }
        self.end(now);
        self.claimed = Some((name, session));
        Ok(())
    }

    fn start(&mut self, request: Request, now: Duration) -> Result<(), String> {
        let claim = (request.client.clone(), request.session);
        if self.claimed.take_if(|claimed| *claimed == claim).is_none() {
            return Err(NO_LONGER.into());
        }
        let typist = self
            .board
            .devices
            .typist(request.document.uses_mouse())
            .map_err(|e| {
                eprintln!("no virtual keyboard: {e}");
                "The kernel offers no virtual keyboard (uinput), so macros cannot type.".to_owned()
            })?;
        self.client = Some(Client {
            name: request.client,
            session: request.session,
            document: Arc::new(request.document),
            paused: request.paused,
            present: request.present,
            typist,
            _watch: request.watch,
        });
        self.settle(now);
        Ok(())
    }

    fn end(&mut self, now: Duration) {
        self.finish(End::Stopped, now);
        self.client = None;
        self.shown = None;
        self.settle(now);
    }

    fn change(&mut self, name: &str, now: Duration, change: impl FnOnce(&mut Client<D::Typist>)) {
        if let Some(client) = self.client.as_mut().filter(|client| client.name == name) {
            change(client);
            self.settle(now);
        }
    }

    fn settle(&mut self, now: Duration) {
        let listens =
            |client: &&Client<_>| client.present.active && !client.present.locked && !client.paused;
        let client = self.client.as_ref().filter(listens);
        let numbers = client
            .filter(|_| !self.asleep)
            .map(|client| client.document.numbers());
        self.listening = numbers.is_some();
        match numbers {
            Some(numbers) => {
                self.look_at = None;
                self.board.look(&numbers, now);
            }
            None => {
                self.finish(End::Stopped, now);
                self.board.release();
            }
        }
        self.show();
    }

    fn show(&mut self) {
        let Some(client) = &self.client else {
            return;
        };
        let progress = Progress {
            listening: self.listening,
            keyboards: self.board.count(),
            occupied: self.board.occupied.len(),
            unusable: self.board.unusable.len(),
            playing: self.playing.as_ref().map(|(player, _)| player.number),
        };
        if self.shown.as_ref() != Some(&progress) {
            (self.announce)(&client.name, News::Progress(progress.clone()));
            self.shown = Some(progress);
        }
    }

    fn play(&mut self, name: &str, number: u8, run: u32, now: Duration) -> Result<(), String> {
        if self.playing.is_some() {
            return Err(STILL_PLAYING.into());
        }
        let client = self.client.as_ref().filter(|client| client.name == name);
        let client = client.ok_or(NOT_ON)?;
        if !self.listening {
            return Err(PAUSED.into());
        }
        let player = Player::new(&client.document, number, now)
            .ok_or_else(|| format!("There is no macro on number pad {number}."))?;
        self.playing = Some((player, run));
        self.show();
        Ok(())
    }

    fn pressed(&mut self, number: u8, now: Duration) {
        if self.playing.is_some() {
            return self.finish(End::Stopped, now);
        }
        if now < self.quiet_until {
            return;
        }
        let Some(name) = self.client.as_ref().map(|client| client.name.clone()) else {
            return;
        };
        if let Err(problem) = self.play(&name, number, 0, now) {
            eprintln!("macro {number} was not played: {problem}");
        }
    }

    pub fn go_on(&mut self, now: Duration) {
        for number in self.board.pressed(now) {
            self.pressed(number, now);
        }
        if self.look_at.is_some_and(|at| at <= now) {
            self.look_at = None;
            if self.listening {
                self.settle(now);
            }
        }
        self.show();
        let (Some(client), Some((player, _))) = (&mut self.client, &mut self.playing) else {
            return;
        };
        match player.play(now, &mut client.typist) {
            Ok(false) => {}
            Ok(true) => self.finish(End::Played, now),
            Err(problem) => self.finish(End::Failed(problem), now),
        }
    }

    fn finish(&mut self, how: End, now: Duration) {
        let Some((mut player, run)) = self.playing.take() else {
            return;
        };
        self.quiet_until = now + AFTER_PLAYING;
        let Some(client) = &mut self.client else {
            return;
        };
        if let Err(e) = player.release(&mut client.typist) {
            eprintln!("keys could not be released: {e}");
        }
        let name = client.name.clone();
        self.show();
        (self.announce)(&name, News::Ended { run, how });
    }
}

#[cfg(test)]
mod tests;
