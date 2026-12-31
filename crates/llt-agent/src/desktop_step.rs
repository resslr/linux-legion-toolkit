use zbus::{Connection, fdo::DBusProxy, names::BusName};

use crate::{
    catalog::{Choices, choice},
    closing::Closer,
    desktop::explain,
    engine::Outcome,
    host::Laptop,
    programs,
    radios::{self, Switch},
    screens::BuiltIn,
    session::DesktopSession,
    sound::Kind as Sound,
    spec::{Field, Input, Kind},
    step::Step,
};

const TOOLKIT_APP: &str = "io.github.LinuxLegionToolkit.App";
const TOOLKIT_PROGRAM: &str = "llt-gui";

#[derive(Debug, Clone, PartialEq)]
pub enum DesktopStep {
    Resolution(String),
    Scale(u32),
    Hdr(bool),
    TurnOffDisplays,
    MuteSpeaker(bool),
    Volume(u32),
    MuteMicrophone(bool),
    PlaySound(String),
    Wifi(Switch),
    AirplaneMode(Switch),
    CloseApps(Vec<String>),
    ShowToolkit,
}

#[zbus::proxy(
    interface = "io.github.LinuxLegionToolkit.App",
    default_service = "io.github.LinuxLegionToolkit.App",
    default_path = "/io/github/LinuxLegionToolkit"
)]
trait ToolkitApp {
    fn activate(&self, token: &str) -> zbus::Result<()>;
}

pub fn kinds() -> Vec<Kind<Step>> {
    let make = |id, label, fields, read: fn(&crate::spec::Item) -> DesktopStep| {
        Kind::new(id, label, fields, move |item| Step::Desktop(read(item)))
    };
    let state = |known: &[(&'static str, &'static str)]| {
        let known = known.to_vec();
        vec![Field::new("value", "Value", Input::Choice { known })]
    };
    let percent = |label, min, max, initial| {
        let unit = "%";
        vec![Field::new(
            "percent",
            label,
            Input::Number {
                min,
                max,
                unit,
                initial,
            },
        )]
    };
    let off_on = [("off", "Off"), ("on", "On")];
    let toggle = [("off", "Off"), ("on", "On"), ("toggle", "Toggle")];
    vec![
        make(
            "resolution",
            "Resolution",
            vec![Field::new(
                "size",
                "Resolution",
                Input::Choice { known: vec![] },
            )],
            |item| DesktopStep::Resolution(item.text("size")),
        ),
        make("dpi", "DPI", percent("DPI", 100, 500, 100), |item| {
            DesktopStep::Scale(item.number("percent"))
        }),
        make("hdr", "HDR", state(&off_on), |item| {
            DesktopStep::Hdr(item.text("value") == "on")
        }),
        make("turn-off-displays", "Turn off displays", vec![], |_| {
            DesktopStep::TurnOffDisplays
        }),
        make(
            "speaker",
            "Speaker",
            state(&[("mute", "Mute"), ("unmute", "Unmute")]),
            |item| DesktopStep::MuteSpeaker(item.text("value") == "mute"),
        ),
        make(
            "speaker-volume",
            "Speaker Volume",
            percent("Volume", 0, 100, 50),
            |item| DesktopStep::Volume(item.number("percent")),
        ),
        make("microphone", "Microphone", state(&off_on), |item| {
            DesktopStep::MuteMicrophone(item.text("value") == "off")
        }),
        make(
            "play-sound",
            "Play sound",
            vec![Field::new(
                "file",
                "Sound file",
                Input::File { content: "sound" },
            )],
            |item| DesktopStep::PlaySound(item.text("file")),
        ),
        make("wifi", "Wi-Fi", state(&toggle), |item| {
            DesktopStep::Wifi(switch(&item.text("value")))
        }),
        make("airplane-mode", "Airplane mode", state(&toggle), |item| {
            DesktopStep::AirplaneMode(switch(&item.text("value")))
        }),
        make(
            "close-app",
            "Close App",
            vec![Field::new(
                "apps",
                "Apps",
                Input::List {
                    max_items: 20,
                    max_length: 255,
                },
            )],
            |item| DesktopStep::CloseApps(item.list("apps")),
        ),
        make("show-app", "Show App", vec![], |_| DesktopStep::ShowToolkit),
    ]
}

fn switch(value: &str) -> Switch {
    match value {
        "on" => Switch::On,
        "toggle" => Switch::Toggle,
        _ => Switch::Off,
    }
}

impl DesktopStep {
    pub fn is_dangerous_on_startup(&self) -> bool {
        matches!(
            self,
            Self::TurnOffDisplays | Self::Wifi(_) | Self::AirplaneMode(_) | Self::CloseApps(_)
        )
    }

    pub async fn carry_out(&self, laptop: &Laptop) -> Outcome {
        match self {
            Self::Resolution(size) => {
                let size = size.clone();
                laptop
                    .built_in_display(move |display| display.set_resolution(&size))
                    .await
                    .map(Some)
            }
            Self::Scale(percent) => {
                let percent = *percent;
                laptop
                    .built_in_display(move |display| display.set_scale(percent))
                    .await
                    .map(Some)
            }
            Self::Hdr(on) => {
                let on = *on;
                laptop
                    .built_in_display(move |display| display.set_hdr(on))
                    .await
                    .map(Some)
            }
            Self::TurnOffDisplays => laptop
                .ask_desktop(DesktopSession::turn_off_displays)
                .await
                .map(|()| None),
            Self::MuteSpeaker(mute) => laptop.sound_tools.set_mute(Sound::Speaker, *mute).map(Some),
            Self::Volume(percent) => laptop.sound_tools.set_volume(*percent).map(Some),
            Self::MuteMicrophone(mute) => laptop
                .sound_tools
                .set_mute(Sound::Microphone, *mute)
                .map(Some),
            Self::PlaySound(file) => laptop
                .sounds
                .play(laptop.sound_tools.player()?, file)
                .map(|()| None),
            Self::Wifi(switch) => {
                laptop.check_foreground()?;
                radios::switch_wifi(&laptop.system, &laptop.rfkill, *switch)
                    .await
                    .map(Some)
            }
            Self::AirplaneMode(switch) => {
                laptop.check_foreground()?;
                radios::switch_airplane_mode(
                    &laptop.system,
                    &laptop.rfkill,
                    &laptop.before_airplane_mode,
                    *switch,
                )
                .await
                .map(Some)
            }
            Self::CloseApps(names) => close(laptop, names).await.map(Some),
            Self::ShowToolkit => show_toolkit(&laptop.session).await.map(|()| None),
        }
    }
}

pub async fn choices(laptop: &Laptop, kind: &str) -> Choices {
    match kind {
        "resolution" => {
            let sizes = laptop.built_in_display(BuiltIn::resolutions).await?;
            Ok(Some(
                sizes
                    .into_iter()
                    .map(|size| choice(size.to_string(), size.label(), None))
                    .collect(),
            ))
        }
        "dpi" => {
            let scales = laptop.built_in_display(BuiltIn::scales).await?;
            Ok(Some(
                scales
                    .into_iter()
                    .map(|scale| choice(scale, format!("{scale}%"), None))
                    .collect(),
            ))
        }
        "hdr" => {
            laptop.ask_desktop(DesktopSession::check_hdr).await?;
            Ok(None)
        }
        "turn-off-displays" => {
            laptop.desktop_support().await?.turning_off?;
            Ok(None)
        }
        "speaker" | "speaker-volume" => has_sound(laptop, Sound::Speaker).await,
        "microphone" => has_sound(laptop, Sound::Microphone).await,
        "play-sound" => {
            laptop.sound_tools.player()?;
            Ok(None)
        }
        "wifi" | "airplane-mode" => radios::check(&laptop.system, &laptop.rfkill)
            .await
            .map(|()| None),
        _ => Ok(None),
    }
}

async fn has_sound(laptop: &Laptop, kind: Sound) -> Choices {
    let tools = laptop.sound_tools.clone();
    blocking::unblock(move || tools.check(kind)).await?;
    Ok(None)
}

async fn close(laptop: &Laptop, names: &[String]) -> Result<String, String> {
    let toolkit: Vec<_> = toolkit_process(&laptop.session)
        .await?
        .into_iter()
        .collect();
    let closer = Closer {
        proc: &laptop.proc,
        user: rustix::process::getuid().as_raw(),
        toolkit: &toolkit,
        core: &laptop.ask_desktop(DesktopSession::core).await,
    };
    closer.close(names)
}

async fn toolkit_process(session: &Connection) -> Result<Option<i32>, String> {
    let ask = async {
        let bus = DBusProxy::new(session).await?;
        let name = BusName::try_from(TOOLKIT_APP)?;
        if !bus.name_has_owner(name.clone()).await? {
            return Ok(None);
        }
        let pid = bus.get_connection_unix_process_id(name).await?;
        Ok::<_, zbus::Error>(i32::try_from(pid).ok())
    };
    ask.await.map_err(|e| explain(e, "The session bus"))
}

async fn show_toolkit(session: &Connection) -> Result<(), String> {
    if toolkit_process(session).await?.is_none() {
        return programs::start(session, &[TOOLKIT_PROGRAM.to_owned()]).await;
    }
    let show = async { ToolkitAppProxy::new(session).await?.activate("").await };
    show.await.map_err(|e| explain(e, "The app"))
}
