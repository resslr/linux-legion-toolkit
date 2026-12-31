use std::{
    sync::{Arc, atomic::Ordering, mpsc::Sender},
    thread,
};

use futures_util::{
    StreamExt,
    future::ready,
    stream::{BoxStream, select_all},
};
use llt_core::special_keys;
use rustix::{
    fd::OwnedFd,
    io::Errno,
    net::{
        AddressFamily, RecvFlags, SocketFlags, SocketType, bind,
        netlink::{KOBJECT_UEVENT, SocketAddrNetlink},
        recv, socket_with,
    },
};
use zbus::{
    Connection, OwnedObjectPath,
    fdo::DBusProxy,
    names::BusName,
    proxy::{CacheProperties, PropertyStream},
};

use crate::{
    engine::Message,
    host::{Laptop, LoginProxy, ToolkitProxy},
    locks::{self, Locks},
    wifi,
};

const KERNEL_EVENTS: u32 = 1;
const EVENT_SIZE: usize = 8 * 1024;
const GAMEMODE: &str = "com.feralinteractive.GameMode";

#[zbus::proxy(
    interface = "org.freedesktop.login1.User",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1/user/self"
)]
trait User {
    #[zbus(property)]
    fn display(&self) -> zbus::Result<(String, OwnedObjectPath)>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1"
)]
trait Session {
    #[zbus(property)]
    fn locked_hint(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn active(&self) -> zbus::Result<bool>;
}

#[zbus::proxy(
    interface = "com.feralinteractive.GameMode",
    default_service = "com.feralinteractive.GameMode",
    default_path = "/com/feralinteractive/GameMode"
)]
trait GameMode {
    #[zbus(property)]
    fn client_count(&self) -> zbus::Result<i32>;
    #[zbus(signal)]
    fn game_registered(&self, pid: i32, path: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    fn game_unregistered(&self, pid: i32, path: &str) -> zbus::Result<()>;
}

pub struct Watch {
    laptop: Arc<Laptop>,
    pub messages: Sender<Message>,
    streams: Vec<BoxStream<'static, Message>>,
    locks: Locks,
}

impl Watch {
    pub async fn start(laptop: Arc<Laptop>, messages: Sender<Message>) -> Self {
        let mut watch = Self {
            laptop,
            messages,
            streams: Vec::new(),
            locks: Locks::default(),
        };
        if let Err(e) = watch.power_mode().await {
            eprintln!("not watching the power mode: {e}");
        }
        if let Err(e) = watch.login().await {
            eprintln!("not watching sleep and the lid: {e}");
        }
        if let Err(e) = watch.session().await {
            eprintln!("not watching the screen lock: {e}");
        }
        if let Err(e) = watch.screen_savers().await {
            eprintln!("not watching the screen savers: {e}");
        }
        if let Err(e) = watch.games().await {
            eprintln!("not watching GameMode: {e}");
        }
        if let Err(e) = watch.wifi().await {
            eprintln!("not watching Wi-Fi: {e}");
        }
        watch
    }

    fn tell(&self, message: Message) {
        let _ = self.messages.send(message);
    }

    fn follow(
        &mut self,
        changes: PropertyStream<'static, bool>,
        tell: impl Fn(bool) -> Option<Message> + Send + 'static,
    ) {
        let values = changes.filter_map(|change| async move { change.get().await.ok() });
        self.streams
            .push(values.filter_map(move |value| ready(tell(value))).boxed());
    }

    async fn power_mode(&mut self) -> zbus::Result<()> {
        let service = ToolkitProxy::new(&self.laptop.toolkit).await?;
        let changes = service.receive_power_mode_changed().await?;
        self.streams
            .push(changes.map(|_| Message::HardwareChanged).boxed());
        let presets = service.receive_preset_changed().await?.map(|signal| {
            let name = signal.args().ok()?.name.to_owned();
            Some(Message::PresetChanged(name))
        });
        self.streams.push(presets.filter_map(ready).boxed());
        let laptop = Arc::clone(&self.laptop);
        let keys = service
            .receive_special_key_pressed()
            .await?
            .map(move |signal| {
                let key = special_keys::with_id(signal.args().ok()?.key)?;
                laptop.check_foreground().ok()?;
                Some(Message::KeyPressed(key.id))
            });
        self.streams.push(keys.filter_map(ready).boxed());
        Ok(())
    }

    async fn login(&mut self) -> zbus::Result<()> {
        let login = LoginProxy::new(&self.laptop.system).await?;
        let macros = self.laptop.macros.clone();
        let sleep = login.receive_prepare_for_sleep().await?.map(move |signal| {
            let start = signal.args().ok()?.start;
            macros.set_asleep(start);
            Some(if start {
                Message::Sleep
            } else {
                Message::Resume
            })
        });
        self.streams.push(sleep.filter_map(ready).boxed());
        let lid = |closed| Message::saw(move |world| world.lid_closed = Some(closed));
        self.tell(lid(login.lid_closed().await?));
        let changes = login.receive_lid_closed_changed().await;
        self.follow(changes, move |closed| Some(lid(closed)));
        Ok(())
    }

    fn lock(&self) -> impl Fn(bool) -> Message + Send + use<> {
        let macros = self.laptop.macros.clone();
        move |locked| {
            macros.set_locked(locked);
            Message::saw(move |world| world.locked = Some(locked))
        }
    }

    async fn screen_savers(&mut self) -> zbus::Result<()> {
        let changes = locks::changes(&self.laptop.session, self.locks.clone()).await?;
        self.streams.push(changes.map(self.lock()).boxed());
        Ok(())
    }

    async fn session(&mut self) -> zbus::Result<()> {
        let (_, path) = login(&self.laptop.system).await?;
        let session = SessionProxy::builder(&self.laptop.system)
            .path(path)
            .build()
            .await?;
        let (locks, tell) = (self.locks.clone(), self.lock());
        let lock = move |locked| tell(locks.hint(locked));
        self.tell(lock(session.locked_hint().await?));
        let changes = session.receive_locked_hint_changed().await;
        self.follow(changes, move |locked| Some(lock(locked)));

        let laptop = Arc::clone(&self.laptop);
        let set_foreground = move |active| {
            laptop.in_foreground.store(active, Ordering::Relaxed);
            laptop.macros.set_foreground(active);
        };
        set_foreground(session.active().await?);
        let changes = session.receive_active_changed().await;
        self.follow(changes, move |active| {
            set_foreground(active);
            None
        });
        Ok(())
    }

    async fn games(&mut self) -> zbus::Result<()> {
        let session = self.laptop.session.clone();
        let bus = DBusProxy::new(&session).await?;
        let gamemode = game_mode(&session).await?;
        let owners = bus
            .receive_name_owner_changed_with_args(&[(0, GAMEMODE)])
            .await?;
        let registered = gamemode.receive_game_registered().await?;
        let unregistered = gamemode.receive_game_unregistered().await?;
        let changes = select_all([
            owners.map(|_| ()).boxed(),
            registered.map(|_| ()).boxed(),
            unregistered.map(|_| ()).boxed(),
        ]);
        let game = |on| Message::saw(move |world| world.gamemode = Some(on));
        self.tell(game(playing(&session).await?));
        let known = changes.filter_map(move |()| {
            let session = session.clone();
            async move { playing(&session).await.ok().map(game) }
        });
        self.streams.push(known.boxed());
        Ok(())
    }

    async fn wifi(&mut self) -> zbus::Result<()> {
        let system = self.laptop.system.clone();
        let changes = wifi::changes(&system).await?;
        let seen = |networks| Message::saw(move |world| world.wifi = networks);
        self.tell(seen(wifi::networks(&system).await?));
        let known = changes.filter_map(move |()| {
            let system = system.clone();
            async move { wifi::networks(&system).await.ok().map(seen) }
        });
        self.streams.push(known.boxed());
        Ok(())
    }

    pub async fn forward(self) {
        let mut messages = select_all(self.streams);
        while let Some(message) = messages.next().await {
            if self.messages.send(message).is_err() {
                return;
            }
        }
    }
}

async fn login(system: &Connection) -> zbus::Result<(String, OwnedObjectPath)> {
    let user = UserProxy::builder(system)
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    user.display().await
}

pub async fn login_session(system: &Connection) -> zbus::Result<String> {
    login(system).await.map(|(id, _)| id)
}

async fn game_mode(session: &Connection) -> zbus::Result<GameModeProxy<'static>> {
    GameModeProxy::builder(session)
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

async fn playing(session: &Connection) -> zbus::Result<bool> {
    let bus = DBusProxy::new(session).await?;
    if !bus.name_has_owner(BusName::try_from(GAMEMODE)?).await? {
        return Ok(false);
    }
    Ok(game_mode(session).await?.client_count().await? > 0)
}

pub fn devices(messages: Sender<Message>, announce_usb: impl Fn() + Send + 'static) {
    let socket = match kernel_events() {
        Ok(socket) => socket,
        Err(e) => {
            eprintln!("not watching the charger, displays and USB: {e}");
            return;
        }
    };
    thread::spawn(move || {
        let mut buffer = [0; EVENT_SIZE];
        loop {
            let changes = match recv(&socket, &mut buffer[..], RecvFlags::empty()) {
                Ok((length, _)) => changes(&buffer[..length.min(EVENT_SIZE)]),
                Err(Errno::INTR) => vec![],
                Err(Errno::NOBUFS) => vec![Message::HardwareChanged, Message::DevicesChanged],
                Err(e) => {
                    eprintln!("no longer watching the charger, displays and USB: {e}");
                    return;
                }
            };
            for change in changes {
                if matches!(change, Message::DevicesChanged) {
                    announce_usb();
                }
                if messages.send(change).is_err() {
                    return;
                }
            }
        }
    });
}

fn kernel_events() -> rustix::io::Result<OwnedFd> {
    let socket = socket_with(
        AddressFamily::NETLINK,
        SocketType::DGRAM,
        SocketFlags::CLOEXEC,
        Some(KOBJECT_UEVENT),
    )?;
    bind(&socket, &SocketAddrNetlink::new(0, KERNEL_EVENTS))?;
    Ok(socket)
}

fn changes(event: &[u8]) -> Vec<Message> {
    event
        .split(|byte| *byte == 0)
        .filter_map(|line| match line {
            b"SUBSYSTEM=power_supply" | b"SUBSYSTEM=drm" => Some(Message::HardwareChanged),
            b"DEVTYPE=usb_device" => Some(Message::DevicesChanged),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_power_display_and_usb_events_matter() {
        let hardware = |event: &[u8]| matches!(changes(event)[..], [Message::HardwareChanged]);
        assert!(hardware(
            b"change@/devices/x\0ACTION=change\0SUBSYSTEM=power_supply\0SEQNUM=1\0"
        ));
        assert!(hardware(b"change@/devices/y\0SUBSYSTEM=drm\0HOTPLUG=1\0"));
        assert!(matches!(
            changes(b"add@/devices/z\0SUBSYSTEM=usb\0DEVTYPE=usb_device\0")[..],
            [Message::DevicesChanged]
        ));
        assert!(changes(b"add@/devices/z\0SUBSYSTEM=usb\0DEVTYPE=usb_interface\0").is_empty());
        assert!(changes(b"").is_empty());
    }

    #[test]
    fn kernel_events_need_no_special_rights() {
        assert!(kernel_events().is_ok());
    }
}
