use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io,
    mem::MaybeUninit,
    os::{
        fd::{AsFd, OwnedFd},
        unix::fs::OpenOptionsExt,
    },
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use evdev::{
    AttributeSet, BusType, EventType, InputEvent, InputId, KeyCode, RelativeAxisCode,
    raw_stream::RawDevice, uinput::VirtualDevice,
};
use input_linux::{EvdevHandle, EventKind};
use llt_core::macros::{Axis, BUTTONS, Input, KEYS, NUMBER_PAD};
use rustix::{
    event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll},
    fs::{
        OFlags,
        inotify::{self, WatchFlags},
    },
    io::{Errno, read, write},
};

use crate::{
    board::{Device, Devices},
    player::Keys,
};

const NODES: &str = "/dev/input";
const CLASS: &str = "/sys/class/input";
const VIRTUAL: &str = "/sys/devices/virtual/input";
const NAME: &str = "Linux Legion Toolkit macros";
const CLOCK_MONOTONIC: i32 = 1;
const PRESSED: i32 = 1;

pub struct Alarm(OwnedFd);

impl Alarm {
    pub fn ring(&self) {
        if let Err(e) = write(&self.0, &1_u64.to_ne_bytes())
            && e != Errno::AGAIN
        {
            eprintln!("an order may be late: {e}");
        }
    }
}

pub struct Hardware {
    pub alarm: Arc<Alarm>,
    plugs: OwnedFd,
}

impl Hardware {
    pub fn new() -> io::Result<Self> {
        let plugs = inotify::init(inotify::CreateFlags::NONBLOCK | inotify::CreateFlags::CLOEXEC)?;
        inotify::add_watch(&plugs, NODES, WatchFlags::CREATE | WatchFlags::DELETE)?;
        let alarm = eventfd(0, EventfdFlags::NONBLOCK | EventfdFlags::CLOEXEC)?;
        Ok(Self {
            alarm: Arc::new(Alarm(alarm)),
            plugs,
        })
    }

    pub fn wait<'a>(
        &self,
        keyboards: impl Iterator<Item = &'a Keyboard>,
        time: Duration,
    ) -> io::Result<bool> {
        let mut sources: Vec<_> = [self.alarm.0.as_fd(), self.plugs.as_fd()]
            .into_iter()
            .chain(keyboards.map(|keyboard| keyboard.0.as_fd()))
            .map(|source| PollFd::from_borrowed_fd(source, PollFlags::IN))
            .collect();
        let time = Timespec::try_from(time).map_err(io::Error::other)?;
        match poll(&mut sources, Some(&time)) {
            Err(Errno::INTR) => return Ok(false),
            result => result?,
        };
        let ready = |place: usize| !sources[place].revents().is_empty();
        let (ordered, plugged) = (ready(0), ready(1));
        if ordered {
            let _ = read(&self.alarm.0, &mut [0; 8]);
        }
        if plugged {
            let mut buffer = [MaybeUninit::uninit(); 4096];
            while read(&self.plugs, &mut buffer).is_ok_and(|(read, _)| !read.is_empty()) {}
        }
        Ok(plugged)
    }
}

impl Devices for Hardware {
    type Device = Keyboard;
    type Typist = Typist;

    fn find(&self) -> BTreeMap<String, PathBuf> {
        let entries = fs::read_dir(NODES).into_iter().flatten().flatten();
        entries
            .filter_map(|entry| {
                let node = entry.file_name().into_string().ok()?;
                let number = node.strip_prefix("event")?;
                number.parse::<u32>().ok()?;
                Some((identity(&node)?, entry.path()))
            })
            .collect()
    }

    fn open(&self, node: &Path) -> io::Result<Keyboard> {
        let flags = OFlags::NONBLOCK.bits().cast_signed();
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(flags)
            .open(node)?;
        RawDevice::try_from(file).map(Keyboard)
    }

    fn typist(&self, mouse: bool) -> io::Result<Typist> {
        let mut keys: AttributeSet<_> = KEYS
            .filter(|code| !NUMBER_PAD.contains(code))
            .map(KeyCode::new)
            .collect();
        if mouse {
            BUTTONS.for_each(|code| keys.insert(KeyCode::new(code)));
        }
        let mut device = VirtualDevice::builder()?
            .name(NAME)
            .input_id(InputId::new(BusType::BUS_VIRTUAL, 0, 0, 1))
            .with_keys(&keys)?;
        if mouse {
            let axes = AttributeSet::from_iter([
                RelativeAxisCode::REL_X,
                RelativeAxisCode::REL_Y,
                RelativeAxisCode::REL_WHEEL,
                RelativeAxisCode::REL_HWHEEL,
            ]);
            device = device.with_relative_axes(&axes)?;
        }
        device.build().map(Typist)
    }
}

fn identity(node: &str) -> Option<String> {
    let device = fs::canonicalize(Path::new(CLASS).join(node).join("device")).ok()?;
    physical(&device)
}

fn physical(device: &Path) -> Option<String> {
    if device.starts_with(VIRTUAL) {
        return None;
    }
    device.file_name()?.to_str().map(str::to_owned)
}

pub struct Keyboard(RawDevice);

impl Device for Keyboard {
    fn name(&self) -> &str {
        self.0.name().unwrap_or("a keyboard without a name")
    }

    fn has(&self, code: u16) -> bool {
        self.0
            .supported_keys()
            .is_some_and(|keys| keys.contains(KeyCode::new(code)))
    }

    fn is_occupied(&mut self) -> bool {
        let grabbed = self.0.grab();
        if let Err(e) = self.0.ungrab() {
            eprintln!("{:?} was not let go: {e}", self.name());
        }
        grabbed.is_err_and(|e| e.raw_os_error() == Some(Errno::BUSY.raw_os_error()))
    }

    fn code_at(&self, index: u16) -> Option<u32> {
        let found = self.0.get_scancode_by_index(index);
        found.ok().map(|(code, _)| code)
    }

    fn set_code(&self, index: u16, code: u16) -> io::Result<()> {
        self.0.update_scancode_by_index(index, code.into(), &[])?;
        if self.code_at(index) == Some(code.into()) {
            Ok(())
        } else {
            Err(io::Error::other("the driver kept another key code"))
        }
    }

    fn listen(&mut self, codes: &[u16]) -> io::Result<()> {
        let handle = EvdevHandle::new(self.0.as_fd());
        handle.set_event_mask_raw(EventKind::Synchronize, &bits(&[EventType::KEY.0]))?;
        handle.set_event_mask_raw(EventKind::Key, &bits(codes))?;
        handle.set_clock_id(CLOCK_MONOTONIC)
    }

    fn pressed(&mut self) -> io::Result<Vec<u16>> {
        match self.0.fetch_events() {
            Ok(events) => Ok(events
                .filter(|event| event.event_type() == EventType::KEY && event.value() == PRESSED)
                .map(|event| event.code())
                .collect()),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }
}

fn bits(codes: &[u16]) -> Vec<u8> {
    let mut bits = vec![0; 96];
    for code in codes {
        bits[usize::from(code / 8)] |= 1 << (code % 8);
    }
    bits
}

pub struct Typist(VirtualDevice);

impl Keys for Typist {
    fn send(&mut self, inputs: &[Input]) -> Result<(), String> {
        inputs
            .iter()
            .try_for_each(|input| self.0.emit(&events(*input)))
            .map_err(|e| format!("The kernel refused a key: {e}."))
    }
}

fn events(input: Input) -> Vec<InputEvent> {
    let relative =
        |axis: RelativeAxisCode, value| InputEvent::new(EventType::RELATIVE.0, axis.0, value);
    match input {
        Input::Key { code, pressed } | Input::Button { code, pressed } => {
            vec![InputEvent::new(EventType::KEY.0, code, pressed.into())]
        }
        Input::Wheel { axis, steps } => vec![match axis {
            Axis::Vertical => relative(RelativeAxisCode::REL_WHEEL, -steps),
            Axis::Horizontal => relative(RelativeAxisCode::REL_HWHEEL, steps),
        }],
        Input::Move { x, y } => vec![
            relative(RelativeAxisCode::REL_X, x),
            relative(RelativeAxisCode::REL_Y, y),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_virtual_devices_are_left_out() {
        for (path, id) in [
            (
                "/sys/devices/platform/i8042/serio0/input/input3",
                Some("input3"),
            ),
            (
                "/sys/devices/virtual/misc/uhid/0005:046D:B342.0007/input/input31",
                Some("input31"),
            ),
            ("/sys/devices/virtual/input/input40", None),
        ] {
            assert_eq!(physical(Path::new(path)).as_deref(), id, "{path}");
        }
    }

    #[test]
    fn the_mask_holds_exactly_the_wanted_codes() {
        let mask = bits(&[0x290, 0x2ad]);
        assert_eq!(mask.len() * 8, 0x300);
        let set: Vec<_> = (0..0x300)
            .filter(|code| mask[code / 8] >> (code % 8) & 1 == 1)
            .collect();
        assert_eq!(set, [0x290, 0x2ad]);
    }

    #[test]
    fn the_wheel_turns_the_same_way_as_it_was_recorded() {
        let wheel = |axis, steps| {
            let [event] = events(Input::Wheel { axis, steps })[..] else {
                panic!("one event");
            };
            (event.code(), event.value())
        };
        assert_eq!(wheel(Axis::Vertical, 2), (8, -2));
        assert_eq!(wheel(Axis::Horizontal, 2), (6, 2));
    }
}
