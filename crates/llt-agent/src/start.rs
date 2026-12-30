use std::{
    collections::BTreeMap,
    env, fs,
    os::{linux::net::SocketAddrExt, unix::net::SocketAddr, unix::net::UnixStream},
    path::Path,
};

use zbus::{Connection, OwnedObjectPath, proxy::CacheProperties};

use crate::{desktop::explain, watch::login_session};

pub const NO_DESKTOP: &str = "There is no desktop session here.";
const UNIT: &str = "llt-agent.service";
const MARKER: &str = "llt-agent/started";
const SYSTEMD: &str = "systemd";
const SWITCHED_OFF: [&str; 3] = ["disabled", "masked", "masked-runtime"];
const RUNTIME: &str = "XDG_RUNTIME_DIR";
const WAYLAND: &str = "WAYLAND_DISPLAY";
const X11: &str = "DISPLAY";
const OF_A_DESKTOP: [&str; 11] = [
    WAYLAND,
    X11,
    "XAUTHORITY",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_DESKTOP",
    "XDG_SESSION_TYPE",
    "DESKTOP_SESSION",
    "SWAYSOCK",
    "I3SOCK",
    "HYPRLAND_INSTANCE_SIGNATURE",
    "NIRI_SOCKET",
];

type Variables = BTreeMap<String, String>;

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1"
)]
trait Manager {
    #[zbus(property)]
    fn environment(&self) -> zbus::Result<Vec<String>>;
    fn unset_and_set_environment(&self, unset: &[&str], set: &[&str]) -> zbus::Result<()>;
    fn get_unit_file_state(&self, name: &str) -> zbus::Result<String>;
    fn load_unit(&self, name: &str) -> zbus::Result<OwnedObjectPath>;
    fn start_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;
    fn restart_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Service",
    default_service = "org.freedesktop.systemd1"
)]
trait Service {
    #[zbus(property, name = "MainPID")]
    fn main_pid(&self) -> zbus::Result<u32>;
}

fn variables<'a>(lines: impl IntoIterator<Item = &'a str>) -> Variables {
    let pairs = lines.into_iter().filter_map(|line| line.split_once('='));
    pairs
        .filter(|(name, value)| OF_A_DESKTOP.contains(name) && !value.is_empty())
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

fn own_variables() -> Variables {
    let value = |name: &&str| env::var(name).ok().filter(|value| !value.is_empty());
    OF_A_DESKTOP
        .iter()
        .filter_map(|name| Some(((*name).to_owned(), value(name)?)))
        .collect()
}

fn display_of(variables: &Variables) -> Option<(&'static str, &str)> {
    [WAYLAND, X11]
        .into_iter()
        .find_map(|name| Some((name, variables.get(name)?.as_str())))
}

fn is_same_display(one: &Variables, other: &Variables) -> bool {
    display_of(one) == display_of(other)
}

fn is_running(variables: &Variables, runtime: &Path) -> bool {
    match display_of(variables) {
        Some((WAYLAND, name)) => UnixStream::connect(runtime.join(name)).is_ok(),
        Some((_, display)) => x_server_runs(display),
        None => false,
    }
}

fn x_server_runs(display: &str) -> bool {
    let display = display.strip_prefix("unix").unwrap_or(display);
    let Some(number) = display.strip_prefix(':') else {
        return false;
    };
    let number = number.split('.').next().unwrap_or(number);
    let socket = format!("/tmp/.X11-unix/X{number}");
    UnixStream::connect(&socket).is_ok()
        || SocketAddr::from_abstract_name(&socket)
            .and_then(|address| UnixStream::connect_addr(&address))
            .is_ok()
}

pub fn is_in_a_desktop() -> bool {
    let runtime = env::var_os(RUNTIME).unwrap_or_default();
    is_running(&own_variables(), Path::new(&runtime))
}

#[derive(Debug, PartialEq)]
struct Change {
    unset: Vec<&'static str>,
    set: Vec<String>,
}

fn change(own: &Variables, manager: &Variables, manager_runs: bool) -> Option<Change> {
    let same = is_same_display(own, manager);
    if manager_runs && !same {
        return None;
    }
    let stale = |name: &&&str| manager.contains_key(**name) && !own.contains_key(**name);
    let wrong = |(name, value): &(&String, &String)| manager.get(*name) != Some(*value);
    Some(Change {
        unset: if same {
            vec![]
        } else {
            OF_A_DESKTOP.iter().filter(stale).copied().collect()
        },
        set: own
            .iter()
            .filter(wrong)
            .map(|(name, value)| format!("{name}={value}"))
            .collect(),
    })
}

fn is_outdated(running: &Variables, wanted: &Variables, marker: &str, session: &str) -> bool {
    !is_same_display(running, wanted) || is_new_login(marker, session)
}

pub fn is_new_login(marker: &str, session: &str) -> bool {
    !marker.is_empty() && !session.is_empty() && marker != session
}

pub async fn start(system: &Connection, session: &Connection) -> Result<(), String> {
    let runtime = env::var_os(RUNTIME).ok_or(NO_DESKTOP)?;
    let runtime = Path::new(&runtime);
    let own = own_variables();
    if !is_running(&own, runtime) {
        return Err(NO_DESKTOP.into());
    }
    let login = login_session(system).await.unwrap_or_default();
    let marker = fs::read_to_string(runtime.join(MARKER)).unwrap_or_default();
    start_unit(session, &own, runtime, &login, &marker)
        .await
        .map_err(|e| explain(e, SYSTEMD))
}

async fn start_unit(
    session: &Connection,
    own: &Variables,
    runtime: &Path,
    login: &str,
    marker: &str,
) -> zbus::Result<()> {
    let manager = ManagerProxy::builder(session)
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    let known = manager.environment().await?;
    let known = variables(known.iter().map(String::as_str));
    let wanted = match change(own, &known, is_running(&known, runtime)) {
        Some(Change { unset, set }) => {
            if !(unset.is_empty() && set.is_empty()) {
                let set: Vec<_> = set.iter().map(String::as_str).collect();
                manager.unset_and_set_environment(&unset, &set).await?;
            }
            own
        }
        None => &known,
    };
    let state = manager.get_unit_file_state(UNIT).await?;
    if SWITCHED_OFF.contains(&state.as_str()) {
        return Ok(());
    }
    let service = ServiceProxy::builder(session)
        .path(manager.load_unit(UNIT).await?)
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    let environment = match service.main_pid().await? {
        0 => None,
        pid => fs::read(format!("/proc/{pid}/environ")).ok(),
    };
    let running = environment.map(|text| {
        let text = String::from_utf8_lossy(&text).into_owned();
        variables(text.split('\0'))
    });
    if running.is_some_and(|running| is_outdated(&running, wanted, marker, login)) {
        manager.restart_unit(UNIT, "replace").await?;
    } else {
        manager.start_unit(UNIT, "replace").await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use tempfile::TempDir;

    use super::*;

    fn of(text: &str) -> Variables {
        variables(text.split(' '))
    }

    #[test]
    fn a_new_desktop_replaces_what_is_left_of_the_last_one() {
        let sway = of("WAYLAND_DISPLAY=wayland-1 SWAYSOCK=/run/s PATH=/bin");
        assert_eq!(sway.len(), 2);
        let found = change(&sway, &Variables::new(), false).unwrap();
        assert_eq!(found.set, ["SWAYSOCK=/run/s", "WAYLAND_DISPLAY=wayland-1"]);
        assert!(found.unset.is_empty());

        let i3 = of("DISPLAY=:1 XDG_CURRENT_DESKTOP=i3");
        let found = change(&i3, &sway, false).unwrap();
        assert_eq!(found.unset, ["WAYLAND_DISPLAY", "SWAYSOCK"]);
        assert_eq!(found.set, ["DISPLAY=:1", "XDG_CURRENT_DESKTOP=i3"]);
    }

    #[test]
    fn a_running_desktop_keeps_its_environment() {
        let plasma = of("WAYLAND_DISPLAY=wayland-0 DISPLAY=:0 XDG_CURRENT_DESKTOP=KDE");
        let nested = of("WAYLAND_DISPLAY=wayland-1 XDG_CURRENT_DESKTOP=sway");
        assert_eq!(change(&nested, &plasma, true), None);
        let started_early = of("WAYLAND_DISPLAY=wayland-0 XDG_SESSION_TYPE=wayland");
        let found = change(&started_early, &plasma, true).unwrap();
        assert!(found.unset.is_empty());
        assert_eq!(found.set, ["XDG_SESSION_TYPE=wayland"]);
    }

    #[test]
    fn a_service_of_an_earlier_login_is_outdated() {
        let (one, two) = (of("WAYLAND_DISPLAY=wayland-1"), of("DISPLAY=:0"));
        assert!(!is_outdated(&one, &one, "2", "2"));
        assert!(is_outdated(&one, &one, "2", "5"));
        assert!(is_outdated(&one, &two, "2", "2"));
        assert!(!is_new_login("", "2") && !is_new_login("2", ""));
    }

    #[test]
    fn only_a_display_that_answers_is_running() {
        let folder = TempDir::new().unwrap();
        let wayland = of("WAYLAND_DISPLAY=wayland-1 DISPLAY=:0");
        assert!(!is_running(&wayland, folder.path()));
        let _socket = UnixListener::bind(folder.path().join("wayland-1")).unwrap();
        assert!(is_running(&wayland, folder.path()));
        assert!(!is_running(&of("DISPLAY=example.org:0"), folder.path()));
    }
}
