use std::{
    env,
    path::Path,
    process::{Command, Stdio},
    sync::{Mutex, PoisonError},
    thread,
    time::Duration,
};

use rustix::{
    fd::OwnedFd,
    process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal},
};

use crate::{chosen_file, tool};

const EARLY_END: Duration = Duration::from_millis(400);

#[derive(Default)]
pub struct Player(Mutex<Option<OwnedFd>>);

impl Player {
    pub fn play(&self, tool: &Path, file: &str) -> Result<(), String> {
        let file = chosen_file::find("sound file", file, env::var_os("HOME").as_deref())?;
        let failed = |e: std::io::Error| format!("The sound was not played: {e}.");
        let mut playing = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(earlier) = playing.take() {
            let _ = pidfd_send_signal(earlier, Signal::TERM);
        }
        let mut child = Command::new(tool)
            .arg(&file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(failed)?;
        match tool::wait_for(&mut child, EARLY_END).map_err(failed)? {
            Some(true) => return Ok(()),
            Some(false) => {
                return Err(format!(
                    "The sound was not played. Check that {} is a sound file.",
                    file.display()
                ));
            }
            None => {}
        }
        *playing = pidfd_open(Pid::from_child(&child), PidfdFlags::empty()).ok();
        thread::spawn(move || child.wait());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, thread::sleep};

    use tempfile::TempDir;

    use super::*;
    use crate::stand_in;

    const PAUSE: Duration = Duration::from_millis(100);
    const PLAYER: &str = r#"
case "$1" in
    *.txt) exit 1 ;;
    *long*) echo $$ >> pids; exec sleep 30 ;;
esac
echo "$*" >> calls
"#;

    #[test]
    fn a_new_sound_ends_the_earlier_one() {
        let folder = TempDir::new().unwrap();
        let tool = stand_in::tool(folder.path(), "pw-play", PLAYER);
        let file = |name: &str| {
            let file = folder.path().join(name);
            fs::write(&file, "").unwrap();
            file.to_str().unwrap().to_owned()
        };
        let player = Player::default();
        player.play(&tool, &file("long.wav")).unwrap();
        let short = file("short.wav");
        player.play(&tool, &short).unwrap();
        assert_eq!(stand_in::calls(folder.path()), [short.as_str()]);
        let pid = fs::read_to_string(folder.path().join("pids")).unwrap();
        let process = Path::new("/proc").join(pid.trim());
        for _ in 0..50 {
            if !process.exists() {
                break;
            }
            sleep(PAUSE);
        }
        assert!(!process.exists());

        let problem = player.play(&tool, &file("notes.txt")).unwrap_err();
        assert!(problem.contains("is a sound file"), "{problem}");
        for missing in ["/nonexistent.wav", folder.path().to_str().unwrap()] {
            let problem = player.play(&tool, missing).unwrap_err();
            assert!(problem.contains("was not found"), "{problem}");
        }
    }
}
