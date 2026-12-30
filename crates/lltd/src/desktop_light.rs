use std::time::Duration;

use llt_core::white_backlight::Request;
use zbus::{OwnedObjectPath, connection, fdo::DBusProxy, proxy::CacheProperties};

const NAME: &str = "org.freedesktop.UPower";
const TIMEOUT: Duration = Duration::from_secs(5);

#[zbus::proxy(
    interface = "org.freedesktop.UPower",
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower"
)]
trait Upower {
    fn enumerate_kbd_backlights(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
}

#[zbus::proxy(
    interface = "org.freedesktop.UPower.KbdBacklight",
    default_service = "org.freedesktop.UPower"
)]
trait KbdBacklight {
    fn set_brightness(&self, value: i32) -> zbus::Result<()>;
    #[zbus(property)]
    fn native_path(&self) -> zbus::Result<String>;
}

pub fn set(request: &Request) {
    if let Err(e) = zbus::block_on(ask(request)) {
        eprintln!("UPower did not set the keyboard backlight: {e}");
    }
}

async fn ask(request: &Request) -> zbus::Result<()> {
    let connection = connection::Builder::system()
        .method_timeout(TIMEOUT)
        .build()
        .await?;
    let bus = DBusProxy::new(&connection).await?;
    if !bus.name_has_owner(NAME.try_into()?).await? {
        return Ok(());
    }
    let service = UpowerProxy::builder(&connection)
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    for path in service.enumerate_kbd_backlights().await? {
        let light = KbdBacklightProxy::builder(&connection)
            .path(path)
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        if is_light(&light.native_path().await?, &request.light) {
            return light.set_brightness(request.level.into()).await;
        }
    }
    Ok(())
}

fn is_light(native_path: &str, name: &str) -> bool {
    native_path.rsplit('/').next() == Some(name)
}

#[cfg(test)]
mod tests {
    use super::is_light;

    #[test]
    fn only_the_light_of_the_laptop_matches() {
        let name = "platform::kbd_backlight";
        assert!(is_light(
            "/sys/devices/x/leds/platform::kbd_backlight",
            name
        ));
        assert!(!is_light(
            "/sys/devices/x/leds/platform::kbd_backlight_1",
            name
        ));
        assert!(!is_light("/sys/devices/x/leds/usb::kbd_backlight", name));
        assert!(!is_light("", name));
    }
}
