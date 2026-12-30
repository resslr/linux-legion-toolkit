use std::{
    io::{self, Read},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(10);
const PAUSE: Duration = Duration::from_millis(20);

pub fn run(tool: &Path, purpose: &str, arguments: &[&str]) -> Result<String, String> {
    let name = tool.file_name().unwrap_or_default().to_string_lossy();
    let failed = |e: io::Error| format!("{name} did not work: {e}.");
    let mut child = Command::new(tool)
        .args(arguments)
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(failed)?;
    let output = child.stdout.take().map(|mut pipe| {
        thread::spawn(move || {
            let mut text = String::new();
            pipe.read_to_string(&mut text).map(|_| text)
        })
    });
    if !succeeds(&mut child).map_err(failed)? {
        return Err(format!("{name} could not reach {purpose}."));
    }
    match output.map(thread::JoinHandle::join) {
        Some(Ok(text)) => text.map_err(failed),
        _ => Err(format!("{name} gave no answer.")),
    }
}

fn succeeds(child: &mut Child) -> io::Result<bool> {
    match wait_for(child, TIMEOUT)? {
        Some(success) => Ok(success),
        None => {
            child.kill()?;
            child.wait()?;
            Ok(false)
        }
    }
}

pub fn wait_for(child: &mut Child, limit: Duration) -> io::Result<Option<bool>> {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status.success()));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        thread::sleep(PAUSE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_failing_tool_is_an_error() {
        let run = |tool: &str| run(Path::new(tool), "the display settings", &["hello"]);
        assert!(run("/nonexistent").is_err());
        assert_eq!(
            run("/usr/bin/false").unwrap_err(),
            "false could not reach the display settings."
        );
        assert_eq!(run("/usr/bin/echo").unwrap(), "hello\n");
    }
}
