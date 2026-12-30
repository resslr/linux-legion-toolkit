use std::{
    fs::File,
    io::Read,
    sync::{Arc, atomic::Ordering},
    thread,
    time::{Duration, SystemTime},
};

use futures_util::StreamExt;
use llt_core::{FeatureId, battery, charger, features};
use rustix::event::{PollFd, PollFlags, poll};
use zbus::{Connection, object_server::SignalEmitter};

use crate::{Hardware, Toolkit, login::LoginProxy};

const PROFILE: &str = "/sys/firmware/acpi/platform_profile";
const RESUME_DELAY: Duration = Duration::from_secs(3);
const SETTLE: Duration = Duration::from_millis(300);
const RETRY_INTERVAL: Duration = Duration::from_secs(5);
const BATTERY_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq)]
pub enum Reaction {
    AnnounceOnly,
    KeepPresetApplied,
}

pub fn power_mode(hardware: Arc<Hardware>, emitter: SignalEmitter<'static>, reaction: Reaction) {
    thread::spawn(move || {
        let mut known = None;
        let mut failing = false;
        loop {
            let result = wait_for_change(&hardware, &emitter, reaction, &mut known);
            if let Err(e) = &result {
                if !failing {
                    eprintln!("the power mode cannot be watched, trying again: {e}");
                }
                thread::sleep(RETRY_INTERVAL);
            }
            failing = result.is_err();
        }
    });
}

pub fn battery(hardware: Arc<Hardware>, emitter: SignalEmitter<'static>) {
    thread::spawn(move || {
        let mut known = hardware.look_at_charger().low_since();
        loop {
            if let Some(mut battery) = battery::read(&hardware.sys) {
                hardware.battery.update(&mut battery, SystemTime::now());
            }
            let (low_since, settling) = {
                let charger = hardware.look_at_charger();
                (charger.low_since(), charger.settling())
            };
            if low_since.is_some()
                && low_since != known
                && let Err(e) = zbus::block_on(Toolkit::low_wattage_charger_connected(&emitter))
            {
                eprintln!("the low wattage charger was not announced: {e}");
            }
            known = low_since;
            thread::sleep(if settling {
                charger::SETTLE
            } else {
                BATTERY_INTERVAL
            });
        }
    });
}

pub fn lighting(hardware: Arc<Hardware>) {
    thread::spawn(move || {
        let _guard = hardware.lock();
        hardware.send_lighting_again();
    });
}

fn wait_for_change(
    hardware: &Hardware,
    emitter: &SignalEmitter<'_>,
    reaction: Reaction,
    known: &mut Option<String>,
) -> std::io::Result<()> {
    let mut file = File::open(PROFILE)?;
    file.read_to_string(&mut String::new())?;
    if let Some(mode) = newly_set(known, settled_power_mode(hardware))
        && let Err(e) = zbus::block_on(Toolkit::power_mode_changed(emitter, &mode))
    {
        eprintln!("the new power mode was not announced: {e}");
    }
    if reaction == Reaction::KeepPresetApplied {
        let _guard = hardware.lock();
        hardware.keep_preset_applied();
    }
    let mut events = [PollFd::new(&file, PollFlags::PRI)];
    poll(&mut events, None)?;
    thread::sleep(SETTLE);
    Ok(())
}

fn settled_power_mode(hardware: &Hardware) -> Option<String> {
    let _guard = hardware.lock();
    features::read(&hardware.sys, FeatureId::PowerMode)
        .ok()
        .map(|feature| feature.value)
}

fn newly_set(known: &mut Option<String>, current: Option<String>) -> Option<String> {
    let current = current?;
    let before = known.replace(current.clone())?;
    (before != current).then_some(current)
}

pub async fn resume(connection: &Connection, hardware: Arc<Hardware>) -> zbus::Result<()> {
    let login = LoginProxy::new(connection).await?;
    let mut signals = login.receive_prepare_for_sleep().await?;
    while let Some(signal) = signals.next().await {
        if signal.args()?.start {
            continue;
        }
        let hardware = Arc::clone(&hardware);
        blocking::unblock(move || {
            thread::sleep(RESUME_DELAY);
            let _guard = hardware.lock();
            hardware.custom_applied.store(false, Ordering::Relaxed);
            hardware.keep_preset_applied();
            hardware.send_lighting_again();
        })
        .await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::newly_set;

    #[test]
    fn announces_only_real_power_mode_changes() {
        let mut known = None;
        let mut see = |mode: Option<&str>| newly_set(&mut known, mode.map(str::to_owned));
        assert_eq!(see(Some("balance")), None);
        assert_eq!(see(Some("balance")), None);
        assert_eq!(see(Some("quiet")), Some("quiet".into()));
        assert_eq!(see(None), None);
        assert_eq!(see(Some("quiet")), None);
        assert_eq!(see(Some("balance")), Some("balance".into()));
    }
}
