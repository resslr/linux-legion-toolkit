mod client;
mod heads;
mod power;
mod wire;

#[cfg(test)]
pub mod fake;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    env,
    ffi::OsStr,
    io::{self, ErrorKind},
    net::Shutdown,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use crate::watching::{End, SHORTEST_IDLE, Seen, Wanted, Watched};
use client::{Client, REGISTRY};
pub use heads::Heads;
use power::Protocol;
pub use power::turn_off;
use wire::{Body, Event};

const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);
const RETURN_CHECK: Duration = Duration::from_secs(SHORTEST_IDLE as u64 + 2);
const CAN_HDR: u32 = 0x8;
const SEAT: &str = "wl_seat";
const OUTPUT: &str = "wl_output";
const IDLE: &str = "ext_idle_notifier_v1";
const DEVICES: &str = "kde_output_device_registry_v2";
const DEVICE: &str = "kde_output_device_v2";
const KDE_SETTINGS: &str = "kde_output_management_v2";
const DEVICES_VERSION: u32 = 21;
const DEVICE_VERSION: u32 = 3;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Offers {
    pub idle: bool,
    pub displays: bool,
    pub turning_off: bool,
    pub hdr: bool,
    pub kde_settings: bool,
    pub heads: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Object {
    Idle(u32),
    Presence,
    Power,
    Devices,
    Device,
}

#[derive(Debug, Clone, Copy, Default)]
struct Device {
    enabled: bool,
    can_hdr: bool,
    hdr: bool,
}

pub fn socket() -> Option<PathBuf> {
    socket_in(
        env::var_os("XDG_RUNTIME_DIR").as_deref(),
        env::var_os("WAYLAND_DISPLAY").as_deref(),
    )
}

fn socket_in(runtime: Option<&OsStr>, name: Option<&OsStr>) -> Option<PathBuf> {
    let name = Path::new(name.filter(|name| !name.is_empty())?);
    if name.is_absolute() {
        return Some(name.to_owned());
    }
    runtime.map(|folder| Path::new(folder).join(name))
}

pub fn offers(socket: &Path) -> io::Result<Offers> {
    let client = Client::connect(socket)?;
    Ok(Offers {
        idle: client.offers(IDLE) && client.offers(SEAT),
        displays: client.offers(power::KDE),
        turning_off: Protocol::of(&client).is_some(),
        hdr: reports_hdr(&client),
        kde_settings: client.offers(KDE_SETTINGS),
        heads: client.offers(heads::MANAGER),
    })
}

pub fn can_hdr(socket: &Path) -> io::Result<bool> {
    let wanted = Wanted {
        hdr: true,
        ..Wanted::default()
    };
    let session = Session::open(socket, wanted, BTreeSet::new())?;
    Ok(session.devices.values().any(|device| device.can_hdr))
}

pub fn compositor(socket: &Path) -> Option<i32> {
    let client = Client::connect(socket).ok()?;
    let peer = rustix::net::sockopt::socket_peercred(client.stream()).ok()?;
    Some(peer.pid.as_raw_nonzero().get())
}

fn reports_hdr(client: &Client) -> bool {
    client.offers(DEVICES)
        || client
            .find(DEVICE)
            .is_some_and(|(_, version)| version >= DEVICE_VERSION)
}

pub struct Session {
    client: Client,
    wanted: Wanted,
    objects: HashMap<u32, Object>,
    started: bool,
    power_manager: Option<u32>,
    power: BTreeMap<u32, (u32, bool)>,
    devices: BTreeMap<u32, Device>,
    device_globals: BTreeMap<u32, u32>,
    seen: Seen,
    still_idle: BTreeSet<u32>,
    back_unless_idle_at: Option<Instant>,
}

impl Session {
    pub fn open(socket: &Path, wanted: Wanted, still_idle: BTreeSet<u32>) -> io::Result<Self> {
        let client = Client::connect(socket)?;
        let mut session = Self {
            client,
            wanted,
            objects: HashMap::new(),
            started: false,
            power_manager: None,
            power: BTreeMap::new(),
            devices: BTreeMap::new(),
            device_globals: BTreeMap::new(),
            seen: Seen::default(),
            still_idle,
            back_unless_idle_at: None,
        };
        session.start()?;
        let ready = session.client.ask_for_the_end()?;
        loop {
            let event = session.client.receive()?;
            if event.object == ready {
                break;
            }
            session.handle(&event)?;
        }
        session.client.expect_answers_within(None)?;
        session.update_seen();
        Ok(session)
    }

    fn create(&mut self, object: Object) -> u32 {
        let id = self.client.new_id();
        self.objects.insert(id, object);
        id
    }

    fn start(&mut self) -> io::Result<()> {
        if !self.wanted.idle.is_empty() {
            self.watch_idle()?;
        }
        if self.wanted.displays {
            self.power_manager = Protocol::Kde.bind(&mut self.client)?;
        }
        if self.wanted.hdr
            && let Some((name, _)) = self.client.find(DEVICES)
        {
            let devices = self.client.bind(name, DEVICES, DEVICES_VERSION)?;
            self.objects.insert(devices, Object::Devices);
        }
        for name in self.client.globals().keys().copied().collect::<Vec<_>>() {
            self.watch_screen(name)?;
        }
        self.started = true;
        Ok(())
    }

    fn watch_idle(&mut self) -> io::Result<()> {
        let (Some((notifier, version)), Some((seat, _))) =
            (self.client.find(IDLE), self.client.find(SEAT))
        else {
            return Ok(());
        };
        let version = version.min(2);
        let notifier = self.client.bind(notifier, IDLE, version)?;
        let seat = self.client.bind(seat, SEAT, 1)?;
        let input_only = if version == 2 { 2 } else { 1 };
        let mut wanted = Vec::new();
        for seconds in &self.wanted.idle {
            let idle = self.still_idle.contains(seconds);
            self.seen.idle.insert(*seconds, idle);
            wanted.push((Object::Idle(*seconds), *seconds));
        }
        if !self.still_idle.is_empty() {
            self.back_unless_idle_at = Some(Instant::now() + RETURN_CHECK);
            wanted.push((Object::Presence, SHORTEST_IDLE));
        }
        for (object, seconds) in wanted {
            let id = self.create(object);
            let body = Body::new()
                .number(id)
                .number(seconds.saturating_mul(1000))
                .number(seat);
            self.client.send(notifier, input_only, body)?;
        }
        Ok(())
    }

    fn user_is_back(&mut self) {
        self.back_unless_idle_at = None;
        for seconds in std::mem::take(&mut self.still_idle) {
            self.seen.idle.insert(seconds, false);
        }
    }

    fn watch_screen(&mut self, name: u32) -> io::Result<()> {
        let Some(global) = self.client.globals().get(&name) else {
            return Ok(());
        };
        let version = global.version;
        if global.interface == OUTPUT
            && let Some(manager) = self.power_manager
        {
            let output = self.client.bind(name, OUTPUT, 1)?;
            let power = self.create(Object::Power);
            self.power.insert(power, (name, true));
            let body = Body::new().number(power).number(output);
            self.client.send(manager, 0, body)?;
        } else if global.interface == DEVICE && self.wanted.hdr && version >= DEVICE_VERSION {
            let device = self.client.bind(name, DEVICE, DEVICE_VERSION)?;
            self.objects.insert(device, Object::Device);
            self.device_globals.insert(name, device);
            self.devices.insert(device, Device::default());
        }
        Ok(())
    }

    fn handle_next(&mut self) -> io::Result<()> {
        let event = self.client.receive()?;
        self.handle(&event)
    }

    fn handle(&mut self, event: &Event) -> io::Result<()> {
        if event.object == REGISTRY {
            return self.change_globals(event);
        }
        match self.objects.get(&event.object).copied() {
            Some(Object::Idle(seconds)) => {
                self.still_idle.remove(&seconds);
                self.seen.idle.insert(seconds, event.opcode == 0);
                Ok(())
            }
            Some(Object::Presence) => {
                self.back_unless_idle_at = None;
                if event.opcode != 0 {
                    self.user_is_back();
                }
                Ok(())
            }
            Some(Object::Power) => self.change_power(event),
            Some(Object::Devices) if event.opcode == 1 => {
                let device = event.reader().number()?;
                self.objects.insert(device, Object::Device);
                self.devices.insert(device, Device::default());
                Ok(())
            }
            Some(Object::Device) => self.change_device(event),
            Some(Object::Devices) | None => Ok(()),
        }
    }

    fn change_globals(&mut self, event: &Event) -> io::Result<()> {
        let name = event.reader().number()?;
        if event.opcode == 0 {
            return if self.started {
                self.watch_screen(name)
            } else {
                Ok(())
            };
        }
        self.power.retain(|_, (output, _)| *output != name);
        if let Some(device) = self.device_globals.remove(&name) {
            self.devices.remove(&device);
        }
        Ok(())
    }

    fn change_power(&mut self, event: &Event) -> io::Result<()> {
        if let Some(now) = Protocol::Kde.mode_of(event)?
            && let Some((_, on)) = self.power.get_mut(&event.object)
        {
            *on = now;
        }
        Ok(())
    }

    fn change_device(&mut self, event: &Event) -> io::Result<()> {
        let mut body = event.reader();
        if event.opcode == 36 {
            self.devices.remove(&event.object);
            self.objects.remove(&event.object);
            return self.client.send(event.object, 0, Body::new());
        }
        let Some(device) = self.devices.get_mut(&event.object) else {
            return Ok(());
        };
        match event.opcode {
            6 => device.enabled = body.number()? != 0,
            10 => device.can_hdr = body.number()? & CAN_HDR != 0,
            15 => device.hdr = body.number()? != 0,
            _ => {}
        }
        Ok(())
    }

    fn update_seen(&mut self) {
        if !self.power.is_empty() {
            self.seen.displays_on = Some(self.power.values().any(|(_, on)| *on));
        }
        if self.wanted.hdr && reports_hdr(&self.client) {
            let on = |device: &Device| device.enabled && device.can_hdr && device.hdr;
            self.seen.hdr = Some(self.devices.values().any(on));
        }
    }

    fn wait(&mut self) -> io::Result<()> {
        let Some(limit) = self.back_unless_idle_at else {
            self.client.expect_answers_within(None)?;
            return self.handle_next();
        };
        let left = limit.saturating_duration_since(Instant::now());
        let left = left.max(Duration::from_millis(1));
        self.client.expect_answers_within(Some(left))?;
        match self.handle_next() {
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                self.user_is_back();
                Ok(())
            }
            other => other,
        }
    }
}

impl Watched for Session {
    fn seen(&self) -> &Seen {
        &self.seen
    }

    fn next_change(&mut self) -> io::Result<()> {
        let before = self.seen.clone();
        while self.seen == before {
            self.wait()?;
            while self.client.has_more() {
                self.handle_next()?;
            }
            self.update_seen();
        }
        Ok(())
    }

    fn end(&self) -> End {
        match self.client.stream().try_clone() {
            Ok(stream) => Box::new(move || {
                let _ = stream.shutdown(Shutdown::Both);
            }),
            Err(_) => Box::new(|| ()),
        }
    }

    fn still_idle(&self) -> BTreeSet<u32> {
        let idle = self.seen.idle.iter().filter(|(_, idle)| **idle);
        idle.map(|(seconds, _)| *seconds)
            .chain(self.still_idle.iter().copied())
            .collect()
    }
}

#[cfg(test)]
mod tests;
