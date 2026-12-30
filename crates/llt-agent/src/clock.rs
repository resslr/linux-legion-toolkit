use std::{
    cell::RefCell,
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant},
};

use jiff::{Timestamp, Zoned, tz::TimeZone};

use crate::sun::{Place, ZONES};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct LocalTime(pub i64);

impl LocalTime {
    pub fn minute_of_day(self) -> u16 {
        self.0.rem_euclid(1440).try_into().unwrap_or_default()
    }

    pub fn weekday(self) -> u8 {
        (self.0.div_euclid(1440) + 3)
            .rem_euclid(7)
            .try_into()
            .unwrap_or_default()
    }
}

const LONGEST_SHIFT: i64 = 180;

#[derive(Default)]
pub struct PassedMinutes(BTreeMap<LocalTime, i64>);

impl PassedMinutes {
    pub fn is_repeat(&mut self, local: LocalTime, minute: i64) -> bool {
        self.0
            .retain(|_, passed| (0..=LONGEST_SHIFT).contains(&(minute - *passed)));
        self.0
            .insert(local, minute)
            .is_some_and(|passed| passed < minute)
    }
}

pub trait Clock {
    fn now(&self) -> Duration;
    fn local(&self, minute: i64) -> LocalTime;
    fn second_of_day(&self) -> u32;
    fn unix(&self) -> i64;
    fn place(&self) -> Option<Place>;

    fn minute(&self) -> i64 {
        self.unix().div_euclid(60)
    }

    fn until_next(&self, period: u32) -> Duration {
        Duration::from_secs((period - self.second_of_day() % period).into())
    }
}

pub struct SystemClock {
    start: Instant,
    place: RefCell<(String, Option<Place>)>,
}

impl SystemClock {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
            place: RefCell::default(),
        }
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    fn local(&self, minute: i64) -> LocalTime {
        local_in(&TimeZone::system(), minute)
    }

    fn second_of_day(&self) -> u32 {
        let now = Zoned::now();
        let seconds =
            i32::from(now.hour()) * 3600 + i32::from(now.minute()) * 60 + i32::from(now.second());
        seconds.try_into().unwrap_or_default()
    }

    fn unix(&self) -> i64 {
        Timestamp::now().as_second()
    }

    fn place(&self) -> Option<Place> {
        let zone = zone()?;
        let mut known = self.place.borrow_mut();
        if known.0 != zone {
            *known = (zone.clone(), Place::of_zone(Path::new(ZONES), &zone));
        }
        known.1
    }
}

fn local_in(zone: &TimeZone, minute: i64) -> LocalTime {
    let seconds = minute * 60;
    let offset = Timestamp::from_second(seconds).map_or(0, |time| zone.to_offset(time).seconds());
    LocalTime((seconds + i64::from(offset)).div_euclid(60))
}

pub fn zone() -> Option<String> {
    TimeZone::system().iana_name().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_time_knows_the_day() {
        let thursday = LocalTime(8 * 60 + 5);
        assert_eq!((thursday.weekday(), thursday.minute_of_day()), (3, 485));
        let monday = LocalTime(4 * 1440);
        assert_eq!((monday.weekday(), monday.minute_of_day()), (0, 0));
    }

    #[test]
    fn local_time_follows_the_change_of_the_clocks() {
        let zone = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
        let at = |time: &str| {
            let minute = time.parse::<Timestamp>().unwrap().as_second() / 60;
            let around = [minute - 1, minute].map(|minute| local_in(&zone, minute));
            around.map(|local| (local.weekday(), local.minute_of_day()))
        };
        assert_eq!(at("2027-03-28T01:00:00Z"), [(6, 119), (6, 180)]);
        assert_eq!(at("2026-10-25T01:00:00Z"), [(6, 179), (6, 120)]);
    }

    #[test]
    fn only_an_hour_that_comes_again_is_a_repeat() {
        let mut passed = PassedMinutes::default();
        assert!(!passed.is_repeat(LocalTime(150), 1000));
        assert!(!passed.is_repeat(LocalTime(150), 1000));
        assert!(passed.is_repeat(LocalTime(150), 1060));
        assert!(!passed.is_repeat(LocalTime(151), 1061));
        assert!(!passed.is_repeat(LocalTime(151), 1061 + 9 * 60));
        assert!(!passed.is_repeat(LocalTime(151), 900));
    }

    #[test]
    fn periods_start_at_midnight() {
        struct Fixed(u32);
        impl Clock for Fixed {
            fn now(&self) -> Duration {
                Duration::ZERO
            }
            fn local(&self, minute: i64) -> LocalTime {
                LocalTime(minute)
            }
            fn second_of_day(&self) -> u32 {
                self.0
            }
            fn unix(&self) -> i64 {
                0
            }
            fn place(&self) -> Option<Place> {
                None
            }
        }
        let until = |second, period| Fixed(second).until_next(period).as_secs();
        assert_eq!((until(0, 60), until(59, 60)), (60, 1));
        assert_eq!((until(3599, 1800), until(3600, 1800)), (1, 1800));
        assert_eq!(until(86_399, 7 * 60), 7 * 60 - 86_399 % (7 * 60));
    }

    #[test]
    fn the_system_clock_agrees_with_the_calendar() {
        let now = Zoned::now();
        let clock = SystemClock::new();
        let local = clock.local(clock.minute());
        let weekday = now.weekday().to_monday_zero_offset();
        let minute = i64::from(now.hour()) * 60 + i64::from(now.minute());
        if i64::from(local.minute_of_day()) == minute {
            assert_eq!(i64::from(local.weekday()), i64::from(weekday));
        }
        assert!((i64::from(local.minute_of_day()) - minute).abs() <= 1 || minute == 1439);
    }
}
