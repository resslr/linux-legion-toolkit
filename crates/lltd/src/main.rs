mod desktop_light;
mod gpu;
mod login;
mod power_service;
mod watch;

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use futures_util::future::try_join;
use llt_core::{
    BUS_NAME, Error, FeatureId, OBJECT_PATH, Status, Sysfs, battery, charger, custom, features,
    gpu_clocks::{Keeper, Offsets},
    gpu_mode,
    lighting::{self, Change},
    white_backlight,
};
use serde::{Serialize, de::DeserializeOwned};
use zbus::{Connection, connection, fdo, interface, message::Header, object_server::SignalEmitter};
use zbus_polkit::policykit1::{AuthorityProxy, CheckAuthorizationFlags, Subject};

use watch::Reaction;

const MAX_JSON_SIZE: usize = 64 * 1024;
const CONTROL_ACTION: &str = "io.github.LinuxLegionToolkit.control";

struct Toolkit {
    hardware: Arc<Hardware>,
    polkit: Option<AuthorityProxy<'static>>,
}

#[derive(Default)]
struct Hardware {
    sys: Sysfs,
    state: PathBuf,
    exclusive: Mutex<()>,
    custom_applied: AtomicBool,
    battery: battery::Tracker,
    charger: Mutex<charger::Watch>,
    clocks: gpu::Clocks,
    power_service: Option<PowerService>,
    desktop_light: Option<DesktopLight>,
}

type PowerService = Box<dyn Fn(&str) + Send + Sync>;
type DesktopLight = Box<dyn Fn(&white_backlight::Request) + Send + Sync>;

impl Hardware {
    fn lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.exclusive.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn look_at_charger(&self) -> std::sync::MutexGuard<'_, charger::Watch> {
        let low = charger::low_wattage(&self.sys);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let mut watch = self.charger.lock().unwrap_or_else(|e| e.into_inner());
        watch.see(low, now);
        watch
    }

    fn set_feature(&self, id: FeatureId, value: &str) -> llt_core::Result<()> {
        if id == FeatureId::PowerMode && value == "godmode" {
            return self.activate(None);
        }
        if id == FeatureId::HybridMode {
            gpu_mode::request(&self.sys, &self.state, value)?;
            eprintln!("{id} changes to {value} with the next restart");
            return Ok(());
        }
        if id == FeatureId::PowerMode {
            return self.set_power_mode(value);
        }
        self.set_through_services(id, value)
            .map_err(|e| e.unchanged(id))?;
        eprintln!("{id} set to {value}");
        Ok(())
    }

    fn set_through_services(&self, id: FeatureId, value: &str) -> llt_core::Result<()> {
        features::set_through(
            &self.sys,
            id,
            value,
            |mode| {
                if let Some(switch) = &self.power_service {
                    switch(mode);
                }
            },
            |request| {
                if let Some(set) = &self.desktop_light {
                    set(request);
                }
            },
        )
    }

    fn set_power_mode(&self, value: &str) -> llt_core::Result<()> {
        let id = FeatureId::PowerMode;
        if value == "extreme" {
            self.leave_custom().map_err(|e| e.unchanged(id))?;
        }
        if let Err(e) = self.set_through_services(id, value) {
            self.keep_preset_applied();
            return Err(e.unchanged(id));
        }
        eprintln!("{id} set to {value}");
        self.leave_custom().map_err(|e| {
            e.explain("The power mode was changed, but Lenovo's fan curve was not restored.")
        })
    }

    fn leave_custom(&self) -> llt_core::Result<()> {
        self.custom_applied.store(false, Ordering::Relaxed);
        if custom::leave(&self.sys, &self.state)? {
            eprintln!("Lenovo's fan curve restored");
        }
        Ok(())
    }

    fn activate(&self, preset: Option<&str>) -> llt_core::Result<()> {
        self.keep_in_use(custom::activate(&self.sys, &self.state, preset))
    }

    fn cycle_preset(&self) -> llt_core::Result<()> {
        let Some(name) = custom::following(&self.sys, &self.state)? else {
            return Ok(());
        };
        if features::read(&self.sys, FeatureId::PowerMode)?.value == "godmode" {
            self.activate(Some(&name))
        } else {
            custom::select(&self.sys, &self.state, &name)
        }
    }

    fn custom_mode(&self) -> llt_core::Result<custom::CustomMode> {
        drop(self.lock());
        custom::read(&self.sys, &self.state)
    }

    fn change_custom(
        &self,
        change: impl FnOnce(&Self) -> llt_core::Result<()>,
        announce: impl FnOnce(&str),
    ) -> llt_core::Result<custom::CustomMode> {
        let _guard = self.lock();
        let before = custom::active(&self.sys, &self.state);
        change(self)?;
        if let Some(active) = custom::active(&self.sys, &self.state)
            && before.as_ref() != Some(&active)
        {
            announce(&active);
        }
        custom::read(&self.sys, &self.state)
    }

    fn save_in_use(&self, original: &str, preset: custom::Preset) -> llt_core::Result<()> {
        self.keep_in_use(custom::save_in_use(
            &self.sys,
            &self.state,
            original,
            preset,
        ))
    }

    fn keep_in_use(&self, applied: llt_core::Result<custom::Presets>) -> llt_core::Result<()> {
        let stored = applied.inspect_err(|e| {
            if matches!(e.cause(), Error::Undone { .. }) {
                self.custom_applied.store(false, Ordering::Relaxed);
            }
        })?;
        self.custom_applied.store(true, Ordering::Relaxed);
        eprintln!("custom mode preset {:?} applied", stored.active);
        custom::remember(&self.state, &stored)
    }

    fn send_lighting_again(&self) {
        match lighting::send_again(&self.sys, &self.state) {
            Ok(true) => eprintln!("the keyboard's lighting was sent again"),
            Ok(false) => {}
            Err(e) => eprintln!("the keyboard's lighting was not sent again: {e}"),
        }
    }

    fn keep_preset_applied(&self) {
        let on = features::read(&self.sys, FeatureId::PowerMode)
            .map(|feature| feature.value == "godmode");
        let result = match on {
            Ok(false) => self.leave_custom(),
            Ok(true)
                if custom::configured(&self.state)
                    && !self.custom_applied.load(Ordering::Relaxed) =>
            {
                self.activate(None)
            }
            Ok(true) => Ok(()),
            Err(e) => Err(e),
        };
        if let Err(e) = result {
            eprintln!("{e}");
        }
    }
}

#[interface(name = "io.github.LinuxLegionToolkit1")]
impl Toolkit {
    #[zbus(property(emits_changed_signal = "const"))]
    fn version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }

    #[zbus(signal)]
    async fn power_mode_changed(emitter: &SignalEmitter<'_>, mode: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn preset_changed(emitter: &SignalEmitter<'_>, name: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn low_wattage_charger_connected(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    async fn get_status(&self) -> fdo::Result<String> {
        let status = self
            .run(|hw| {
                let mut status = Status::read(&hw.sys)?;
                gpu_mode::show_requested(&mut status, &hw.state);
                if let Some(battery) = &mut status.battery {
                    hw.battery.update(battery, SystemTime::now());
                    if let Some(adapter) = &mut battery.adapter {
                        adapter.weak = hw.look_at_charger().low_since().is_some();
                    }
                }
                Ok(status)
            })
            .await?;
        to_json(&status)
    }

    async fn set_feature(
        &self,
        name: &str,
        value: &str,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        let id = parse_id(name)?;
        let value = value.to_owned();
        self.authorize(&header).await?;
        self.run_exclusive(move |hw| hw.set_feature(id, &value))
            .await
    }

    async fn get_custom_mode(&self) -> fdo::Result<String> {
        let custom = self.run(Hardware::custom_mode).await?;
        to_json(&custom)
    }

    async fn save_preset(
        &self,
        original: &str,
        preset: &str,
        apply: bool,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<String> {
        let original = original.to_owned();
        let preset: custom::Preset = from_json(preset)?;
        self.change_custom(&header, &emitter, move |hw| {
            if apply {
                hw.save_in_use(&original, preset)
            } else {
                custom::save(&hw.sys, &hw.state, &original, preset)
            }
        })
        .await
    }

    async fn apply_preset(
        &self,
        name: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<String> {
        let name = name.to_owned();
        self.change_custom(&header, &emitter, move |hw| hw.activate(Some(&name)))
            .await
    }

    async fn cycle_preset(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<String> {
        self.change_custom(&header, &emitter, Hardware::cycle_preset)
            .await
    }

    async fn delete_preset(
        &self,
        name: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<String> {
        let name = name.to_owned();
        self.change_custom(&header, &emitter, move |hw| {
            custom::delete(&hw.sys, &hw.state, &name)
        })
        .await
    }

    async fn get_gpu_clocks(&self) -> fdo::Result<String> {
        let clocks = self.run(|hw| hw.clocks.read(&hw.sys, &hw.state)).await?;
        to_json(&clocks)
    }

    async fn set_gpu_clocks(
        &self,
        core: i32,
        memory: i32,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<String> {
        let offsets = Offsets { core, memory };
        self.change_clocks(&header, move |hw| hw.clocks.apply(&hw.state, offsets))
            .await
    }

    async fn keep_gpu_clocks(
        &self,
        keep: bool,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<String> {
        self.change_clocks(&header, move |hw| {
            Keeper::new(&hw.state)?.keep_after_restart(keep)
        })
        .await
    }

    async fn get_lighting(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<String> {
        self.authorize(&header).await?;
        let lighting = self
            .run_exclusive(|hw| lighting::read(&hw.sys, &hw.state))
            .await?;
        to_json(&lighting)
    }

    async fn set_brightness(
        &self,
        level: i32,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<String> {
        let change = Change::Brightness(to_byte(level)?);
        self.change_lighting(&header, change).await
    }

    async fn set_profile(
        &self,
        profile: i32,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<String> {
        let change = Change::Profile(to_byte(profile)?);
        self.change_lighting(&header, change).await
    }

    async fn set_effects(
        &self,
        profile: i32,
        effects: &str,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<String> {
        let change = Change::Effects(to_byte(profile)?, from_json(effects)?);
        self.change_lighting(&header, change).await
    }

    async fn restore_profile(
        &self,
        profile: i32,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<String> {
        let change = Change::Restore(to_byte(profile)?);
        self.change_lighting(&header, change).await
    }

    async fn select_rgb_preset(
        &self,
        preset: i32,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<String> {
        let change = Change::SelectRgbPreset(to_byte(preset)?);
        self.change_lighting(&header, change).await
    }

    async fn edit_rgb_preset(
        &self,
        preset: i32,
        contents: &str,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<String> {
        let change = Change::EditRgbPreset(to_byte(preset)?, from_json(contents)?);
        self.change_lighting(&header, change).await
    }
}

impl Toolkit {
    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Hardware) -> llt_core::Result<T> + Send + 'static,
    ) -> fdo::Result<T> {
        let hardware = Arc::clone(&self.hardware);
        blocking::unblock(move || work(&hardware))
            .await
            .map_err(to_fdo)
    }

    async fn run_exclusive<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Hardware) -> llt_core::Result<T> + Send + 'static,
    ) -> fdo::Result<T> {
        self.run(move |hw| {
            let _guard = hw.lock();
            work(hw)
        })
        .await
    }

    async fn change_custom(
        &self,
        header: &Header<'_>,
        emitter: &SignalEmitter<'_>,
        change: impl FnOnce(&Hardware) -> llt_core::Result<()> + Send + 'static,
    ) -> fdo::Result<String> {
        self.authorize(header).await?;
        let emitter = emitter.to_owned();
        let announce = move |name: &str| {
            if let Err(e) = zbus::block_on(Self::preset_changed(&emitter, name)) {
                eprintln!("the new preset was not announced: {e}");
            }
        };
        let custom = self
            .run(move |hw| hw.change_custom(change, announce))
            .await?;
        to_json(&custom)
    }

    async fn change_clocks(
        &self,
        header: &Header<'_>,
        change: impl FnOnce(&Hardware) -> llt_core::Result<()> + Send + 'static,
    ) -> fdo::Result<String> {
        self.authorize(header).await?;
        let clocks = self
            .run_exclusive(move |hw| {
                change(hw)?;
                hw.clocks.read(&hw.sys, &hw.state)
            })
            .await?;
        to_json(&clocks)
    }

    async fn change_lighting(&self, header: &Header<'_>, change: Change) -> fdo::Result<String> {
        self.authorize(header).await?;
        let lighting = self
            .run_exclusive(move |hw| lighting::change(&hw.sys, &hw.state, change))
            .await?;
        to_json(&lighting)
    }

    async fn authorize(&self, header: &Header<'_>) -> fdo::Result<()> {
        let denied = |why: String| fdo::Error::AccessDenied(why);
        let polkit = self.polkit.as_ref().ok_or_else(|| {
            denied("Nothing was changed. The service on the session bus can only read.".into())
        })?;
        let subject = Subject::new_for_message_header(header).map_err(|e| denied(e.to_string()))?;
        let result = polkit
            .check_authorization(
                &subject,
                CONTROL_ACTION,
                &HashMap::new(),
                CheckAuthorizationFlags::ALLOW_USER_INTERACTION,
                "",
            )
            .await
            .map_err(|e| {
                denied(format!(
                    "Nothing was changed. The permission check failed: {e}."
                ))
            })?;
        if result.is_authorized {
            Ok(())
        } else {
            Err(denied(
                "Nothing was changed. Only the user at the laptop or an administrator may do this."
                    .into(),
            ))
        }
    }
}

fn to_json(value: &impl Serialize) -> fdo::Result<String> {
    serde_json::to_string(value).map_err(|e| fdo::Error::Failed(e.to_string()))
}

fn from_json<T: DeserializeOwned>(text: &str) -> fdo::Result<T> {
    if text.len() > MAX_JSON_SIZE {
        return Err(fdo::Error::InvalidArgs(
            "Nothing was changed. The request is too large.".into(),
        ));
    }
    serde_json::from_str(text).map_err(|e| {
        fdo::Error::InvalidArgs(format!("Nothing was changed. The data is not valid: {e}."))
    })
}

fn to_byte(value: i32) -> fdo::Result<u8> {
    u8::try_from(value).map_err(|_| {
        fdo::Error::InvalidArgs(format!("Nothing was changed. {value} is out of range."))
    })
}

fn parse_id(name: &str) -> fdo::Result<FeatureId> {
    name.parse().map_err(fdo::Error::InvalidArgs)
}

fn to_fdo(e: Error) -> fdo::Error {
    let message = e.plain();
    let details = e.to_string();
    if details != message {
        eprintln!("request failed: {details}");
    }
    match e.cause() {
        Error::Unsupported(_) | Error::NotAllowed(_) => fdo::Error::NotSupported(message),
        Error::InvalidValue { .. } => fdo::Error::InvalidArgs(message),
        _ => fdo::Error::Failed(message),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let session = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => false,
        ["--session"] => true,
        _ => return Err("usage: lltd [--session]".into()),
    };
    zbus::block_on(async {
        let (builder, polkit) = if session {
            (connection::Builder::session(), None)
        } else {
            let polkit = AuthorityProxy::new(&Connection::system().await?).await?;
            (connection::Builder::system(), Some(polkit))
        };
        let hardware = Arc::new(Hardware {
            state: std::env::var_os("STATE_DIRECTORY")
                .unwrap_or_else(|| "/var/lib/lltd".into())
                .into(),
            power_service: Some(Box::new(power_service::switch)),
            desktop_light: Some(Box::new(desktop_light::set)),
            ..Hardware::default()
        });
        let toolkit = Toolkit {
            hardware: Arc::clone(&hardware),
            polkit,
        };
        let connection = builder
            .serve_at(OBJECT_PATH, toolkit)
            .name(BUS_NAME)
            .build()
            .await?;
        eprintln!("lltd {} ready", env!("CARGO_PKG_VERSION"));
        let emitter = SignalEmitter::new(&connection, OBJECT_PATH)?.into_owned();
        if session {
            watch::power_mode(hardware, emitter, Reaction::AnnounceOnly);
            return std::future::pending().await;
        }
        watch::power_mode(
            Arc::clone(&hardware),
            emitter.clone(),
            Reaction::KeepPresetApplied,
        );
        watch::battery(Arc::clone(&hardware), emitter);
        gpu::restore(Arc::clone(&hardware));
        watch::lighting(Arc::clone(&hardware));
        let shutdown = gpu::shutdown(&connection, Arc::clone(&hardware));
        try_join(watch::resume(&connection, hardware), shutdown).await?;
        std::future::pending().await
    })
}

#[cfg(test)]
mod tests;
