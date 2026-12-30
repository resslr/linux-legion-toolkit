use std::sync::mpsc::{Receiver, channel};

use tempfile::TempDir;

use super::{fake::Compositor, *};
use crate::{
    screens::BuiltIn,
    watching::{self, Follower, IN_USE, RETRY_INTERVAL},
};

fn wanted() -> Wanted {
    Wanted {
        idle: [10, 60].into(),
        displays: true,
        hdr: true,
    }
}

fn state(short: bool, long: bool, displays_on: bool, hdr: bool) -> Seen {
    Seen {
        idle: [(10, short), (60, long)].into(),
        displays_on: Some(displays_on),
        hdr: Some(hdr),
    }
}

fn start(compositor: &Compositor) -> (Follower, Seen, Receiver<Seen>) {
    let (sender, receiver) = channel();
    let report = move |seen| {
        let _ = sender.send(seen);
    };
    let (follower, seen) = follow(compositor, report);
    (follower, seen, receiver)
}

fn follow(compositor: &Compositor, report: impl Fn(Seen) + Send + 'static) -> (Follower, Seen) {
    let socket = compositor.socket.clone();
    let open = move |still_idle| Session::open(&socket, wanted(), still_idle);
    watching::follow(wanted().idle, open, report)
}

fn next(reports: &Receiver<Seen>) -> Seen {
    reports.recv_timeout(Duration::from_secs(10)).unwrap()
}

#[test]
fn the_desktop_tells_about_idling_displays_and_hdr() {
    let folder = TempDir::new().unwrap();
    let compositor = Compositor::start(folder.path());
    let (_follower, seen, reports) = start(&compositor);
    assert_eq!(seen, state(false, false, true, false));
    assert_eq!(next(&reports), seen);
    compositor.idle(10, true);
    assert_eq!(next(&reports), state(true, false, true, false));
    compositor.idle(60, true);
    assert_eq!(next(&reports), state(true, true, true, false));
    compositor.displays(false);
    assert_eq!(next(&reports), state(true, true, false, false));
    compositor.idle(60, false);
    assert_eq!(next(&reports), state(true, false, false, false));
    compositor.hdr(true);
    assert_eq!(next(&reports), state(true, false, false, true));
    compositor.unplug();
    assert_eq!(next(&reports), state(true, false, false, false));
}

#[test]
fn a_restarted_desktop_is_watched_again() {
    let folder = TempDir::new().unwrap();
    let compositor = Compositor::start(folder.path());
    let (_follower, _, reports) = start(&compositor);
    next(&reports);
    compositor.displays(false);
    assert_eq!(next(&reports), state(false, false, false, false));
    compositor.disconnect();
    compositor.displays(true);
    assert_eq!(next(&reports), state(false, false, true, false));
}

#[test]
fn a_user_who_is_away_stays_away_when_the_desktop_restarts() {
    let folder = TempDir::new().unwrap();
    let compositor = Compositor::start(folder.path());
    let (_follower, _, reports) = start(&compositor);
    next(&reports);
    compositor.idle(10, true);
    compositor.idle(60, true);
    while next(&reports) != state(true, true, true, false) {}
    for _ in 0..2 {
        compositor.disconnect();
        assert_eq!(next(&reports), state(true, true, true, false));
    }
    compositor.idle(10, true);
    compositor.idle(10, false);
    while next(&reports) != state(false, false, true, false) {}
}

fn resumed(compositor: &Compositor, limit: Duration) -> Session {
    let still_idle = [10, 60].into();
    let mut session = Session::open(&compositor.socket, wanted(), still_idle).unwrap();
    assert_eq!(session.seen, state(true, true, true, false));
    session.back_unless_idle_at = Some(Instant::now() + limit);
    session
}

#[test]
fn a_user_who_came_back_during_the_restart_is_noticed() {
    let folder = TempDir::new().unwrap();
    let compositor = Compositor::start(folder.path());
    let mut session = resumed(&compositor, Duration::from_millis(20));
    session.next_change().unwrap();
    assert_eq!(session.seen, state(false, false, true, false));
    assert_eq!(session.back_unless_idle_at, None);
}

#[test]
fn a_user_who_is_still_away_is_not_said_to_be_back() {
    let folder = TempDir::new().unwrap();
    let compositor = Compositor::start(folder.path());
    let mut session = resumed(&compositor, Duration::from_secs(60));
    compositor.idle(10, true);
    compositor.displays(false);
    session.next_change().unwrap();
    assert_eq!(session.seen, state(true, true, false, false));
    assert_eq!(session.back_unless_idle_at, None);
}

#[test]
fn nothing_is_reported_after_the_end() {
    let folder = TempDir::new().unwrap();
    let compositor = Compositor::start(folder.path());
    let (follower, _, reports) = start(&compositor);
    next(&reports);
    drop(follower);
    assert!(reports.recv_timeout(RETRY_INTERVAL * 3).is_err());
}

#[test]
fn older_and_other_desktops_offer_less() {
    let folder = TempDir::new().unwrap();
    let all = Offers {
        idle: true,
        displays: true,
        turning_off: true,
        hdr: true,
        ..Offers::default()
    };
    let compositor = Compositor::start(folder.path());
    assert_eq!(offers(&compositor.socket).unwrap(), all);
    let compositor = Compositor::offering(
        folder.path(),
        &[
            (SEAT, 9),
            (IDLE, 1),
            (power::KDE, 1),
            (OUTPUT, 4),
            (DEVICE, 20),
        ],
    );
    assert_eq!(offers(&compositor.socket).unwrap(), all);
    let (_follower, seen, _reports) = start(&compositor);
    assert_eq!(seen, state(false, false, true, false));

    let compositor = Compositor::offering(folder.path(), &[(SEAT, 9), (OUTPUT, 4), (DEVICE, 2)]);
    let none = Offers::default();
    assert_eq!(offers(&compositor.socket).unwrap(), none);
    assert!(offers(&folder.path().join("missing")).is_err());
}

#[test]
fn the_socket_follows_the_environment() {
    let find = |runtime: Option<&str>, name: Option<&str>| {
        socket_in(runtime.map(OsStr::new), name.map(OsStr::new))
    };
    assert_eq!(
        find(Some("/run/user/1"), Some("wayland-1")),
        Some("/run/user/1/wayland-1".into())
    );
    assert_eq!(find(None, Some("/tmp/w")), Some("/tmp/w".into()));
    assert_eq!(find(Some("/run/user/1"), Some("")), None);
    assert_eq!(find(Some("/run/user/1"), None), None);
}

#[test]
fn compositors_without_own_tools_change_the_built_in_display() {
    let folder = TempDir::new().unwrap();
    let compositor = Compositor::offering(folder.path(), &[(heads::MANAGER, 4)]);
    assert!(offers(&compositor.socket).unwrap().heads);
    let display = BuiltIn(Box::new(Heads(compositor.socket.clone())));
    assert_eq!(display.refresh_rates().unwrap(), [48, 60, 165].into());
    display.set_refresh_rate(165).unwrap();
    assert_eq!(compositor.display(), (164_998, 0));
    display.set_scale(150).unwrap();
    assert_eq!(compositor.display(), (164_998, 384));
    let problem = display.set_refresh_rate(120).unwrap_err();
    assert_eq!(compositor.display(), (164_998, 384), "{problem}");
    compositor.refuse_changes();
    let refused = display.set_refresh_rate(60).unwrap_err();
    assert!(refused.contains("refused"), "{refused}");
    assert_eq!(compositor.display(), (164_998, 384));
}

#[test]
fn displays_turn_off_only_once_nobody_moves_the_mouse() {
    let folder = TempDir::new().unwrap();
    let compositor = Compositor::start(folder.path());
    assert_eq!(power::turn_off(&compositor.socket), Err(IN_USE.into()));
    assert!(!compositor.is_dark());
    compositor.everybody_is_away();
    assert_eq!(power::turn_off(&compositor.socket), Ok(()));
    assert!(compositor.is_dark());
}
