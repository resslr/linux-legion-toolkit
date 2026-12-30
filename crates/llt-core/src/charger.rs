use std::time::Duration;

use crate::{Sysfs, battery, features::LEGION};

pub const SETTLE: Duration = Duration::from_secs(10);
const FULL_POWER: u32 = 1;
const NO_ANSWER: u32 = 0;

pub fn low_wattage(sys: &Sysfs) -> Option<bool> {
    let read = |attr: &str| sys.parse::<u32>(format!("{LEGION}/{attr}")).ok();
    let (fit, mode) = (read("isacfitforoc"), read("powerchargemode"));
    if fit.is_none() && mode.is_none() {
        return None;
    }
    if !battery::adapter_connected(sys)? {
        return Some(false);
    }
    if mode == Some(NO_ANSWER) {
        return None;
    }
    Some([fit, mode].into_iter().flatten().any(|n| n != FULL_POWER))
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum State {
    #[default]
    Unknown,
    Fine,
    Suspected(Duration),
    Low(Duration),
}

#[derive(Debug, Default)]
pub struct Watch(State);

impl Watch {
    pub fn see(&mut self, low: Option<bool>, now: Duration) -> Option<bool> {
        self.0 = match (self.0, low) {
            (state, None) => state,
            (_, Some(false)) => State::Fine,
            (State::Unknown, Some(true)) => State::Low(now),
            (State::Fine, Some(true)) => State::Suspected(now),
            (State::Suspected(since), Some(true)) => match now.checked_sub(since) {
                Some(waited) if waited >= SETTLE => State::Low(since),
                Some(_) => State::Suspected(since),
                None => State::Suspected(now),
            },
            (State::Low(since), Some(true)) => State::Low(since),
        };
        match self.0 {
            State::Unknown | State::Suspected(_) => None,
            State::Fine => Some(false),
            State::Low(_) => Some(true),
        }
    }

    pub fn settling(&self) -> bool {
        matches!(self.0, State::Suspected(_))
    }

    pub fn low_since(&self) -> Option<Duration> {
        match self.0 {
            State::Low(since) => Some(since),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn a_moment_of_low_power_after_plugging_in_is_no_warning() {
        let mut watch = Watch::default();
        assert_eq!(watch.see(Some(false), at(100)), Some(false));
        assert_eq!(watch.see(Some(true), at(101)), None);
        assert!(watch.settling());
        assert_eq!(watch.see(Some(true), at(110)), None);
        assert_eq!(watch.see(Some(false), at(110)), Some(false));
        assert_eq!(watch.see(Some(true), at(111)), None);
        assert_eq!(watch.see(Some(true), at(120)), None);
        assert_eq!(watch.see(Some(true), at(121)), Some(true));
        assert!(!watch.settling());
        assert_eq!(watch.low_since(), Some(at(111)));
    }

    #[test]
    fn what_is_there_at_the_start_needs_no_wait() {
        assert_eq!(Watch::default().see(Some(true), at(5)), Some(true));
    }

    #[test]
    fn a_missing_answer_changes_nothing() {
        let mut watch = Watch::default();
        assert_eq!(watch.see(None, at(1)), None);
        assert_eq!(watch.see(Some(true), at(2)), Some(true));
        assert_eq!(watch.see(None, at(3)), Some(true));
        assert_eq!(watch.low_since(), Some(at(2)));
        watch.see(Some(false), at(4));
        watch.see(Some(true), at(5));
        assert_eq!(watch.see(None, at(60)), None);
    }

    #[test]
    fn a_charger_that_stays_connected_counts_once() {
        let mut watch = Watch::default();
        watch.see(Some(false), at(0));
        watch.see(Some(true), at(30));
        for time in [40, 3600] {
            assert_eq!(watch.see(Some(true), at(time)), Some(true));
            assert_eq!(watch.low_since(), Some(at(30)));
        }
        assert_eq!(watch.see(None, at(7200)), Some(true));
        assert_eq!(watch.low_since(), Some(at(30)));
        watch.see(Some(false), at(7230));
        watch.see(Some(true), at(7260));
        watch.see(Some(true), at(7270));
        assert_eq!(watch.low_since(), Some(at(7260)));
    }

    #[test]
    fn a_clock_set_back_starts_the_wait_again() {
        let mut watch = Watch::default();
        watch.see(Some(false), at(1000));
        watch.see(Some(true), at(1001));
        assert_eq!(watch.see(Some(true), at(500)), None);
        assert_eq!(watch.see(Some(true), at(510)), Some(true));
    }
}
