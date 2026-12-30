mod advice;
mod catalog;
mod causes;
mod clock;
mod closing;
mod connectors;
mod desktop;
mod desktop_step;
mod engine;
mod file;
mod host;
mod journal;
mod locks;
mod macros;
mod mutter;
mod niri;
mod pace;
mod processes;
mod programs;
mod radios;
mod rfkill;
mod rules;
mod screens;
mod service;
mod session;
mod sound;
mod spec;
mod start;
mod step;
mod sun;
mod tool;
mod trigger;
mod usb;
mod watch;
mod watching;
mod wayland;
mod wifi;
mod world;
mod x11;

#[cfg(test)]
mod bus_tests;
#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod stand_in;

use std::{
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{Arc, atomic::AtomicBool, mpsc::channel},
    thread,
    time::Duration,
};

use llt_core::Sysfs;
use zbus::{Connection, connection, object_server::SignalEmitter};

use crate::{
    clock::SystemClock,
    engine::{Engine, Message},
    host::{Laptop, SharedLaptop},
    journal::Journal,
    macros::{Helper, Macros},
    rfkill::Rfkill,
    service::{Agent, BUS_NAME, OBJECT_PATH, Publisher},
    session::DesktopSession,
    sound::Tools,
    start::NO_DESKTOP,
    watch::Watch,
};

const WITHOUT_DESKTOP: u8 = 3;
const CHANGE_TIMEOUT: Duration = Duration::from_secs(120);

fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] if !start::is_in_a_desktop() => {
            eprintln!("{NO_DESKTOP}");
            return Ok(ExitCode::from(WITHOUT_DESKTOP));
        }
        [] => zbus::block_on(run(false))?,
        ["--session"] => zbus::block_on(run(true))?,
        ["--start"] => zbus::block_on(start_service())?,
        _ => return Err("usage: llt-agent [--start | --session]".into()),
    }
    Ok(ExitCode::SUCCESS)
}

async fn start_service() -> Result<(), Box<dyn std::error::Error>> {
    let (system, session) = (Connection::system().await?, Connection::session().await?);
    Ok(start::start(&system, &session).await?)
}

async fn run(test_service: bool) -> Result<(), Box<dyn std::error::Error>> {
    let system = connection::Builder::system()
        .method_timeout(CHANGE_TIMEOUT)
        .build()
        .await?;
    let session = connection::Builder::session()
        .method_timeout(CHANGE_TIMEOUT)
        .build()
        .await?;
    let login = watch::login_session(&system).await.unwrap_or_default();
    let toolkit = if test_service { &session } else { &system }.clone();
    let path = env::var_os("PATH").unwrap_or_default();
    let rules = file::default_path()?;
    let find = |tool: &str| programs::find(tool, None, &path).ok();
    let sys = Sysfs::default();
    let laptop = Arc::new(Laptop {
        proc: "/proc".into(),
        toolkit,
        system,
        session: session.clone(),
        desktop: DesktopSession::of_the_environment(
            session.clone(),
            sys.clone(),
            find("kscreen-doctor"),
        ),
        sys,
        sound_tools: Tools::find(find),
        sounds: Default::default(),
        rfkill: Rfkill {
            sys: Sysfs::default(),
            device: "/dev/rfkill".into(),
        },
        before_airplane_mode: Default::default(),
        in_foreground: AtomicBool::new(true),
        sleep_lock: Default::default(),
        macros: Macros::start(
            rules.with_file_name("macros.json"),
            Helper::new(Connection::system().await?),
            session.clone(),
        )?,
        state: env::var_os("STATE_DIRECTORY").map(Into::into),
    });
    let watch = serve(&session, laptop, rules, first_start(&login)).await?;
    let emitter = SignalEmitter::new(&session, OBJECT_PATH)?.into_owned();
    watch::devices(watch.messages.clone(), move || {
        if let Err(e) = zbus::block_on(Agent::devices_changed(&emitter)) {
            eprintln!("could not announce a USB device: {e}");
        }
    });
    watch.messages.send(Message::HardwareChanged)?;
    eprintln!("llt-agent {} ready", env!("CARGO_PKG_VERSION"));
    watch.forward().await;
    Err("the connection to the desktop or the system ended".into())
}

async fn serve(
    session: &Connection,
    laptop: Arc<Laptop>,
    file: PathBuf,
    startup: bool,
) -> Result<Watch, Box<dyn std::error::Error>> {
    let (sender, receiver) = channel();
    let (journal, ids) = (Arc::new(Journal::default()), Arc::default());
    let agent = Agent::new(
        Arc::clone(&laptop),
        file,
        sender.clone(),
        Arc::clone(&journal),
        Arc::clone(&ids),
    )?;
    session.object_server().at(OBJECT_PATH, agent).await?;
    let macros = macros::Service(laptop.macros.clone());
    session.object_server().at(OBJECT_PATH, macros).await?;
    session.request_name(BUS_NAME).await?;
    let publisher = Publisher {
        journal,
        emitter: SignalEmitter::new(session, OBJECT_PATH)?.into_owned(),
    };
    let engine = Engine::new(
        SharedLaptop::new(Arc::clone(&laptop), sender.clone()),
        SystemClock::new(),
        publisher,
        ids,
    );
    thread::spawn(move || engine.work(&receiver));
    let watch = Watch::start(laptop, sender.clone()).await;
    sender.send(Message::Ready { startup })?;
    Ok(watch)
}

fn first_start(session: &str) -> bool {
    is_first_start(env::var_os("RUNTIME_DIRECTORY").as_deref(), session)
}

fn is_first_start(runtime: Option<&OsStr>, session: &str) -> bool {
    let Some(marker) = runtime.map(|dir| Path::new(dir).join("started")) else {
        return true;
    };
    let last = fs::read_to_string(&marker).ok();
    if let Err(e) = fs::write(&marker, session) {
        eprintln!("{}: {e}", marker.display());
    }
    last.is_none_or(|last| start::is_new_login(&last, session))
}
