use std::{
    env,
    ffi::OsStr,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use zbus::{Connection, OwnedObjectPath, Variant};

use crate::desktop::explain;

pub const UNIT_PREFIX: &str = "llt-automation-";
const WITHOUT_EXPANSION: &str = "no-env-expand";
static STARTED: AtomicU64 = AtomicU64::new(0);

type Properties<'a> = [(&'a str, Variant<'a>)];

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1"
)]
trait Systemd {
    fn start_transient_unit(
        &self,
        name: &str,
        mode: &str,
        properties: &Properties<'_>,
        auxiliary: &[(&str, &Properties<'_>)],
    ) -> zbus::Result<OwnedObjectPath>;
}

pub fn find(program: &str, home: Option<&OsStr>, path: &OsStr) -> Result<PathBuf, String> {
    let runnable = |file: &PathBuf| {
        fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    let found = match (program.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => Some(Path::new(home).join(rest)).filter(runnable),
        _ if program.starts_with('/') => Some(PathBuf::from(program)).filter(runnable),
        _ if program.contains('/') => {
            return Err(format!("The program {program:?} needs its full path."));
        }
        _ => env::split_paths(path)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(program))
            .find(runnable),
    };
    found.ok_or_else(|| format!("The program {program:?} was not found."))
}

pub async fn start(session: &Connection, command: &[String]) -> Result<(), String> {
    let (program, arguments) = command
        .split_first()
        .ok_or("There is no program to start.")?;
    let file = find(
        program,
        env::var_os("HOME").as_deref(),
        &env::var_os("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin".into()),
    )?;
    let file = file
        .to_str()
        .ok_or("The path of the program has characters that are not supported.")?;
    let argv: Vec<&str> = std::iter::once(file)
        .chain(arguments.iter().map(String::as_str))
        .collect();
    let name = format!(
        "{UNIT_PREFIX}{}-{}.service",
        std::process::id(),
        STARTED.fetch_add(1, Ordering::Relaxed)
    );
    let properties = [
        ("Description", Variant::from("Started by an action")),
        ("Type", Variant::from("exec")),
        ("CollectMode", Variant::from("inactive-or-failed")),
        ("Slice", Variant::from("app.slice")),
        (
            "ExecStartEx",
            Variant::from(vec![(file, argv, vec![WITHOUT_EXPANSION])]),
        ),
    ];
    let start = async {
        SystemdProxy::new(session)
            .await?
            .start_transient_unit(&name, "fail", &properties, &[])
            .await
    };
    match start.await {
        Ok(_) => Ok(()),
        Err(e) => Err(format!(
            "The program {program:?} was not started. {}",
            explain(e, "systemd")
        )),
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn programs_are_looked_up_like_a_shell_would() {
        let dir = TempDir::new().unwrap();
        let make = |name: &str, mode: u32| {
            let file = dir.path().join(name);
            fs::write(&file, "").unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
            file
        };
        let tool = make("tool", 0o755);
        make("plain", 0o644);
        let path = env::join_paths([Path::new("relative"), dir.path()]).unwrap();
        let home = Some(dir.path().as_os_str());
        assert_eq!(find("tool", home, &path).unwrap(), tool);
        assert_eq!(find("~/tool", home, &path).unwrap(), tool);
        assert_eq!(find(tool.to_str().unwrap(), None, &path).unwrap(), tool);
        assert!(find("plain", home, &path).is_err());
        let relative = find("../tool", home, &path).unwrap_err();
        assert!(relative.contains("full path"));
        assert!(find("tool --flag", home, &path).is_err());
    }
}
