mod iwd;

use std::collections::BTreeSet;

use futures_util::{Stream, StreamExt, stream::select};
use zbus::{
    Connection, MatchRule, MessageStream, OwnedObjectPath, fdo::DBusProxy, message, names::BusName,
    proxy::CacheProperties,
};

const SERVICE: &str = "org.freedesktop.NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIFI: u32 = 2;
const CONNECTED: u32 = 100;
const ATTEMPTS: usize = 3;

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager"
)]
trait Manager {
    #[zbus(property)]
    fn devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Device",
    default_service = "org.freedesktop.NetworkManager"
)]
trait Device {
    #[zbus(property)]
    fn device_type(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn state(&self) -> zbus::Result<u32>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Device.Wireless",
    default_service = "org.freedesktop.NetworkManager"
)]
trait Wireless {
    #[zbus(property)]
    fn active_access_point(&self) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.AccessPoint",
    default_service = "org.freedesktop.NetworkManager"
)]
trait AccessPoint {
    #[zbus(property)]
    fn ssid(&self) -> zbus::Result<Vec<u8>>;
}

async fn changes_of_network_manager(
    system: &Connection,
) -> zbus::Result<impl Stream<Item = ()> + use<>> {
    let rule = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .sender(SERVICE)
        .interface(DEVICE)
        .member("StateChanged")
        .build()?;
    let signals = MessageStream::for_match_rule(rule, system, None).await?;
    Ok(signals.filter_map(|signal| async move {
        let (new, old, _): (u32, u32, u32) = signal.ok()?.body().deserialize().ok()?;
        (new == CONNECTED || old == CONNECTED).then_some(())
    }))
}

pub async fn changes(system: &Connection) -> zbus::Result<impl Stream<Item = ()> + use<>> {
    Ok(select(
        changes_of_network_manager(system).await?.boxed(),
        iwd::changes(system).await?.boxed(),
    ))
}

pub async fn networks(system: &Connection) -> zbus::Result<Option<BTreeSet<String>>> {
    let bus = DBusProxy::new(system).await?;
    if bus.name_has_owner(BusName::try_from(SERVICE)?).await? {
        return networks_of_network_manager(system).await;
    }
    if bus.name_has_owner(BusName::try_from(iwd::SERVICE)?).await? {
        return iwd::networks(system).await;
    }
    Ok(None)
}

async fn networks_of_network_manager(
    system: &Connection,
) -> zbus::Result<Option<BTreeSet<String>>> {
    let manager = ManagerProxy::builder(system)
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    let mut found = None;
    for path in manager.devices().await? {
        if let Some(network) = network_of_present_device(system, &manager, &path).await? {
            found.get_or_insert_with(BTreeSet::new).extend(network);
        }
    }
    Ok(found)
}

async fn network_of_present_device(
    system: &Connection,
    manager: &ManagerProxy<'_>,
    path: &OwnedObjectPath,
) -> zbus::Result<Option<Option<String>>> {
    for _ in 1..ATTEMPTS {
        if let Ok(network) = network_of_device(system, path).await {
            return Ok(network);
        }
        if !manager.devices().await?.contains(path) {
            return Ok(None);
        }
    }
    network_of_device(system, path).await
}

async fn network_of_device(
    system: &Connection,
    path: &OwnedObjectPath,
) -> zbus::Result<Option<Option<String>>> {
    let device = DeviceProxy::builder(system)
        .path(path)
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    if device.device_type().await? != WIFI {
        return Ok(None);
    }
    Ok(Some(if device.state().await? == CONNECTED {
        network(system, path).await?
    } else {
        None
    }))
}

async fn network(system: &Connection, device: &OwnedObjectPath) -> zbus::Result<Option<String>> {
    let access_point = WirelessProxy::builder(system)
        .path(device)
        .cache_properties(CacheProperties::No)
        .build()
        .await?
        .active_access_point()
        .await?;
    if access_point.as_str() == "/" {
        return Ok(None);
    }
    let ssid = AccessPointProxy::builder(system)
        .path(access_point)
        .cache_properties(CacheProperties::No)
        .build()
        .await?
        .ssid()
        .await?;
    Ok(Some(String::from_utf8_lossy(&ssid).into_owned()))
}
