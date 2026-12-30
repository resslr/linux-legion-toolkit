use llt_core::macros;
use zbus::{fdo, interface, message::Header, object_server::SignalEmitter};

use super::{
    Macros,
    control::{Order, Status},
};
use crate::service::to_json;

pub struct Service(pub Macros);

impl Service {
    async fn change(
        &self,
        change: impl FnOnce(&Macros) -> Result<(), String> + Send + 'static,
    ) -> fdo::Result<()> {
        let macros = self.0.clone();
        blocking::unblock(move || change(&macros))
            .await
            .map_err(|problem| fdo::Error::Failed(format!("Nothing was changed. {problem}")))
    }
}

#[interface(name = "io.github.LinuxLegionToolkit.Macros1")]
impl Service {
    fn get_macros(&self) -> fdo::Result<String> {
        to_json(&self.0.document().map_err(fdo::Error::Failed)?)
    }

    async fn save_macros(&self, macros: &str) -> fdo::Result<()> {
        let document = macros::parse(macros).map_err(|problem| {
            fdo::Error::InvalidArgs(format!("The macros were not saved. {problem}"))
        })?;
        self.change(move |macros| macros.save(document, true)).await
    }

    async fn set_enabled(&self, enabled: bool) -> fdo::Result<()> {
        self.change(move |macros| {
            let mut document = macros.document()?;
            document.enabled = enabled;
            macros.save(document, true)
        })
        .await
    }

    fn get_status(&self) -> fdo::Result<String> {
        to_json(&self.0.status())
    }

    fn allow(&self) {
        self.0.send(Order::Allow);
    }

    fn set_recording(&self, recording: bool, #[zbus(header)] header: Header<'_>) {
        let sender = header.sender().map(|name| name.to_owned().into());
        self.0.set_recorder(sender.filter(|_| recording));
    }

    fn stop_macro(&self) {
        self.0.stop(None);
    }

    #[zbus(signal)]
    pub async fn status_changed(emitter: &SignalEmitter<'_>, status: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    pub async fn macros_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

pub fn announce(emitter: &SignalEmitter<'_>, status: &Status) {
    let sent = to_json(status)
        .map_err(|e| e.to_string())
        .and_then(|text| zbus::block_on(emitter.status_changed(&text)).map_err(|e| e.to_string()));
    if let Err(e) = sent {
        eprintln!("could not announce the state of macros: {e}");
    }
}
