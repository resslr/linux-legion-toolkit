use std::{sync::Arc, time::Duration};

use llt_core::macros::{Document, Input, Macro};

const LATEST: Duration = Duration::from_secs(1);
const SPACING: Duration = Duration::from_millis(2);

pub trait Keys {
    fn send(&mut self, inputs: &[Input]) -> Result<(), String>;
}

pub struct Player {
    pub number: u8,
    recorded: Macro,
    pass: u8,
    next: usize,
    due: Duration,
    down: Vec<Input>,
}

impl Player {
    pub fn new(document: &Arc<Document>, number: u8, now: Duration) -> Option<Self> {
        let recorded = document.macros.get(&number)?.clone();
        let first = recorded.delay(recorded.events.first()?);
        Some(Self {
            number,
            recorded,
            pass: 1,
            next: 0,
            due: now + first,
            down: Vec::new(),
        })
    }

    pub fn wait(&self, now: Duration) -> Duration {
        self.due.saturating_sub(now)
    }

    pub fn play(&mut self, now: Duration, keys: &mut impl Keys) -> Result<bool, String> {
        if now < self.due {
            return Ok(false);
        }
        let Some(event) = self.recorded.events.get(self.next).copied() else {
            return Ok(true);
        };
        let held = event.input.held();
        if let Some((up, true)) = held {
            self.down.push(up);
        }
        keys.send(&[event.input])?;
        if let Some((up, false)) = held {
            self.down.retain(|held| *held != up);
        }
        self.next += 1;
        if self.next == self.recorded.events.len() {
            if self.pass == self.recorded.repeat {
                return Ok(true);
            }
            self.pass += 1;
            self.next = 0;
        }
        if now.saturating_sub(self.due) > LATEST {
            self.due = now;
        }
        self.due += self.recorded.delay(&self.recorded.events[self.next]);
        self.due = self.due.max(now + SPACING);
        Ok(false)
    }

    pub fn release(&mut self, keys: &mut impl Keys) -> Result<(), String> {
        if self.down.is_empty() {
            return Ok(());
        }
        let ups: Vec<_> = self.down.iter().rev().copied().collect();
        keys.send(&ups)?;
        self.down.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use llt_core::macros::parse;
    use serde_json::json;

    use super::*;

    #[derive(Default)]
    struct Typed(Vec<(u16, bool)>, bool);

    impl Keys for Typed {
        fn send(&mut self, inputs: &[Input]) -> Result<(), String> {
            if self.1 {
                return Err("It did not answer.".into());
            }
            for input in inputs {
                let Input::Key { code, pressed } = *input else {
                    return Err("only keys".into());
                };
                self.0.push((code, pressed));
            }
            Ok(())
        }
    }

    fn document(repeat: u8, ignore_delays: bool) -> Arc<Document> {
        let key = |code: u16, pressed: bool, delay: u32| json!({ "type": "key", "code": code, "pressed": pressed, "delay": delay });
        let events = [
            key(42, true, 100),
            key(30, true, 50),
            key(30, false, 50),
            key(42, false, 20),
        ];
        let recorded =
            json!({ "repeat": repeat, "ignore_delays": ignore_delays, "events": events });
        let text = json!({ "version": 1, "macros": { "1": recorded } });
        Arc::new(parse(&text.to_string()).unwrap())
    }

    fn at(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    #[test]
    fn events_keep_their_distance_even_if_one_is_late() {
        let (mut typed, document) = (Typed::default(), document(2, false));
        let mut player = Player::new(&document, 1, at(1000)).unwrap();
        assert_eq!(player.wait(at(1000)), at(100));
        assert_eq!(player.play(at(1099), &mut typed), Ok(false));
        assert!(typed.0.is_empty());
        assert_eq!(player.play(at(1110), &mut typed), Ok(false));
        assert_eq!(player.wait(at(1110)), at(40));
        for time in [1150, 1200] {
            assert_eq!(player.play(at(time), &mut typed), Ok(false));
        }
        assert_eq!(player.play(at(1220), &mut typed), Ok(false));
        assert_eq!(player.wait(at(1220)), at(100));
        assert_eq!(player.play(at(9000), &mut typed), Ok(false));
        assert_eq!(player.wait(at(9000)), at(50));
        for time in [9050, 9100] {
            assert_eq!(player.play(at(time), &mut typed), Ok(false));
        }
        assert_eq!(player.play(at(9120), &mut typed), Ok(true));
        assert_eq!(typed.0.len(), 8);
    }

    #[test]
    fn whatever_is_down_is_released_in_reverse() {
        let (mut typed, document) = (Typed::default(), document(1, true));
        let mut player = Player::new(&document, 1, at(0)).unwrap();
        assert_eq!(player.play(at(0), &mut typed), Ok(false));
        assert_eq!(player.play(at(1), &mut typed), Ok(false));
        assert_eq!(typed.0.len(), 1);
        assert_eq!(player.play(at(2), &mut typed), Ok(false));
        player.release(&mut typed).unwrap();
        player.release(&mut typed).unwrap();
        assert_eq!(typed.0, [(42, true), (30, true), (30, false), (42, false)]);
        assert!(Player::new(&document, 2, at(0)).is_none());
    }

    #[test]
    fn a_key_counts_as_down_until_its_release_was_sent() {
        let (mut typed, document) = (Typed::default(), document(1, true));
        let mut player = Player::new(&document, 1, at(0)).unwrap();
        player.play(at(0), &mut typed).unwrap();
        player.play(at(2), &mut typed).unwrap();
        typed.1 = true;
        assert!(player.play(at(4), &mut typed).is_err());
        assert!(player.release(&mut typed).is_err());
        typed.1 = false;
        player.release(&mut typed).unwrap();
        assert_eq!(typed.0[2..], [(30, false), (42, false)]);
    }
}
