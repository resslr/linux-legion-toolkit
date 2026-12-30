use std::time::Duration;

use zbus::{connection, fdo::DBusProxy, proxy::CacheProperties};

const NAME: &str = "net.hadess.PowerProfiles";
const TIMEOUT: Duration = Duration::from_secs(5);

#[zbus::proxy(
    interface = "net.hadess.PowerProfiles",
    default_service = "net.hadess.PowerProfiles",
    default_path = "/net/hadess/PowerProfiles"
)]
trait PowerProfiles {
    #[zbus(property)]
    fn set_active_profile(&self, profile: &str) -> zbus::Result<()>;
}

pub fn switch(mode: &str) {
    if let Some(profile) = profile(mode)
        && let Err(e) = zbus::block_on(activate(profile))
    {
        eprintln!("the power profile service did not switch to {profile}: {e}");
    }
}

fn profile(mode: &str) -> Option<&'static str> {
    match mode {
        "quiet" => Some("power-saver"),
        "balance" => Some("balanced"),
        "performance" => Some("performance"),
        _ => None,
    }
}

async fn activate(profile: &str) -> zbus::Result<()> {
    let connection = connection::Builder::system()
        .method_timeout(TIMEOUT)
        .build()
        .await?;
    let bus = DBusProxy::new(&connection).await?;
    if !bus.name_has_owner(NAME.try_into()?).await? {
        return Ok(());
    }
    let service = PowerProfilesProxy::builder(&connection)
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    service.set_active_profile(profile).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_modes_the_service_knows_are_passed_on() {
        assert_eq!(profile("quiet"), Some("power-saver"));
        assert_eq!(profile("extreme"), None);
        assert_eq!(profile("godmode"), None);
    }
}
