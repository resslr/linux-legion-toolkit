use std::{
    io,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    time::Duration,
};

use llt_core::Sysfs;

use crate::{
    screens::is_built_in,
    watching::{End, Seen, Watched},
};

const INTERVAL: Duration = if cfg!(test) {
    Duration::from_millis(20)
} else {
    Duration::from_secs(3)
};

struct Connector {
    external: bool,
    connected: bool,
    lit: bool,
}

fn connectors(sys: &Sysfs) -> Vec<Connector> {
    sys.children("class/drm")
        .into_iter()
        .filter_map(|dir| {
            let name = dir.file_name()?.to_str()?.to_owned();
            let (_, connector) = name.strip_prefix("card")?.split_once('-')?;
            let is = |file: &str, value: &str| sys.read(dir.join(file)).is_ok_and(|v| v == value);
            let status = sys.read(dir.join("status")).ok()?;
            Some(Connector {
                external: !is_built_in(connector) && !connector.starts_with("Writeback"),
                connected: status == "connected",
                lit: is("enabled", "enabled") && is("dpms", "On"),
            })
        })
        .collect()
}

pub fn external_display(sys: &Sysfs) -> Option<bool> {
    let found = connectors(sys);
    let mut external = found.iter().filter(|connector| connector.external);
    (!found.is_empty()).then(|| external.any(|connector| connector.connected))
}

pub fn displays_on(sys: &Sysfs) -> Option<bool> {
    let found = connectors(sys);
    let mut connected = found.iter().filter(|connector| connector.connected);
    let first = connected.next()?;
    Some(first.lit || connected.any(|connector| connector.lit))
}

pub struct Watching {
    sys: Sysfs,
    seen: Seen,
    stop: Receiver<()>,
    stopper: Sender<()>,
}

fn look(sys: &Sysfs) -> Seen {
    Seen {
        displays_on: displays_on(sys),
        ..Seen::default()
    }
}

impl Watching {
    pub fn open(sys: Sysfs) -> Self {
        let (stopper, stop) = channel();
        Self {
            seen: look(&sys),
            sys,
            stop,
            stopper,
        }
    }
}

impl Watched for Watching {
    fn seen(&self) -> &Seen {
        &self.seen
    }

    fn next_change(&mut self) -> io::Result<()> {
        loop {
            if self.stop.recv_timeout(INTERVAL) != Err(RecvTimeoutError::Timeout) {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let now = look(&self.sys);
            if now != self.seen {
                self.seen = now;
                return Ok(());
            }
        }
    }

    fn end(&self) -> End {
        let stopper = self.stopper.clone();
        Box::new(move || {
            let _ = stopper.send(());
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::mpsc::channel};

    use tempfile::TempDir;

    use super::*;
    use crate::watching::follow;

    fn write(root: &TempDir, files: &[(&str, &str)]) {
        for (path, text) in files {
            let path = root.path().join("class/drm").join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }

    fn fake(files: &[(&str, &str)]) -> (TempDir, Sysfs) {
        let root = TempDir::new().unwrap();
        write(&root, files);
        let sys = Sysfs::new(root.path());
        (root, sys)
    }

    #[test]
    fn only_screens_that_are_not_built_in_are_external() {
        let (root, sys) = fake(&[
            ("card1-eDP-1/status", "connected"),
            ("card0-DP-3/status", "disconnected"),
            ("card0-Writeback-1/status", "connected"),
            ("renderD128/dev", "226:128"),
        ]);
        assert_eq!(external_display(&sys), Some(false));
        write(&root, &[("card0-DP-3/status", "connected")]);
        assert_eq!(external_display(&sys), Some(true));
        assert_eq!(external_display(&fake(&[]).1), None);
    }

    #[test]
    fn a_display_without_a_picture_is_off() {
        let (root, sys) = fake(&[
            ("card0-DP-3/status", "disconnected"),
            ("card0-DP-3/enabled", "disabled"),
            ("card0-DP-3/dpms", "On"),
        ]);
        assert_eq!(displays_on(&sys), None);
        write(
            &root,
            &[
                ("card1-eDP-1/status", "connected"),
                ("card1-eDP-1/enabled", "enabled"),
                ("card1-eDP-1/dpms", "On"),
            ],
        );
        let (sender, reports) = channel();
        let open = move |_| Ok(Watching::open(sys.clone()));
        let (_follower, first) = follow([].into(), open, move |seen| {
            let _ = sender.send(seen.displays_on);
        });
        assert_eq!(first.displays_on, Some(true));
        let next = || reports.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(next(), Some(true));
        write(&root, &[("card1-eDP-1/dpms", "Off")]);
        assert_eq!(next(), Some(false));
        write(&root, &[("card1-eDP-1/dpms", "On")]);
        assert_eq!(next(), Some(true));
        write(&root, &[("card1-eDP-1/enabled", "disabled")]);
        assert_eq!(next(), Some(false));
    }
}
