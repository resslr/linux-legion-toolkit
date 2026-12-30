use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard},
};

use serde::Serialize;

const KEPT: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Running,
    Done,
    Failed,
    Stopped,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepResult {
    pub step: String,
    pub result: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Run {
    pub id: u64,
    pub rule: String,
    pub cause: String,
    pub state: State,
    pub message: Option<String>,
    pub started: i64,
    pub steps: Vec<StepResult>,
}

pub trait Reporter {
    fn report(&self, run: &Run);
}

#[derive(Default)]
pub struct Journal(Mutex<VecDeque<Run>>);

impl Journal {
    fn runs(&self) -> MutexGuard<'_, VecDeque<Run>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn record(&self, run: &Run) {
        let mut runs = self.runs();
        match runs.iter_mut().find(|known| known.id == run.id) {
            Some(known) => known.clone_from(run),
            None => {
                runs.push_front(run.clone());
                runs.truncate(KEPT);
            }
        }
    }

    pub fn newest_first(&self) -> Vec<Run> {
        self.runs().iter().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_is_updated_in_place_and_old_ones_drop_out() {
        let journal = Journal::default();
        let mut run = Run {
            id: 0,
            rule: "A".into(),
            cause: "manual".into(),
            state: State::Running,
            message: None,
            started: 0,
            steps: Vec::new(),
        };
        for id in 0..150 {
            run.id = id;
            journal.record(&run);
        }
        run.state = State::Done;
        journal.record(&run);
        let runs = journal.newest_first();
        assert_eq!(runs.len(), KEPT);
        assert_eq!((runs[0].id, runs[0].state), (149, State::Done));
    }
}
