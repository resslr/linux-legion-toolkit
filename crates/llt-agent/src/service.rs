use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
        mpsc::Sender,
    },
};

use serde::Serialize;
use zbus::{fdo, interface, object_server::SignalEmitter};

use crate::{
    advice::Adviser,
    catalog::Catalog,
    display::{self, Setting},
    engine::Message,
    file::{self, Kept},
    host::Laptop,
    journal::{Journal, Reporter, Run},
    rules::{self, Document, Program},
    session::DesktopSession,
};

pub const BUS_NAME: &str = "io.github.LinuxLegionToolkit.Agent";
pub const OBJECT_PATH: &str = "/io/github/LinuxLegionToolkit/Agent";

type Saved = Kept<(Document, Program)>;

#[derive(Clone)]
pub struct Agent {
    laptop: Arc<Laptop>,
    saved: Arc<Mutex<Saved>>,
    messages: Sender<Message>,
    journal: Arc<Journal>,
    ids: Arc<AtomicU64>,
    catalog: Arc<Mutex<Option<Arc<Catalog>>>>,
}

impl Agent {
    pub fn new(
        laptop: Arc<Laptop>,
        file: PathBuf,
        messages: Sender<Message>,
        journal: Arc<Journal>,
        ids: Arc<AtomicU64>,
    ) -> Result<Self, String> {
        let saved = Saved::new(file, file::load);
        let program = saved.value.1.clone();
        let agent = Self {
            laptop,
            saved: Arc::new(Mutex::new(saved)),
            messages,
            journal,
            ids,
            catalog: Arc::default(),
        };
        agent.send(Message::Rules(program))?;
        Ok(agent)
    }

    fn saved(&self) -> MutexGuard<'_, Saved> {
        self.saved.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn send(&self, message: Message) -> Result<(), String> {
        self.messages
            .send(message)
            .map_err(|_| "The automation service is stopping.".to_owned())
    }

    fn use_repaired_file(&self, saved: &mut Saved) -> Result<bool, String> {
        let repaired = saved.repaired();
        if repaired {
            self.send(Message::Rules(saved.value.1.clone()))?;
        }
        Ok(repaired)
    }

    fn save(&self, document: Document, program: Program) -> Result<(), String> {
        let mut saved = self.saved();
        if self.use_repaired_file(&mut saved)? {
            return Err("The actions file was repaired, so its actions are in use again.".into());
        }
        let kept = document.clone();
        saved.replace((document, program.clone()), &kept)?;
        self.send(Message::Rules(program))
    }

    async fn read_catalog(&self) -> Arc<Catalog> {
        let catalog = Arc::new(Catalog::read(&self.laptop).await);
        *self.last_catalog() = Some(Arc::clone(&catalog));
        catalog
    }

    fn last_catalog(&self) -> MutexGuard<'_, Option<Arc<Catalog>>> {
        self.catalog.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub fn to_json(value: &impl Serialize) -> fdo::Result<String> {
    serde_json::to_string(value).map_err(|e| fdo::Error::Failed(e.to_string()))
}

#[interface(name = "io.github.LinuxLegionToolkit.Agent1")]
impl Agent {
    fn get_rules(&self) -> fdo::Result<String> {
        let mut saved = self.saved();
        self.use_repaired_file(&mut saved)
            .map_err(fdo::Error::Failed)?;
        match &saved.problem {
            Some(problem) => Err(fdo::Error::Failed(problem.clone())),
            None => to_json(&saved.value.0),
        }
    }

    async fn save_rules(
        &self,
        rules: &str,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<String> {
        let refused = |problem: String| format!("The actions were not saved. {problem}");
        let (document, program) =
            rules::read(rules).map_err(|problem| fdo::Error::InvalidArgs(refused(problem)))?;
        let agent = self.clone();
        let copy = (document.clone(), program.clone());
        blocking::unblock(move || agent.save(copy.0, copy.1))
            .await
            .map_err(|problem| fdo::Error::Failed(refused(problem)))?;
        emitter.rules_changed().await?;
        let mut warnings = Adviser::new(&program).all(&document);
        if !document.rules.is_empty() {
            warnings.extend(self.read_catalog().await.warnings(&document));
        }
        to_json(&warnings)
    }

    async fn get_warnings(&self) -> fdo::Result<String> {
        let (document, program) = self.saved().value.clone();
        let mut warnings = Adviser::new(&program).all(&document);
        if !document.rules.is_empty() {
            let last = self.last_catalog().clone();
            let catalog = match last {
                Some(catalog) => catalog,
                None => self.read_catalog().await,
            };
            warnings.extend(catalog.warnings(&document));
        }
        to_json(&warnings)
    }

    fn check_rule(&self, rule: &str) -> fdo::Result<String> {
        let rule = rules::parse_draft(rule).map_err(fdo::Error::InvalidArgs)?;
        let program = self.saved().value.1.clone();
        to_json(&Adviser::new(&program).one(&rule))
    }

    fn run_rule(&self, name: &str) -> fdo::Result<u64> {
        if !self.saved().value.0.rules.iter().any(|r| r.name == name) {
            return Err(fdo::Error::InvalidArgs(format!(
                "Nothing was run. There is no action {name:?}."
            )));
        }
        let id = self.ids.fetch_add(1, Ordering::Relaxed);
        self.send(Message::Run {
            id,
            rule: name.to_owned(),
        })
        .map_err(fdo::Error::Failed)?;
        Ok(id)
    }

    fn stop_rule(&self, name: &str) -> fdo::Result<()> {
        self.send(Message::Stop(name.to_owned()))
            .map_err(fdo::Error::Failed)
    }

    async fn get_catalog(&self) -> fdo::Result<String> {
        to_json(&*self.read_catalog().await)
    }

    async fn get_display(&self) -> fdo::Result<String> {
        to_json(&display::read(&self.laptop).await)
    }

    async fn set_display(&self, name: &str, value: &str) -> fdo::Result<()> {
        let setting = Setting::parse(name, value).map_err(fdo::Error::InvalidArgs)?;
        let changed = self
            .laptop
            .built_in_display(move |display| display.set(setting));
        changed.await.map(|_| ()).map_err(fdo::Error::Failed)
    }

    async fn turn_off_displays(&self) -> fdo::Result<()> {
        let turned_off = self.laptop.ask_desktop(DesktopSession::turn_off_displays);
        turned_off.await.map_err(fdo::Error::Failed)
    }

    fn get_runs(&self) -> fdo::Result<String> {
        to_json(&self.journal.newest_first())
    }

    #[zbus(signal)]
    pub async fn run_changed(emitter: &SignalEmitter<'_>, run: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    pub async fn rules_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    pub async fn devices_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

pub struct Publisher {
    pub journal: Arc<Journal>,
    pub emitter: SignalEmitter<'static>,
}

impl Reporter for Publisher {
    fn report(&self, run: &Run) {
        self.journal.record(run);
        let sent = serde_json::to_string(run)
            .map_err(|e| e.to_string())
            .and_then(|text| {
                zbus::block_on(self.emitter.run_changed(&text)).map_err(|e| e.to_string())
            });
        if let Err(e) = sent {
            eprintln!("could not announce a run: {e}");
        }
    }
}
