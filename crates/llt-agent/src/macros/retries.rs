use std::time::Duration;

const MOST: u32 = 3;

pub struct Retries {
    after: Duration,
    stable: Duration,
    count: u32,
    opened: Option<Duration>,
}

impl Retries {
    pub fn new(after: Duration, stable: Duration) -> Self {
        Self {
            after,
            stable,
            count: 0,
            opened: None,
        }
    }

    pub fn reset(&mut self) {
        self.count = 0;
    }

    pub fn opened(&mut self, now: Duration) {
        self.opened = Some(now);
    }

    pub fn next(&mut self, now: Duration) -> Option<Duration> {
        let opened = self.opened.take();
        if opened.is_some_and(|opened| now.saturating_sub(opened) >= self.stable) {
            self.reset();
        }
        if self.count == MOST {
            return None;
        }
        self.count += 1;
        Some(now + self.after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn a_service_that_keeps_stopping_is_started_three_times_only() {
        let mut retries = Retries::new(at(3), at(60));
        let mut now = at(0);
        for _ in 0..3 {
            retries.opened(now);
            now += at(59);
            assert_eq!(retries.next(now), Some(now + at(3)));
        }
        retries.opened(now);
        assert_eq!(retries.next(now), None);
        assert_eq!(retries.next(now + at(600)), None);

        retries.opened(now);
        now += at(60);
        assert_eq!(retries.next(now), Some(now + at(3)));

        retries.next(now);
        retries.next(now);
        assert_eq!(retries.next(now), None);
        retries.reset();
        assert!(retries.next(now).is_some());
    }
}
