use std::{
    collections::HashMap,
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use super::{
    CAN_HDR, DEVICE, DEVICES, IDLE, OUTPUT, SEAT,
    heads::MANAGER as HEADS,
    power::KDE as POWER,
    wire::{Body, Link, Reader},
};

const SERVER_ID: u32 = 0xff00_0000;
const HEAD: u32 = SERVER_ID + 200;
const MONITOR: u32 = SERVER_ID + 201;
pub const RATES: [u32; 3] = [60_000, 164_998, 48_000];
const SERIAL: u32 = 7;
const PATIENCE: Duration = Duration::from_secs(10);

struct Client {
    link: Link,
    idle: Vec<(u32, u32)>,
    power: Vec<u32>,
    devices: Vec<u32>,
}

impl Client {
    fn new(stream: &UnixStream) -> Self {
        Self {
            link: Link::new(stream.try_clone().unwrap()),
            idle: Vec::new(),
            power: Vec::new(),
            devices: Vec::new(),
        }
    }
}

#[derive(Default)]
struct Shared {
    clients: Vec<Client>,
    off: bool,
    hdr: bool,
    rate: usize,
    scale: i32,
    refuses: bool,
    away: bool,
}

pub struct Compositor {
    pub socket: PathBuf,
    shared: Arc<Mutex<Shared>>,
}

impl Compositor {
    pub fn start(folder: &Path) -> Self {
        Self::offering(
            folder,
            &[(SEAT, 9), (IDLE, 2), (POWER, 1), (OUTPUT, 4), (DEVICES, 26)],
        )
    }

    pub fn with_heads(folder: &Path) -> Self {
        Self::offering(
            folder,
            &[(SEAT, 9), (IDLE, 2), (POWER, 1), (OUTPUT, 4), (HEADS, 4)],
        )
    }

    pub fn offering(folder: &Path, globals: &'static [(&'static str, u32)]) -> Self {
        let socket = folder.join("wayland-test");
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let state = Arc::clone(&shared);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                let state = Arc::clone(&state);
                thread::spawn(move || serve(stream, globals, &state));
            }
        });
        Self { socket, shared }
    }

    pub fn idle(&self, seconds: u32, idle: bool) {
        self.when(|client| {
            let ids = client.idle.iter().filter(|(time, _)| *time == seconds);
            let ids: Vec<_> = ids.map(|(_, id)| *id).collect();
            for id in &ids {
                let event = u16::from(!idle);
                client.link.send(*id, event, Body::new()).ok()?;
            }
            (!ids.is_empty()).then_some(())
        });
    }

    pub fn displays(&self, on: bool) {
        self.shared.lock().unwrap().off = !on;
        self.when(|client| {
            let id = *client.power.first()?;
            show_power(&mut client.link, id, on);
            Some(())
        });
    }

    pub fn hdr(&self, on: bool) {
        self.shared.lock().unwrap().hdr = on;
        self.when(|client| {
            let id = *client.devices.first()?;
            client.link.send(id, 15, Body::new().number(on.into())).ok()
        });
    }

    pub fn display(&self) -> (u32, i32) {
        let shared = self.shared.lock().unwrap();
        (RATES[shared.rate], shared.scale)
    }

    pub fn everybody_is_away(&self) {
        self.shared.lock().unwrap().away = true;
    }

    pub fn is_dark(&self) -> bool {
        self.shared.lock().unwrap().off
    }

    pub fn refuse_changes(&self) {
        self.shared.lock().unwrap().refuses = true;
    }

    pub fn unplug(&self) {
        self.when(|client| {
            let id = client.devices.pop()?;
            client.link.send(id, 36, Body::new()).ok()
        });
    }

    pub fn disconnect(&self) {
        for client in self.shared.lock().unwrap().clients.drain(..) {
            let _ = client.link.stream().shutdown(std::net::Shutdown::Both);
        }
    }

    fn when(&self, mut act: impl FnMut(&mut Client) -> Option<()>) {
        let start = Instant::now();
        while start.elapsed() < PATIENCE {
            let mut shared = self.shared.lock().unwrap();
            let told = shared.clients.iter_mut().filter_map(&mut act).count();
            drop(shared);
            if told > 0 {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("no client asked for this");
    }
}

fn show_power(link: &mut Link, id: u32, on: bool) {
    let mode = if on { 0 } else { 3 };
    link.send(id, 0, Body::new().number(1)).unwrap();
    link.send(id, 1, Body::new().number(mode)).unwrap();
    link.send(id, 2, Body::new()).unwrap();
}

fn show_device(link: &mut Link, id: u32, hdr: bool) {
    let mode = SERVER_ID + 100;
    link.send(id, 14, Body::new().text("HDMI-A-1")).unwrap();
    link.send(id, 2, Body::new().number(mode)).unwrap();
    let size = Body::new().number(3840).number(2160);
    link.send(mode, 0, size).unwrap();
    link.send(id, 6, Body::new().number(1)).unwrap();
    link.send(id, 10, Body::new().number(CAN_HDR | 1)).unwrap();
    link.send(id, 15, Body::new().number(hdr.into())).unwrap();
    link.send(id, 3, Body::new()).unwrap();
}

fn show_heads(link: &mut Link, manager: u32, shared: &Shared) {
    for (head, name) in [(HEAD, "eDP-1"), (MONITOR, "DP-3")] {
        link.send(manager, 0, Body::new().number(head)).unwrap();
        link.send(head, 0, Body::new().text(name)).unwrap();
        let built_in = head == HEAD;
        let modes = if built_in { &RATES[..] } else { &RATES[..1] };
        let first = if built_in { HEAD + 10 } else { MONITOR + 20 };
        for (mode, rate) in (first..).zip(modes) {
            link.send(head, 3, Body::new().number(mode)).unwrap();
            let size = Body::new().number(2560).number(1600);
            link.send(mode, 0, size).unwrap();
            link.send(mode, 1, Body::new().number(*rate)).unwrap();
        }
        link.send(head, 4, Body::new().number(1)).unwrap();
        let (rate, scale) = if built_in {
            (shared.rate as u32, shared.scale.max(256))
        } else {
            (0, 256)
        };
        link.send(head, 5, Body::new().number(first + rate))
            .unwrap();
        let place = if built_in { 0 } else { 2560 };
        link.send(head, 6, Body::new().integer(place).integer(0))
            .unwrap();
        link.send(head, 7, Body::new().number(0)).unwrap();
        link.send(head, 8, Body::new().integer(scale)).unwrap();
    }
    link.send(manager, 1, Body::new().number(SERIAL)).unwrap();
}

#[derive(Default)]
struct Configuration {
    id: u32,
    heads: HashMap<u32, u32>,
    rate: Option<usize>,
    scale: Option<i32>,
}

impl Configuration {
    fn take(&mut self, object: u32, opcode: u16, body: &mut Reader<'_>) {
        if object == self.id {
            assert_eq!(opcode, 0);
            let configured = body.number().unwrap();
            self.heads.insert(configured, body.number().unwrap());
            return;
        }
        let built_in = self.heads[&object] == HEAD;
        match opcode {
            0 => {
                assert!(built_in);
                self.rate = Some((body.number().unwrap() - HEAD - 10) as usize);
            }
            2 => assert!(!built_in),
            4 => {
                assert!(built_in);
                self.scale = Some(body.integer().unwrap());
            }
            _ => panic!("unexpected request {opcode}"),
        }
    }

    fn apply(&self, shared: &mut Shared) -> u16 {
        assert_eq!(self.heads.len(), 2);
        if shared.refuses {
            return 1;
        }
        shared.rate = self.rate.unwrap_or(shared.rate);
        shared.scale = self.scale.unwrap_or(shared.scale);
        0
    }
}

fn serve(stream: UnixStream, globals: &[(&str, u32)], shared: &Mutex<Shared>) {
    let mut requests = Link::new(stream.try_clone().unwrap());
    let mut link = Link::new(stream.try_clone().unwrap());
    let mut bound: HashMap<u32, &str> = HashMap::new();
    let mut mine = Client::new(&stream);
    let mut configuration = Configuration::default();
    let mut synced = 0;
    let mut switches = Vec::new();
    while let Ok(request) = requests.receive() {
        let mut body = request.reader();
        match (request.object, request.opcode) {
            (1, 1) => {
                assert_eq!(body.number().unwrap(), 2);
                for (name, (interface, version)) in (1..).zip(globals) {
                    let global = Body::new().number(name).text(interface).number(*version);
                    link.send(2, 0, global).unwrap();
                }
            }
            (1, 0) => {
                let callback = body.number().unwrap();
                link.send(callback, 0, Body::new().number(0)).unwrap();
                link.send(1, 1, Body::new().number(callback)).unwrap();
                synced += 1;
                if synced == 2 {
                    let done = std::mem::replace(&mut mine, Client::new(&stream));
                    shared.lock().unwrap().clients.push(done);
                }
            }
            (2, 0) => {
                let name = body.number().unwrap() as usize;
                let (interface, offered) = globals[name - 1];
                assert_eq!(body.text().unwrap(), interface);
                assert!((1..=offered).contains(&body.number().unwrap()));
                let id = body.number().unwrap();
                bound.insert(id, interface);
                let hdr = shared.lock().unwrap().hdr;
                if interface == DEVICES {
                    link.send(id, 1, Body::new().number(SERVER_ID)).unwrap();
                    show_device(&mut link, SERVER_ID, hdr);
                    mine.devices.push(SERVER_ID);
                } else if interface == HEADS {
                    show_heads(&mut link, id, &shared.lock().unwrap());
                } else if interface == DEVICE {
                    show_device(&mut link, id, hdr);
                    mine.devices.push(id);
                }
            }
            (object, opcode) => match bound.get(&object) {
                Some(&POWER) => {
                    let id = body.number().unwrap();
                    assert_eq!(bound[&body.number().unwrap()], OUTPUT);
                    show_power(&mut link, id, !shared.lock().unwrap().off);
                    mine.power.push(id);
                    switches.push(id);
                }
                Some(&HEADS) => {
                    assert_eq!(opcode, 0);
                    configuration.id = body.number().unwrap();
                    assert_eq!(body.number().unwrap(), SERIAL);
                }
                Some(&IDLE) => {
                    assert!(opcode == 1 || opcode == 2);
                    let id = body.number().unwrap();
                    let milliseconds = body.number().unwrap();
                    assert_eq!(bound[&body.number().unwrap()], SEAT);
                    mine.idle.push((milliseconds / 1000, id));
                    if shared.lock().unwrap().away {
                        link.send(id, 0, Body::new()).unwrap();
                    }
                }
                _ if switches.contains(&object) => {
                    assert_eq!(opcode, 0);
                    let on = body.number().unwrap() == 0;
                    let mut shared = shared.lock().unwrap();
                    if on || shared.away {
                        shared.off = !on;
                        show_power(&mut link, object, on);
                    }
                }
                _ if (object, opcode) == (configuration.id, 2) => {
                    let answer = configuration.apply(&mut shared.lock().unwrap());
                    link.send(object, answer, Body::new()).unwrap();
                }
                _ if configuration.id != 0 => configuration.take(object, opcode, &mut body),
                _ => assert_eq!((object, opcode), (SERVER_ID, 0)),
            },
        }
    }
}
