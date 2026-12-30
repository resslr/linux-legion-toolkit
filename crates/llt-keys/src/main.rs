mod allowed;
mod board;
mod control;
mod hardware;
mod login;
mod player;
mod service;

use std::{
    env,
    path::PathBuf,
    sync::mpsc::{Receiver, channel, sync_channel},
    time::Instant,
};

use futures_util::StreamExt;
use llt_core::macros::{KEYS_NAME, KEYS_PATH};
use zbus::{Connection, OwnedFd};
use zbus_polkit::policykit1::AuthorityProxy;

use board::Board;
use control::{Control, Order};
use hardware::Hardware;
use login::LoginProxy;
use service::{Orders, Service, announce};

type Failure = Box<dyn std::error::Error>;

fn main() -> Result<(), Failure> {
    let args: Vec<String> = env::args().skip(1).collect();
    let folder = |name, usual: &str| env::var_os(name).unwrap_or_else(|| usual.into());
    let runtime = PathBuf::from(folder("RUNTIME_DIRECTORY", "/run/llt-keys"));
    let state = PathBuf::from(folder("STATE_DIRECTORY", "/var/lib/llt-keys"));
    let mut board = Board::new(Hardware::new()?, runtime.join("changed-keys.json"))?;
    board.repair()?;
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => serve(board, state),
        ["restore"] => Ok(()),
        _ => Err("usage: llt-keys [restore]".into()),
    }
}

fn serve(board: Board<Hardware>, state: PathBuf) -> Result<(), Failure> {
    let (sender, orders) = channel();
    let sender = Orders::new(sender, board.devices.alarm.clone());
    let connection = zbus::block_on(async {
        let connection = Connection::system().await?;
        let polkit = AuthorityProxy::new(&connection).await?;
        let service = Service::new(sender.clone(), polkit, state);
        connection.object_server().at(KEYS_PATH, service).await?;
        connection.request_name(KEYS_NAME).await?;
        zbus::Result::Ok(connection)
    })?;
    let bus = connection.clone();
    let _sleep = connection.spawn("sleep", async move {
        if let Err(e) = watch_sleep(&bus, &sender).await {
            eprintln!("macros do not stop before the laptop sleeps: {e}");
        }
    });
    let bus = connection.clone();
    let control = Control::new(board, move |client, news| announce(&bus, client, news));
    work(control, &orders)?;
    zbus::block_on(connection.release_name(KEYS_NAME))?;
    Ok(())
}

fn work(
    mut control: Control<Hardware, impl Fn(&str, control::News)>,
    orders: &Receiver<Order>,
) -> std::io::Result<()> {
    let start = Instant::now();
    while !control.is_unused(start.elapsed()) {
        let time = control.wait(start.elapsed());
        let plugged = control.board.devices.wait(control.board.open(), time)?;
        let now = start.elapsed();
        if plugged {
            control.plugged(now);
        }
        while let Ok(order) = orders.try_recv() {
            control.handle(order, now);
        }
        control.go_on(now);
    }
    Ok(())
}

async fn watch_sleep(connection: &Connection, orders: &Orders) -> zbus::Result<()> {
    let login = LoginProxy::new(connection).await?;
    let mut signals = login.receive_prepare_for_sleep().await?;
    let mut lock = hold_sleep(&login).await;
    while let Some(signal) = signals.next().await {
        let asleep = signal.args()?.start;
        let (done, wait) = sync_channel(1);
        orders.send(Order::Asleep(asleep, done));
        let _ = blocking::unblock(move || wait.recv()).await;
        lock = if asleep {
            drop(lock);
            None
        } else {
            hold_sleep(&login).await
        };
    }
    Ok(())
}

async fn hold_sleep(login: &LoginProxy<'_>) -> Option<OwnedFd> {
    let lock = login
        .inhibit(
            "sleep",
            "Linux Legion Toolkit",
            "Macros release their keys",
            "delay",
        )
        .await;
    lock.inspect_err(|e| eprintln!("sleep does not wait for macros: {e}"))
        .ok()
}
