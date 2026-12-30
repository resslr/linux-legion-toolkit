use std::{
    io::{self, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::Duration,
};

use futures_util::StreamExt;
use llt_core::{
    Sysfs, gpu,
    gpu_clocks::{Keeper, Offsets, Overclock, Problem, Reply},
};
use zbus::{Connection, OwnedFd};

use crate::{Hardware, login::LoginProxy};

const SOCKET: &str = "/run/lltd-gpu.sock";
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);
const START_DELAY: Duration = Duration::from_secs(20);
const MAX_ANSWER: u64 = 64 * 1024;

pub struct Clocks {
    socket: PathBuf,
}

impl Default for Clocks {
    fn default() -> Self {
        Self {
            socket: SOCKET.into(),
        }
    }
}

impl Clocks {
    pub fn read(&self, sys: &Sysfs, state: &Path) -> llt_core::Result<Option<Overclock>> {
        if !self.socket.exists() || gpu::find(sys).is_none() {
            return Ok(None);
        }
        Keeper::new(state)?.read().map(Some)
    }

    pub fn apply(&self, state: &Path, offsets: Offsets) -> llt_core::Result<()> {
        Keeper::new(state)?.apply(offsets, |offsets| self.send(offsets))?;
        eprintln!(
            "GPU clock offsets set to core {} and memory {} MHz",
            offsets.core, offsets.memory
        );
        Ok(())
    }

    fn send(&self, offsets: Offsets) -> Reply {
        let mut stream = match UnixStream::connect(&self.socket) {
            Ok(stream) => stream,
            Err(e) => return Reply::Refused(Problem::Driver(format!("clock helper: {e}"))),
        };
        exchange(&mut stream, offsets).unwrap_or_else(|e| Reply::Failed {
            problem: Problem::Driver(format!("clock helper: {e}")),
            restored: false,
        })
    }
}

fn exchange(stream: &mut UnixStream, offsets: Offsets) -> io::Result<Reply> {
    stream.set_read_timeout(Some(ANSWER_TIMEOUT))?;
    stream.set_write_timeout(Some(ANSWER_TIMEOUT))?;
    stream.write_all(&serde_json::to_vec(&offsets)?)?;
    stream.shutdown(Shutdown::Write)?;
    let mut answer = String::new();
    stream.take(MAX_ANSWER).read_to_string(&mut answer)?;
    Ok(serde_json::from_str(&answer)?)
}

pub fn restore(hardware: Arc<Hardware>) {
    thread::spawn(move || {
        thread::sleep(START_DELAY);
        let _guard = hardware.lock();
        let wanted = Keeper::new(&hardware.state).and_then(|k| k.wanted_after_restart());
        let result = match wanted {
            Ok(Some(offsets)) => hardware.clocks.apply(&hardware.state, offsets),
            Ok(None) => Ok(()),
            Err(e) => Err(e),
        };
        if let Err(e) = result {
            eprintln!("{e}");
        }
    });
}

pub async fn shutdown(connection: &Connection, hardware: Arc<Hardware>) -> zbus::Result<()> {
    let login = LoginProxy::new(connection).await?;
    let mut signals = login.receive_prepare_for_shutdown().await?;
    let mut delay = delay_shutdown(&login).await;
    while let Some(signal) = signals.next().await {
        let starts = signal.args()?.start;
        let hardware = Arc::clone(&hardware);
        let noted = blocking::unblock(move || {
            let _guard = hardware.lock();
            Keeper::new(&hardware.state)?.shutting_down(starts)
        })
        .await;
        if let Err(e) = noted {
            eprintln!("{e}");
        }
        drop(delay.take());
        if !starts {
            delay = delay_shutdown(&login).await;
        }
    }
    Ok(())
}

async fn delay_shutdown(login: &LoginProxy<'_>) -> Option<OwnedFd> {
    let reason = "Noting that the GPU ran well with the chosen clocks";
    login
        .inhibit("shutdown", "Linux Legion Toolkit", reason, "delay")
        .await
        .inspect_err(|e| eprintln!("cannot delay shutdowns: {e}"))
        .ok()
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use tempfile::TempDir;

    use super::*;

    const WANTED: Offsets = Offsets {
        core: 100,
        memory: 500,
    };

    fn helper(folder: &TempDir, answer: &'static str) -> (Clocks, thread::JoinHandle<String>) {
        let socket = folder.path().join("helper.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let served = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            stream.read_to_string(&mut request).unwrap();
            stream.write_all(answer.as_bytes()).unwrap();
            request
        });
        (Clocks { socket }, served)
    }

    #[test]
    fn offsets_reach_the_helper_and_its_answer_is_kept() {
        let folder = TempDir::new().unwrap();
        let range = r#"{"min":-500,"max":500,"step":1}"#;
        let answer = format!(
            r#"{{"done":{{"offsets":{{"core":100,"memory":500}},"limits":{{"core":{range},"memory":{range}}}}}}}"#
        );
        let (clocks, served) = helper(&folder, answer.leak());
        clocks.apply(folder.path(), WANTED).unwrap();
        assert_eq!(served.join().unwrap(), r#"{"core":100,"memory":500}"#);
        let shown = Keeper::new(folder.path()).unwrap().read().unwrap();
        assert!(shown.in_use && shown.limits.is_some());
        assert_eq!(shown.offsets, WANTED);
    }

    #[test]
    fn a_silent_or_broken_helper_is_an_error() {
        for answer in ["", "nonsense", r#"{"refused":{"driver":"no"}}"#] {
            let folder = TempDir::new().unwrap();
            let (clocks, served) = helper(&folder, answer);
            assert!(clocks.apply(folder.path(), WANTED).is_err());
            served.join().unwrap();
            let shown = Keeper::new(folder.path()).unwrap().read().unwrap();
            assert!(!shown.in_use);
        }
    }

    #[test]
    fn a_missing_helper_hides_the_feature_and_changes_nothing() {
        let folder = TempDir::new().unwrap();
        let clocks = Clocks {
            socket: folder.path().join("missing.sock"),
        };
        let shown = clocks.read(&Sysfs::new(folder.path()), folder.path());
        assert!(shown.unwrap().is_none());
        assert!(clocks.apply(folder.path(), WANTED).is_err());
    }
}
