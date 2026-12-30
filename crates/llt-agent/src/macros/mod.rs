mod control;
mod helper;
mod retries;
mod service;

#[cfg(test)]
mod bus_tests;

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        mpsc::{RecvTimeoutError, Sender, channel, sync_channel},
    },
    thread,
    time::Duration,
};

use llt_core::macros::{self, Document};
use zbus::{Connection, names::OwnedUniqueName, object_server::SignalEmitter};

use crate::{
    engine::Outcome,
    file::{self, Kept},
    service::OBJECT_PATH,
};
use control::{Control, Order, Status};
pub use helper::Helper;
pub use service::Service;
use service::ServiceSignals;

const STOPPING: &str = "The macros service is stopping.";
const BUSY: &str = "Macros did not answer in time.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Enable(bool),
    Toggle,
    Play(u8),
}

#[derive(Clone)]
pub struct Macros {
    saved: Arc<Mutex<Kept<Document>>>,
    patience: Duration,
    status: Arc<Mutex<Status>>,
    orders: Sender<Order>,
    emitter: SignalEmitter<'static>,
}

impl Action {
    pub fn read(text: &str) -> Self {
        match text {
            "on" => Self::Enable(true),
            "off" => Self::Enable(false),
            "toggle" => Self::Toggle,
            play => Self::Play(
                play.strip_prefix("play-")
                    .and_then(|number| number.parse().ok())
                    .unwrap_or_default(),
            ),
        }
    }

    pub fn names() -> Vec<(&'static str, &'static str)> {
        vec![
            ("on", "On"),
            ("off", "Off"),
            ("toggle", "Toggle"),
            ("play-0", "Play macro 0"),
            ("play-1", "Play macro 1"),
            ("play-2", "Play macro 2"),
            ("play-3", "Play macro 3"),
            ("play-4", "Play macro 4"),
            ("play-5", "Play macro 5"),
            ("play-6", "Play macro 6"),
            ("play-7", "Play macro 7"),
            ("play-8", "Play macro 8"),
            ("play-9", "Play macro 9"),
        ]
    }
}

impl Macros {
    pub fn start(file: PathBuf, helper: Helper, session: Connection) -> zbus::Result<Self> {
        if let Err(e) = file::remove(&file.with_file_name("macros-permission.json")) {
            eprintln!("{e}");
        }
        let kept = Kept::new(file, |path| {
            file::load_as(path, "The macros", macros::parse)
        });
        let first = Arc::new(kept.value.clone());
        let (orders, received) = channel();
        let emitter = SignalEmitter::new(&session, OBJECT_PATH)?.into_owned();
        let macros = Self {
            saved: Arc::new(Mutex::new(kept)),
            patience: helper.pace.answer,
            status: Arc::default(),
            orders: orders.clone(),
            emitter: emitter.clone(),
        };
        let status = Arc::clone(&macros.status);
        let announce = move |new: &Status| {
            status
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone_from(new);
            service::announce(&emitter, new);
        };
        macros.send(Order::Use {
            document: first,
            ask: false,
        });
        let control = Control::new(helper, session, orders, announce);
        thread::spawn(move || control.work(&received));
        Ok(macros)
    }

    fn send(&self, order: Order) {
        if self.orders.send(order).is_err() {
            eprintln!("{STOPPING}");
        }
    }

    fn saved(&self) -> MutexGuard<'_, Kept<Document>> {
        self.saved.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn status(&self) -> Status {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_locked(&self, locked: bool) {
        self.send(Order::Locked(locked));
    }

    pub fn set_foreground(&self, foreground: bool) {
        self.send(Order::Foreground(foreground));
    }

    pub fn set_asleep(&self, asleep: bool) {
        self.send(Order::Asleep(asleep));
    }

    fn set_recorder(&self, recorder: Option<OwnedUniqueName>) {
        self.send(Order::Recording(recorder));
    }

    pub fn stop(&self, number: Option<u8>) {
        self.send(Order::Stop(number));
    }

    pub fn play(
        &self,
        number: u8,
        ended: impl FnOnce(Outcome) + Send + 'static,
    ) -> Result<(), String> {
        let (answer, answered) = sync_channel(0);
        let ended = Box::new(ended);
        self.send(Order::Play {
            number,
            answer,
            ended,
        });
        answered.recv_timeout(self.patience).map_err(|e| match e {
            RecvTimeoutError::Timeout => BUSY.to_owned(),
            RecvTimeoutError::Disconnected => STOPPING.to_owned(),
        })?
    }

    pub fn recorded(&self) -> BTreeSet<u8> {
        self.saved().value.numbers()
    }

    fn document(&self) -> Result<Document, String> {
        let mut saved = self.saved();
        if saved.repaired() {
            self.start_using(&saved.value, false);
        }
        match &saved.problem {
            Some(problem) => Err(problem.clone()),
            None => Ok(saved.value.clone()),
        }
    }

    fn start_using(&self, document: &Document, ask: bool) {
        self.send(Order::Use {
            document: Arc::new(document.clone()),
            ask,
        });
    }

    pub fn change(&self, action: Action) -> Result<(), String> {
        let mut document = self.document()?;
        document.enabled = match action {
            Action::Enable(enabled) => enabled,
            Action::Toggle => !document.enabled,
            Action::Play(number) => return self.play(number, |_| ()),
        };
        self.save(document, false)
    }

    fn save(&self, document: Document, ask: bool) -> Result<(), String> {
        let mut saved = self.saved();
        if saved.repaired() {
            self.start_using(&saved.value, false);
            return Err("The macros file was repaired, so its macros are in use again.".into());
        }
        let kept = document.clone();
        saved.replace(document, &kept)?;
        self.start_using(&kept, ask);
        if let Err(e) = zbus::block_on(self.emitter.macros_changed()) {
            eprintln!("could not announce changed macros: {e}");
        }
        Ok(())
    }
}
