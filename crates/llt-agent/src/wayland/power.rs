use std::{
    collections::BTreeMap,
    io::{self, ErrorKind},
    path::Path,
    thread,
    time::{Duration, Instant},
};

use super::{
    ANSWER_TIMEOUT, IDLE, OUTPUT, SEAT,
    client::Client,
    wire::{Body, Event},
};
use crate::watching::{IN_USE, NOT_OFF, STILL, WAIT_FOR_STILLNESS};

pub const KDE: &str = "org_kde_kwin_dpms_manager";
pub const SHARED: &str = "zwlr_output_power_manager_v1";
const TAKEN: &str =
    "The displays were not turned off, because another program controls their power.";
const NO_WAY_BACK: &str = "The displays were not turned off, because this desktop does not tell when you are back, so nothing would turn them on again.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Kde,
    Shared,
}

impl Protocol {
    const ALL: [Self; 2] = [Self::Kde, Self::Shared];

    pub fn of(client: &Client) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|protocol| client.offers(protocol.manager()))
    }

    fn manager(self) -> &'static str {
        match self {
            Self::Kde => KDE,
            Self::Shared => SHARED,
        }
    }

    pub fn bind(self, client: &mut Client) -> io::Result<Option<u32>> {
        client
            .find(self.manager())
            .map(|(name, _)| client.bind(name, self.manager(), 1))
            .transpose()
    }

    pub fn mode_of(self, event: &Event) -> io::Result<Option<bool>> {
        match (self, event.opcode) {
            (Self::Kde, 1) | (Self::Shared, 0) => {
                Ok(Some(event.reader().number()? == self.mode(true)))
            }
            _ => Ok(None),
        }
    }

    fn is_refusal(self, event: &Event) -> bool {
        self == Self::Shared && event.opcode == 1
    }

    fn mode(self, on: bool) -> u32 {
        match (self, on) {
            (Self::Kde, true) | (Self::Shared, false) => 0,
            (Self::Kde, false) => 3,
            (Self::Shared, true) => 1,
        }
    }
}

struct Switch {
    client: Client,
    protocol: Protocol,
    screens: BTreeMap<u32, bool>,
    stillness: Option<u32>,
    is_still: bool,
}

pub fn turn_off(socket: &Path) -> Result<(), String> {
    let failed = |e: io::Error| match e.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => NOT_OFF.to_owned(),
        _ => format!("{NOT_OFF} {e}."),
    };
    let mut switch = Switch::open(socket)
        .map_err(failed)?
        .ok_or("This desktop does not let apps turn off displays.")?;
    if switch.screens.is_empty() {
        return Err(TAKEN.into());
    }
    if switch.lit().is_empty() {
        return Ok(());
    }
    let notices_input = switch.watch_for_input().map_err(failed)?;
    let wakes_itself = switch.protocol == Protocol::Kde;
    if !notices_input && !wakes_itself {
        return Err(NO_WAY_BACK.into());
    }
    if notices_input {
        switch
            .wait(WAIT_FOR_STILLNESS, |switch| switch.is_still)
            .map_err(|_| IN_USE)?;
    }
    let dark = switch.lit();
    if let Err(e) = switch.set(&dark, false) {
        let _ = switch.set(&dark, true);
        let interrupted = notices_input && !switch.is_still;
        return Err(if interrupted {
            IN_USE.into()
        } else {
            failed(e)
        });
    }
    if wakes_itself {
        return Ok(());
    }
    thread::spawn(move || {
        if let Err(e) = switch.wake(&dark) {
            eprintln!("the displays were not turned on again: {e}");
        }
    });
    Ok(())
}

impl Switch {
    fn open(socket: &Path) -> io::Result<Option<Self>> {
        let mut client = Client::connect(socket)?;
        let Some(protocol) = Protocol::of(&client) else {
            return Ok(None);
        };
        let Some(manager) = protocol.bind(&mut client)? else {
            return Ok(None);
        };
        let outputs: Vec<u32> = client
            .globals()
            .iter()
            .filter(|(_, global)| global.interface == OUTPUT)
            .map(|(name, _)| *name)
            .collect();
        let mut screens = BTreeMap::new();
        for name in outputs {
            let output = client.bind(name, OUTPUT, 1)?;
            let power = client.new_id();
            let body = Body::new().number(power).number(output);
            client.send(manager, 0, body)?;
            screens.insert(power, false);
        }
        let mut switch = Self {
            client,
            protocol,
            screens,
            stillness: None,
            is_still: false,
        };
        let ready = switch.client.ask_for_the_end()?;
        while switch.handle_next()? != ready {}
        Ok(Some(switch))
    }

    fn lit(&self) -> Vec<u32> {
        let lit = self.screens.iter().filter(|(_, on)| **on);
        lit.map(|(id, _)| *id).collect()
    }

    fn handle_next(&mut self) -> io::Result<u32> {
        let event = self.client.receive()?;
        if Some(event.object) == self.stillness {
            self.is_still = event.opcode == 0;
        } else if let Some(on) = self.screens.get_mut(&event.object) {
            *on = self.protocol.mode_of(&event)?.unwrap_or(*on);
            if self.protocol.is_refusal(&event) {
                self.screens.remove(&event.object);
            }
        }
        Ok(event.object)
    }

    fn wait(&mut self, limit: Duration, done: impl Fn(&Self) -> bool) -> io::Result<()> {
        let deadline = Instant::now() + limit;
        while !done(self) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ErrorKind::TimedOut.into());
            }
            self.client.expect_answers_within(Some(left))?;
            self.handle_next()?;
        }
        Ok(())
    }

    fn set(&mut self, screens: &[u32], on: bool) -> io::Result<()> {
        for id in screens {
            if self.screens.contains_key(id) {
                let mode = Body::new().number(self.protocol.mode(on));
                self.client.send(*id, 0, mode)?;
            }
        }
        self.wait(ANSWER_TIMEOUT, |switch| {
            let mut states = screens.iter().filter_map(|id| switch.screens.get(id));
            states.all(|now| *now == on)
        })
    }

    fn watch_for_input(&mut self) -> io::Result<bool> {
        let (Some((notifier, version)), Some((seat, _))) =
            (self.client.find(IDLE), self.client.find(SEAT))
        else {
            return Ok(false);
        };
        let version = version.min(2);
        let notifier = self.client.bind(notifier, IDLE, version)?;
        let seat = self.client.bind(seat, SEAT, 1)?;
        let input_only = if version == 2 { 2 } else { 1 };
        let stillness = self.client.new_id();
        let milliseconds = u32::try_from(STILL.as_millis()).unwrap_or(u32::MAX);
        let body = Body::new()
            .number(stillness)
            .number(milliseconds)
            .number(seat);
        self.client.send(notifier, input_only, body)?;
        self.stillness = Some(stillness);
        Ok(true)
    }

    fn wake(mut self, dark: &[u32]) -> io::Result<()> {
        self.client.expect_answers_within(None)?;
        while self.is_still && self.lit().is_empty() {
            self.handle_next()?;
        }
        self.set(dark, true)
    }
}
