use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU32, Ordering},
        mpsc::{Sender, sync_channel},
    },
    thread,
    time::Duration,
};

use futures_util::{
    StreamExt,
    future::{AbortHandle, abortable},
    stream::select,
};
use llt_core::macros::{self, Document, KEYS_PATH};
use zbus::{
    Connection, fdo, fdo::DBusProxy, interface, message::Header, names::UniqueName,
    object_server::SignalEmitter,
};
use zbus_polkit::policykit1::{AuthorityProxy, CheckAuthorizationFlags, Subject};

use crate::{
    allowed::Allowed,
    control::{End, News, Order, Request},
    hardware::Alarm,
    login::{self, Desk},
};

const TYPE_ACTION: &str = "io.github.LinuxLegionToolkit.type";
const UNTIL_THE_DESKTOP_KNOWS_THE_KEYBOARD: Duration = Duration::from_millis(700);
const NOT_HERE: &str = "Macros only play for the user who sits at the laptop.";
const NEW: &str = "These macros are new, so your password is needed before they can play.";
const REFUSED: &str = "The password was not accepted, so these macros do not play.";
const DISMISSED: &str = "The password was not entered, so these macros do not play.";
const TURNED_OFF: &str = "Macros were turned off meanwhile.";
const NOBODY_ASKS: &str = "Your desktop did not show a password window, so these macros do not play. Start its polkit authentication agent, then try again.";

#[derive(Clone)]
pub struct Orders {
    sender: Sender<Order>,
    alarm: Arc<Alarm>,
}

impl Orders {
    pub fn new(sender: Sender<Order>, alarm: Arc<Alarm>) -> Self {
        Self { sender, alarm }
    }

    pub fn send(&self, order: Order) {
        if self.sender.send(order).is_err() {
            eprintln!("the service is stopping");
        }
        self.alarm.ring();
    }
}

type Questions = HashMap<String, (u32, AbortHandle)>;

pub struct Service {
    orders: Orders,
    polkit: AuthorityProxy<'static>,
    allowed: PathBuf,
    questions: Mutex<Questions>,
    asked: AtomicU32,
}

fn sender(header: &Header<'_>) -> fdo::Result<UniqueName<'static>> {
    let sender = header.sender().map(|name| name.to_owned());
    sender.ok_or_else(|| fdo::Error::AccessDenied("The sender is unknown.".into()))
}

fn failed(what: &str) -> impl Fn(zbus::Error) -> fdo::Error {
    move |e| fdo::Error::Failed(format!("{what}: {e}."))
}

fn denied(problem: impl Into<String>) -> fdo::Error {
    fdo::Error::AccessDenied(problem.into())
}

#[interface(name = "io.github.LinuxLegionToolkit.Keys1")]
impl Service {
    async fn start(
        &self,
        session: u32,
        document: &str,
        ask: bool,
        paused: bool,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> fdo::Result<()> {
        let client = sender(&header)?;
        let bus = DBusProxy::new(connection).await?;
        let user = bus.get_connection_unix_user(client.clone().into()).await?;
        let unknown = failed("The login service did not answer");
        let desk = Desk::of(connection, user).await.map_err(&unknown)?;
        let desk = desk.ok_or_else(|| denied(NOT_HERE))?;
        if !desk.presence().await.map_err(&unknown)?.active {
            return Err(denied(NOT_HERE));
        }
        let document = macros::parse(document).map_err(fdo::Error::InvalidArgs)?;
        if document.macros.is_empty() {
            return Err(fdo::Error::InvalidArgs("There are no macros.".into()));
        }
        let name = client.to_string();
        self.order(|answer| Order::Claim {
            client: name.clone(),
            session,
            answer,
        })
        .await?;
        let started = self
            .start_for(
                client, session, user, desk, document, ask, paused, &header, connection,
            )
            .await;
        if started.is_err() {
            self.orders.send(Order::End(name, session));
        }
        started
    }

    fn end(&self, session: u32, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        let name = sender(&header)?.to_string();
        let questions = self.questions();
        if let Some((_, question)) = questions.get(&name).filter(|(asked, _)| *asked <= session) {
            question.abort();
        }
        drop(questions);
        self.orders.send(Order::End(name, session));
        Ok(())
    }

    fn pause(&self, paused: bool, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        let name = sender(&header)?.to_string();
        self.orders.send(Order::Pause(name, paused));
        Ok(())
    }

    fn play(&self, number: u8, run: u32, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        let client = sender(&header)?.to_string();
        self.orders.send(Order::Play {
            client,
            number,
            run,
        });
        Ok(())
    }

    fn stop(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.orders.send(Order::Stop(sender(&header)?.to_string()));
        Ok(())
    }

    #[zbus(signal)]
    async fn changed(emitter: &SignalEmitter<'_>, progress: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn ended(
        emitter: &SignalEmitter<'_>,
        run: u32,
        stopped: bool,
        problem: &str,
    ) -> zbus::Result<()>;
}

impl Service {
    pub fn new(orders: Orders, polkit: AuthorityProxy<'static>, allowed: PathBuf) -> Self {
        Self {
            orders,
            polkit,
            allowed,
            questions: Mutex::default(),
            asked: AtomicU32::default(),
        }
    }

    fn questions(&self) -> MutexGuard<'_, Questions> {
        self.questions.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn forget_question(&self, client: &str, session: u32) {
        let mut questions = self.questions();
        if questions
            .get(client)
            .is_some_and(|(asked, _)| *asked == session)
        {
            questions.remove(client);
        }
    }

    async fn order(&self, order: impl FnOnce(crate::control::Answer) -> Order) -> fdo::Result<()> {
        let (answer, answered) = sync_channel(1);
        self.orders.send(order(answer));
        let answer = blocking::unblock(move || answered.recv()).await;
        answer
            .map_err(|_| fdo::Error::Failed("The service is stopping.".into()))?
            .map_err(fdo::Error::Failed)
    }

    #[expect(clippy::too_many_arguments)]
    async fn start_for(
        &self,
        client: UniqueName<'static>,
        session: u32,
        user: u32,
        desk: Desk,
        document: Document,
        ask: bool,
        paused: bool,
        header: &Header<'_>,
        connection: &Connection,
    ) -> fdo::Result<()> {
        let unknown = failed("The login service did not answer");
        let mut gone = login::gone(connection, client.clone())
            .await
            .map_err(failed("The system bus did not answer"))?;
        let changes = desk.changes().await;
        let new = Allowed::of(&self.allowed, user).new_numbers(&document);
        if !new.is_empty() {
            let present = desk.presence().await.map_err(&unknown)?;
            if !ask || present.locked {
                return Err(denied(NEW));
            }
            let vanished = async {
                gone.next().await;
            };
            self.ask(&client, session, &new, header, vanished).await?;
            let saved = Allowed::of(&self.allowed, user).add(&document);
            saved.map_err(|e| {
                eprintln!("the permission was not saved: {e}");
                fdo::Error::Failed("The permission could not be saved.".into())
            })?;
        }
        let present = desk.presence().await.map_err(&unknown)?;
        let name = client.to_string();
        let (orders, watched) = (self.orders.clone(), name.clone());
        let watch = connection.spawn("client", async move {
            let mut events = select(changes.map(|()| true), gone.map(|()| false));
            while let Some(true) = events.next().await {
                let present = desk.presence().await.unwrap_or_default();
                orders.send(Order::Presence(watched.clone(), present));
            }
            orders.send(Order::End(watched, u32::MAX));
        });
        self.order(|answer| {
            let request = Request {
                client: name,
                session,
                document,
                paused,
                present,
                watch: Box::new(watch),
            };
            Order::Start(Box::new(request), answer)
        })
        .await?;
        blocking::unblock(|| thread::sleep(UNTIL_THE_DESKTOP_KNOWS_THE_KEYBOARD)).await;
        Ok(())
    }

    async fn ask(
        &self,
        client: &UniqueName<'static>,
        session: u32,
        new: &[u8],
        header: &Header<'_>,
        vanished: impl Future<Output = ()>,
    ) -> fdo::Result<()> {
        let subject = Subject::new_for_message_header(header).map_err(|e| denied(e.to_string()))?;
        let message = question(new);
        let details = HashMap::from([("polkit.message", message.as_str())]);
        let id = format!("macros-{}", self.asked.fetch_add(1, Ordering::Relaxed));
        let check = self.polkit.check_authorization(
            &subject,
            TYPE_ACTION,
            &details,
            CheckAuthorizationFlags::ALLOW_USER_INTERACTION,
            &id,
        );
        let (check, handle) = abortable(check);
        let earlier = self
            .questions()
            .insert(client.to_string(), (session, handle.clone()));
        if let Some((_, earlier)) = earlier {
            earlier.abort();
        }
        let vanished = async {
            vanished.await;
            handle.abort();
            std::future::pending::<()>().await;
        };
        let answer = futures_util::future::select(Box::pin(check), Box::pin(vanished)).await;
        self.forget_question(client.as_str(), session);
        let futures_util::future::Either::Left((answer, _)) = answer else {
            return Err(denied(TURNED_OFF));
        };
        let Ok(answer) = answer else {
            if let Err(e) = self.polkit.cancel_check_authorization(&id).await {
                eprintln!("the question for the password stays open: {e}");
            }
            return Err(denied(TURNED_OFF));
        };
        let result = answer.map_err(failed("The permission check failed"))?;
        if result.is_authorized {
            eprintln!("the user allowed the macros on {new:?}");
            Ok(())
        } else if result.is_challenge {
            Err(denied(NOBODY_ASKS))
        } else if result.details.contains_key("polkit.dismissed") {
            Err(denied(DISMISSED))
        } else {
            Err(denied(REFUSED))
        }
    }
}

fn question(new: &[u8]) -> String {
    let numbers: Vec<_> = new.iter().map(u8::to_string).collect();
    match numbers.split_last() {
        Some((last, first)) if !first.is_empty() => format!(
            "Authentication is required so that the new macros {} and {last} can type for you.",
            first.join(", ")
        ),
        _ => format!(
            "Authentication is required so that the new macro {} can type for you.",
            numbers.concat()
        ),
    }
}

pub fn announce(connection: &Connection, client: &str, news: News) {
    let send = async {
        let emitter =
            SignalEmitter::new(connection, KEYS_PATH)?.set_destination(client.try_into()?);
        match news {
            News::Progress(progress) => {
                let text = serde_json::to_string(&progress).unwrap_or_default();
                Service::changed(&emitter, &text).await
            }
            News::Ended { run, how } => {
                let (stopped, problem) = match how {
                    End::Played => (false, String::new()),
                    End::Stopped => (true, String::new()),
                    End::Failed(problem) => (false, problem),
                };
                Service::ended(&emitter, run, stopped, &problem).await
            }
        }
    };
    if let Err(e) = zbus::block_on(send) {
        eprintln!("the toolkit was not told what macros do: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::question;

    #[test]
    fn the_question_names_the_new_macros() {
        assert!(question(&[7]).contains("the new macro 7 can type"));
        assert!(question(&[1, 7, 9]).contains("the new macros 1, 7 and 9 can type"));
    }
}
