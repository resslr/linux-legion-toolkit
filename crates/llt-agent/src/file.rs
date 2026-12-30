use std::{
    env,
    fs::{self, DirBuilder, File},
    io::{self, Read},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
};

use llt_core::store;
use serde::Serialize;

use crate::rules::{self, Document, Program};

const MAX_SIZE: u64 = 8 * 1024 * 1024;

pub fn default_path() -> Result<PathBuf, String> {
    let absolute = |name: &str| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let config = absolute("XDG_CONFIG_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".config")))
        .ok_or("Neither XDG_CONFIG_HOME nor HOME is set.")?;
    Ok(config.join("linux-legion-toolkit/automation.json"))
}

pub fn load(path: &Path) -> Result<(Document, Program), String> {
    load_as(path, "The actions", rules::read)
}

pub fn load_as<T: Default>(
    path: &Path,
    what: &str,
    read: impl Fn(&str) -> Result<T, String>,
) -> Result<T, String> {
    let shown = path.display();
    let unreadable = |e: io::Error| format!("{what} in {shown} could not be read: {e}.");
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(e) => return Err(unreadable(e)),
    };
    let details = file.metadata().map_err(unreadable)?;
    if !details.is_file() || details.uid() != rustix::process::getuid().as_raw() {
        return Err(format!(
            "{shown} is not used. It must be a file of your own."
        ));
    }
    if details.mode() & 0o022 != 0 {
        return Err(format!(
            "{shown} is not used, because others may write to it. Run: chmod 600 {shown}"
        ));
    }
    let mut text = String::new();
    file.by_ref()
        .take(MAX_SIZE)
        .read_to_string(&mut text)
        .map_err(unreadable)?;
    read(&text).map_err(|problem| format!("{what} in {shown} cannot be used. {problem}"))
}

pub fn save(path: &Path, document: &impl Serialize) -> Result<(), String> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let store = || {
        if let Some(folder) = target.parent() {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)?;
        }
        match fs::remove_file(target.with_extension("new")) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => store::save(&target, document),
        }
    };
    store().map_err(|e| format!("{} could not be written: {e}.", target.display()))
}

pub fn remove(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            Err(format!("{} could not be deleted: {e}.", path.display()))
        }
        _ => Ok(()),
    }
}

pub struct Kept<T> {
    pub value: T,
    pub problem: Option<String>,
    path: PathBuf,
    load: fn(&Path) -> Result<T, String>,
}

impl<T: Default> Kept<T> {
    pub fn new(path: PathBuf, load: fn(&Path) -> Result<T, String>) -> Self {
        let mut kept = Self {
            value: T::default(),
            problem: Some(String::new()),
            path,
            load,
        };
        if !kept.repaired()
            && let Some(problem) = &kept.problem
        {
            eprintln!("{problem}");
        }
        kept
    }

    pub fn repaired(&mut self) -> bool {
        if self.problem.is_none() {
            return false;
        }
        match (self.load)(&self.path) {
            Ok(value) => {
                self.value = value;
                self.problem = None;
                true
            }
            Err(problem) => {
                self.problem = Some(problem);
                false
            }
        }
    }

    pub fn replace(&mut self, value: T, document: &impl Serialize) -> Result<(), String> {
        if self.problem.is_some() {
            set_aside(&self.path)?;
        }
        save(&self.path, document)?;
        self.value = value;
        self.problem = None;
        Ok(())
    }
}

fn set_aside(path: &Path) -> Result<(), String> {
    let kept = std::iter::once("broken.json".to_owned())
        .chain((2..).map(|number| format!("broken-{number}.json")))
        .map(|extension| path.with_extension(extension))
        .find(|kept| fs::symlink_metadata(kept).is_err())
        .unwrap_or_else(|| path.with_extension("broken.json"));
    match fs::rename(path, kept) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(format!(
            "The old file {} could not be set aside: {e}.",
            path.display()
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use tempfile::TempDir;

    use super::*;

    const RULES: &str = r#"{
        "version": 1,
        "rules": [{ "name": "A", "steps": [{ "type": "delay", "seconds": 1 }] }]
    }"#;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().mode() & 0o777
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn rules_are_saved_privately_and_read_back() {
        let home = TempDir::new().unwrap();
        let path = home.path().join("new/folder/automation.json");
        assert_eq!(load(&path).unwrap().0, Document::default());
        let document = rules::parse(RULES).unwrap();
        save(&path, &document).unwrap();
        assert_eq!(load(&path).unwrap().0, document);
        assert_eq!(mode(&path), 0o600);
        fs::write(path.with_extension("new"), "left over").unwrap();
        set_mode(&path.with_extension("new"), 0o666);
        save(&path, &document).unwrap();
        assert_eq!(mode(&path), 0o600);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn a_file_others_can_write_to_is_refused() {
        let home = TempDir::new().unwrap();
        let path = home.path().join("automation.json");
        fs::write(&path, RULES).unwrap();
        set_mode(&path, 0o666);
        assert!(load(&path).unwrap_err().contains("others may write"));
        set_mode(&path, 0o600);
        assert_eq!(load(&path).unwrap().0.rules.len(), 1);
        assert!(load(home.path()).unwrap_err().contains("file of your own"));
    }

    #[test]
    fn a_linked_file_stays_linked() {
        let home = TempDir::new().unwrap();
        let (real, link) = (home.path().join("dotfile"), home.path().join("link.json"));
        fs::write(&real, RULES).unwrap();
        symlink(&real, &link).unwrap();
        save(&link, &Document::default()).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(load(&real).unwrap().0, Document::default());
    }

    #[test]
    fn a_broken_file_is_kept() {
        let home = TempDir::new().unwrap();
        let path = home.path().join("automation.json");
        fs::write(&path, "{").unwrap();
        assert!(load(&path).is_err());
        set_aside(&path).unwrap();
        let kept = home.path().join("automation.broken.json");
        assert_eq!(fs::read_to_string(&kept).unwrap(), "{");
        assert!(set_aside(&path).is_ok());
        fs::write(&path, "[").unwrap();
        set_aside(&path).unwrap();
        assert_eq!(fs::read_to_string(&kept).unwrap(), "{");
        let second = home.path().join("automation.broken-2.json");
        assert_eq!(fs::read_to_string(second).unwrap(), "[");
    }
}
