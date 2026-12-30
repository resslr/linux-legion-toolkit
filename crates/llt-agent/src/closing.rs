use std::{
    collections::BTreeSet,
    fs,
    iter::successors,
    path::Path,
    time::{Duration, Instant},
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fd::OwnedFd,
    process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal},
};

use crate::{
    locks::is_locker,
    processes::{self, Process},
};

const PATIENCE: Duration = Duration::from_secs(3);
const APPS: &str = "/app.slice/";
const DESKTOP_GROUP: &str = "/session.slice/";
const LONGEST_LINE: usize = 100;
const SESSION: &str = "/session-";
const SCOPE: &str = ".scope";

const DESKTOP: &[&[&str]] = &[
    SYSTEM,
    PLASMA,
    GTK_DESKTOPS,
    OTHER_DESKTOPS,
    WINDOW_MANAGERS,
];

const SYSTEM: &[&str] = &[
    "systemd",
    "(sd-pam)",
    "dbus-broker",
    "dbus-broker-launch",
    "dbus-daemon",
    "dbus-launch",
    "dbus-run-session",
    "gdm-wayland-session",
    "gdm-x-session",
    "gdm-session-worker",
    "sddm-helper",
    "sddm-helper-start-wayland",
    "sddm-helper-start-x11user",
    "lightdm",
    "greetd",
    "ly-dm",
    "uwsm",
    "xinit",
    "startx",
    "Xorg",
    "Xwayland",
    "xwayland-satellite",
    "pipewire",
    "pipewire-pulse",
    "pipewire-media-session",
    "wireplumber",
    "pulseaudio",
    "gnome-keyring-daemon",
    "ssh-agent",
    "gpg-agent",
    "gcr-ssh-agent",
    "ibus-daemon",
    "fcitx5",
    "at-spi-bus-launcher",
    "at-spi2-registryd",
    "dconf-service",
    "xss-lock",
    "tmux",
    "screen",
    "zellij",
    "dtach",
    "abduco",
    "llt-agent",
    "llt-gui",
];

const PLASMA: &[&str] = &[
    "startplasma-wayland",
    "startplasma-x11",
    "plasma_session",
    "plasmashell",
    "ksmserver",
    "ksmserver-logout-greeter",
    "kscreenlocker_greet",
    "kwin_wayland",
    "kwin_wayland_wrapper",
    "kwin_x11",
    "kded5",
    "kded6",
    "kactivitymanagerd",
    "kglobalacceld",
    "kwalletd5",
    "kwalletd6",
    "ksecretd",
    "org_kde_powerdevil",
    "polkit-kde-authentication-agent-1",
];

const GTK_DESKTOPS: &[&str] = &[
    "gnome-session",
    "gnome-session-binary",
    "gnome-session-service",
    "gnome-session-init-worker",
    "gnome-shell",
    "gnome-screensaver",
    "gnome-flashback",
    "mutter",
    "mutter-x11-frames",
    "polkit-gnome-authentication-agent-1",
    "cinnamon",
    "cinnamon-session",
    "cinnamon-session-binary",
    "cinnamon-screensaver",
    "cinnamon-launcher",
    "nemo-desktop",
    "muffin",
    "mate-session",
    "mate-panel",
    "mate-settings-daemon",
    "mate-power-manager",
    "mate-screensaver",
    "marco",
    "caja",
    "xfce4-session",
    "xfce4-panel",
    "xfce4-power-manager",
    "xfce4-notifyd",
    "xfce4-screensaver",
    "xfce-polkit",
    "xfconfd",
    "xfdesktop",
    "xfsettingsd",
    "xfwm4",
    "wrapper-2.0",
    "budgie-session",
    "budgie-session-binary",
    "budgie-wm",
    "budgie-panel",
    "budgie-daemon",
    "budgie-desktop",
    "budgie-desktop-view",
    "budgie-polkit-dialog",
    "budgie-screensaver",
    "magpie-wm",
    "gala",
    "io.elementary.wingpanel",
];

const OTHER_DESKTOPS: &[&str] = &[
    "lxqt-session",
    "lxqt-panel",
    "lxqt-notificationd",
    "lxqt-globalkeysd",
    "lxqt-policykit-agent",
    "lxqt-powermanagement",
    "lxqt-runner",
    "pcmanfm",
    "pcmanfm-qt",
    "lxsession",
    "lxpanel",
    "lxpolkit",
    "startdde",
    "deepin-kwin_x11",
    "deepin-kwin_wayland",
    "enlightenment",
    "enlightenment_start",
];

const WINDOW_MANAGERS: &[&str] = &[
    "sway",
    "swaybar",
    "swaybg",
    "swayidle",
    "swaync",
    "Hyprland",
    "start-hyprland",
    "hyprpaper",
    "hypridle",
    "hyprpolkitagent",
    "niri",
    "niri-session",
    "labwc",
    "river",
    "wayfire",
    "weston",
    "dwl",
    "miracle-wm",
    "waybar",
    "ironbar",
    "quickshell",
    "qs",
    "noctalia-shell",
    "ags",
    "eww",
    "wf-panel",
    "nwg-panel",
    "mako",
    "dunst",
    "fnott",
    "kanshi",
    "i3",
    "i3bar",
    "i3status",
    "i3status-rs",
    "i3blocks",
    "awesome",
    "bspwm",
    "sxhkd",
    "openbox",
    "fluxbox",
    "icewm",
    "icewm-session",
    "herbstluftwm",
    "qtile",
    "xmonad",
    "dwm",
    "leftwm",
    "spectrwm",
    "cwm",
    "fvwm3",
    "jwm",
    "twm",
    "metacity",
    "compiz",
    "picom",
    "polybar",
    "tint2",
    "xmobar",
];

const FAMILIES: [&str; 6] = [
    "xdg-desktop-portal",
    "gsd-",
    "csd-",
    "cosmic-panel",
    "cosmic-applet",
    "dde-",
];

const COSMIC: [&str; 11] = [
    "cosmic-app-library",
    "cosmic-bg",
    "cosmic-comp",
    "cosmic-greeter",
    "cosmic-idle",
    "cosmic-launcher",
    "cosmic-notifications",
    "cosmic-osd",
    "cosmic-session",
    "cosmic-settings-daemon",
    "cosmic-workspaces",
];

const SHELLS: [&str; 10] = [
    "sh", "bash", "dash", "zsh", "fish", "ksh", "mksh", "tcsh", "nu", "elvish",
];

fn desktop_programs() -> impl Iterator<Item = &'static str> {
    DESKTOP.iter().copied().flatten().chain(&COSMIC).copied()
}

pub fn is_protected(name: &str) -> bool {
    let name = name.trim();
    let same = |known: &str| known.eq_ignore_ascii_case(name);
    desktop_programs().any(same)
        || SHELLS.into_iter().any(same)
        || FAMILIES.iter().any(|start| name.starts_with(start))
        || is_locker(name)
}

fn belongs_to_the_desktop(process: &Process) -> bool {
    process
        .names()
        .any(|name| !SHELLS.contains(&name) && is_protected(name))
        || SHELLS.contains(&process.comm.as_str())
        || desktop_programs().any(|name| process.is(name))
}

pub struct Closer<'a> {
    pub proc: &'a Path,
    pub user: u32,
    pub toolkit: &'a [i32],
    pub core: &'a [i32],
}

enum Place {
    App,
    Desktop,
    Unclear,
}

struct Asked {
    name: String,
    handle: OwnedFd,
}

impl Closer<'_> {
    pub fn close(&self, names: &[String]) -> Result<String, String> {
        let found: Vec<_> = processes::own(self.proc, self.user)
            .filter_map(|(pid, process)| Some((pid, matching(&process, names)?, process.parent)))
            .collect();
        let (mut allowed, mut kept, mut unclear) = (Vec::new(), Vec::new(), Vec::new());
        for found in found {
            match self.place_of(found.0) {
                Place::App => allowed.push(found),
                Place::Desktop => kept.push(found.1),
                Place::Unclear => unclear.push(found.1),
            }
        }
        let pids: BTreeSet<_> = allowed.iter().map(|(pid, _, _)| *pid).collect();
        let mut asked = Vec::new();
        for (pid, _, parent) in &allowed {
            if !pids.contains(parent) {
                asked.extend(self.ask(*pid, names)?);
            }
        }
        let closed: BTreeSet<_> = asked.iter().map(|asked| asked.name.clone()).collect();
        let open = still_open(asked);
        let left = |names: Vec<String>| -> BTreeSet<_> {
            let mut names: BTreeSet<_> = names.into_iter().collect();
            names.retain(|name| !closed.contains(name));
            names
        };
        let (kept, unclear) = (left(kept), left(unclear));
        if !open.is_empty() {
            Err(format!(
                "{} was asked to close but is still open.",
                joined(&open)
            ))
        } else if !kept.is_empty() {
            Err(format!(
                "{} was not closed, because it belongs to the desktop or to this toolkit.",
                joined(&kept)
            ))
        } else if !unclear.is_empty() {
            Err(format!(
                "{} was not closed, because it was not started as an app of this desktop.",
                joined(&unclear)
            ))
        } else if closed.is_empty() {
            Ok(format!("{} was not open.", names.join(", ")))
        } else {
            Ok(format!("Closed: {}.", joined(&closed)))
        }
    }

    fn group(&self, pid: i32) -> Option<String> {
        fs::read_to_string(self.proc.join(pid.to_string()).join("cgroup")).ok()
    }

    fn carries(&self, pid: i32, others: &[i32]) -> bool {
        others.iter().any(|other| {
            let parents = successors(Some(*other), |pid| processes::parent(self.proc, *pid));
            parents.take(LONGEST_LINE).any(|parent| parent == pid)
        })
    }

    fn is_started_by_the_session(&self, group: &str) -> bool {
        let is_session = |group: &str| {
            group
                .trim_end()
                .rsplit_once(SESSION)
                .is_some_and(|(_, session)| session.ends_with(SCOPE) && !session.contains('/'))
        };
        let own = |pid: &i32| processes::find(self.proc, self.user, *pid).is_some();
        is_session(group)
            && self
                .core
                .iter()
                .filter(|pid| own(pid))
                .any(|pid| self.group(*pid).as_deref() == Some(group))
    }

    fn place_of(&self, pid: i32) -> Place {
        let own = i32::try_from(std::process::id()).unwrap_or_default();
        let Some(process) = processes::find(self.proc, self.user, pid) else {
            return Place::Unclear;
        };
        if self.toolkit.contains(&pid)
            || belongs_to_the_desktop(&process)
            || self.carries(pid, &[own])
            || self.carries(pid, self.core)
        {
            return Place::Desktop;
        }
        match self.group(pid) {
            Some(group) if group.contains(APPS) => Place::App,
            Some(group) if self.is_started_by_the_session(&group) => Place::App,
            Some(group) if group.contains(DESKTOP_GROUP) => Place::Desktop,
            _ => Place::Unclear,
        }
    }

    fn is_app(&self, pid: i32) -> bool {
        matches!(self.place_of(pid), Place::App)
    }

    fn ask(&self, pid: i32, names: &[String]) -> Result<Option<Asked>, String> {
        let Some(Ok(handle)) = Pid::from_raw(pid).map(|pid| pidfd_open(pid, PidfdFlags::empty()))
        else {
            return Ok(None);
        };
        let same = processes::find(self.proc, self.user, pid)
            .and_then(|process| matching(&process, names))
            .filter(|_| self.is_app(pid));
        let Some(name) = same else {
            return Ok(None);
        };
        match pidfd_send_signal(&handle, Signal::TERM) {
            Ok(()) => Ok(Some(Asked { name, handle })),
            Err(rustix::io::Errno::SRCH) => Ok(None),
            Err(e) => Err(format!("{name} could not be asked to close: {e}.")),
        }
    }
}

fn matching(process: &Process, names: &[String]) -> Option<String> {
    names.iter().find(|name| process.is(name)).cloned()
}

fn joined(names: &BTreeSet<String>) -> String {
    names.iter().cloned().collect::<Vec<_>>().join(", ")
}

fn still_open(asked: Vec<Asked>) -> BTreeSet<String> {
    let deadline = Instant::now() + PATIENCE;
    asked
        .into_iter()
        .filter(|asked| {
            !ended(
                &asked.handle,
                deadline.saturating_duration_since(Instant::now()),
            )
        })
        .map(|asked| asked.name)
        .collect()
}

fn ended(handle: &OwnedFd, limit: Duration) -> bool {
    let mut handles = [PollFd::new(handle, PollFlags::IN)];
    let limit = Timespec::try_from(limit).ok();
    poll(&mut handles, limit.as_ref()).is_ok_and(|ready| ready > 0)
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader},
        os::unix::fs::MetadataExt,
        process::{Child, Command, Stdio},
    };

    use tempfile::TempDir;

    use super::*;

    const APP_GROUP: &str = "0::/user.slice/user@1000.service/app.slice/app-x.scope";
    const SHELL_GROUP: &str = "0::/user.slice/user@1000.service/session.slice/x.service";
    const LOGIN_GROUP: &str = "0::/user.slice/user-1000.slice/session-2.scope\n";

    struct Started {
        proc: TempDir,
        children: Vec<Child>,
    }

    impl Started {
        fn new() -> Self {
            Self {
                proc: TempDir::new().unwrap(),
                children: Vec::new(),
            }
        }

        fn list(&self, pid: u32, name: &str, group: &str, parent: u32) {
            let dir = self.proc.path().join(pid.to_string());
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("comm"), name).unwrap();
            fs::write(dir.join("cmdline"), name).unwrap();
            fs::write(dir.join("cgroup"), group).unwrap();
            fs::write(dir.join("stat"), format!("{pid} (a) b) S {parent} 1")).unwrap();
        }

        fn start(&mut self, name: &str, group: &str, script: &str) -> usize {
            let mut child = Command::new("sh")
                .args(["-c", &format!("{script} echo; exec sleep 30")])
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut ready = String::new();
            BufReader::new(child.stdout.take().unwrap())
                .read_line(&mut ready)
                .unwrap();
            self.list(child.id(), name, group, 1);
            self.children.push(child);
            self.children.len() - 1
        }

        fn close(&self, names: &[&str], toolkit: &[i32]) -> Result<String, String> {
            self.close_beside(&[], names, toolkit)
        }

        fn close_beside(
            &self,
            core: &[i32],
            names: &[&str],
            toolkit: &[i32],
        ) -> Result<String, String> {
            let names: Vec<_> = names.iter().map(|name| (*name).to_owned()).collect();
            Closer {
                proc: self.proc.path(),
                user: fs::metadata(self.proc.path()).unwrap().uid(),
                toolkit,
                core,
            }
            .close(&names)
        }

        fn runs(&mut self, index: usize) -> bool {
            self.children[index].try_wait().unwrap().is_none()
        }
    }

    impl Drop for Started {
        fn drop(&mut self) {
            for child in &mut self.children {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    #[test]
    fn only_the_named_apps_are_closed() {
        let mut started = Started::new();
        let player = started.start("player", APP_GROUP, "");
        let editor = started.start("editor", APP_GROUP, "");
        assert_eq!(started.close(&["gone"], &[]).unwrap(), "gone was not open.");
        assert_eq!(started.close(&["player"], &[]).unwrap(), "Closed: player.");
        assert!(!started.runs(player));
        assert!(started.runs(editor));
    }

    #[test]
    fn the_desktop_and_the_toolkit_are_never_closed() {
        let mut started = Started::new();
        let shell = started.start("panel", SHELL_GROUP, "");
        let window_manager = started.start("kwin_wayland", APP_GROUP, "");
        let app = started.start("python3", APP_GROUP, "");
        let toolkit = [i32::try_from(started.children[app].id()).unwrap()];
        for name in ["panel", "kwin_wayland", "python3"] {
            let problem = started.close(&[name], &toolkit).unwrap_err();
            assert!(problem.contains("belongs to the desktop"), "{problem}");
        }
        started.list(std::process::id(), "agent", APP_GROUP, 1);
        assert!(started.close(&["agent"], &toolkit).is_err());
        for index in [shell, window_manager, app] {
            assert!(started.runs(index));
        }
        assert!(is_protected(" Plasmashell "));
        for name in [
            "bash",
            "zellij",
            "gsd-power",
            "cosmic-panel-button",
            "hyprland",
        ] {
            assert!(is_protected(name), "{name}");
        }
        for name in ["steam", "cosmic-files", "foot", "bashful"] {
            assert!(!is_protected(name), "{name}");
        }
    }

    #[test]
    fn apps_that_a_compositor_started_are_closed_and_the_rest_of_the_session_is_not() {
        let mut started = Started::new();
        let id = |started: &Started, index: usize| started.children[index].id();
        let launcher = started.start("my-login", LOGIN_GROUP, "");
        let compositor = started.start("my-wm", LOGIN_GROUP, "");
        let core = [i32::try_from(id(&started, compositor)).unwrap()];
        let (login_id, wm_id) = (id(&started, launcher), id(&started, compositor));
        let stat = started.proc.path().join(format!("{wm_id}/stat"));
        fs::write(stat, format!("{wm_id} (my-wm) S {login_id} 1")).unwrap();
        let app = started.start("player", LOGIN_GROUP, "");
        let script = started.start("game.sh", LOGIN_GROUP, "");
        let elsewhere = started.start(
            "editor",
            "0::/user.slice/user-1000.slice/session-7.scope",
            "",
        );
        let mut kept = vec![launcher, compositor, elsewhere];
        for name in [
            "bash",
            "tmux",
            "swaylock",
            "waybar",
            "xdg-desktop-portal-wlr",
        ] {
            kept.push(started.start(name, LOGIN_GROUP, ""));
            assert!(started.close_beside(&core, &[name], &[]).is_err(), "{name}");
        }
        for name in ["my-login", "my-wm", "editor"] {
            let problem = started.close_beside(&core, &[name], &[]).unwrap_err();
            assert_eq!(problem.contains("not started as an app"), name == "editor");
        }
        assert!(started.close(&["player"], &[]).is_err());
        assert!(
            started
                .close_beside(&core, &["player", "game.sh"], &[])
                .is_ok()
        );
        assert!(!started.runs(app));
        assert!(!started.runs(script));
        for index in kept {
            assert!(started.runs(index));
        }
    }

    #[test]
    fn helpers_are_left_to_their_app() {
        let mut started = Started::new();
        let helper = started.start("browser", APP_GROUP, "");
        let main = started.start("browser", APP_GROUP, "");
        let (helper_id, main_id) = (started.children[helper].id(), started.children[main].id());
        let stat = started.proc.path().join(format!("{helper_id}/stat"));
        fs::write(stat, format!("{helper_id} (browser) S {main_id} 1")).unwrap();
        assert!(started.close(&["browser"], &[]).is_ok());
        assert!(!started.runs(main));
        assert!(started.runs(helper));
    }

    #[test]
    fn an_app_that_stays_open_is_reported_and_not_killed() {
        let mut started = Started::new();
        let stubborn = started.start("stubborn", APP_GROUP, "trap '' TERM;");
        assert_eq!(
            started.close(&["stubborn"], &[]).unwrap_err(),
            "stubborn was asked to close but is still open."
        );
        assert!(started.runs(stubborn));
    }
}
