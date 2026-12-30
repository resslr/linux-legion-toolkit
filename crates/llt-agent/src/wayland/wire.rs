use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
};

const HEADER: usize = 8;
const FIRST_ID: u32 = 2;

pub fn invalid(problem: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, problem)
}

fn padded(length: usize) -> usize {
    length.next_multiple_of(4)
}

pub struct Body(Vec<u8>);

impl Body {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn number(mut self, value: u32) -> Self {
        self.0.extend(value.to_ne_bytes());
        self
    }

    pub fn integer(self, value: i32) -> Self {
        self.number(u32::from_ne_bytes(value.to_ne_bytes()))
    }

    pub fn text(self, value: &str) -> Self {
        let length = value.len() + 1;
        let mut body = self.number(u32::try_from(length).unwrap_or_default());
        let end = body.0.len() + padded(length);
        body.0.extend(value.as_bytes());
        body.0.resize(end, 0);
        body
    }
}

pub struct Event {
    pub object: u32,
    pub opcode: u16,
    body: Vec<u8>,
}

impl Event {
    pub fn reader(&self) -> Reader<'_> {
        Reader(&self.body)
    }
}

pub struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    pub fn number(&mut self) -> io::Result<u32> {
        let (first, rest) = self
            .0
            .split_first_chunk()
            .ok_or_else(|| invalid("a message is too short"))?;
        self.0 = rest;
        Ok(u32::from_ne_bytes(*first))
    }

    pub fn integer(&mut self) -> io::Result<i32> {
        self.number()
            .map(|value| i32::from_ne_bytes(value.to_ne_bytes()))
    }

    pub fn text(&mut self) -> io::Result<String> {
        let length = self.number()? as usize;
        let (text, rest) = self
            .0
            .split_at_checked(padded(length))
            .ok_or_else(|| invalid("a text is too short"))?;
        self.0 = rest;
        let text = &text[..length.saturating_sub(1)];
        Ok(String::from_utf8_lossy(text).into_owned())
    }
}

pub struct Link {
    stream: UnixStream,
    received: Vec<u8>,
    last_id: u32,
}

impl Link {
    pub fn new(stream: UnixStream) -> Self {
        Self {
            stream,
            received: Vec::new(),
            last_id: FIRST_ID - 1,
        }
    }

    pub fn stream(&self) -> &UnixStream {
        &self.stream
    }

    pub fn new_id(&mut self) -> u32 {
        self.last_id += 1;
        self.last_id
    }

    pub fn send(&mut self, object: u32, opcode: u16, body: Body) -> io::Result<()> {
        let size = u32::try_from(HEADER + body.0.len())
            .ok()
            .filter(|size| *size <= u16::MAX.into())
            .ok_or_else(|| invalid("a message is too long"))?;
        let mut message = Body::new()
            .number(object)
            .number(size << 16 | u32::from(opcode))
            .0;
        message.extend(body.0);
        self.stream.write_all(&message)
    }

    fn waiting(&self) -> io::Result<Option<usize>> {
        let mut header = Reader(&self.received);
        if self.received.len() < HEADER {
            return Ok(None);
        }
        header.number()?;
        let size = (header.number()? >> 16) as usize;
        if size < HEADER {
            return Err(invalid("a message has an impossible size"));
        }
        Ok((self.received.len() >= size).then_some(size))
    }

    pub fn has_more(&self) -> bool {
        matches!(self.waiting(), Ok(Some(_)))
    }

    pub fn receive(&mut self) -> io::Result<Event> {
        let size = loop {
            if let Some(size) = self.waiting()? {
                break size;
            }
            let mut chunk = [0; 4096];
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(length) => self.received.extend(&chunk[..length]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        };
        let rest = self.received.split_off(size);
        let message = std::mem::replace(&mut self.received, rest);
        let mut header = Reader(&message);
        let object = header.number()?;
        let opcode = (header.number()? & 0xffff) as u16;
        Ok(Event {
            object,
            opcode,
            body: message[HEADER..].to_vec(),
        })
    }
}
