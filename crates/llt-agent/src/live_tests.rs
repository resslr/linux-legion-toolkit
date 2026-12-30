use std::{
    env, fs,
    process::Command,
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

use llt_core::Sysfs;

use crate::{
    programs,
    session::DesktopSession,
    sound::{Kind, Tools},
    watching::{Follower, Seen, Wanted},
};

const PATIENCE: Duration = Duration::from_secs(20);

fn desktop() -> DesktopSession {
    env::var("LLT_TEST_BUILT_IN").expect("name the display that these tests may change");
    let bus = zbus::block_on(zbus::Connection::session()).unwrap();
    let path = env::var_os("PATH").unwrap();
    let doctor = programs::find("kscreen-doctor", None, &path).ok();
    let sys = env::var("LLT_TEST_SYS").map_or_else(|_| Sysfs::default(), Sysfs::new);
    DesktopSession::of_the_environment(bus, sys, doctor)
}

fn move_the_mouse() {
    let command = env::var("LLT_TEST_INPUT").expect("a command that makes some input");
    let done = Command::new("sh").args(["-c", &command]).status().unwrap();
    assert!(done.success());
}

fn watch(desktop: &DesktopSession, wanted: Wanted) -> (Vec<Follower>, Receiver<Seen>) {
    let (sender, receiver) = channel();
    let (followers, first) = desktop.follow(&wanted, move |seen| {
        let _ = sender.send(seen);
    });
    println!("at first: {first:?}");
    (followers, receiver)
}

fn wait_for(reports: &Receiver<Seen>, what: impl Fn(&Seen) -> bool) {
    let start = Instant::now();
    loop {
        let left = PATIENCE.saturating_sub(start.elapsed());
        let seen = reports
            .recv_timeout(left)
            .expect("the desktop told nothing");
        println!("after {:.1?}: {seen:?}", start.elapsed());
        if what(&seen) {
            return;
        }
    }
}

#[test]
#[ignore = "changes the displays of the desktop it runs in"]
fn the_built_in_display_changes() {
    let desktop = desktop();
    let display = desktop.built_in_display().unwrap();
    println!("{:?}", display.set_refresh_rate(7).unwrap_err());
    let sizes = display.resolutions().unwrap();
    println!("{} resolutions", sizes.len());
    for size in sizes.iter().rev() {
        println!("{}", display.set_resolution(&size.to_string()).unwrap());
        for hertz in display.refresh_rates().unwrap() {
            display.set_refresh_rate(hertz).unwrap();
            println!("  runs at {hertz} Hz");
        }
    }
    match display.scales() {
        Ok(scales) => {
            println!("scales: {scales:?}");
            for percent in scales.iter().rev() {
                println!("{:?}", display.set_scale(*percent));
            }
        }
        Err(reason) => println!("scales: {reason}"),
    }
    println!("HDR: {:?}", desktop.check_hdr());
}

#[test]
#[ignore = "needs a desktop without a user"]
fn inactivity_is_noticed() {
    let desktop = desktop();
    println!("{:?}", desktop.support().unwrap());
    let wanted = Wanted {
        idle: [2, 4].into(),
        ..Wanted::default()
    };
    let (_followers, reports) = watch(&desktop, wanted);
    for _ in 0..2 {
        move_the_mouse();
        wait_for(&reports, |seen| seen.idle[&2] && !seen.idle[&4]);
        wait_for(&reports, |seen| seen.idle[&2] && seen.idle[&4]);
        move_the_mouse();
        wait_for(&reports, |seen| !seen.idle[&2] && !seen.idle[&4]);
    }
}

#[test]
#[ignore = "turns off the displays of the desktop it runs in"]
fn displays_turn_off_and_wake_up() {
    let desktop = desktop();
    let command =
        env::var("LLT_TEST_POWER").expect("a command that succeeds while displays are on");
    let are_on = || {
        let done = Command::new("sh").args(["-c", &command]).status();
        done.unwrap().success()
    };
    let wait_until = |on: bool| {
        let start = Instant::now();
        while are_on() != on {
            assert!(start.elapsed() < PATIENCE, "the displays are not {on}");
            std::thread::sleep(Duration::from_millis(100));
        }
        println!("displays on: {on}");
    };
    for _ in 0..2 {
        desktop.turn_off_displays().unwrap();
        wait_until(false);
        std::thread::sleep(Duration::from_secs(3));
        assert!(!are_on(), "the displays did not stay off");
        move_the_mouse();
        wait_until(true);
    }
}

#[test]
#[ignore = "needs a desktop that tells when displays turn off"]
fn dark_displays_are_noticed() {
    let desktop = desktop();
    let wanted = Wanted {
        displays: true,
        ..Wanted::default()
    };
    let (_followers, reports) = watch(&desktop, wanted);
    desktop.turn_off_displays().unwrap();
    wait_for(&reports, |seen| seen.displays_on == Some(false));
    move_the_mouse();
    wait_for(&reports, |seen| seen.displays_on == Some(true));
}

#[test]
#[ignore = "needs a desktop"]
fn the_core_of_the_desktop_is_known() {
    let core = desktop().core();
    let name = |pid: &i32| fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
    println!("{:?}", core.iter().map(name).collect::<Vec<_>>());
    assert!(!core.is_empty());
}

#[test]
#[ignore = "changes the volume of the sound system it runs beside"]
fn the_volume_changes() {
    let path = env::var_os("LLT_TEST_SOUND").expect("a folder with the tools to use");
    let tools = Tools::find(|name| programs::find(name, None, &path).ok());
    for percent in [30, 0, 80] {
        println!("{:?}", tools.set_volume(percent).unwrap());
    }
    for mute in [true, false] {
        println!("{:?}", tools.set_mute(Kind::Speaker, mute).unwrap());
    }
    println!("{:?}", tools.set_mute(Kind::Microphone, true));
    println!("{:?}", tools.player());
}
