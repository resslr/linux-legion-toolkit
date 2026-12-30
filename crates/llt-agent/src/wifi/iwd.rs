use std::collections::BTreeSet;

use futures_util::{Stream, StreamExt, stream::select_all};
use zbus::{
    Connection, MatchRule, MessageStream, OwnedObjectPath, fdo::ObjectManagerProxy, message,
};

pub const SERVICE: &str = "net.connman.iwd";
const STATION: &str = "net.connman.iwd.Station";
const NETWORK: &str = "net.connman.iwd.Network";
const CONNECTED: [&str; 2] = ["connected", "roaming"];

pub async fn changes(system: &Connection) -> zbus::Result<impl Stream<Item = ()> + use<>> {
    let signal = || MatchRule::builder().msg_type(message::Type::Signal);
    let stations = signal()
        .sender(SERVICE)
        .interface("org.freedesktop.DBus.Properties")
        .member("PropertiesChanged")
        .arg(0, STATION)
        .build()?;
    let objects = signal()
        .sender(SERVICE)
        .interface("org.freedesktop.DBus.ObjectManager")
        .build()?;
    let owners = signal()
        .sender("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .arg(0, SERVICE)
        .build()?;
    let mut changes = Vec::new();
    for rule in [stations, objects, owners] {
        let signals = MessageStream::for_match_rule(rule, system, None).await?;
        changes.push(signals.map(|_| ()).boxed());
    }
    Ok(select_all(changes))
}

pub async fn networks(system: &Connection) -> zbus::Result<Option<BTreeSet<String>>> {
    let objects = ObjectManagerProxy::builder(system)
        .destination(SERVICE)
        .path("/")
        .build()
        .await?
        .get_managed_objects()
        .await?;
    let mut found = None;
    for interfaces in objects.values() {
        let Some(station) = interfaces.get(STATION) else {
            continue;
        };
        let names: &mut BTreeSet<_> = found.get_or_insert_default();
        let state = station.get("State").map(|state| <&str>::try_from(&**state));
        if !matches!(state, Some(Ok(state)) if CONNECTED.contains(&state)) {
            continue;
        }
        let network = station.get("ConnectedNetwork");
        let network = network.and_then(|path| OwnedObjectPath::try_from(path.clone()).ok());
        let name = network
            .and_then(|path| objects.get(&path)?.get(NETWORK)?.get("Name"))
            .and_then(|name| <&str>::try_from(&**name).ok());
        names.extend(name.map(str::to_owned));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;
    use zbus::{fdo::ObjectManager, interface};

    use super::*;
    use crate::{bus_tests::Bus, wifi};

    struct FakeStation {
        state: &'static str,
    }

    #[interface(name = "net.connman.iwd.Station")]
    impl FakeStation {
        #[zbus(property)]
        fn state(&self) -> &str {
            self.state
        }

        #[zbus(property)]
        fn connected_network(&self) -> OwnedObjectPath {
            "/net/connman/iwd/0/4/net".try_into().unwrap()
        }
    }

    struct FakeNetwork;

    #[interface(name = "net.connman.iwd.Network")]
    impl FakeNetwork {
        #[zbus(property)]
        fn name(&self) -> &str {
            "Café"
        }
    }

    #[test]
    fn iwd_tells_the_network_when_there_is_no_network_manager() {
        let folder = TempDir::new().unwrap();
        let bus = Bus::start(&folder);
        zbus::block_on(async {
            let (served, client) = (bus.connect().await, bus.connect().await);
            assert_eq!(wifi::networks(&client).await.unwrap(), None);
            let mut changes = wifi::changes(&client).await.unwrap();
            let server = served.object_server();
            server.at("/", ObjectManager).await.unwrap();
            let station = FakeStation {
                state: "disconnected",
            };
            let (device, network) = ("/net/connman/iwd/0/4", "/net/connman/iwd/0/4/net");
            server.at(device, station).await.unwrap();
            server.at(network, FakeNetwork).await.unwrap();
            served.request_name(SERVICE).await.unwrap();
            changes.next().await.unwrap();
            let none = Some(BTreeSet::new());
            assert_eq!(wifi::networks(&client).await.unwrap(), none);

            let station = server.interface::<_, FakeStation>(device).await.unwrap();
            station.get_mut().await.state = "connected";
            let emitter = station.signal_emitter();
            station.get().await.state_changed(emitter).await.unwrap();
            changes.next().await.unwrap();
            let connected = Some(["Café".to_owned()].into());
            assert_eq!(wifi::networks(&client).await.unwrap(), connected);
        });
    }
}
