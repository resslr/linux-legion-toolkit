use std::{
    collections::{BTreeSet, HashMap},
    io,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    thread::{self, sleep},
    time::{Duration, Instant},
};

use futures_util::{StreamExt, future::AbortHandle, future::abortable, stream::select_all};
use serde::{Deserialize, Serialize};
use zbus::{
    Connection, OwnedVariant, Proxy, Type, Variant, fdo::DBusProxy, names::BusName,
    proxy::CacheProperties,
};

use crate::{
    desktop::explain,
    screens::{Area, Change, Display, Hdr, IS_OFF, Mode, Screen, Size, is_built_in, make_room},
    watching::{End, IN_USE, NOT_OFF, STILL, Seen, WAIT_FOR_STILLNESS, Wanted, Watched},
};

const NAME: &str = "The desktop";
const TEMPORARY: u32 = 1;
const POWER_ON: i32 = 0;
const POWER_OFF: i32 = 3;
const PAUSE: Duration = Duration::from_millis(100);
const ANSWER_TIME: Duration = Duration::from_secs(3);
const LONGEST_WAIT: Duration = Duration::from_secs(60 * 60);
const HDR_COLORS: u32 = 1;

struct Family {
    displays: &'static str,
    displays_path: &'static str,
    idle: &'static str,
    idle_path: &'static str,
}

const FAMILIES: [Family; 2] = [
    Family {
        displays: "org.gnome.Mutter.DisplayConfig",
        displays_path: "/org/gnome/Mutter/DisplayConfig",
        idle: "org.gnome.Mutter.IdleMonitor",
        idle_path: "/org/gnome/Mutter/IdleMonitor/Core",
    },
    Family {
        displays: "org.cinnamon.Muffin.DisplayConfig",
        displays_path: "/org/cinnamon/Muffin/DisplayConfig",
        idle: "org.cinnamon.Muffin.IdleMonitor",
        idle_path: "/org/cinnamon/Muffin/IdleMonitor/Core",
    },
];

type Properties = HashMap<String, OwnedVariant>;
type Settings = HashMap<&'static str, OwnedVariant>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
struct MonitorName {
    connector: String,
    vendor: String,
    product: String,
    serial: String,
}

#[derive(Debug, Serialize, Deserialize, Type)]
struct MonitorMode {
    id: String,
    width: i32,
    height: i32,
    hertz: f64,
    preferred_scale: f64,
    scales: Vec<f64>,
    properties: Properties,
}

#[derive(Debug, Serialize, Deserialize, Type)]
struct Monitor {
    name: MonitorName,
    modes: Vec<MonitorMode>,
    properties: Properties,
}

#[derive(Debug, Serialize, Deserialize, Type)]
struct Place {
    x: i32,
    y: i32,
    scale: f64,
    transform: u32,
    primary: bool,
    monitors: Vec<MonitorName>,
    properties: Properties,
}

#[derive(Debug, Serialize, Deserialize, Type)]
struct State {
    serial: u32,
    monitors: Vec<Monitor>,
    places: Vec<Place>,
    properties: Properties,
}

type WantedMonitor = (String, String, Settings);
type WantedPlace = (i32, i32, f64, u32, bool, Vec<WantedMonitor>);

fn flag(properties: &Properties, name: &str) -> bool {
    properties
        .get(name)
        .is_some_and(|value| bool::try_from(value).unwrap_or(false))
}

fn number(properties: &Properties, name: &str) -> Option<u32> {
    u32::try_from(properties.get(name)?).ok()
}

impl MonitorMode {
    fn size(&self) -> Size {
        let length = |pixels: i32| u32::try_from(pixels).unwrap_or_default();
        Size {
            width: length(self.width),
            height: length(self.height),
        }
    }

    fn describe(&self) -> Mode {
        let kind = self.properties.get("refresh-rate-mode");
        Mode {
            id: self.id.clone(),
            size: self.size(),
            hertz: self.hertz,
            scales: Some(self.scales.clone()),
            variable: kind
                .is_some_and(|kind| <&str>::try_from(kind).is_ok_and(|kind| kind == "variable")),
        }
    }
}

impl Monitor {
    fn is_built_in(&self) -> bool {
        flag(&self.properties, "is-builtin") || is_built_in(&self.name.connector)
    }

    fn current(&self) -> Option<usize> {
        let mut modes = self.modes.iter();
        modes.position(|mode| flag(&mode.properties, "is-current"))
    }

    fn hdr(&self) -> Hdr {
        let Some(modes) = self.properties.get("supported-color-modes") else {
            return Hdr::Unknown;
        };
        let modes = modes.try_clone().map(Vec::<u32>::try_from);
        if !matches!(modes, Ok(Ok(modes)) if modes.contains(&HDR_COLORS)) {
            return Hdr::Missing;
        }
        Hdr::Is(number(&self.properties, "color-mode") == Some(HDR_COLORS))
    }

    fn kept_settings(&self) -> Settings {
        let mut kept = Settings::new();
        for (now, setting) in [
            ("color-mode", "color-mode"),
            ("rgb-range", "rgb-range"),
            ("is-underscanning", "underscanning"),
        ] {
            if let Some(Ok(value)) = self.properties.get(now).map(OwnedVariant::try_clone) {
                kept.insert(setting, value);
            }
        }
        kept
    }
}

impl State {
    fn built_in(&self) -> Result<&Monitor, String> {
        let mut monitors = self.monitors.iter();
        monitors
            .find(|monitor| monitor.is_built_in() && monitor.current().is_some())
            .filter(|monitor| self.place_of(monitor).is_some())
            .ok_or_else(|| IS_OFF.to_owned())
    }

    fn place_of(&self, monitor: &Monitor) -> Option<usize> {
        let mut places = self.places.iter();
        places.position(|place| place.monitors.contains(&monitor.name))
    }

    fn monitor(&self, name: &MonitorName) -> Option<&Monitor> {
        self.monitors.iter().find(|monitor| monitor.name == *name)
    }

    fn area(&self, place: &Place, size: Size, scale: f64) -> Area {
        let in_pixels = number(&self.properties, "layout-mode") == Some(2);
        let scale = if in_pixels { 1.0 } else { scale };
        let turned = place.transform % 2 == 1;
        Area::of((place.x, place.y), size, turned, scale)
    }

    fn wanted(&self, change: &Change) -> Result<Vec<WantedPlace>, String> {
        let built_in = self.built_in()?;
        let changed = self.place_of(built_in).ok_or(IS_OFF)?;
        let mode_of = |monitor: &Monitor| {
            let wanted = (monitor.name == built_in.name)
                .then_some(change.mode.as_ref())
                .flatten();
            let modes = &monitor.modes;
            match wanted {
                Some(id) => modes.iter().position(|mode| mode.id == *id),
                None => monitor.current(),
            }
        };
        let gone = "The displays changed at the same moment. Try again.";
        let mode = &built_in.modes[mode_of(built_in).ok_or(gone)?];
        let mut areas = Vec::new();
        for place in &self.places {
            let first = place.monitors.first().and_then(|name| self.monitor(name));
            let size = first.and_then(|monitor| Some(monitor.modes[monitor.current()?].size()));
            areas.push(self.area(place, size.ok_or(gone)?, place.scale));
        }
        let scale = change.scale.unwrap_or(self.places[changed].scale);
        let area = self.area(&self.places[changed], mode.size(), scale);
        make_room(&mut areas, changed, area);

        let mut wanted = Vec::new();
        for (index, (place, area)) in self.places.iter().zip(areas).enumerate() {
            let mut monitors = Vec::new();
            for name in &place.monitors {
                let monitor = self.monitor(name).ok_or(gone)?;
                let mode = mode_of(monitor).ok_or(gone)?;
                let mut settings = monitor.kept_settings();
                if let Some(on) = change.hdr
                    && monitor.name == built_in.name
                {
                    settings.insert("color-mode", u32::from(on).into());
                }
                let mode = monitor.modes[mode].id.clone();
                monitors.push((name.connector.clone(), mode, settings));
            }
            let scale = if index == changed { scale } else { place.scale };
            let (transform, primary) = (place.transform, place.primary);
            wanted.push((area.x, area.y, scale, transform, primary, monitors));
        }
        Ok(wanted)
    }
}

#[derive(Clone)]
pub struct Mutter {
    session: Connection,
    family: &'static Family,
}

impl Mutter {
    pub fn find(session: &Connection) -> Option<Self> {
        let owned = async {
            let bus = DBusProxy::new(session).await.ok()?;
            for family in &FAMILIES {
                let name = BusName::try_from(family.displays).ok()?;
                if bus.name_has_owner(name).await.unwrap_or(false) {
                    return Some(family);
                }
            }
            None
        };
        zbus::block_on(owned).map(|family| Self {
            session: session.clone(),
            family,
        })
    }

    async fn proxy(&self, name: &'static str, path: &'static str) -> zbus::Result<Proxy<'static>> {
        zbus::proxy::Builder::new(&self.session)
            .destination(name)
            .path(path)
            .interface(name)
            .cache_properties(CacheProperties::No)
            .build()
            .await
    }

    async fn displays(&self) -> zbus::Result<Proxy<'static>> {
        self.proxy(self.family.displays, self.family.displays_path)
            .await
    }

    async fn idle(&self) -> zbus::Result<Proxy<'static>> {
        self.proxy(self.family.idle, self.family.idle_path).await
    }

    async fn state(&self) -> zbus::Result<State> {
        self.displays().await?.call("GetCurrentState", &()).await
    }

    async fn power(&self) -> zbus::Result<i32> {
        self.displays().await?.get_property("PowerSaveMode").await
    }

    async fn set_power(&self, mode: i32) -> zbus::Result<()> {
        let displays = self.displays().await?;
        displays.set_property("PowerSaveMode", mode).await?;
        Ok(())
    }

    async fn idle_time(&self) -> zbus::Result<Duration> {
        let milliseconds: u64 = self.idle().await?.call("GetIdletime", &()).await?;
        Ok(Duration::from_millis(milliseconds))
    }

    fn ask<T>(&self, question: impl Future<Output = zbus::Result<T>>) -> Result<T, String> {
        zbus::block_on(question).map_err(|e| explain(e, NAME))
    }

    pub fn tells_idle_time(&self) -> bool {
        zbus::block_on(self.idle_time()).is_ok()
    }

    pub fn tells_power(&self) -> bool {
        zbus::block_on(self.power()).is_ok_and(|mode| mode >= POWER_ON)
    }

    pub fn hdr(&self) -> Option<bool> {
        let state = zbus::block_on(self.state()).ok()?;
        let known: Vec<_> = state.monitors.iter().map(Monitor::hdr).collect();
        if known.iter().all(|hdr| *hdr == Hdr::Unknown) {
            return None;
        }
        Some(known.iter().any(|hdr| matches!(hdr, Hdr::Is(_))))
    }

    fn reaches_power(&self, off: bool) -> Result<bool, String> {
        let deadline = Instant::now() + ANSWER_TIME;
        loop {
            if (self.ask(self.power())? != POWER_ON) == off {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            sleep(PAUSE);
        }
    }

    pub fn turn_off(&self) -> Result<(), String> {
        if self.ask(self.power())? != POWER_ON {
            return Ok(());
        }
        let deadline = Instant::now() + WAIT_FOR_STILLNESS;
        while self.ask(self.idle_time())? < STILL {
            if Instant::now() >= deadline {
                return Err(IN_USE.into());
            }
            sleep(PAUSE);
        }
        self.ask(self.set_power(POWER_OFF))?;
        if !self.reaches_power(true)? {
            return Err(NOT_OFF.into());
        }
        let mutter = self.clone();
        thread::spawn(move || {
            if let Err(e) = mutter.wake() {
                eprintln!("the displays were not turned on again: {e}");
            }
        });
        Ok(())
    }

    fn wake(&self) -> io::Result<()> {
        let wanted = Wanted {
            idle: [0].into(),
            displays: true,
            hdr: false,
        };
        let mut watching = Watching::open(self.clone(), wanted)?;
        while watching.seen.displays_on == Some(false) && !watching.is_back {
            watching.look_again()?;
        }
        if zbus::block_on(self.power()).map_err(io::Error::other)? != POWER_ON {
            zbus::block_on(self.set_power(POWER_ON)).map_err(io::Error::other)?;
        }
        Ok(())
    }
}

impl Display for Mutter {
    fn read(&self) -> Result<Screen, String> {
        let state = self.ask(self.state())?;
        let built_in = state.built_in()?;
        let place = state.place_of(built_in).ok_or(IS_OFF)?;
        Ok(Screen {
            modes: built_in.modes.iter().map(MonitorMode::describe).collect(),
            current: built_in.current(),
            scale: Some(state.places[place].scale),
            hdr: built_in.hdr(),
        })
    }

    fn change(&self, change: &Change) -> Result<(), String> {
        let state = self.ask(self.state())?;
        let wanted = state.wanted(change)?;
        let mut properties = HashMap::new();
        if flag(&state.properties, "supports-changing-layout-mode")
            && let Some(layout) = number(&state.properties, "layout-mode")
        {
            properties.insert("layout-mode", Variant::from(layout));
        }
        self.ask(async {
            let displays = self.displays().await?;
            let request = (state.serial, TEMPORARY, wanted, properties);
            displays.call("ApplyMonitorsConfig", &request).await
        })
    }
}

enum News {
    Active,
    Changed,
    Stop,
}

struct Watching {
    mutter: Mutter,
    wanted: Wanted,
    seen: Seen,
    news: Receiver<News>,
    sender: Sender<News>,
    listener: AbortHandle,
    waits_for_input: bool,
    is_back: bool,
    next_look: Duration,
}

impl Drop for Watching {
    fn drop(&mut self) {
        self.listener.abort();
    }
}

impl Watching {
    fn open(mutter: Mutter, wanted: Wanted) -> io::Result<Self> {
        let (sender, news) = channel();
        let listener = mutter.listen(sender.clone()).map_err(io::Error::other)?;
        let mut watching = Self {
            mutter,
            wanted,
            seen: Seen::default(),
            news,
            sender,
            listener,
            waits_for_input: false,
            is_back: false,
            next_look: LONGEST_WAIT,
        };
        watching.look().map_err(io::Error::other)?;
        Ok(watching)
    }

    fn look(&mut self) -> zbus::Result<()> {
        let mut seen = Seen::default();
        if self.wanted.displays {
            seen.displays_on = Some(zbus::block_on(self.mutter.power())? == POWER_ON);
        }
        if self.wanted.hdr {
            let state = zbus::block_on(self.mutter.state())?;
            let on = |monitor: &Monitor| {
                monitor.hdr() == Hdr::Is(true) && state.place_of(monitor).is_some()
            };
            seen.hdr = Some(state.monitors.iter().any(on));
        }
        self.next_look = LONGEST_WAIT;
        if !self.wanted.idle.is_empty() {
            let idle_time = zbus::block_on(self.mutter.idle_time())?;
            for seconds in &self.wanted.idle {
                let limit = Duration::from_secs((*seconds).into());
                seen.idle.insert(*seconds, idle_time >= limit);
                if idle_time < limit {
                    self.next_look = self.next_look.min(limit - idle_time);
                }
            }
            if seen.idle.values().any(|idle| *idle) && !self.waits_for_input {
                zbus::block_on(async {
                    let idle = self.mutter.idle().await?;
                    idle.call::<_, _, u32>("AddUserActiveWatch", &()).await
                })?;
                self.waits_for_input = true;
            }
        }
        self.seen = seen;
        Ok(())
    }

    fn look_again(&mut self) -> io::Result<()> {
        match self.news.recv_timeout(self.next_look) {
            Ok(News::Active) => {
                self.waits_for_input = false;
                self.is_back = true;
            }
            Ok(News::Changed) | Err(RecvTimeoutError::Timeout) => {}
            Ok(News::Stop) | Err(RecvTimeoutError::Disconnected) => {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
        self.look().map_err(io::Error::other)
    }
}

impl Mutter {
    pub fn watch(self, wanted: Wanted) -> io::Result<impl Watched> {
        Watching::open(self, wanted)
    }

    fn listen(&self, news: Sender<News>) -> zbus::Result<AbortHandle> {
        let signals = zbus::block_on(async {
            let displays = self.displays().await?;
            let idle = self.idle().await?;
            let bus = DBusProxy::new(&self.session).await?;
            let owners = bus
                .receive_name_owner_changed_with_args(&[(0, self.family.displays)])
                .await?;
            let power = zbus::fdo::PropertiesProxy::builder(&self.session)
                .destination(self.family.displays)
                .path(self.family.displays_path)
                .build()
                .await?;
            zbus::Result::Ok(select_all([
                idle.receive_signal("WatchFired")
                    .await?
                    .map(|_| News::Active)
                    .boxed(),
                displays
                    .receive_signal("MonitorsChanged")
                    .await?
                    .map(|_| News::Changed)
                    .boxed(),
                power
                    .receive_properties_changed()
                    .await?
                    .map(|_| News::Changed)
                    .boxed(),
                owners.map(|_| News::Stop).boxed(),
            ]))
        })?;
        let (forward, listener) = abortable(async move {
            let mut signals = signals;
            while let Some(change) = signals.next().await {
                if news.send(change).is_err() {
                    return;
                }
            }
            let _ = news.send(News::Stop);
        });
        thread::spawn(move || zbus::block_on(forward));
        Ok(listener)
    }
}

impl Watched for Watching {
    fn seen(&self) -> &Seen {
        &self.seen
    }

    fn next_change(&mut self) -> io::Result<()> {
        let before = self.seen.clone();
        while self.seen == before {
            self.look_again()?;
        }
        Ok(())
    }

    fn end(&self) -> End {
        let sender = self.sender.clone();
        Box::new(move || {
            let _ = sender.send(News::Stop);
        })
    }

    fn still_idle(&self) -> BTreeSet<u32> {
        BTreeSet::new()
    }
}

#[cfg(test)]
mod tests;
