use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    str::FromStr,
};

use crate::{Error, Result};

#[derive(Debug, Clone)]
pub struct Sysfs {
    root: PathBuf,
}

impl Default for Sysfs {
    fn default() -> Self {
        Self::new("/sys")
    }
}

impl Sysfs {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub(crate) fn path(&self, path: impl AsRef<Path>) -> PathBuf {
        self.root.join(path)
    }

    pub(crate) fn exists(&self, path: impl AsRef<Path>) -> bool {
        self.root.join(path).exists()
    }

    pub fn read(&self, path: impl AsRef<Path>) -> Result<String> {
        let path = self.root.join(path);
        fs::read_to_string(&path)
            .map(|s| s.trim().to_owned())
            .map_err(|source| Error::Io {
                path: path.display().to_string(),
                source,
            })
    }

    pub(crate) fn read_bytes(&self, path: impl AsRef<Path>) -> Result<Vec<u8>> {
        let path = self.root.join(path);
        fs::read(&path).map_err(|source| Error::Io {
            path: path.display().to_string(),
            source,
        })
    }

    pub(crate) fn write(&self, path: impl AsRef<Path>, value: &str) -> Result<()> {
        let path = self.root.join(path);
        fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&path)
            .and_then(|mut file| file.write_all(value.as_bytes()))
            .map_err(|source| Error::Io {
                path: path.display().to_string(),
                source,
            })
    }

    pub fn parse<T: FromStr>(&self, path: impl AsRef<Path>) -> Result<T> {
        let value = self.read(&path)?;
        value.parse().map_err(|_| self.bad_value(path, value))
    }

    pub(crate) fn is_on(&self, path: impl AsRef<Path>) -> Result<bool> {
        match self.parse::<u8>(&path)? {
            0 => Ok(false),
            1 => Ok(true),
            n => Err(self.bad_value(path, n.to_string())),
        }
    }

    pub(crate) fn turn(&self, path: impl AsRef<Path>, on: bool) -> Result<()> {
        self.write(path, if on { "1" } else { "0" })
    }

    pub fn children(&self, dir: impl AsRef<Path>) -> Vec<PathBuf> {
        let dir = dir.as_ref();
        let mut out: Vec<_> = fs::read_dir(self.root.join(dir))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| dir.join(e.file_name()))
            .collect();
        out.sort();
        out
    }

    pub(crate) fn bad_value(&self, path: impl AsRef<Path>, value: String) -> Error {
        Error::Parse {
            path: self.root.join(path).display().to_string(),
            value,
        }
    }
}

pub(crate) fn is_set(words: &str, bit: usize) -> bool {
    words
        .split_whitespace()
        .rev()
        .nth(bit / 64)
        .and_then(|word| u64::from_str_radix(word, 16).ok())
        .is_some_and(|word| word >> (bit % 64) & 1 == 1)
}
