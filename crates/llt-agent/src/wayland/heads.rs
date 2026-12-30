use std::{collections::HashMap, io, path::PathBuf, time::Duration};

use super::{
    client::Client,
    wire::{Body, Event, invalid},
};
use crate::screens::{
    Area, Change, Display, Hdr, IS_OFF, Mode, Screen, Size, is_built_in, make_room,
};

pub const MANAGER: &str = "zwlr_output_manager_v1";
const VERSION: u32 = 2;
const CHANGE_TIMEOUT: Duration = Duration::from_secs(10);
const SCALE_UNIT: f64 = 256.0;
const BUSY: &str = "The displays changed at the same moment. Try again.";

pub struct Heads(pub PathBuf);

#[derive(Debug, Clone, Default)]
struct Head {
    name: String,
    enabled: bool,
    modes: Vec<u32>,
    current: u32,
    position: (i32, i32),
    turned: bool,
    scale: f64,
}

#[derive(Debug, Clone, Copy, Default)]
struct HeadMode {
    width: u32,
    height: u32,
    millihertz: u32,
}

#[derive(Clone, Copy)]
enum Object {
    Head,
    Mode,
}

struct Settings {
    client: Client,
    manager: u32,
    serial: u32,
    objects: HashMap<u32, Object>,
    heads: HashMap<u32, Head>,
    modes: HashMap<u32, HeadMode>,
}

impl HeadMode {
    fn id(self) -> String {
        format!("{}x{}@{}", self.width, self.height, self.millihertz)
    }

    fn describe(self) -> Mode {
        Mode {
            id: self.id(),
            size: Size {
                width: self.width,
                height: self.height,
            },
            hertz: f64::from(self.millihertz) / 1000.0,
            scales: None,
            variable: false,
        }
    }
}

impl Settings {
    fn read(heads: &Heads) -> io::Result<Self> {
        let mut client = Client::connect(&heads.0)?;
        let (name, version) = client
            .find(MANAGER)
            .ok_or_else(|| invalid("the display settings are gone"))?;
        let manager = client.bind(name, MANAGER, version.min(VERSION))?;
        let mut settings = Self {
            client,
            manager,
            serial: 0,
            objects: HashMap::new(),
            heads: HashMap::new(),
            modes: HashMap::new(),
        };
        let ready = settings.client.ask_for_the_end()?;
        while settings.handle_next()?.object != ready {}
        Ok(settings)
    }

    fn handle_next(&mut self) -> io::Result<Event> {
        let event = self.client.receive()?;
        self.handle(&event)?;
        Ok(event)
    }

    fn handle(&mut self, event: &Event) -> io::Result<()> {
        let mut body = event.reader();
        if event.object == self.manager {
            match event.opcode {
                0 => {
                    let head = body.number()?;
                    self.objects.insert(head, Object::Head);
                    self.heads.insert(head, Head::default());
                }
                1 => self.serial = body.number()?,
                _ => {}
            }
            return Ok(());
        }
        match self.objects.get(&event.object) {
            Some(Object::Head) => {
                let Some(head) = self.heads.get_mut(&event.object) else {
                    return Ok(());
                };
                match event.opcode {
                    0 => head.name = body.text()?,
                    3 => {
                        let mode = body.number()?;
                        head.modes.push(mode);
                        self.objects.insert(mode, Object::Mode);
                        self.modes.insert(mode, HeadMode::default());
                    }
                    4 => head.enabled = body.number()? != 0,
                    5 => head.current = body.number()?,
                    6 => head.position = (body.integer()?, body.integer()?),
                    7 => head.turned = body.number()? % 2 == 1,
                    8 => head.scale = f64::from(body.integer()?) / SCALE_UNIT,
                    9 => {
                        self.heads.remove(&event.object);
                    }
                    _ => {}
                }
            }
            Some(Object::Mode) => {
                let Some(mode) = self.modes.get_mut(&event.object) else {
                    return Ok(());
                };
                match event.opcode {
                    0 => (mode.width, mode.height) = (body.number()?, body.number()?),
                    1 => mode.millihertz = body.number()?,
                    3 => {
                        self.modes.remove(&event.object);
                    }
                    _ => {}
                }
            }
            None => {}
        }
        Ok(())
    }

    fn built_in(&self) -> Option<u32> {
        let mut heads = self.heads.iter();
        heads
            .find(|(_, head)| head.enabled && is_built_in(&head.name))
            .map(|(id, _)| *id)
    }

    fn area(&self, head: &Head, mode: u32, scale: f64) -> Area {
        let mode = self.modes.get(&mode).copied().unwrap_or_default();
        let size = Size {
            width: mode.width,
            height: mode.height,
        };
        Area::of(head.position, size, head.turned, scale)
    }

    fn change(&mut self, change: &Change) -> io::Result<Result<(), String>> {
        let Some(built_in) = self.built_in() else {
            return Ok(Err(IS_OFF.into()));
        };
        let head = self.heads[&built_in].clone();
        let mode = match &change.mode {
            None => head.current,
            Some(wanted) => {
                let offered = |id: &&u32| self.modes.get(id).is_some_and(|m| m.id() == *wanted);
                match head.modes.iter().find(offered) {
                    Some(mode) => *mode,
                    None => return Ok(Err(BUSY.into())),
                }
            }
        };
        let scale = change.scale.unwrap_or(head.scale);
        let ids: Vec<u32> = self.heads.keys().copied().collect();
        let lit: Vec<u32> = ids
            .iter()
            .copied()
            .filter(|id| self.heads[id].enabled)
            .collect();
        let mut areas: Vec<Area> = lit
            .iter()
            .map(|id| &self.heads[id])
            .map(|head| self.area(head, head.current, head.scale))
            .collect();
        let changed = lit.iter().position(|id| *id == built_in).unwrap_or(0);
        make_room(&mut areas, changed, self.area(&head, mode, scale));

        let configuration = self.client.new_id();
        let body = Body::new().number(configuration).number(self.serial);
        self.client.send(self.manager, 0, body)?;
        for id in ids {
            let Some(place) = lit.iter().position(|lit| *lit == id) else {
                self.client.send(configuration, 1, Body::new().number(id))?;
                continue;
            };
            let configured = self.client.new_id();
            let body = Body::new().number(configured).number(id);
            self.client.send(configuration, 0, body)?;
            let area = &areas[place];
            if (area.x, area.y) != self.heads[&id].position {
                let body = Body::new().integer(area.x).integer(area.y);
                self.client.send(configured, 2, body)?;
            }
            if id == built_in {
                if mode != head.current {
                    self.client.send(configured, 0, Body::new().number(mode))?;
                }
                if change.scale.is_some() {
                    let scale = (scale * SCALE_UNIT).round() as i32;
                    self.client
                        .send(configured, 4, Body::new().integer(scale))?;
                }
            }
        }
        self.client.send(configuration, 2, Body::new())?;
        self.client.expect_answers_within(Some(CHANGE_TIMEOUT))?;
        loop {
            let event = self.handle_next()?;
            if event.object == configuration {
                return Ok(match event.opcode {
                    0 => Ok(()),
                    1 => Err("The desktop refused this setting of the display.".into()),
                    _ => Err(BUSY.into()),
                });
            }
        }
    }
}

fn unreachable(e: io::Error) -> String {
    format!("The desktop did not answer about its displays: {e}.")
}

impl Display for Heads {
    fn read(&self) -> Result<Screen, String> {
        let settings = Settings::read(self).map_err(unreachable)?;
        let head = settings
            .built_in()
            .map(|id| &settings.heads[&id])
            .ok_or(IS_OFF)?;
        let modes = || {
            let known = |id: &u32| Some((*id, settings.modes.get(id)?.describe()));
            head.modes.iter().filter_map(known)
        };
        Ok(Screen {
            current: modes().position(|(id, _)| id == head.current),
            modes: modes().map(|(_, mode)| mode).collect(),
            scale: Some(head.scale),
            hdr: Hdr::Unknown,
        })
    }

    fn change(&self, change: &Change) -> Result<(), String> {
        Settings::read(self)
            .and_then(|mut settings| settings.change(change))
            .map_err(unreachable)?
    }
}
