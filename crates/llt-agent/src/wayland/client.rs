use std::{collections::BTreeMap, io, os::unix::net::UnixStream, path::Path, time::Duration};

use super::wire::{Body, Event, Link, invalid};

pub const REGISTRY: u32 = 2;
const DISPLAY: u32 = 1;
const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);

pub struct Client {
    link: Link,
    globals: BTreeMap<u32, Global>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Global {
    pub interface: String,
    pub version: u32,
}

impl Client {
    pub fn connect(socket: &Path) -> io::Result<Self> {
        let stream = UnixStream::connect(socket)?;
        stream.set_write_timeout(Some(ANSWER_TIMEOUT))?;
        let mut client = Self {
            link: Link::new(stream),
            globals: BTreeMap::new(),
        };
        client.expect_answers_within(Some(ANSWER_TIMEOUT))?;
        let registry = client.new_id();
        client.send(DISPLAY, 1, Body::new().number(registry))?;
        let ready = client.ask_for_the_end()?;
        while client.receive()?.object != ready {}
        Ok(client)
    }

    pub fn expect_answers_within(&self, limit: Option<Duration>) -> io::Result<()> {
        self.stream().set_read_timeout(limit)
    }

    pub fn stream(&self) -> &UnixStream {
        self.link.stream()
    }

    pub fn new_id(&mut self) -> u32 {
        self.link.new_id()
    }

    pub fn send(&mut self, object: u32, opcode: u16, body: Body) -> io::Result<()> {
        self.link.send(object, opcode, body)
    }

    pub fn ask_for_the_end(&mut self) -> io::Result<u32> {
        let ready = self.new_id();
        self.send(DISPLAY, 0, Body::new().number(ready))?;
        Ok(ready)
    }

    pub fn globals(&self) -> &BTreeMap<u32, Global> {
        &self.globals
    }

    pub fn find(&self, interface: &str) -> Option<(u32, u32)> {
        self.globals
            .iter()
            .find(|(_, global)| global.interface == interface)
            .map(|(name, global)| (*name, global.version))
    }

    pub fn offers(&self, interface: &str) -> bool {
        self.find(interface).is_some()
    }

    pub fn bind(&mut self, name: u32, interface: &str, version: u32) -> io::Result<u32> {
        let id = self.new_id();
        let body = Body::new()
            .number(name)
            .text(interface)
            .number(version)
            .number(id);
        self.send(REGISTRY, 0, body)?;
        Ok(id)
    }

    pub fn has_more(&self) -> bool {
        self.link.has_more()
    }

    pub fn receive(&mut self) -> io::Result<Event> {
        let event = self.link.receive()?;
        match (event.object, event.opcode) {
            (DISPLAY, 0) => return Err(invalid("the desktop refused a request")),
            (REGISTRY, 0) => {
                let mut body = event.reader();
                let name = body.number()?;
                let interface = body.text()?;
                let version = body.number()?;
                self.globals.insert(name, Global { interface, version });
            }
            (REGISTRY, _) => {
                self.globals.remove(&event.reader().number()?);
            }
            _ => {}
        }
        Ok(event)
    }
}
