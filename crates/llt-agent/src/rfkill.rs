use std::{fs::OpenOptions, io::Write, path::PathBuf};

use llt_core::Sysfs;
use rustix::fs::{Access, access};

const CHANGE_ALL: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Wifi,
    Bluetooth,
    Modem,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Wifi => "wlan",
            Self::Bluetooth => "bluetooth",
            Self::Modem => "wwan",
        }
    }

    fn number(self) -> u8 {
        match self {
            Self::Wifi => 1,
            Self::Bluetooth => 2,
            Self::Modem => 5,
        }
    }
}

pub struct Rfkill {
    pub sys: Sysfs,
    pub device: PathBuf,
}

impl Rfkill {
    fn states(&self, kind: Kind) -> Vec<bool> {
        let free = |file: PathBuf| self.sys.read(file).is_ok_and(|blocked| blocked == "0");
        self.sys
            .children("class/rfkill")
            .into_iter()
            .filter(|dir| {
                self.sys
                    .read(dir.join("type"))
                    .is_ok_and(|now| now == kind.name())
            })
            .map(|dir| free(dir.join("soft")) && free(dir.join("hard")))
            .collect()
    }

    pub fn has(&self, kind: Kind) -> bool {
        !self.states(kind).is_empty()
    }

    pub fn is_on(&self, kind: Kind) -> bool {
        self.states(kind).contains(&true)
    }

    pub fn may_switch(&self) -> bool {
        access(&self.device, Access::WRITE_OK).is_ok()
    }

    pub fn switch(&self, kind: Kind, on: bool) -> Result<(), String> {
        let event = [0, 0, 0, 0, kind.number(), CHANGE_ALL, u8::from(!on), 0];
        let mut device = OpenOptions::new().write(true).open(&self.device);
        let sent = device.as_mut().map(|device| device.write_all(&event));
        match sent {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(format!("The kernel refused the change: {e}.")),
            Err(e) => Err(format!("{}: {e}.", self.device.display())),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use std::{
        fs,
        path::Path,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        thread::{self, JoinHandle, sleep},
        time::Duration,
    };

    use tempfile::TempDir;

    use super::*;

    pub struct Kernel {
        pub rfkill: Rfkill,
        ended: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    fn change(sys: &Path, event: &[u8]) {
        assert_eq!((event[..4].to_vec(), event[5]), (vec![0; 4], CHANGE_ALL));
        for entry in fs::read_dir(sys.join("class/rfkill")).unwrap().flatten() {
            let kind = fs::read_to_string(entry.path().join("type")).unwrap();
            let all = [Kind::Wifi, Kind::Bluetooth, Kind::Modem];
            let kind = all.iter().find(|known| known.name() == kind).unwrap();
            if kind.number() == event[4] {
                fs::write(entry.path().join("soft"), event[6].to_string()).unwrap();
            }
        }
    }

    impl Kernel {
        pub fn start(root: &Path, radios: &[(Kind, bool, bool)]) -> Self {
            let sys = root.join("sys");
            for (index, (kind, soft, hard)) in radios.iter().enumerate() {
                let dir = sys.join(format!("class/rfkill/rfkill{index}"));
                fs::create_dir_all(&dir).unwrap();
                fs::write(dir.join("type"), kind.name()).unwrap();
                fs::write(dir.join("soft"), u8::from(*soft).to_string()).unwrap();
                fs::write(dir.join("hard"), u8::from(*hard).to_string()).unwrap();
            }
            let device = root.join("rfkill");
            fs::write(&device, "").unwrap();
            let ended = Arc::new(AtomicBool::new(false));
            let (stop, file, folder) = (Arc::clone(&ended), device.clone(), sys.clone());
            let thread = thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let event = fs::read(&file).unwrap();
                    if event.len() == 8 {
                        fs::write(&file, "").unwrap();
                        change(&folder, &event);
                    }
                    sleep(Duration::from_millis(5));
                }
            });
            Self {
                rfkill: Rfkill {
                    sys: Sysfs::new(sys),
                    device,
                },
                ended,
                thread: Some(thread),
            }
        }
    }

    impl Drop for Kernel {
        fn drop(&mut self) {
            self.ended.store(true, Ordering::Relaxed);
            let _ = self.thread.take().unwrap().join();
        }
    }

    #[test]
    fn a_radio_is_on_when_nothing_blocks_it() {
        let folder = TempDir::new().unwrap();
        let radios = [
            (Kind::Wifi, false, true),
            (Kind::Bluetooth, true, false),
            (Kind::Bluetooth, false, false),
        ];
        let kernel = Kernel::start(folder.path(), &radios);
        let rfkill = &kernel.rfkill;
        assert!(rfkill.has(Kind::Wifi) && !rfkill.is_on(Kind::Wifi));
        assert!(rfkill.is_on(Kind::Bluetooth) && !rfkill.has(Kind::Modem));
        assert!(rfkill.may_switch());
        let missing = Rfkill {
            sys: Sysfs::new(folder.path()),
            device: folder.path().join("missing"),
        };
        assert!(!missing.may_switch());
        assert!(missing.switch(Kind::Wifi, false).is_err());
    }
}
