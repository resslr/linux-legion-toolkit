use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::Duration,
};

use crate::world::World;

pub const SHORTEST_IDLE: u32 = 10;

pub const RETRY_INTERVAL: Duration = if cfg!(test) {
    Duration::from_millis(50)
} else {
    Duration::from_secs(5)
};

pub const STILL: Duration = Duration::from_secs(1);
pub const WAIT_FOR_STILLNESS: Duration = if cfg!(test) {
    Duration::from_secs(3)
} else {
    Duration::from_secs(10)
};
pub const NOT_OFF: &str = "The displays were not turned off.";
pub const IN_USE: &str =
    "The displays were not turned off, because the laptop is in use or an app keeps them on.";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Wanted {
    pub idle: BTreeSet<u32>,
    pub displays: bool,
    pub hdr: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    pub idle: BTreeMap<u32, bool>,
    pub displays_on: Option<bool>,
    pub hdr: Option<bool>,
}

impl Wanted {
    pub fn take(&mut self, idle: bool, displays: bool, hdr: bool) -> Self {
        let taken = Self {
            idle: if idle {
                std::mem::take(&mut self.idle)
            } else {
                BTreeSet::new()
            },
            displays: self.displays && displays,
            hdr: self.hdr && hdr,
        };
        self.displays &= !displays;
        self.hdr &= !hdr;
        taken
    }
}

impl Seen {
    pub fn update(self, world: &mut World) {
        for (seconds, idle) in self.idle {
            if let Some(known) = world.idle.get_mut(&seconds) {
                *known = idle;
            }
        }
        world.displays_on = self.displays_on.or(world.displays_on);
        world.hdr = self.hdr.or(world.hdr);
    }

    pub fn add(&mut self, other: Self) {
        self.idle.extend(other.idle);
        self.displays_on = other.displays_on.or(self.displays_on);
        self.hdr = other.hdr.or(self.hdr);
    }
}

pub type End = Box<dyn FnOnce() + Send>;

pub trait Watched: Send + 'static {
    fn seen(&self) -> &Seen;
    fn next_change(&mut self) -> io::Result<()>;
    fn end(&self) -> End;
    fn still_idle(&self) -> BTreeSet<u32> {
        BTreeSet::new()
    }
}

#[derive(Default)]
struct Following {
    stopped: bool,
    end: Option<End>,
}

pub struct Follower(Arc<Mutex<Following>>);

impl Drop for Follower {
    fn drop(&mut self) {
        let mut following = locked(&self.0);
        following.stopped = true;
        let end = following.end.take();
        drop(following);
        if let Some(end) = end {
            end();
        }
    }
}

fn locked(following: &Mutex<Following>) -> MutexGuard<'_, Following> {
    following.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn follow<W: Watched>(
    idle: BTreeSet<u32>,
    open: impl Fn(BTreeSet<u32>) -> io::Result<W> + Send + 'static,
    report: impl Fn(Seen) + Send + 'static,
) -> (Follower, Seen) {
    let first = open(BTreeSet::new())
        .inspect_err(|e| eprintln!("the desktop cannot be watched, trying again: {e}"))
        .ok();
    let seen = match &first {
        Some(watched) => watched.seen().clone(),
        None => Seen {
            idle: idle.into_iter().map(|seconds| (seconds, false)).collect(),
            ..Seen::default()
        },
    };
    let shared = Arc::new(Mutex::new(Following::default()));
    let follower = Follower(Arc::clone(&shared));
    thread::spawn(move || {
        let mut watched = first;
        let mut still_idle = BTreeSet::new();
        loop {
            if let Some(watched) = watched {
                still_idle = watch(watched, &shared, &report);
            }
            if locked(&shared).stopped {
                return;
            }
            thread::sleep(RETRY_INTERVAL);
            if locked(&shared).stopped {
                return;
            }
            watched = open(still_idle.clone()).ok();
        }
    });
    (follower, seen)
}

fn watch<W: Watched>(
    mut watched: W,
    shared: &Mutex<Following>,
    report: &impl Fn(Seen),
) -> BTreeSet<u32> {
    let publish = |watched: &W| {
        let mut following = locked(shared);
        if !following.stopped {
            following.end = Some(watched.end());
            report(watched.seen().clone());
        }
        !following.stopped
    };
    while publish(&watched) {
        if let Err(e) = watched.next_change() {
            if !locked(shared).stopped {
                eprintln!("the desktop is no longer watched, trying again: {e}");
            }
            break;
        }
    }
    watched.still_idle()
}
