use std::{sync::mpsc::Sender, thread, time::Duration};

use futures_util::{
    StreamExt,
    future::{Either, select},
    stream::{BoxStream, select_all},
};
use llt_core::macros::{Document, KEYS_NAME, Progress};
use zbus::{
    Connection,
    fdo::{self, DBusProxy},
    proxy::CacheProperties,
};

use super::control::{Order, State, Trouble};
use crate::desktop::explain;

const THE_HELPER: &str = "The service for macro keys";
const MISSING: &str = "The service for macro keys could not be started. Install the toolkit again.";
const STOPPED: &str = "The service for macro keys stopped, so macros are paused.";

#[zbus::proxy(
    interface = "io.github.LinuxLegionToolkit.Keys1",
    default_service = "io.github.LinuxLegionToolkit.Keys",
    default_path = "/io/github/LinuxLegionToolkit/Keys"
)]
trait Keys {
    fn start(&self, session: u32, document: &str, ask: bool, paused: bool) -> zbus::Result<()>;
    fn end(&self, session: u32) -> zbus::Result<()>;
    fn pause(&self, paused: bool) -> zbus::Result<()>;
    fn play(&self, number: u8, run: u32) -> zbus::Result<()>;
    fn stop(&self) -> zbus::Result<()>;
    #[zbus(signal)]
    fn changed(&self, progress: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    fn ended(&self, run: u32, stopped: bool, problem: &str) -> zbus::Result<()>;
}

#[derive(Debug, Clone, Copy)]
pub struct Pace {
    pub answer: Duration,
    pub retry: Duration,
    pub stable: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            answer: Duration::from_secs(2),
            retry: Duration::from_secs(3),
            stable: Duration::from_secs(60),
        }
    }
}

#[derive(Clone)]
pub struct Helper {
    system: Connection,
    pub pace: Pace,
}

pub fn lost() -> Trouble {
    Trouble {
        state: State::Interrupted,
        message: STOPPED.into(),
    }
}

impl Helper {
    pub fn new(system: Connection) -> Self {
        Self {
            system,
            pace: Pace::default(),
        }
    }

    #[cfg(test)]
    pub fn quick(system: Connection) -> Self {
        Self {
            system,
            pace: Pace {
                answer: Duration::from_millis(500),
                retry: Duration::from_millis(300),
                ..Pace::default()
            },
        }
    }

    async fn keys(&self) -> zbus::Result<KeysProxy<'static>> {
        KeysProxy::builder(&self.system)
            .cache_properties(CacheProperties::No)
            .build()
            .await
    }

    pub async fn events(&self) -> zbus::Result<BoxStream<'static, Order>> {
        let keys = self.keys().await?;
        let changed = keys
            .receive_changed()
            .await?
            .filter_map(|signal| async move {
                let progress: Progress = serde_json::from_str(signal.args().ok()?.progress).ok()?;
                Some(Order::Progress(progress))
            });
        let ended = keys.receive_ended().await?.filter_map(|signal| async move {
            let args = signal.args().ok()?;
            Some(Order::Ended {
                run: args.run,
                stopped: args.stopped,
                problem: args.problem.to_owned(),
            })
        });
        let owners = DBusProxy::new(&self.system)
            .await?
            .receive_name_owner_changed_with_args(&[(0, KEYS_NAME)])
            .await?;
        let lost = owners.filter_map(|change| async move {
            let gone = change.args().is_ok_and(|args| args.new_owner().is_none());
            gone.then_some(Order::Lost)
        });
        Ok(select_all([changed.boxed(), ended.boxed(), lost.boxed()]).boxed())
    }

    pub fn start(
        &self,
        link: u32,
        document: &Document,
        ask: bool,
        paused: bool,
        orders: Sender<Order>,
    ) {
        let (helper, text) = (self.clone(), serde_json::to_string(document));
        thread::spawn(move || {
            let started = zbus::block_on(async {
                let text = text.map_err(|e| zbus::Error::Failure(e.to_string()))?;
                let keys = helper.keys().await?;
                keys.start(link, &text, ask, paused).await
            });
            let result = started.map_err(trouble);
            let _ = orders.send(Order::Opened { link, result });
        });
    }

    fn quickly(
        &self,
        call: impl AsyncFnOnce(KeysProxy<'static>) -> zbus::Result<()>,
    ) -> Result<(), Trouble> {
        let patience = self.pace.answer;
        let asked = async { call(self.keys().await?).await };
        let late = blocking::unblock(move || thread::sleep(patience));
        let answer = zbus::block_on(async {
            match select(Box::pin(asked), late).await {
                Either::Left((answer, _)) => Some(answer),
                Either::Right(_) => None,
            }
        });
        answer.ok_or_else(lost)?.map_err(trouble)
    }

    pub fn end(&self, link: u32) -> Result<(), Trouble> {
        self.quickly(async move |keys| keys.end(link).await)
    }

    pub fn pause(&self, paused: bool) -> Result<(), Trouble> {
        self.quickly(async move |keys| keys.pause(paused).await)
    }

    pub fn play(&self, number: u8, run: u32) -> Result<(), Trouble> {
        self.quickly(async move |keys| keys.play(number, run).await)
    }

    pub fn stop(&self) -> Result<(), Trouble> {
        self.quickly(async |keys| keys.stop().await)
    }
}

fn trouble(e: zbus::Error) -> Trouble {
    let failed = |message: String| Trouble {
        state: State::Failed,
        message,
    };
    let cannot_start = |name: &str| {
        name.starts_with("org.freedesktop.systemd1.")
            || name.starts_with("org.freedesktop.DBus.Error.Spawn.")
    };
    match e {
        zbus::Error::FDO(e) => match *e {
            fdo::Error::AccessDenied(message) => Trouble {
                state: State::NotAllowed,
                message,
            },
            fdo::Error::NoReply(_) | fdo::Error::Disconnected(_) => lost(),
            fdo::Error::ServiceUnknown(_)
            | fdo::Error::NameHasNoOwner(_)
            | fdo::Error::SpawnServiceNotFound(_)
            | fdo::Error::SpawnChildExited(_)
            | fdo::Error::SpawnFailed(_) => failed(MISSING.into()),
            e => failed(explain(e.into(), THE_HELPER)),
        },
        zbus::Error::MethodError(name, _, _) if cannot_start(&name) => failed(MISSING.into()),
        e => failed(explain(e, THE_HELPER)),
    }
}
