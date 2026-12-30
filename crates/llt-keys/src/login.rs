use futures_util::{
    StreamExt,
    stream::{BoxStream, select_all},
};
use zbus::{Connection, OwnedFd, OwnedObjectPath, fdo::DBusProxy, names::UniqueName};

use crate::control::Presence;

const SEAT: &str = "seat0";

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
pub trait Login {
    fn get_user(&self, user: u32) -> zbus::Result<OwnedObjectPath>;

    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::Result<OwnedFd>;

    #[zbus(signal)]
    fn prepare_for_sleep(&self, start: bool) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.User",
    default_service = "org.freedesktop.login1"
)]
trait User {
    #[zbus(property)]
    fn display(&self) -> zbus::Result<(String, OwnedObjectPath)>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1"
)]
trait Session {
    #[zbus(property)]
    fn active(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn locked_hint(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn remote(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn seat(&self) -> zbus::Result<(String, OwnedObjectPath)>;
}

pub struct Desk(SessionProxy<'static>);

impl Desk {
    pub async fn of(connection: &Connection, user: u32) -> zbus::Result<Option<Self>> {
        let login = LoginProxy::new(connection).await?;
        let user = UserProxy::builder(connection)
            .path(login.get_user(user).await?)
            .build()
            .await?;
        let (id, path) = user.display().await?;
        if id.is_empty() {
            return Ok(None);
        }
        let session = SessionProxy::builder(connection).path(path).build().await?;
        let here = !session.remote().await? && session.seat().await?.0 == SEAT;
        Ok(here.then_some(Self(session)))
    }

    pub async fn presence(&self) -> zbus::Result<Presence> {
        Ok(Presence {
            active: self.0.active().await?,
            locked: self.0.locked_hint().await?,
        })
    }

    pub async fn changes(&self) -> BoxStream<'static, ()> {
        let active = self.0.receive_active_changed().await;
        let locked = self.0.receive_locked_hint_changed().await;
        select_all([active.map(|_| ()).boxed(), locked.map(|_| ()).boxed()]).boxed()
    }
}

pub async fn gone(
    connection: &Connection,
    name: UniqueName<'static>,
) -> zbus::Result<BoxStream<'static, ()>> {
    let bus = DBusProxy::new(connection).await?;
    let owners = bus
        .receive_name_owner_changed_with_args(&[(0, name.as_str())])
        .await?;
    let present = bus.name_has_owner(name.clone().into()).await?;
    let gone = owners.filter_map(|change| async move {
        let gone = change.args().is_ok_and(|args| args.new_owner().is_none());
        gone.then_some(())
    });
    let already = futures_util::stream::iter((!present).then_some(()));
    Ok(already.chain(gone).boxed())
}
