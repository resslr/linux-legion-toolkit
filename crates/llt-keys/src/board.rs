use std::{
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use llt_core::{macros::NUMBER_PAD, store};
use serde::{Deserialize, Serialize};

use crate::player::Keys;

const REPLACEMENTS: std::ops::RangeInclusive<u16> = 0x290..=0x2ad;
const MAX_KEYMAP: u16 = 8192;
const WITHOUT_A_KEY: [u32; 2] = [0, 240];
const MAYBE_STILL_HELD: Duration = Duration::from_millis(600);

pub trait Device {
    fn name(&self) -> &str;
    fn has(&self, code: u16) -> bool;
    fn is_occupied(&mut self) -> bool;
    fn code_at(&self, index: u16) -> Option<u32>;
    fn set_code(&self, index: u16, code: u16) -> io::Result<()>;
    fn listen(&mut self, codes: &[u16]) -> io::Result<()>;
    fn pressed(&mut self) -> io::Result<Vec<u16>>;
}

pub trait Devices {
    type Device: Device;
    type Typist: Keys;

    fn find(&self) -> BTreeMap<String, PathBuf>;
    fn open(&self, node: &Path) -> io::Result<Self::Device>;
    fn typist(&self, mouse: bool) -> io::Result<Self::Typist>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Change {
    index: u16,
    original: u16,
    replacement: u16,
}

struct Keyboard<D> {
    device: D,
    numbers: BTreeMap<u16, u8>,
    since: Duration,
}

pub struct Board<D: Devices> {
    pub devices: D,
    record: PathBuf,
    changes: BTreeMap<String, Vec<Change>>,
    keyboards: BTreeMap<String, Keyboard<D::Device>>,
    others: BTreeSet<String>,
    pub occupied: BTreeSet<String>,
    pub unusable: BTreeSet<String>,
}

impl<D: Devices> Board<D> {
    pub fn new(devices: D, record: PathBuf) -> io::Result<Self> {
        let changes = match fs::read_to_string(&record) {
            Ok(text) => serde_json::from_str(&text)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e),
        };
        Ok(Self {
            devices,
            record,
            changes,
            keyboards: BTreeMap::new(),
            others: BTreeSet::new(),
            occupied: BTreeSet::new(),
            unusable: BTreeSet::new(),
        })
    }

    pub fn count(&self) -> usize {
        self.keyboards.len()
    }

    pub fn open(&self) -> impl Iterator<Item = &D::Device> {
        self.keyboards.values().map(|keyboard| &keyboard.device)
    }

    pub fn repair(&mut self) -> io::Result<()> {
        if self.changes.is_empty() {
            return Ok(());
        }
        let present = self.devices.find();
        self.changes.retain(|id, changes| {
            let Some(node) = present.get(id) else {
                return false;
            };
            match self.devices.open(node) {
                Ok(device) => undo(&device, changes),
                Err(e) => eprintln!("{id} could not be opened to restore its keys: {e}"),
            }
            !changes.is_empty()
        });
        self.save()
    }

    fn save(&self) -> io::Result<()> {
        if !self.changes.is_empty() {
            return store::save(&self.record, &self.changes);
        }
        match fs::remove_file(&self.record) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    pub fn look(&mut self, numbers: &BTreeSet<u8>, now: Duration) {
        let present = self.devices.find();
        let gone = |id: &String| !present.contains_key(id);
        for id in self.changes.keys().filter(|id| gone(id)) {
            self.keyboards.remove(id);
        }
        self.changes.retain(|id, _| !gone(id));
        self.others.retain(|id| !gone(id));
        self.unusable.clear();
        self.occupied.clear();
        let mut lost = Vec::new();
        for (id, keyboard) in &mut self.keyboards {
            if keyboard.device.is_occupied() {
                lost.push(id.clone());
            }
        }
        for id in lost {
            self.drop_keyboard(&id);
        }
        for (id, node) in &present {
            if self.keyboards.contains_key(id) || self.others.contains(id) {
                continue;
            }
            if let Err(e) = self.take(id, node, numbers, now) {
                eprintln!("the number pad of {id} cannot be used: {e}");
                self.unusable.insert(id.clone());
            }
        }
        if let Err(e) = self.save() {
            eprintln!("the list of changed keys was not updated: {e}");
        }
    }

    fn take(
        &mut self,
        id: &str,
        node: &Path,
        numbers: &BTreeSet<u8>,
        now: Duration,
    ) -> io::Result<()> {
        let mut device = self.devices.open(node)?;
        let found = digits(&device, numbers);
        if found.is_empty() {
            self.others.insert(id.to_owned());
            return Ok(());
        }
        if device.is_occupied() {
            eprintln!("another program keeps {:?} to itself", device.name());
            self.occupied.insert(id.to_owned());
            return Ok(());
        }
        let used: BTreeSet<_> = keymap(&device).map(|(_, code)| code).collect();
        let mut free = REPLACEMENTS
            .rev()
            .filter(|code| !device.has(*code) && !used.contains(&u32::from(*code)));
        let mut chosen = BTreeMap::new();
        for number in found.iter().map(|(_, number)| *number) {
            if let Entry::Vacant(entry) = chosen.entry(number) {
                let code = free
                    .next()
                    .ok_or_else(|| io::Error::other("it uses all macro codes itself"))?;
                entry.insert(code);
            }
        }
        let changed = found.into_iter().map(|(index, number)| Change {
            index,
            original: NUMBER_PAD[usize::from(number)],
            replacement: chosen[&number],
        });
        let planned: Vec<_> = changed.chain(stand_ins(&device, &chosen)).collect();
        let codes: Vec<_> = chosen.values().copied().collect();
        device.listen(&codes)?;
        self.changes.insert(id.to_owned(), planned.clone());
        self.save()?;
        let changed = planned
            .iter()
            .rev()
            .try_for_each(|change| device.set_code(change.index, change.replacement));
        if let Err(e) = changed {
            self.give_back(id, &device);
            return Err(e);
        }
        eprintln!("listening to the number pad of {:?}", device.name());
        let keyboard = Keyboard {
            device,
            numbers: chosen.into_iter().map(|(n, code)| (code, n)).collect(),
            since: now,
        };
        self.keyboards.insert(id.to_owned(), keyboard);
        Ok(())
    }

    fn give_back(&mut self, id: &str, device: &D::Device) {
        if let Some(changes) = self.changes.get_mut(id) {
            undo(device, changes);
            if changes.is_empty() {
                self.changes.remove(id);
            }
        }
    }

    pub fn pressed(&mut self, now: Duration) -> Vec<u8> {
        let mut found = Vec::new();
        let mut gone = Vec::new();
        for (id, keyboard) in &mut self.keyboards {
            match keyboard.device.pressed() {
                Ok(_) if now.saturating_sub(keyboard.since) < MAYBE_STILL_HELD => {}
                Ok(codes) => {
                    found.extend(codes.iter().filter_map(|code| keyboard.numbers.get(code)))
                }
                Err(e) => {
                    eprintln!("{:?} is gone: {e}", keyboard.device.name());
                    gone.push(id.clone());
                }
            }
        }
        for id in gone {
            self.drop_keyboard(&id);
        }
        found
    }

    fn drop_keyboard(&mut self, id: &str) {
        if let Some(keyboard) = self.keyboards.remove(id) {
            self.give_back(id, &keyboard.device);
        }
    }

    pub fn release(&mut self) {
        for (id, keyboard) in std::mem::take(&mut self.keyboards) {
            self.give_back(&id, &keyboard.device);
        }
        self.others.clear();
        self.occupied.clear();
        self.unusable.clear();
        if let Err(e) = self.save() {
            eprintln!("the list of changed keys was not updated: {e}");
        }
    }
}

fn keymap(device: &impl Device) -> impl Iterator<Item = (u16, u32)> {
    (0..MAX_KEYMAP).map_while(|index| Some((index, device.code_at(index)?)))
}

fn digits(device: &impl Device, numbers: &BTreeSet<u8>) -> Vec<(u16, u8)> {
    let wanted: BTreeMap<_, _> = numbers
        .iter()
        .map(|number| (NUMBER_PAD[usize::from(*number)], *number))
        .filter(|(code, _)| device.has(*code))
        .collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    keymap(device)
        .filter_map(|(index, code)| {
            let number = wanted.get(&u16::try_from(code).ok()?)?;
            Some((index, *number))
        })
        .collect()
}

fn stand_ins(device: &impl Device, chosen: &BTreeMap<u8, u16>) -> Vec<Change> {
    let unused: Vec<_> = keymap(device)
        .filter(|(_, code)| WITHOUT_A_KEY.contains(code))
        .filter_map(|(index, code)| Some((index, u16::try_from(code).ok()?)))
        .collect();
    let digits = chosen.keys().map(|number| NUMBER_PAD[usize::from(*number)]);
    let places = unused.into_iter().rev().zip(digits);
    places
        .map(|((index, original), digit)| Change {
            index,
            original,
            replacement: digit,
        })
        .collect()
}

fn undo(device: &impl Device, changes: &mut Vec<Change>) {
    changes.retain(|change| {
        if device.code_at(change.index) != Some(change.replacement.into()) {
            return false;
        }
        match device.set_code(change.index, change.original) {
            Ok(()) => false,
            Err(e) => {
                eprintln!("a key of {:?} was not restored: {e}", device.name());
                true
            }
        }
    });
}
