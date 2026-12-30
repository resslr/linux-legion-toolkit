use std::{collections::VecDeque, time::Duration};

const PAUSE: Duration = Duration::from_secs(600);

struct Limit {
    window: Duration,
    runs: usize,
    words: &'static str,
    starts: VecDeque<Duration>,
    paused_until: Option<Duration>,
}

impl Limit {
    fn new(runs: usize, window: Duration, words: &'static str) -> Self {
        Self {
            window,
            runs,
            words,
            starts: VecDeque::new(),
            paused_until: None,
        }
    }

    fn allows(&mut self, now: Duration) -> Result<bool, String> {
        if self.paused_until.is_some_and(|until| now < until) {
            return Ok(false);
        }
        self.paused_until = None;
        self.starts
            .retain(|start| now.saturating_sub(*start) < self.window);
        if self.starts.len() >= self.runs {
            self.starts.clear();
            self.paused_until = Some(now + PAUSE);
            return Err(format!(
                "It ran {} times within {}, so it pauses for {} minutes.",
                self.runs,
                self.words,
                PAUSE.as_secs() / 60
            ));
        }
        Ok(true)
    }
}

pub struct Pace {
    fast: Limit,
    slow: Limit,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            fast: Limit::new(10, Duration::from_secs(60), "a minute"),
            slow: Limit::new(20, Duration::from_secs(600), "10 minutes"),
        }
    }
}

impl Pace {
    pub fn may_start(&mut self, now: Duration, repeats_by_design: bool) -> Result<bool, String> {
        if !self.fast.allows(now)? || !repeats_by_design && !self.slow.allows(now)? {
            return Ok(false);
        }
        self.fast.starts.push_back(now);
        if !repeats_by_design {
            self.slow.starts.push_back(now);
        }
        Ok(true)
    }
}
