use std::{collections::BTreeSet, path::PathBuf};

use llt_core::Sysfs;
use zbus::Connection;

use crate::{
    catalog::Missing,
    connectors,
    mutter::Mutter,
    niri::Niri,
    screens::{BuiltIn, Doctor, NO_HDR},
    watching::{Follower, Seen, Wanted, follow},
    wayland::{self, Heads},
    x11::{self, X11},
};

const NO_SESSION: &str = "No desktop session was found.";
const NO_SETTINGS: &str = "This desktop does not let apps change its displays.";
const NO_DOCTOR: &str = "KDE Plasma changes displays with kscreen-doctor, which is not installed.";
const NO_POWER: &str = "This desktop does not let apps turn off displays.";
const NO_IDLE: &str = "This desktop does not tell when you are inactive.";
const NO_DISPLAY_STATE: &str = "This desktop does not tell when displays turn off.";
const NO_HDR_STATE: &str = "This desktop does not tell whether HDR is on.";
const NO_HDR_DISPLAY: &str = "No connected display can show HDR.";

#[derive(Clone)]
pub struct DesktopSession {
    pub wayland: Option<PathBuf>,
    pub x11: Option<X11>,
    pub niri: Option<Niri>,
    pub bus: Connection,
    pub sys: Sysfs,
    pub kscreen: Option<PathBuf>,
}

enum Server<'a> {
    Wayland(&'a PathBuf, wayland::Offers),
    X11(&'a X11, x11::Offers),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Support {
    pub idle: Result<(), Missing>,
    pub displays: Result<(), Missing>,
    pub turning_off: Result<(), Missing>,
    pub hdr: Result<(), Missing>,
}

fn known(found: bool, reason: &str) -> Result<(), Missing> {
    if found { Ok(()) } else { Err(reason.into()) }
}

impl DesktopSession {
    pub fn of_the_environment(bus: Connection, sys: Sysfs, kscreen: Option<PathBuf>) -> Self {
        let wayland = wayland::socket();
        Self {
            x11: wayland.is_none().then(X11::of_the_session).flatten(),
            wayland,
            niri: Niri::of_the_session(),
            bus,
            sys,
            kscreen,
        }
    }

    fn server(&self) -> Result<Server<'_>, String> {
        let unanswered = |e| {
            eprintln!("the desktop could not be asked what it offers: {e}");
            "The desktop did not answer.".to_owned()
        };
        match (&self.wayland, &self.x11) {
            (Some(socket), _) => {
                let offers = wayland::offers(socket).map_err(unanswered)?;
                Ok(Server::Wayland(socket, offers))
            }
            (None, Some(display)) => {
                let offers = display.offers().map_err(unanswered)?;
                Ok(Server::X11(display, offers))
            }
            (None, None) => Err(NO_SESSION.into()),
        }
    }

    fn kernel_tells_power(&self) -> bool {
        connectors::displays_on(&self.sys).is_some()
    }

    fn mutter(&self) -> Option<Mutter> {
        Mutter::find(&self.bus)
    }

    pub fn built_in_display(&self) -> Result<BuiltIn, String> {
        let server = self.server()?;
        if let Server::Wayland(socket, offers) = &server {
            if offers.kde_settings {
                let doctor = self.kscreen.clone().ok_or(NO_DOCTOR)?;
                return Ok(BuiltIn(Box::new(Doctor(doctor))));
            }
            if offers.heads {
                return Ok(BuiltIn(Box::new(Heads(socket.to_path_buf()))));
            }
        }
        match (self.mutter(), server) {
            (Some(mutter), _) => Ok(BuiltIn(Box::new(mutter))),
            (None, Server::X11(display, _)) => Ok(BuiltIn(Box::new(display.clone()))),
            (None, Server::Wayland(..)) => Err(NO_SETTINGS.into()),
        }
    }

    fn mutter_with_power(&self) -> Option<Mutter> {
        self.mutter().filter(Mutter::tells_power)
    }

    fn running_niri(&self) -> Option<&Niri> {
        self.niri.as_ref().filter(|niri| niri.is_there())
    }

    pub fn turn_off_displays(&self) -> Result<(), String> {
        match self.server()? {
            Server::Wayland(..) if connectors::displays_on(&self.sys) == Some(false) => Ok(()),
            Server::Wayland(socket, offers) if offers.turning_off => wayland::turn_off(socket),
            Server::Wayland(..) => match (self.mutter_with_power(), self.running_niri()) {
                (Some(mutter), _) => mutter.turn_off(),
                (None, Some(niri)) => niri.turn_off(),
                (None, None) => Err(NO_POWER.into()),
            },
            Server::X11(display, _) => display.turn_off(),
        }
    }

    pub fn support(&self) -> Result<Support, String> {
        let server = self.server()?;
        let mutter = self.mutter();
        let color = mutter.as_ref().and_then(Mutter::hdr);
        let hdr = |knows: bool, capable: bool| match (knows, capable) {
            (false, _) => Err(NO_HDR_STATE.into()),
            (true, false) => Err(NO_HDR_DISPLAY.into()),
            (true, true) => Ok(()),
        };
        Ok(match server {
            Server::Wayland(socket, offers) => {
                let idle = offers.idle || mutter.as_ref().is_some_and(Mutter::tells_idle_time);
                let power = mutter.as_ref().is_some_and(Mutter::tells_power);
                let state = power || offers.displays || self.kernel_tells_power();
                let turning_off = power
                    || offers.displays
                    || offers.turning_off && idle
                    || self.running_niri().is_some();
                Support {
                    idle: known(idle, NO_IDLE),
                    displays: known(state, NO_DISPLAY_STATE),
                    turning_off: known(turning_off, NO_POWER),
                    hdr: if offers.hdr {
                        hdr(true, wayland::can_hdr(socket).unwrap_or(false))
                    } else {
                        hdr(color.is_some(), color == Some(true))
                    },
                }
            }
            Server::X11(_, offers) => Support {
                idle: known(offers.idle, NO_IDLE),
                displays: known(offers.displays, NO_DISPLAY_STATE),
                turning_off: known(offers.displays, NO_POWER),
                hdr: hdr(color.is_some(), color == Some(true)),
            },
        })
    }

    pub fn check_hdr(&self) -> Result<(), Missing> {
        self.built_in_display()?.check_hdr()?.map_err(|reason| {
            if reason == NO_HDR {
                Missing::for_good(reason)
            } else {
                reason.into()
            }
        })
    }

    pub fn core(&self) -> Vec<i32> {
        match (&self.wayland, &self.x11) {
            (Some(socket), _) => wayland::compositor(socket).into_iter().collect(),
            (None, Some(display)) => display.core(),
            (None, None) => vec![],
        }
    }

    pub fn follow(
        &self,
        wanted: &Wanted,
        report: impl Fn(Seen) + Clone + Send + 'static,
    ) -> (Vec<Follower>, Seen) {
        let mut followers = Vec::new();
        let mut seen = Seen::default();
        let mut add = |(follower, first): (Follower, Seen)| {
            followers.push(follower);
            seen.add(first);
        };
        let mut left = wanted.clone();
        if let Some(socket) = self.wayland.clone() {
            let offers = wayland::offers(&socket).unwrap_or(wayland::Offers {
                idle: true,
                displays: true,
                hdr: true,
                ..wayland::Offers::default()
            });
            let own = left.take(offers.idle, offers.displays, offers.hdr);
            if own != Wanted::default() {
                let idle = own.idle.clone();
                let open =
                    move |still_idle| wayland::Session::open(&socket, own.clone(), still_idle);
                add(follow(idle, open, report.clone()));
            }
        } else if let Some(display) = self.x11.clone() {
            let offers = display.offers().unwrap_or(x11::Offers {
                idle: true,
                displays: true,
            });
            let own = left.take(offers.idle, offers.displays, false);
            if own != Wanted::default() {
                let idle = own.idle.clone();
                let open = move |_: BTreeSet<u32>| display.watch(&own);
                add(follow(idle, open, report.clone()));
            }
        }
        if left != Wanted::default()
            && let Some(mutter) = self.mutter()
        {
            let own = left.take(
                mutter.tells_idle_time(),
                mutter.tells_power(),
                mutter.hdr().is_some(),
            );
            if own != Wanted::default() {
                let idle = own.idle.clone();
                let open = move |_: BTreeSet<u32>| mutter.clone().watch(own.clone());
                add(follow(idle, open, report.clone()));
            }
        }
        if left.displays && self.wayland.is_some() && self.kernel_tells_power() {
            let sys = self.sys.clone();
            let open = move |_| Ok(connectors::Watching::open(sys.clone()));
            add(follow(BTreeSet::new(), open, report));
        }
        (followers, seen)
    }
}
