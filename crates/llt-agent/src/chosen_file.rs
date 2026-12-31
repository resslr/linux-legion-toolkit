use std::{
    ffi::OsStr,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

const MAX_TEXT: u64 = 1024 * 1024;

pub fn find(what: &str, file: &str, home: Option<&OsStr>) -> Result<PathBuf, String> {
    let path = match (file.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => Path::new(home).join(rest),
        _ => PathBuf::from(file),
    };
    if !fs::metadata(&path).is_ok_and(|found| found.is_file()) {
        return Err(format!("The {what} {file:?} was not found."));
    }
    File::open(&path)
        .map(|_| path)
        .map_err(|_| format!("The {what} {file:?} may not be read."))
}

pub fn read(what: &str, file: &str, home: Option<&OsStr>) -> Result<String, String> {
    let path = find(what, file, home)?;
    let mut text = String::new();
    let read = File::open(path)
        .and_then(|file| file.take(MAX_TEXT + 1).read_to_string(&mut text))
        .map_err(|e| format!("The {what} {file:?} could not be read: {e}."))?;
    if read as u64 > MAX_TEXT {
        return Err(format!("The {what} {file:?} is too large."));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn a_file_in_the_home_folder_is_found() {
        let home = TempDir::new().unwrap();
        fs::write(home.path().join("a.wav"), "").unwrap();
        let found = find("sound file", "~/a.wav", Some(home.path().as_os_str())).unwrap();
        assert_eq!(found, home.path().join("a.wav"));
        assert!(find("sound file", "~/a.wav", None).is_err());
    }

    #[test]
    fn only_small_text_files_are_read() {
        let folder = TempDir::new().unwrap();
        let read = |contents: &[u8]| {
            let file = folder.path().join("effects.json");
            fs::write(&file, contents).unwrap();
            read("lighting file", file.to_str().unwrap(), None)
        };
        assert_eq!(read(b"[]").unwrap(), "[]");
        let largest = usize::try_from(MAX_TEXT).unwrap();
        assert!(read(&vec![b' '; largest]).is_ok());
        assert!(
            read(&vec![b' '; largest + 1])
                .unwrap_err()
                .contains("too large")
        );
        assert!(read(&[0xFF]).unwrap_err().contains("could not be read"));
        let folder = folder.path().to_str().unwrap();
        assert!(super::read("lighting file", folder, None).is_err());
    }
}
