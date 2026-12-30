use std::{cell::Cell, fs};

use llt_core::gpu_clocks::{
    self, Clocks, Domain, Driver, Keeper, Offsets, Problem, Reading, Reply,
};
use tempfile::TempDir;

struct Fake {
    core: Reading,
    memory: Reading,
    writes: Vec<(Domain, i32)>,
    ignores_writes: bool,
    refuses_memory: bool,
}

impl Fake {
    fn new() -> Self {
        let reading = |limit: i32| Reading {
            offset: 0,
            min: -limit,
            max: limit,
        };
        Self {
            core: reading(1000),
            memory: reading(2000),
            writes: Vec::new(),
            ignores_writes: false,
            refuses_memory: false,
        }
    }
}

impl Driver for Fake {
    fn read(&self, domain: Domain) -> Result<Reading, Problem> {
        Ok(match domain {
            Domain::Core => self.core,
            Domain::Memory => self.memory,
        })
    }

    fn write(&mut self, domain: Domain, offset: i32) -> Result<(), Problem> {
        self.writes.push((domain, offset));
        if self.refuses_memory && domain == Domain::Memory && offset != 0 {
            return Err(no());
        }
        if !self.ignores_writes {
            match domain {
                Domain::Core => self.core.offset = offset,
                Domain::Memory => self.memory.offset = offset,
            }
        }
        Ok(())
    }
}

const WANTED: Offsets = Offsets {
    core: 100,
    memory: 500,
};

fn no() -> Problem {
    Problem::Driver("secret detail".into())
}

fn done(offsets: Offsets) -> Reply {
    gpu_clocks::set(&mut Fake::new(), offsets)
}

fn keeper(state: &TempDir, boot: &str) -> Keeper {
    Keeper::during(state.path(), boot)
}

#[test]
fn ranges_are_those_of_the_driver_within_llts() {
    let limits = gpu_clocks::read(&Fake::new()).unwrap().limits;
    assert_eq!((limits.core.min, limits.core.max), (-500, 500));
    assert_eq!((limits.memory.min, limits.memory.max), (-2000, 2000));
}

#[test]
fn offsets_are_written_and_read_back() {
    let mut driver = Fake::new();
    let Reply::Done(Clocks { offsets, .. }) = gpu_clocks::set(&mut driver, WANTED) else {
        panic!("not applied");
    };
    assert_eq!(offsets, WANTED);
    assert_eq!(driver.writes, [(Domain::Core, 100), (Domain::Memory, 500)]);
}

#[test]
fn offsets_outside_the_range_are_never_written() {
    for wanted in [
        Offsets {
            core: 501,
            memory: 0,
        },
        Offsets {
            core: 0,
            memory: -2001,
        },
        Offsets {
            core: i32::MIN,
            memory: i32::MAX,
        },
    ] {
        let mut driver = Fake::new();
        assert!(matches!(
            gpu_clocks::set(&mut driver, wanted),
            Reply::Refused(_)
        ));
        assert!(driver.writes.is_empty());
    }
}

#[test]
fn a_fixed_clock_is_left_alone() {
    let fixed = Reading {
        offset: 0,
        min: 0,
        max: 0,
    };
    let mut driver = Fake::new();
    driver.memory = fixed;
    let core_only = Offsets {
        core: 50,
        memory: 0,
    };
    assert!(matches!(
        gpu_clocks::set(&mut driver, core_only),
        Reply::Done(_)
    ));
    assert_eq!(driver.writes, [(Domain::Core, 50)]);
    assert!(matches!(
        gpu_clocks::set(&mut driver, WANTED),
        Reply::Refused(_)
    ));
    driver.core = fixed;
    assert!(gpu_clocks::read(&driver).is_err());
}

#[test]
fn a_half_applied_change_is_reset() {
    let mut driver = Fake::new();
    driver.refuses_memory = true;
    let reply = gpu_clocks::set(&mut driver, WANTED);
    assert!(matches!(reply, Reply::Failed { restored: true, .. }));
    assert_eq!(driver.core.offset, 0);
}

#[test]
fn an_unconfirmed_change_is_reset_even_if_the_driver_reports_zero() {
    let mut driver = Fake::new();
    driver.ignores_writes = true;
    assert!(matches!(
        gpu_clocks::set(&mut driver, WANTED),
        Reply::Failed { .. }
    ));
    assert_eq!(driver.writes[2..], [(Domain::Core, 0), (Domain::Memory, 0)]);
}

#[test]
fn nothing_is_applied_after_a_restart_unless_asked() {
    let state = TempDir::new().unwrap();
    let first = keeper(&state, "one");
    assert!(first.keep_after_restart(true).is_err());
    first.apply(WANTED, done).unwrap();
    first.shutting_down(true).unwrap();
    let second = keeper(&state, "two");
    assert_eq!(second.wanted_after_restart().unwrap(), None);
    let shown = second.read().unwrap();
    assert_eq!((shown.offsets, shown.in_use), (WANTED, false));
}

#[test]
fn offsets_return_after_a_clean_restart() {
    let state = TempDir::new().unwrap();
    let first = keeper(&state, "one");
    first.apply(WANTED, done).unwrap();
    first.keep_after_restart(true).unwrap();
    assert_eq!(first.wanted_after_restart().unwrap(), None);
    first.shutting_down(true).unwrap();
    let second = keeper(&state, "two");
    assert_eq!(second.wanted_after_restart().unwrap(), Some(WANTED));
    second.apply(WANTED, done).unwrap();
    assert!(second.read().unwrap().after_restart);
}

#[test]
fn offsets_stay_off_after_a_crash_until_applied_again() {
    let state = TempDir::new().unwrap();
    let first = keeper(&state, "one");
    first.apply(WANTED, done).unwrap();
    first.keep_after_restart(true).unwrap();
    for boot in ["two", "three"] {
        let later = keeper(&state, boot);
        later.shutting_down(true).unwrap();
        assert_eq!(later.wanted_after_restart().unwrap(), None);
        assert!(later.read().unwrap().held_back);
    }
    let last = keeper(&state, "three");
    last.apply(WANTED, done).unwrap();
    assert!(!last.read().unwrap().held_back);
}

#[test]
fn a_crash_while_applying_counts_as_a_crash() {
    let state = TempDir::new().unwrap();
    let first = keeper(&state, "one");
    first.apply(WANTED, done).unwrap();
    first.keep_after_restart(true).unwrap();
    first.shutting_down(true).unwrap();
    let second = keeper(&state, "two");
    let held_back_if_it_ended_here = Cell::new(false);
    second
        .apply(WANTED, |offsets| {
            let next = keeper(&state, "three").read().unwrap();
            held_back_if_it_ended_here.set(next.held_back);
            done(offsets)
        })
        .unwrap();
    assert!(held_back_if_it_ended_here.get());
}

#[test]
fn a_cancelled_shutdown_is_not_a_clean_one() {
    let state = TempDir::new().unwrap();
    let first = keeper(&state, "one");
    first.apply(WANTED, done).unwrap();
    first.keep_after_restart(true).unwrap();
    first.shutting_down(true).unwrap();
    first.shutting_down(false).unwrap();
    assert!(keeper(&state, "two").read().unwrap().held_back);
}

#[test]
fn refused_offsets_keep_the_previous_ones() {
    let state = TempDir::new().unwrap();
    let keeper = keeper(&state, "one");
    keeper.apply(WANTED, done).unwrap();
    let before = keeper.read().unwrap();
    let other = Offsets { core: 1, memory: 1 };
    assert!(keeper.apply(other, |_| Reply::Refused(no())).is_err());
    assert_eq!(keeper.read().unwrap(), before);
}

#[test]
fn a_failure_and_a_reset_both_forget_the_offsets() {
    let state = TempDir::new().unwrap();
    let keeper = keeper(&state, "one");
    for forget in [
        (
            WANTED,
            Reply::Failed {
                problem: no(),
                restored: true,
            },
        ),
        (Offsets::NONE, done(Offsets::NONE)),
    ] {
        keeper.apply(WANTED, done).unwrap();
        keeper.keep_after_restart(true).unwrap();
        let _ = keeper.apply(forget.0, |_| forget.1);
        let shown = keeper.read().unwrap();
        assert_eq!(shown.offsets, Offsets::NONE);
        assert!(!shown.in_use && !shown.after_restart);
        assert!(shown.limits.is_some());
    }
}

#[test]
fn a_damaged_file_does_not_prevent_a_reset() {
    let state = TempDir::new().unwrap();
    fs::write(state.path().join("gpu-clocks.json"), "{").unwrap();
    let keeper = keeper(&state, "one");
    assert!(keeper.wanted_after_restart().is_err());
    assert!(keeper.apply(WANTED, done).is_err());
    keeper.apply(Offsets::NONE, done).unwrap();
    assert!(keeper.read().is_ok());
}
