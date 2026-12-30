use std::{
    fs, io,
    path::{Path, PathBuf},
};

use llt_core::{
    macros::{Document, Event},
    store,
};

const MOST: usize = 20;

pub type Contents = Vec<Vec<Event>>;

pub struct Allowed {
    file: PathBuf,
    contents: Contents,
}

impl Allowed {
    pub fn of(folder: &Path, user: u32) -> Self {
        let file = folder.join(format!("allowed-{user}.json"));
        let contents = read(&file).unwrap_or_else(|e| {
            eprintln!("{} is not used: {e}", file.display());
            Contents::new()
        });
        Self { file, contents }
    }

    pub fn new_numbers(&self, document: &Document) -> Vec<u8> {
        document.new_numbers(&self.contents)
    }

    pub fn add(mut self, document: &Document) -> io::Result<()> {
        let mut contents = document.contents();
        self.contents.retain(|known| !contents.contains(known));
        contents.append(&mut self.contents);
        contents.truncate(MOST);
        store::save(&self.file, &contents)
    }
}

fn read(file: &Path) -> io::Result<Contents> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(serde_json::from_str(&text)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Contents::new()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use llt_core::macros::parse;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;

    fn document(codes: &[u16], repeat: u8) -> Document {
        let macros: serde_json::Map<_, _> = codes
            .iter()
            .enumerate()
            .map(|(number, code)| {
                let events = json!([
                    { "type": "key", "code": code, "pressed": true },
                    { "type": "key", "code": code, "pressed": false, "delay": 5 }
                ]);
                (
                    number.to_string(),
                    json!({ "repeat": repeat, "events": events }),
                )
            })
            .collect();
        parse(&json!({ "version": 1, "macros": macros }).to_string()).unwrap()
    }

    #[test]
    fn only_new_contents_of_that_user_are_new() {
        let folder = TempDir::new().unwrap();
        let of = |user| Allowed::of(folder.path(), user);
        assert_eq!(of(1000).new_numbers(&document(&[30, 31], 1)), [0, 1]);
        of(1000).add(&document(&[30, 31], 1)).unwrap();
        assert!(of(1000).new_numbers(&document(&[31, 30], 7)).is_empty());
        assert_eq!(of(1000).new_numbers(&document(&[30, 32], 1)), [1]);
        assert_eq!(of(1001).new_numbers(&document(&[30], 1)), [0]);
    }

    #[test]
    fn deleted_macros_stay_allowed_but_the_oldest_are_forgotten() {
        let folder = TempDir::new().unwrap();
        let of = || Allowed::of(folder.path(), 1000);
        of().add(&document(&[1], 1)).unwrap();
        of().add(&document(&[2, 3, 4, 5, 6, 7, 8, 9, 10, 11], 1))
            .unwrap();
        assert!(of().new_numbers(&document(&[1], 1)).is_empty());
        of().add(&document(&[12, 13, 14, 15, 16, 17, 18, 19, 20, 21], 1))
            .unwrap();
        assert_eq!(of().new_numbers(&document(&[1, 2, 21], 1)), [0]);
    }

    #[test]
    fn a_damaged_file_allows_nothing() {
        let folder = TempDir::new().unwrap();
        fs::write(folder.path().join("allowed-1000.json"), "[[").unwrap();
        let allowed = Allowed::of(folder.path(), 1000);
        assert_eq!(allowed.new_numbers(&document(&[30], 1)), [0]);
    }
}
