use std::{
    fmt, fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{Error, Result, invalid, store, tuning::Range};

const FILE: &str = "gpu-clocks.json";
const BOOT_ID: &str = "/proc/sys/kernel/random/boot_id";
const LLT_CORE_MHZ: i32 = 500;
const LLT_MEMORY_MHZ: i32 = 3000;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offsets {
    pub core: i32,
    pub memory: i32,
}

impl Offsets {
    pub const NONE: Self = Self { core: 0, memory: 0 };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Domain {
    Core,
    Memory,
}

impl fmt::Display for Domain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Core => "core",
            Self::Memory => "memory",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    pub offset: i32,
    pub min: i32,
    pub max: i32,
}

impl Reading {
    fn fixed(self) -> bool {
        self.min >= self.max || self.min > 0 || self.max < 0
    }

    fn within(self, limit: Range) -> Range {
        if self.fixed() {
            return symmetric(0);
        }
        Range {
            min: self.min.max(limit.min),
            max: self.max.min(limit.max),
            step: limit.step,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    Explained(String),
    Driver(String),
}

pub type Answer<T> = std::result::Result<T, Problem>;

impl From<Problem> for Error {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::Explained(sentence) => Self::Message(sentence),
            Problem::Driver(details) => Self::GpuDriver(details),
        }
    }
}

pub trait Driver {
    fn read(&self, domain: Domain) -> Answer<Reading>;
    fn write(&mut self, domain: Domain, offset: i32) -> Answer<()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub core: Range,
    pub memory: Range,
}

impl Limits {
    const LLT: Self = Self {
        core: symmetric(LLT_CORE_MHZ),
        memory: symmetric(LLT_MEMORY_MHZ),
    };

    fn check(&self, offsets: Offsets) -> Answer<()> {
        for (domain, range, offset) in [
            (Domain::Core, self.core, offsets.core),
            (Domain::Memory, self.memory, offsets.memory),
        ] {
            if !(range.min..=range.max).contains(&offset) {
                return Err(Problem::Explained(format!(
                    "The {domain} offset must be between {} and {} MHz.",
                    range.min, range.max
                )));
            }
        }
        Ok(())
    }
}

const fn symmetric(limit: i32) -> Range {
    Range {
        min: -limit,
        max: limit,
        step: 1,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clocks {
    pub offsets: Offsets,
    pub limits: Limits,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Done(Clocks),
    Refused(Problem),
    Failed { problem: Problem, restored: bool },
}

pub fn read(driver: &impl Driver) -> Answer<Clocks> {
    let core = driver.read(Domain::Core)?;
    let memory = driver.read(Domain::Memory)?;
    if core.fixed() && memory.fixed() {
        return Err(Problem::Explained(
            "The driver does not allow clock offsets on this GPU.".into(),
        ));
    }
    Ok(Clocks {
        offsets: Offsets {
            core: core.offset,
            memory: memory.offset,
        },
        limits: Limits {
            core: core.within(Limits::LLT.core),
            memory: memory.within(Limits::LLT.memory),
        },
    })
}

pub fn set(driver: &mut impl Driver, wanted: Offsets) -> Reply {
    if wanted != Offsets::NONE {
        let refusal = read(driver).and_then(|clocks| clocks.limits.check(wanted));
        if let Err(problem) = refusal {
            return Reply::Refused(problem);
        }
    }
    let problem = match write(driver, wanted) {
        Ok(clocks) => return Reply::Done(clocks),
        Err(problem) => problem,
    };
    Reply::Failed {
        problem,
        restored: write(driver, Offsets::NONE).is_ok(),
    }
}

fn write(driver: &mut impl Driver, wanted: Offsets) -> Answer<Clocks> {
    let core = write_one(driver, Domain::Core, wanted.core);
    let memory = write_one(driver, Domain::Memory, wanted.memory);
    core.and(memory)?;
    let clocks = read(driver)?;
    if clocks.offsets == wanted {
        return Ok(clocks);
    }
    Err(Problem::Explained(format!(
        "The driver reports {} MHz for the core and {} MHz for the memory instead of {} and {}.",
        clocks.offsets.core, clocks.offsets.memory, wanted.core, wanted.memory
    )))
}

fn write_one(driver: &mut impl Driver, domain: Domain, offset: i32) -> Answer<()> {
    if driver.read(domain).is_ok_and(Reading::fixed) {
        return Ok(());
    }
    driver.write(domain, offset)
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Saved {
    offsets: Offsets,
    after_restart: bool,
    applied: Option<Applied>,
    limits: Option<Limits>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Applied {
    boot: String,
    ended_well: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Overclock {
    pub offsets: Offsets,
    pub in_use: bool,
    pub after_restart: bool,
    pub held_back: bool,
    pub limits: Option<Limits>,
}

pub struct Keeper {
    file: PathBuf,
    boot: String,
}

fn boot_id() -> Result<String> {
    fs::read_to_string(BOOT_ID)
        .map(|id| id.trim().to_owned())
        .map_err(|e| Error::Io {
            path: BOOT_ID.to_owned(),
            source: e,
        })
}

impl Keeper {
    pub fn new(state: &Path) -> Result<Self> {
        Ok(Self::during(state, &boot_id()?))
    }

    pub fn during(state: &Path, boot: &str) -> Self {
        Self {
            file: state.join(FILE),
            boot: boot.to_owned(),
        }
    }

    pub fn read(&self) -> Result<Overclock> {
        let saved = self.load()?;
        Ok(Overclock {
            offsets: saved.offsets,
            in_use: self.in_use(&saved),
            after_restart: saved.after_restart,
            held_back: self.held_back(&saved),
            limits: saved.limits,
        })
    }

    pub fn apply(&self, offsets: Offsets, send: impl FnOnce(Offsets) -> Reply) -> Result<()> {
        Limits::LLT.check(offsets).map_err(unchanged)?;
        let before = match self.load() {
            Err(_) if offsets == Offsets::NONE => Saved::default(),
            loaded => loaded?,
        };
        self.save(&Saved {
            offsets,
            applied: Some(Applied {
                boot: self.boot.clone(),
                ended_well: false,
            }),
            ..before.clone()
        })?;
        match send(offsets) {
            Reply::Done(clocks) if offsets == Offsets::NONE => self.save(&Saved {
                limits: Some(clocks.limits),
                ..Saved::default()
            }),
            Reply::Done(clocks) => {
                let saved = self.load()?;
                self.save(&Saved {
                    limits: Some(clocks.limits),
                    ..saved
                })
            }
            Reply::Refused(problem) => {
                self.save(&before)?;
                Err(unchanged(problem))
            }
            Reply::Failed { problem, restored } => {
                self.save(&Saved {
                    limits: before.limits,
                    ..Saved::default()
                })?;
                Err(Error::from(problem).explain(if restored {
                    "The clock offsets were not applied. The GPU runs at its normal clocks again."
                } else {
                    "It is not certain which clocks the GPU uses now. Restart the laptop to get the normal ones."
                }))
            }
        }
    }

    pub fn keep_after_restart(&self, keep: bool) -> Result<()> {
        let saved = self.load()?;
        if keep && !self.in_use(&saved) {
            return Err(invalid(
                "Nothing was changed. Apply the clock offsets first.",
            ));
        }
        self.save(&Saved {
            after_restart: keep,
            ..saved
        })
    }

    pub fn wanted_after_restart(&self) -> Result<Option<Offsets>> {
        let saved = self.load()?;
        let wanted = saved.after_restart
            && !self.in_use(&saved)
            && !self.held_back(&saved)
            && saved.offsets != Offsets::NONE;
        Ok(wanted.then_some(saved.offsets))
    }

    pub fn shutting_down(&self, ends_well: bool) -> Result<()> {
        let mut saved = self.load()?;
        match &mut saved.applied {
            Some(applied) if applied.boot == self.boot => applied.ended_well = ends_well,
            _ => return Ok(()),
        }
        self.save(&saved)
    }

    fn in_use(&self, saved: &Saved) -> bool {
        saved.applied.as_ref().is_some_and(|a| a.boot == self.boot)
    }

    fn held_back(&self, saved: &Saved) -> bool {
        saved.after_restart
            && !saved
                .applied
                .as_ref()
                .is_some_and(|a| a.boot == self.boot || a.ended_well)
    }

    fn load(&self) -> Result<Saved> {
        store::load(&self.file)
            .map(Option::unwrap_or_default)
            .map_err(|e| invalid(store::unreadable(&self.file, &e)))
    }

    fn save(&self, saved: &Saved) -> Result<()> {
        store::save(&self.file, saved).map_err(|source| {
            Error::Io {
                path: self.file.display().to_string(),
                source,
            }
            .explain("The clock offsets could not be saved.")
        })
    }
}

fn unchanged(problem: Problem) -> Error {
    Error::from(problem).explain("The clock offsets were not changed.")
}
