use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    thread::sleep,
    time::Duration,
};

use zbus::{
    Connection, OwnedObjectPath,
    fdo::{self, DBusProxy, ObjectManagerProxy},
    names::BusName,
    proxy::CacheProperties,
};

use crate::{
    catalog::Missing,
    desktop::explain,
    rfkill::{Kind, Rfkill},
};

const NETWORK: &str = "org.freedesktop.NetworkManager";
const NETWORK_NAME: &str = "NetworkManager";
const BLUETOOTH: &str = "org.bluez";
const BLUETOOTH_NAME: &str = "The Bluetooth service";
const ADAPTER: &str = "org.bluez.Adapter1";
const NO_WAY: &str = "Wi-Fi can be changed with NetworkManager, which is not running, or with /dev/rfkill, which this user may not use.";
const WIFI_FOUND: u32 = 1;
const MODEM_FOUND: u32 = 2;
const TRIES: u32 = 30;
const PAUSE: Duration = Duration::from_millis(100);

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager"
)]
trait Network {
    #[zbus(property)]
    fn radio_flags(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn wireless_enabled(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_wireless_enabled(&self, on: bool) -> zbus::Result<()>;
    #[zbus(property)]
    fn wwan_enabled(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_wwan_enabled(&self, on: bool) -> zbus::Result<()>;
}

#[zbus::proxy(interface = "org.bluez.Adapter1", default_service = "org.bluez")]
trait Adapter {
    #[zbus(property)]
    fn powered(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_powered(&self, on: bool) -> zbus::Result<()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    Off,
    On,
    Toggle,
}

impl Switch {
    fn wanted(self, now: bool) -> bool {
        match self {
            Self::Off => false,
            Self::On => true,
            Self::Toggle => !now,
        }
    }
}

#[derive(Default)]
pub struct BeforeAirplaneMode(Mutex<Vec<Radio>>);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Radio {
    Wifi,
    Modem,
    Bluetooth(OwnedObjectPath),
    Kernel(Kind),
}

impl Radio {
    fn name(&self) -> &'static str {
        match self {
            Self::Wifi | Self::Kernel(Kind::Wifi) => "Wi-Fi",
            Self::Modem | Self::Kernel(Kind::Modem) => "The mobile network",
            Self::Bluetooth(_) | Self::Kernel(Kind::Bluetooth) => "Bluetooth",
        }
    }

    fn is_wifi(&self) -> bool {
        matches!(self, Self::Wifi | Self::Kernel(Kind::Wifi))
    }
}

struct Radios<'a> {
    system: &'a Connection,
    network: NetworkProxy<'a>,
    rfkill: &'a Rfkill,
    found: Vec<Radio>,
}

impl<'a> Radios<'a> {
    async fn find(system: &'a Connection, rfkill: &'a Rfkill) -> Result<Self, String> {
        let unreachable = |e| explain(e, NETWORK_NAME);
        let network = NetworkProxy::builder(system)
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .map_err(unreachable)?;
        let mut found = Vec::new();
        if runs(system, NETWORK).await? {
            let flags = network.radio_flags().await.map_err(unreachable)?;
            if flags & WIFI_FOUND != 0 {
                found.push(Radio::Wifi);
            }
            if flags & MODEM_FOUND != 0 {
                found.push(Radio::Modem);
            }
        } else {
            found.extend(kernel_radios(rfkill, &[Kind::Wifi, Kind::Modem]));
            if !found.is_empty() && !rfkill.may_switch() {
                return Err(NO_WAY.into());
            }
        }
        Ok(Self {
            system,
            network,
            rfkill,
            found,
        })
    }

    async fn find_bluetooth(&mut self) -> Result<(), String> {
        if !runs(self.system, BLUETOOTH).await? {
            if self.rfkill.may_switch() {
                let kernel = kernel_radios(self.rfkill, &[Kind::Bluetooth]);
                self.found.extend(kernel);
            }
            return Ok(());
        }
        let list = async {
            ObjectManagerProxy::builder(self.system)
                .destination(BLUETOOTH)
                .path("/")
                .build()
                .await?
                .get_managed_objects()
                .await
                .map_err(zbus::Error::from)
        };
        let objects = list.await.map_err(|e| explain(e, BLUETOOTH_NAME))?;
        let mut adapters: Vec<_> = objects
            .into_iter()
            .filter(|(_, interfaces)| interfaces.keys().any(|name| name.as_str() == ADAPTER))
            .map(|(path, _)| Radio::Bluetooth(path))
            .collect();
        self.found.append(&mut adapters);
        Ok(())
    }

    async fn adapter(&self, path: &OwnedObjectPath) -> zbus::Result<AdapterProxy<'a>> {
        AdapterProxy::builder(self.system)
            .path(path.clone())
            .cache_properties(CacheProperties::No)
            .build()
            .await
    }

    async fn is_on(&self, radio: &Radio) -> Result<bool, String> {
        let state = async {
            match radio {
                Radio::Wifi => self.network.wireless_enabled().await,
                Radio::Modem => self.network.wwan_enabled().await,
                Radio::Bluetooth(path) => self.adapter(path).await?.powered().await,
                Radio::Kernel(kind) => Ok(self.rfkill.is_on(*kind)),
            }
        };
        state.await.map_err(|e| explain(e, radio.service()))
    }

    async fn switch(&self, radio: &Radio, on: bool) -> Result<(), String> {
        if self.is_on(radio).await? == on {
            return Ok(());
        }
        let change = async {
            match radio {
                Radio::Wifi => self.network.set_wireless_enabled(on).await,
                Radio::Modem => self.network.set_wwan_enabled(on).await,
                Radio::Bluetooth(path) => self.adapter(path).await?.set_powered(on).await,
                Radio::Kernel(kind) => {
                    let failed = |reason| zbus::Error::from(fdo::Error::Failed(reason));
                    self.rfkill.switch(*kind, on).map_err(failed)
                }
            }
        };
        let (name, word) = (radio.name(), if on { "on" } else { "off" });
        change.await.map_err(|e| {
            let reason = explain(e, radio.service());
            format!("{name} did not turn {word}. {reason}")
        })?;
        for _ in 0..TRIES {
            if self.is_on(radio).await? == on {
                return Ok(());
            }
            sleep(PAUSE);
        }
        Err(if on {
            format!("{name} is still off. A key or switch of the laptop may block it.")
        } else {
            format!("{name} is still on.")
        })
    }

    async fn on(&self) -> Result<Vec<Radio>, String> {
        let mut on = Vec::new();
        for radio in &self.found {
            if self.is_on(radio).await? {
                on.push(radio.clone());
            }
        }
        Ok(on)
    }

    async fn switch_all(&self, radios: &[Radio], on: bool) -> Result<(), String> {
        let mut problems = Vec::new();
        for radio in radios {
            problems.extend(self.switch(radio, on).await.err());
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join(" "))
        }
    }
}

impl Radio {
    fn service(&self) -> &'static str {
        match self {
            Self::Wifi | Self::Modem => NETWORK_NAME,
            Self::Bluetooth(_) => BLUETOOTH_NAME,
            Self::Kernel(_) => "The kernel",
        }
    }
}

fn kernel_radios(rfkill: &Rfkill, kinds: &[Kind]) -> Vec<Radio> {
    let present = kinds.iter().filter(|kind| rfkill.has(**kind));
    present.map(|kind| Radio::Kernel(*kind)).collect()
}

async fn runs(system: &Connection, service: &'static str) -> Result<bool, String> {
    let ask = async {
        let name = BusName::try_from(service)?;
        let bus = DBusProxy::new(system).await?;
        bus.name_has_owner(name).await.map_err(zbus::Error::from)
    };
    ask.await.map_err(|e| explain(e, "The system bus"))
}

fn wifi(radios: &Radios<'_>) -> Result<Radio, Missing> {
    let mut found = radios.found.iter();
    let wifi = found.find(|radio| radio.is_wifi()).cloned();
    wifi.ok_or_else(|| Missing::for_good("This laptop has no Wi-Fi."))
}

pub async fn check(system: &Connection, rfkill: &Rfkill) -> Result<(), Missing> {
    wifi(&Radios::find(system, rfkill).await?).map(|_| ())
}

pub async fn switch_wifi(
    system: &Connection,
    rfkill: &Rfkill,
    switch: Switch,
) -> Result<String, String> {
    let radios = Radios::find(system, rfkill).await?;
    let wifi = wifi(&radios).map_err(|missing| missing.reason)?;
    let on = switch.wanted(radios.is_on(&wifi).await?);
    radios.switch(&wifi, on).await?;
    Ok(format!("Wi-Fi is {}.", if on { "on" } else { "off" }))
}

pub async fn switch_airplane_mode(
    system: &Connection,
    rfkill: &Rfkill,
    before: &BeforeAirplaneMode,
    switch: Switch,
) -> Result<String, String> {
    let mut radios = Radios::find(system, rfkill).await?;
    radios.find_bluetooth().await?;
    let running = radios.on().await?;
    if switch.wanted(running.is_empty()) {
        before.remember(&running);
        radios.switch_all(&running, false).await?;
        return Ok("Airplane mode is on.".into());
    }
    let mut wanted = before.recall();
    if running.is_empty() {
        wanted.retain(|radio| radios.found.contains(radio));
        if wanted.is_empty() {
            wanted.clone_from(&radios.found);
        }
        radios.switch_all(&wanted, true).await?;
    }
    Ok("Airplane mode is off.".into())
}

impl BeforeAirplaneMode {
    fn radios(&self) -> MutexGuard<'_, Vec<Radio>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn remember(&self, running: &[Radio]) {
        let mut radios = self.radios();
        for radio in running {
            if !radios.contains(radio) {
                radios.push(radio.clone());
            }
        }
    }

    fn recall(&self) -> Vec<Radio> {
        std::mem::take(&mut *self.radios())
    }
}
