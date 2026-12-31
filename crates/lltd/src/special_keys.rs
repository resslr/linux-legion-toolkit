use std::{fs::File, io, path::Path, sync::Arc, thread, time::Duration};

use evdev::{EventSummary, InputEvent, raw_stream::RawDevice};
use llt_core::special_keys::{self, SpecialKey};
use zbus::object_server::SignalEmitter;

use crate::{Hardware, Toolkit};

const NODES: &str = "/dev/input";
const RETRY_INTERVAL: Duration = Duration::from_secs(30);
const PRESSED: i32 = 1;

pub fn watch(hardware: Arc<Hardware>, emitter: SignalEmitter<'static>) {
    thread::spawn(move || {
        let mut failing = false;
        loop {
            if let Some(node) = special_keys::node(&hardware.sys)
                && let Err(e) = listen(&Path::new(NODES).join(node), &emitter)
                && !failing
            {
                eprintln!("the special keys cannot be read, trying again: {e}");
                failing = true;
            }
            thread::sleep(RETRY_INTERVAL);
        }
    });
}

fn listen(node: &Path, emitter: &SignalEmitter<'_>) -> io::Result<()> {
    let mut device = RawDevice::try_from(File::open(node)?)?;
    if device.name() != Some(special_keys::DEVICE) {
        return Err(io::Error::other("another device took its place"));
    }
    loop {
        for key in device.fetch_events()?.filter_map(pressed) {
            if let Err(e) = zbus::block_on(Toolkit::special_key_pressed(emitter, key.id)) {
                eprintln!("a special key was not announced: {e}");
            }
        }
    }
}

fn pressed(event: InputEvent) -> Option<SpecialKey> {
    match event.destructure() {
        EventSummary::Key(_, code, PRESSED) => special_keys::with_code(code.code()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use evdev::{EventType, KeyCode};

    use super::*;

    #[test]
    fn only_presses_of_special_keys_are_announced() {
        let id = |code: KeyCode, value: i32| {
            pressed(InputEvent::new(EventType::KEY.0, code.code(), value)).map(|key| key.id)
        };
        assert_eq!(id(KeyCode::KEY_FAVORITES, 1), Some("star"));
        assert_eq!(id(KeyCode::KEY_FAVORITES, 0), None);
        assert_eq!(id(KeyCode::KEY_FAVORITES, 2), None);
        assert_eq!(id(KeyCode::KEY_MICMUTE, 1), None);
        assert_eq!(id(KeyCode::KEY_A, 1), None);
        let codes = [
            (KeyCode::new(0x232), "refresh-rate"),
            (KeyCode::KEY_SELECTIVE_SCREENSHOT, "screenshot"),
            (KeyCode::KEY_HELP, "support"),
            (KeyCode::KEY_PROG1, "extra-1"),
            (KeyCode::KEY_PROG4, "extra-4"),
        ];
        for (code, name) in codes {
            assert_eq!(id(code, 1), Some(name));
        }
    }
}
