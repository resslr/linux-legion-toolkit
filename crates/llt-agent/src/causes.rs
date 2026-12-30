use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use crate::{
    desktop_step::DesktopStep,
    step::{LateEffect, Step},
    world::World,
};

const LATE_EFFECT: Duration = Duration::from_secs(10);
const WATCHED_SCANS: u8 = 3;

pub type Chain = BTreeSet<String>;

struct AppCause {
    chain: Chain,
    scans_left: u8,
    certain: bool,
}

#[derive(Default)]
pub struct Causes {
    late: BTreeMap<LateEffect, (Duration, Chain)>,
    apps: BTreeMap<(String, bool), AppCause>,
}

impl Causes {
    pub fn expect(
        &mut self,
        step: &Step,
        apps: &BTreeMap<String, bool>,
        chain: &Chain,
        now: Duration,
    ) {
        if let Some(effect) = step.late_effect() {
            self.late.insert(effect, (now + LATE_EFFECT, chain.clone()));
        }
        for (app, known) in apps {
            let running = self.seems_running(app, *known);
            match step {
                Step::Desktop(DesktopStep::CloseApps(names))
                    if running && names.iter().any(|name| name.eq_ignore_ascii_case(app)) =>
                {
                    self.expect_app(app, false, true, chain);
                }
                Step::Program(command) if !running => {
                    self.expect_app(app, true, mentions(command, app), chain);
                }
                _ => {}
            }
        }
    }

    fn seems_running(&self, app: &str, known: bool) -> bool {
        let pending = self.apps.get(&(app.to_owned(), !known));
        known != pending.is_some_and(|cause| cause.certain)
    }

    fn expect_app(&mut self, app: &str, starts: bool, certain: bool, chain: &Chain) {
        let cause = self
            .apps
            .entry((app.to_owned(), starts))
            .or_insert(AppCause {
                chain: Chain::new(),
                scans_left: WATCHED_SCANS,
                certain,
            });
        cause.chain.extend(chain.iter().cloned());
        cause.scans_left = WATCHED_SCANS;
        cause.certain |= certain;
    }

    pub fn scanned(&mut self, started_by_rules: &BTreeSet<String>) {
        self.apps.retain(|_, cause| cause.scans_left > 0);
        for ((app, starts), cause) in &mut self.apps {
            cause.scans_left -= 1;
            cause.certain |= *starts && started_by_rules.contains(app);
        }
    }

    pub fn take(&mut self, before: &World, after: &World, now: Duration) -> Chain {
        if let Some(change) = after.app_change_since(before) {
            return match self.apps.remove(&change) {
                Some(cause) if cause.certain => cause.chain,
                _ => Chain::new(),
            };
        }
        after
            .late_change_since(before)
            .and_then(|effect| self.late.get(&effect))
            .filter(|(until, _)| now < *until)
            .map(|(_, chain)| chain.clone())
            .unwrap_or_default()
    }
}

fn mentions(command: &[String], app: &str) -> bool {
    let app = app.to_lowercase();
    command
        .iter()
        .any(|argument| argument.to_lowercase().contains(&app))
}
