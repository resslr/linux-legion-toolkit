use std::{
    env,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};

const TURN_OFF: &[u8] = b"{\"Action\":{\"PowerOffMonitors\":{}}}\n";
const DONE: &str = "{\"Ok\":";
const ANSWER_TIME: Duration = Duration::from_secs(3);

#[derive(Debug, Clone)]
pub struct Niri(PathBuf);

impl Niri {
    pub fn of_the_session() -> Option<Self> {
        env::var_os("NIRI_SOCKET").map(|socket| Self(socket.into()))
    }

    pub fn is_there(&self) -> bool {
        UnixStream::connect(&self.0).is_ok()
    }

    pub fn turn_off(&self) -> Result<(), String> {
        let ask = || {
            let mut niri = UnixStream::connect(&self.0)?;
            niri.set_read_timeout(Some(ANSWER_TIME))?;
            niri.write_all(TURN_OFF)?;
            let mut answer = String::new();
            BufReader::new(niri).read_line(&mut answer)?;
            std::io::Result::Ok(answer)
        };
        match ask() {
            Ok(answer) if answer.starts_with(DONE) => Ok(()),
            Ok(answer) => Err(format!("The displays were not turned off: {answer:?}.")),
            Err(e) => Err(format!("The displays were not turned off: {e}.")),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{os::unix::net::UnixListener, thread};

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn niri_is_asked_on_its_socket() {
        let folder = TempDir::new().unwrap();
        let socket = folder.path().join("niri.sock");
        let server = UnixListener::bind(&socket).unwrap();
        let answers = thread::spawn(move || {
            for answer in ["{\"Ok\":\"Handled\"}\n", "{\"Err\":\"no\"}\n"] {
                let (mut client, _) = server.accept().unwrap();
                let mut request = String::new();
                let mut reader = BufReader::new(client.try_clone().unwrap());
                reader.read_line(&mut request).unwrap();
                assert_eq!(request.as_bytes(), TURN_OFF);
                client.write_all(answer.as_bytes()).unwrap();
            }
        });
        let niri = Niri(socket);
        assert_eq!(niri.turn_off(), Ok(()));
        assert!(niri.turn_off().unwrap_err().contains("no"));
        answers.join().unwrap();
        assert!(!Niri(folder.path().join("missing")).is_there());
    }
}
