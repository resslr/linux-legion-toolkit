use std::{
    collections::BTreeSet,
    env,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
};

use llt_core::{FeatureId, Sysfs, battery, custom::CustomMode, features, lighting::Backlight};
use zbus::{Connection, OwnedFd};

use crate::{
    chosen_file, connectors,
    desktop::{self, explain},
    engine::{Host, Message, Outcome, Playing},
    macros::Macros,
    processes::{self, Processes},
    programs,
    radios::BeforeAirplaneMode,
    retired,
    rfkill::Rfkill,
    screens::BuiltIn,
    session::{DesktopSession, Support},
    sound::{self, Player},
    step::Step,
    usb,
    watching::{Follower, Seen, Wanted},
    world::Hardware,
};

pub const SERVICE: &str = "The lltd service";

#[zbus::proxy(
    interface = "io.github.LinuxLegionToolkit1",
    default_service = "io.github.LinuxLegionToolkit",
    default_path = "/io/github/LinuxLegionToolkit"
)]
pub trait Toolkit {
    fn set_feature(&self, name: &str, value: &str) -> zbus::Result<()>;
    fn get_custom_mode(&self) -> zbus::Result<String>;
    fn apply_preset(&self, name: &str) -> zbus::Result<String>;
    fn cycle_preset(&self) -> zbus::Result<String>;
    fn set_brightness(&self, level: i32) -> zbus::Result<String>;
    fn get_lighting(&self) -> zbus::Result<String>;
    fn set_effects(&self, profile: i32, effects: &str) -> zbus::Result<String>;
    fn set_logo(&self, on: bool) -> zbus::Result<String>;
    fn set_profile(&self, profile: i32) -> zbus::Result<String>;
    fn select_rgb_preset(&self, preset: i32) -> zbus::Result<String>;
    #[zbus(signal)]
    fn power_mode_changed(&self, mode: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    fn preset_changed(&self, name: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    fn special_key_pressed(&self, key: &str) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
pub trait Login {
    #[zbus(signal)]
    fn prepare_for_sleep(&self, start: bool) -> zbus::Result<()>;
    #[zbus(property)]
    fn lid_closed(&self) -> zbus::Result<bool>;
    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::Result<OwnedFd>;
}

pub struct Laptop {
    pub sys: Sysfs,
    pub proc: PathBuf,
    pub toolkit: Connection,
    pub system: Connection,
    pub session: Connection,
    pub desktop: DesktopSession,
    pub sound_tools: sound::Tools,
    pub sounds: Player,
    pub rfkill: Rfkill,
    pub before_airplane_mode: BeforeAirplaneMode,
    pub in_foreground: AtomicBool,
    pub sleep_lock: Mutex<Option<OwnedFd>>,
    pub macros: Macros,
}

impl Laptop {
    pub async fn service(&self) -> Result<ToolkitProxy<'_>, String> {
        ToolkitProxy::new(&self.toolkit)
            .await
            .map_err(|e| explain(e, SERVICE))
    }

    pub async fn custom_mode(&self) -> Result<CustomMode, String> {
        let text = self
            .service()
            .await?
            .get_custom_mode()
            .await
            .map_err(|e| explain(e, SERVICE))?;
        custom_mode(&text)
    }

    pub async fn ask_desktop<T: Send + 'static>(
        &self,
        question: impl FnOnce(&DesktopSession) -> T + Send + 'static,
    ) -> T {
        let desktop = self.desktop.clone();
        blocking::unblock(move || question(&desktop)).await
    }

    pub async fn desktop_support(&self) -> Result<Support, String> {
        self.ask_desktop(DesktopSession::support).await
    }

    pub async fn built_in_display<T: Send + 'static>(
        &self,
        act: impl FnOnce(&BuiltIn) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        self.ask_desktop(|desktop| act(&desktop.built_in_display()?))
            .await
    }

    pub fn check_foreground(&self) -> Result<(), String> {
        if self.in_foreground.load(Ordering::Relaxed) {
            Ok(())
        } else {
            Err("Nothing was changed. Another user is using the laptop.".into())
        }
    }

    async fn set_feature(&self, id: FeatureId, value: &str) -> Outcome {
        self.check_foreground()?;
        if features::read(&self.sys, id).is_ok_and(|now| now.value == value) {
            return Ok(None);
        }
        answered(self.service().await?.set_feature(id.name(), value).await)
    }

    pub async fn has_panel_logo(&self) -> Result<bool, String> {
        let answer = self
            .service()
            .await?
            .get_lighting()
            .await
            .map_err(|e| explain(e, SERVICE))?;
        match serde_json::from_str(&answer) {
            Ok(Backlight::Spectrum(lighting)) => Ok(lighting.logo.is_some()),
            Ok(Backlight::Rgb(_)) => Ok(false),
            Err(e) => Err(format!("{SERVICE} gave an unknown answer: {e}.")),
        }
    }

    async fn service_in_foreground(&self) -> Result<ToolkitProxy<'_>, String> {
        self.check_foreground()?;
        self.service().await
    }

    async fn cycle_preset(&self) -> Outcome {
        let service = self.service_in_foreground().await?;
        let answer = service
            .cycle_preset()
            .await
            .map_err(|e| explain(e, SERVICE))?;
        let custom = custom_mode(&answer)?;
        let name = custom.presets.active;
        Ok(Some(if custom.presets.presets.len() < 2 {
            "There is only one Custom Mode preset.".into()
        } else if custom.on {
            format!("Custom Mode uses the preset {name}.")
        } else {
            format!("Custom Mode will use the preset {name}.")
        }))
    }

    async fn carry_out(&self, step: &Step) -> Outcome {
        match step {
            Step::Feature(id, value) => self.set_feature(*id, value).await,
            Step::Preset(name) => {
                answered(self.service_in_foreground().await?.apply_preset(name).await)
            }
            Step::CyclePreset => self.cycle_preset().await,
            Step::KeyboardBrightness(level) => {
                let service = self.service_in_foreground().await?;
                answered(service.set_brightness(small(*level)).await)
            }
            Step::LightingProfile(profile) => {
                let service = self.service_in_foreground().await?;
                answered(service.set_profile(small(*profile)).await)
            }
            Step::ImportLighting { profile, file } => {
                let service = self.service_in_foreground().await?;
                let home = env::var_os("HOME");
                let effects = chosen_file::read("lighting file", file, home.as_deref())?;
                answered(service.set_effects(small(*profile), &effects).await)
            }
            Step::PanelLogo(on) => {
                answered(self.service_in_foreground().await?.set_logo(*on).await)
            }
            Step::RgbPreset(preset) => {
                let service = self.service_in_foreground().await?;
                answered(service.select_rgb_preset(small(*preset)).await)
            }
            Step::ScreenBrightness(percent) => {
                self.check_foreground()?;
                desktop::set_brightness(&self.session, &self.system, &self.sys, *percent)
                    .await
                    .map(|()| None)
            }
            Step::RefreshRate(hertz) => {
                let hertz = *hertz;
                self.built_in_display(move |display| display.set_refresh_rate(hertz))
                    .await
                    .map(|()| None)
            }
            Step::CycleRefreshRate => self
                .built_in_display(BuiltIn::cycle_refresh_rate)
                .await
                .map(Some),
            Step::Desktop(step) => step.carry_out(self).await,
            Step::Notification(text) => desktop::notify(&self.session, text).await.map(|()| None),
            Step::Program(command) => programs::start(&self.session, command).await.map(|()| None),
            Step::Macro(action) => self.macros.change(*action).map(|()| None),
            Step::Delay(_) | Step::QuickAction(_) => Ok(None),
            Step::Retired => Err(retired::REASON.into()),
        }
    }

    async fn lock_sleep(&self) -> zbus::Result<OwnedFd> {
        LoginProxy::new(&self.system)
            .await?
            .inhibit(
                "sleep",
                "Linux Legion Toolkit",
                "Actions run before sleep",
                "delay",
            )
            .await
    }
}

fn answered<T>(answer: zbus::Result<T>) -> Outcome {
    answer.map(|_| None).map_err(|e| explain(e, SERVICE))
}

pub fn custom_mode(text: &str) -> Result<CustomMode, String> {
    serde_json::from_str(text).map_err(|e| format!("{SERVICE} gave an unknown answer: {e}."))
}

fn small(value: u32) -> i32 {
    value.try_into().unwrap_or(i32::MAX)
}

pub struct SharedLaptop {
    laptop: Arc<Laptop>,
    messages: Sender<Message>,
    followers: Mutex<Vec<Follower>>,
}

impl SharedLaptop {
    pub fn new(laptop: Arc<Laptop>, messages: Sender<Message>) -> Self {
        Self {
            laptop,
            messages,
            followers: Mutex::default(),
        }
    }
}

impl Host for SharedLaptop {
    fn hardware(&self) -> Hardware {
        let sys = &self.laptop.sys;
        Hardware {
            charger: battery::adapter_connected(sys),
            battery: battery::read(sys).map(|battery| battery.charge.percent),
            power_mode: features::read(sys, FeatureId::PowerMode)
                .ok()
                .map(|feature| feature.value),
            external_display: connectors::external_display(sys),
        }
    }

    fn processes(&self, names: &BTreeSet<String>) -> Processes {
        let user = rustix::process::getuid().as_raw();
        processes::scan(&self.laptop.proc, user, names)
    }

    fn perform(&self, step: &Step) -> Outcome {
        zbus::block_on(self.laptop.carry_out(step))
    }

    fn play_macro(&self, playing: Playing) -> Result<(), String> {
        let messages = self.messages.clone();
        self.laptop.macros.play(playing.number, move |outcome| {
            let _ = messages.send(Message::MacroEnded(playing, outcome));
        })
    }

    fn stop_macro(&self, number: u8) {
        self.laptop.macros.stop(Some(number));
    }

    fn hold_sleep(&self, hold: bool) {
        let mut lock = self
            .laptop
            .sleep_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !hold {
            *lock = None;
        } else if lock.is_none() {
            match zbus::block_on(self.laptop.lock_sleep()) {
                Ok(fd) => *lock = Some(fd),
                Err(e) => eprintln!("sleep will not wait for rules: {e}"),
            }
        }
    }

    fn follow_desktop(&self, wanted: &Wanted) -> Seen {
        let mut followers = self.followers.lock().unwrap_or_else(|e| e.into_inner());
        followers.clear();
        let messages = self.messages.clone();
        let (started, seen) = self.laptop.desktop.follow(wanted, move |seen| {
            let _ = messages.send(Message::saw(|world| seen.update(world)));
        });
        *followers = started;
        seen
    }

    fn usb_devices(&self) -> BTreeSet<String> {
        usb::connected(&self.laptop.sys)
    }

    fn active_preset(&self) -> Option<String> {
        zbus::block_on(self.laptop.custom_mode())
            .inspect_err(|e| eprintln!("the active preset is not known: {e}"))
            .ok()
            .map(|custom| custom.presets.active)
    }
}
