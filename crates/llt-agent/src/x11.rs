mod settings;

use std::{
    env,
    fmt::Debug,
    io,
    sync::Arc,
    thread::{self, sleep},
    time::{Duration, Instant},
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fd::AsFd,
    io::Errno,
    net::{Shutdown, shutdown, sockopt::socket_peercred},
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        dpms::{self, DPMSMode},
        res::{self, ClientIdMask, ClientIdSpec},
        sync::{self, CreateAlarmAux, Int64, TESTTYPE},
        xproto::ConnectionExt,
    },
    rust_connection::RustConnection,
};

use crate::watching::{End, IN_USE, NOT_OFF, STILL, Seen, WAIT_FOR_STILLNESS, Wanted, Watched};

const IDLE_COUNTER: &[u8] = b"IDLETIME";
const PAUSE: Duration = Duration::from_millis(100);
const ANSWER_TIME: Duration = Duration::from_secs(3);
const ASK_AGAIN: Timespec = Timespec {
    tv_sec: 2,
    tv_nsec: 0,
};
const NO_POWER: &str = "This desktop does not let apps turn off displays.";

#[derive(Debug, Clone)]
pub struct X11(String);

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Offers {
    pub idle: bool,
    pub displays: bool,
}

fn broken(e: impl Debug) -> io::Error {
    io::Error::other(format!("the X server refused: {e:?}"))
}

fn wait_for_input(stream: impl AsFd, limit: Option<Timespec>) -> io::Result<()> {
    let mut handles = [PollFd::new(&stream, PollFlags::IN)];
    match poll(&mut handles, limit.as_ref()) {
        Ok(_) | Err(Errno::INTR) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

pub fn is_local(display: &str) -> bool {
    let server = display.strip_prefix("unix").unwrap_or(display);
    server.starts_with(':') || server.starts_with('/')
}

impl X11 {
    pub fn of_the_session() -> Option<Self> {
        let display = env::var("DISPLAY").ok()?;
        is_local(&display).then_some(Self(display))
    }

    fn connect(&self) -> io::Result<Server> {
        let (connection, screen) = RustConnection::connect(Some(&self.0)).map_err(broken)?;
        Ok(Server { connection, screen })
    }

    pub fn offers(&self) -> io::Result<Offers> {
        let server = self.connect()?;
        Ok(Offers {
            idle: server.idle_counter().is_ok(),
            displays: server.can_turn_off(),
        })
    }

    pub fn core(&self) -> Vec<i32> {
        let Ok(server) = self.connect() else {
            return vec![];
        };
        let itself = socket_peercred(server.connection.stream()).ok();
        let itself = itself.map(|peer| peer.pid.as_raw_nonzero().get());
        itself
            .into_iter()
            .chain(server.window_manager().ok().flatten())
            .collect()
    }

    pub fn watch(&self, wanted: &Wanted) -> io::Result<impl Watched + use<>> {
        Watching::open(self.connect()?, wanted)
    }

    pub fn turn_off(&self) -> Result<(), String> {
        let failed = |e: io::Error| format!("{NOT_OFF} {e}.");
        let server = self.connect().map_err(failed)?;
        if !server.can_turn_off() {
            return Err(NO_POWER.into());
        }
        let before = server.power().map_err(failed)?;
        let deadline = Instant::now() + WAIT_FOR_STILLNESS;
        while server.idle_time().map_err(failed)? < STILL {
            if Instant::now() >= deadline {
                return Err(IN_USE.into());
            }
            sleep(PAUSE);
        }
        if !before.on {
            server.force(DPMSMode::ON).map_err(failed)?;
        }
        if before.saves_power {
            return server.force_off().map_err(failed);
        }
        let timeouts = server.pause_timeouts().map_err(failed)?;
        let darkened = server.force_off();
        if darkened.is_err() {
            let _ = server.stop_saving_power(timeouts);
        } else {
            thread::spawn(move || {
                if let Err(e) = server.wake(timeouts) {
                    eprintln!("the displays were not turned on again: {e}");
                }
            });
        }
        darkened.map_err(failed)
    }
}

struct Power {
    on: bool,
    saves_power: bool,
}

type Timeouts = (u16, u16, u16);

struct Server {
    connection: RustConnection,
    screen: usize,
}

impl Server {
    fn window_manager(&self) -> io::Result<Option<i32>> {
        let connection = &self.connection;
        let name = format!("WM_S{}", self.screen);
        let selection = connection.intern_atom(false, name.as_bytes());
        let selection = selection.map_err(broken)?.reply().map_err(broken)?.atom;
        let owner = connection.get_selection_owner(selection);
        let owner = owner.map_err(broken)?.reply().map_err(broken)?.owner;
        if owner == x11rb::NONE {
            return Ok(None);
        }
        res::query_version(connection, 1, 2).map_err(broken)?;
        let wanted = ClientIdSpec {
            client: owner,
            mask: ClientIdMask::LOCAL_CLIENT_PID,
        };
        let ids = res::query_client_ids(connection, &[wanted]);
        let ids = ids.map_err(broken)?.reply().map_err(broken)?.ids;
        let pid = ids.iter().find_map(|id| id.value.first());
        Ok(pid.and_then(|pid| i32::try_from(*pid).ok()))
    }

    fn idle_counter(&self) -> io::Result<sync::Counter> {
        let connection = &self.connection;
        let version = sync::initialize(connection, 3, 1).map_err(broken)?;
        version.reply().map_err(broken)?;
        let counters = sync::list_system_counters(connection).map_err(broken)?;
        let counters = counters.reply().map_err(broken)?.counters;
        counters
            .iter()
            .find(|counter| counter.name == IDLE_COUNTER)
            .map(|counter| counter.counter)
            .ok_or_else(|| io::ErrorKind::Unsupported.into())
    }

    fn idle_time(&self) -> io::Result<Duration> {
        let counter = self.idle_counter()?;
        let value = sync::query_counter(&self.connection, counter).map_err(broken)?;
        let value = value.reply().map_err(broken)?.counter_value;
        let high = u64::try_from(value.hi).unwrap_or_default();
        Ok(Duration::from_millis(high << 32 | u64::from(value.lo)))
    }

    fn alarm(&self, limit: Duration, test: TESTTYPE) -> io::Result<sync::Alarm> {
        let counter = self.idle_counter()?;
        let milliseconds = i64::try_from(limit.as_millis()).unwrap_or(i64::MAX);
        let number = |value: i64| Int64 {
            hi: (value >> 32) as i32,
            lo: (value & 0xffff_ffff) as u32,
        };
        let alarm = self.connection.generate_id().map_err(broken)?;
        let settings = CreateAlarmAux::new()
            .counter(counter)
            .value_type(sync::VALUETYPE::ABSOLUTE)
            .value(number(milliseconds))
            .test_type(test)
            .delta(number(0))
            .events(1);
        let created = sync::create_alarm(&self.connection, alarm, &settings);
        created.map_err(broken)?.check().map_err(broken)?;
        Ok(alarm)
    }

    fn can_turn_off(&self) -> bool {
        let capable = dpms::capable(&self.connection);
        capable.is_ok_and(|answer| answer.reply().is_ok_and(|reply| reply.capable))
    }

    fn announces_power(&self) -> bool {
        let select = dpms::select_input(&self.connection, dpms::EventMask::INFO_NOTIFY);
        select.is_ok_and(|request| request.check().is_ok())
    }

    fn power(&self) -> io::Result<Power> {
        let info = dpms::info(&self.connection).map_err(broken)?;
        let info = info.reply().map_err(broken)?;
        Ok(Power {
            on: !info.state || info.power_level == DPMSMode::ON,
            saves_power: info.state,
        })
    }

    fn force(&self, level: DPMSMode) -> io::Result<()> {
        let force = dpms::force_level(&self.connection, level);
        force.map_err(broken)?.check().map_err(broken)
    }

    fn force_off(&self) -> io::Result<()> {
        self.force(DPMSMode::OFF)?;
        let deadline = Instant::now() + ANSWER_TIME;
        while self.power()?.on {
            if Instant::now() >= deadline {
                return Err(io::ErrorKind::TimedOut.into());
            }
            sleep(PAUSE);
        }
        Ok(())
    }

    fn set_timeouts(&self, (standby, suspend, off): Timeouts) -> io::Result<()> {
        let set = dpms::set_timeouts(&self.connection, standby, suspend, off);
        set.map_err(broken)?.check().map_err(broken)
    }

    fn pause_timeouts(&self) -> io::Result<Timeouts> {
        let now = dpms::get_timeouts(&self.connection).map_err(broken)?;
        let now = now.reply().map_err(broken)?;
        self.set_timeouts((0, 0, 0))?;
        let enable = dpms::enable(&self.connection).map_err(broken)?;
        enable.check().map_err(broken)?;
        Ok((now.standby_timeout, now.suspend_timeout, now.off_timeout))
    }

    fn stop_saving_power(&self, timeouts: Timeouts) -> io::Result<()> {
        self.force(DPMSMode::ON)?;
        self.set_timeouts(timeouts)?;
        let disable = dpms::disable(&self.connection).map_err(broken)?;
        disable.check().map_err(broken)
    }

    fn wake(&self, timeouts: Timeouts) -> io::Result<()> {
        self.alarm(STILL / 2, TESTTYPE::NEGATIVE_TRANSITION)?;
        while self.idle_time()? >= STILL / 2 {
            if let Event::SyncAlarmNotify(_) = self.connection.wait_for_event().map_err(broken)? {
                break;
            }
        }
        self.stop_saving_power(timeouts)
    }
}

struct Watching {
    server: Arc<Server>,
    alarms: Vec<(sync::Alarm, u32, bool)>,
    seen: Seen,
    asks_for_power: bool,
}

impl Watching {
    fn open(server: Server, wanted: &Wanted) -> io::Result<Self> {
        let mut alarms = Vec::new();
        let mut seen = Seen::default();
        let mut asks_for_power = false;
        for seconds in &wanted.idle {
            let limit = Duration::from_secs((*seconds).into());
            for (test, idle) in [
                (TESTTYPE::POSITIVE_TRANSITION, true),
                (TESTTYPE::NEGATIVE_TRANSITION, false),
            ] {
                alarms.push((server.alarm(limit, test)?, *seconds, idle));
            }
            seen.idle.insert(*seconds, server.idle_time()? >= limit);
        }
        if wanted.displays {
            asks_for_power = !server.announces_power();
            seen.displays_on = Some(server.power()?.on);
        }
        Ok(Self {
            server: Arc::new(server),
            alarms,
            seen,
            asks_for_power,
        })
    }

    fn handle(&mut self, event: &Event) {
        match event {
            Event::SyncAlarmNotify(notice) => {
                let known = |(alarm, _, _): &&(u32, u32, bool)| *alarm == notice.alarm;
                if let Some((_, seconds, idle)) = self.alarms.iter().find(known) {
                    self.seen.idle.insert(*seconds, *idle);
                }
            }
            Event::DpmsInfoNotify(notice) => {
                let on = !notice.state || notice.power_level == DPMSMode::ON;
                self.seen.displays_on = Some(on);
            }
            _ => {}
        }
    }
}

impl Watched for Watching {
    fn seen(&self) -> &Seen {
        &self.seen
    }

    fn next_change(&mut self) -> io::Result<()> {
        let before = self.seen.clone();
        let server = Arc::clone(&self.server);
        loop {
            if self.asks_for_power {
                self.seen.displays_on = Some(server.power()?.on);
            }
            while let Some(event) = server.connection.poll_for_event().map_err(broken)? {
                self.handle(&event);
            }
            if self.seen != before {
                return Ok(());
            }
            let limit = self.asks_for_power.then_some(ASK_AGAIN);
            wait_for_input(server.connection.stream(), limit)?;
        }
    }

    fn end(&self) -> End {
        let server = Arc::clone(&self.server);
        Box::new(move || {
            let _ = shutdown(server.connection.stream(), Shutdown::Both);
        })
    }
}
