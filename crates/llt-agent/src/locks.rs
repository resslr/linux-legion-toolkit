use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
};

use futures_util::{
    StreamExt,
    stream::{BoxStream, once, select_all},
};
use zbus::{Connection, Proxy, fdo::DBusProxy, names::BusName, proxy::CacheProperties};

const LOCKED_HINT: &str = "the login service";
const GNOME_SAVER: &str = "org.gnome.ScreenSaver";
const GNOME_SHELL: &str = "org.gnome.Shell";
const SAVERS: [(&str, &str); 5] = [
    (
        "org.freedesktop.ScreenSaver",
        "/org/freedesktop/ScreenSaver",
    ),
    (GNOME_SAVER, "/org/gnome/ScreenSaver"),
    ("org.cinnamon.ScreenSaver", "/org/cinnamon/ScreenSaver"),
    ("org.mate.ScreenSaver", "/org/mate/ScreenSaver"),
    ("org.xfce.ScreenSaver", "/org/xfce/ScreenSaver"),
];
const LOCKERS: [&str; 9] = [
    "swaylock",
    "hyprlock",
    "waylock",
    "gtklock",
    "i3lock",
    "xsecurelock",
    "slock",
    "physlock",
    "xtrlock",
];

pub fn is_locker(program: &str) -> bool {
    LOCKERS.contains(&program)
}

#[derive(Clone, Default)]
pub struct Locks(Arc<Mutex<BTreeMap<&'static str, bool>>>);

impl Locks {
    pub fn hint(&self, locked: bool) -> bool {
        self.note(LOCKED_HINT, locked)
    }

    fn note(&self, source: &'static str, locked: bool) -> bool {
        let mut signs = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        signs.insert(source, locked);
        signs.values().any(|locked| *locked)
    }
}

struct Saver {
    name: &'static str,
    proxy: Proxy<'static>,
    bus: DBusProxy<'static>,
}

impl Saver {
    async fn is_owned(&self, name: &'static str) -> bool {
        let Ok(name) = BusName::try_from(name) else {
            return false;
        };
        self.bus.name_has_owner(name).await.unwrap_or(false)
    }

    async fn counts(&self) -> bool {
        self.is_owned(self.name).await
            && !(self.name == GNOME_SAVER && self.is_owned(GNOME_SHELL).await)
    }

    async fn is_active(&self, told: Option<bool>) -> bool {
        if !self.counts().await {
            return false;
        }
        match told {
            Some(active) => active,
            None => self.proxy.call("GetActive", &()).await.unwrap_or(false),
        }
    }
}

pub async fn changes(session: &Connection, locks: Locks) -> zbus::Result<BoxStream<'static, bool>> {
    let mut states = Vec::new();
    for (name, path) in SAVERS {
        let bus = DBusProxy::new(session).await?;
        let owners = bus
            .receive_name_owner_changed_with_args(&[(0, name)])
            .await?;
        let proxy: Proxy<'static> = zbus::proxy::Builder::new(session)
            .destination(name)
            .path(path)
            .interface(name)
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        let signals = proxy.receive_signal("ActiveChanged").await?;
        let saver = Arc::new(Saver { name, proxy, bus });
        let told = select_all([
            once(async { None }).boxed(),
            owners.map(|_| None).boxed(),
            signals.map(|s| s.body().deserialize().ok()).boxed(),
        ]);
        let locks = locks.clone();
        states.push(
            told.then(move |told| {
                let (saver, locks) = (Arc::clone(&saver), locks.clone());
                async move { locks.note(saver.name, saver.is_active(told).await) }
            })
            .boxed(),
        );
    }
    Ok(select_all(states).boxed())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use tempfile::TempDir;
    use zbus::{interface, object_server::SignalEmitter};

    use super::*;
    use crate::bus_tests::Bus;

    const MATE: &str = "/org/mate/ScreenSaver";

    #[derive(Clone, Default)]
    struct FakeSaver(Arc<AtomicBool>);

    macro_rules! fake {
        ($kind:ident, $name:literal) => {
            struct $kind(FakeSaver);

            #[interface(name = $name)]
            impl $kind {
                fn get_active(&self) -> bool {
                    self.0.0.load(Ordering::Relaxed)
                }

                #[zbus(signal)]
                async fn active_changed(
                    emitter: &SignalEmitter<'_>,
                    active: bool,
                ) -> zbus::Result<()>;
            }
        };
    }

    fake!(MateSaver, "org.mate.ScreenSaver");
    fake!(GnomeSaver, "org.gnome.ScreenSaver");

    #[test]
    fn the_savers_of_the_desktops_tell_when_the_screen_is_locked() {
        let folder = TempDir::new().unwrap();
        let bus = Bus::start(&folder);
        zbus::block_on(async {
            let (served, client) = (bus.connect().await, bus.connect().await);
            let (mate, gnome) = (FakeSaver::default(), FakeSaver::default());
            let server = served.object_server();
            server.at(MATE, MateSaver(mate.clone())).await.unwrap();
            let shield = GnomeSaver(gnome.clone());
            server.at("/org/gnome/ScreenSaver", shield).await.unwrap();
            gnome.0.store(true, Ordering::Relaxed);
            for name in [GNOME_SHELL, GNOME_SAVER] {
                served.request_name(name).await.unwrap();
            }
            let locks = Locks::default();
            let mut states = changes(&client, locks.clone()).await.unwrap();
            for _ in SAVERS {
                assert_eq!(states.next().await, Some(false));
            }
            served.request_name("org.mate.ScreenSaver").await.unwrap();
            assert_eq!(states.next().await, Some(false));
            for active in [true, false] {
                mate.0.store(active, Ordering::Relaxed);
                let emitter = SignalEmitter::new(&served, MATE).unwrap();
                MateSaver::active_changed(&emitter, active).await.unwrap();
                assert_eq!(states.next().await, Some(active));
            }
            assert!(locks.hint(true));
            served.release_name(GNOME_SHELL).await.unwrap();
            served.release_name(GNOME_SAVER).await.unwrap();
            assert_eq!(states.next().await, Some(true));
            assert!(!locks.hint(false));
            served.request_name(GNOME_SAVER).await.unwrap();
            assert_eq!(states.next().await, Some(true));
            gnome.0.store(false, Ordering::Relaxed);
            let emitter = SignalEmitter::new(&served, "/org/gnome/ScreenSaver").unwrap();
            GnomeSaver::active_changed(&emitter, false).await.unwrap();
            assert_eq!(states.next().await, Some(false));
        });
    }
}
