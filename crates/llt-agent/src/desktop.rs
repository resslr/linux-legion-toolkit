use std::collections::HashMap;

use llt_core::Sysfs;
use zbus::{
    Connection, DBusError, Variant,
    fdo::{self, DBusProxy},
    names::BusName,
    proxy::CacheProperties,
};

const APP_NAME: &str = "Linux Legion Toolkit";
const APP_ICON: &str = "io.github.LinuxLegionToolkit";
const KDE_BRIGHTNESS: &str = "org.kde.ScreenBrightness";
const WITHOUT_POPUP: u32 = 1;

#[zbus::proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
trait Notifications {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app: &str,
        replaces: u32,
        icon: &str,
        summary: &str,
        body: &str,
        actions: &[&str],
        hints: HashMap<&str, Variant<'_>>,
        timeout: i32,
    ) -> zbus::Result<u32>;
}

#[zbus::proxy(
    interface = "org.kde.ScreenBrightness",
    default_service = "org.kde.ScreenBrightness",
    default_path = "/org/kde/ScreenBrightness"
)]
trait KdeBrightness {
    #[zbus(property, name = "DisplaysDBusNames")]
    fn displays(&self) -> zbus::Result<Vec<String>>;
}

#[zbus::proxy(
    interface = "org.kde.ScreenBrightness.Display",
    default_service = "org.kde.ScreenBrightness"
)]
trait KdeDisplay {
    fn set_brightness(&self, value: i32, flags: u32) -> zbus::Result<()>;
    #[zbus(property)]
    fn is_internal(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn max_brightness(&self) -> zbus::Result<i32>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1/session/auto"
)]
trait OwnSession {
    fn set_brightness(&self, subsystem: &str, name: &str, value: u32) -> zbus::Result<()>;
}

pub fn explain(e: zbus::Error, service: &str) -> String {
    let missing = |e: &fdo::Error| {
        matches!(
            e,
            fdo::Error::ServiceUnknown(_) | fdo::Error::NameHasNoOwner(_)
        )
    };
    match e {
        zbus::Error::FDO(e) if missing(&e) => format!("{service} is not running."),
        zbus::Error::FDO(e) => match e.description() {
            Some(text) if !text.is_empty() => text.to_owned(),
            _ => format!("{service} refused the request."),
        },
        zbus::Error::MethodError(_, Some(text), _) => text,
        e => format!("{service} did not answer: {e}."),
    }
}

pub async fn notify(session: &Connection, text: &str) -> Result<(), String> {
    let show = async {
        NotificationsProxy::new(session)
            .await?
            .notify(
                APP_NAME,
                0,
                APP_ICON,
                APP_NAME,
                &escaped(text),
                &[],
                HashMap::from([("desktop-entry", Variant::from(APP_ICON))]),
                -1,
            )
            .await
    };
    show.await
        .map(|_| ())
        .map_err(|e| explain(e, "The desktop's notification service"))
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub async fn set_brightness(
    session: &Connection,
    system: &Connection,
    sys: &Sysfs,
    percent: u32,
) -> Result<(), String> {
    let bus = DBusProxy::new(session)
        .await
        .map_err(|e| explain(e, "The desktop"))?;
    let kde = BusName::try_from(KDE_BRIGHTNESS).map_err(|e| e.to_string())?;
    if bus.name_has_owner(kde).await.unwrap_or(false) {
        return set_kde_brightness(session, percent)
            .await
            .map_err(|e| explain(e, "KDE's brightness service"))?;
    }
    let (name, max) = backlight(sys).ok_or("No display with adjustable brightness was found.")?;
    let wanted = scaled(percent, max);
    let set = async {
        OwnSessionProxy::new(system)
            .await?
            .set_brightness("backlight", &name, wanted)
            .await
    };
    set.await.map_err(|e| explain(e, "The login service"))?;
    let file = format!("class/backlight/{name}/brightness");
    match sys.parse::<u32>(file) {
        Ok(now) if now == wanted => Ok(()),
        _ => Err(format!(
            "The brightness of the built-in display did not change to {percent}%."
        )),
    }
}

async fn set_kde_brightness(
    session: &Connection,
    percent: u32,
) -> zbus::Result<Result<(), String>> {
    let displays = KdeBrightnessProxy::builder(session)
        .cache_properties(CacheProperties::No)
        .build()
        .await?
        .displays()
        .await?;
    for name in displays {
        let display = KdeDisplayProxy::builder(session)
            .path(format!("/org/kde/ScreenBrightness/{name}"))
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        if display.is_internal().await? {
            let max = u32::try_from(display.max_brightness().await?).unwrap_or_default();
            let value = i32::try_from(scaled(percent, max)).unwrap_or(i32::MAX);
            display.set_brightness(value, WITHOUT_POPUP).await?;
            return Ok(Ok(()));
        }
    }
    Ok(Err("The built-in display is off.".into()))
}

fn scaled(percent: u32, max: u32) -> u32 {
    let value = (u64::from(max) * u64::from(percent.min(100))).div_ceil(100);
    u32::try_from(value).unwrap_or(max)
}

pub fn backlight(sys: &Sysfs) -> Option<(String, u32)> {
    sys.children("class/backlight")
        .into_iter()
        .filter_map(|dir| {
            let name = dir.file_name()?.to_str()?.to_owned();
            let max = sys.parse(dir.join("max_brightness")).ok()?;
            let connected = sys
                .read(dir.join("device/status"))
                .is_ok_and(|status| status == "connected");
            let kind = sys.read(dir.join("type")).unwrap_or_default();
            let rank = ["raw", "platform", "firmware"]
                .iter()
                .position(|known| *known == kind);
            Some(((connected, rank), name, max))
        })
        .max_by_key(|(rank, _, _)| *rank)
        .map(|(_, name, max)| (name, max))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    fn fake(files: &[(&str, &str)]) -> (TempDir, Sysfs) {
        let root = TempDir::new().unwrap();
        for (path, text) in files {
            let path = root.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let sys = Sysfs::new(root.path());
        (root, sys)
    }

    #[test]
    fn the_backlight_of_the_connected_screen_is_used() {
        let (_root, sys) = fake(&[
            ("class/backlight/nvidia_0/max_brightness", "100"),
            ("class/backlight/nvidia_0/type", "firmware"),
            ("class/backlight/intel_backlight/max_brightness", "400"),
            ("class/backlight/intel_backlight/type", "raw"),
            ("class/backlight/intel_backlight/device/status", "connected"),
        ]);
        assert_eq!(backlight(&sys), Some(("intel_backlight".into(), 400)));
        assert_eq!(
            (scaled(1, 40), scaled(50, 400), scaled(100, 7)),
            (1, 200, 7)
        );
    }

    #[test]
    fn notification_text_is_never_markup() {
        assert_eq!(escaped("a <b> & c"), "a &lt;b&gt; &amp; c");
    }
}
