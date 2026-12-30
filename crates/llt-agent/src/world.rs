use std::collections::{BTreeMap, BTreeSet};

use crate::{clock::LocalTime, step::LateEffect};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hardware {
    pub charger: Option<bool>,
    pub battery: Option<u8>,
    pub power_mode: Option<String>,
    pub external_display: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct World {
    pub charger: Option<bool>,
    pub low_wattage: Option<bool>,
    pub battery: Option<u8>,
    pub power_mode: Option<String>,
    pub external_display: Option<bool>,
    pub lid_closed: Option<bool>,
    pub locked: Option<bool>,
    pub locker: Option<bool>,
    pub gamemode: Option<bool>,
    pub steam_game: Option<bool>,
    pub apps: BTreeMap<String, bool>,
    pub time: Option<LocalTime>,
    pub daylight: Option<bool>,
    pub wifi: Option<BTreeSet<String>>,
    pub usb: Option<BTreeSet<String>>,
    pub active_preset: Option<String>,
    pub gpu_mode: Option<String>,
    pub idle: BTreeMap<u32, bool>,
    pub displays_on: Option<bool>,
    pub hdr: Option<bool>,
}

impl World {
    pub fn see(&mut self, seen: Hardware) {
        self.charger = seen.charger.or(self.charger);
        self.battery = seen.battery.or(self.battery);
        self.external_display = seen.external_display.or(self.external_display);
        self.power_mode = seen.power_mode.or_else(|| self.power_mode.take());
    }

    pub fn without_each_change(&self, before: &Self) -> Vec<Self> {
        let Self {
            charger,
            low_wattage,
            battery,
            power_mode,
            external_display,
            lid_closed,
            locked,
            locker,
            gamemode,
            steam_game,
            apps,
            time,
            daylight,
            wifi,
            usb,
            active_preset,
            gpu_mode,
            idle,
            displays_on,
            hdr,
        } = before;
        let mut worlds = Vec::new();
        let mut undo = |restore: &dyn Fn(&mut Self)| {
            let mut world = self.clone();
            restore(&mut world);
            if world != *self {
                worlds.push(world);
            }
        };
        undo(&|world| world.charger = *charger);
        undo(&|world| world.low_wattage = *low_wattage);
        undo(&|world| world.battery = *battery);
        undo(&|world| world.external_display = *external_display);
        undo(&|world| world.power_mode.clone_from(power_mode));
        undo(&|world| world.lid_closed = *lid_closed);
        undo(&|world| world.locked = *locked);
        undo(&|world| world.gamemode = *gamemode);
        undo(&|world| world.time = *time);
        undo(&|world| world.daylight = *daylight);
        undo(&|world| world.wifi.clone_from(wifi));
        undo(&|world| world.usb.clone_from(usb));
        undo(&|world| world.active_preset.clone_from(active_preset));
        undo(&|world| world.gpu_mode.clone_from(gpu_mode));
        undo(&|world| world.idle.clone_from(idle));
        undo(&|world| world.displays_on = *displays_on);
        undo(&|world| world.hdr = *hdr);
        for (name, running) in apps {
            undo(&|world| {
                if let Some(now) = world.apps.get_mut(name) {
                    *now = *running;
                }
            });
        }
        undo(&|world| world.steam_game = *steam_game);
        undo(&|world| world.locker = *locker);
        worlds
    }

    pub fn late_change_since(&self, before: &Self) -> Option<LateEffect> {
        if self.wifi != before.wifi {
            Some(LateEffect::Wifi)
        } else if self.hdr != before.hdr {
            Some(LateEffect::Hdr)
        } else if self.displays_on != before.displays_on {
            Some(LateEffect::Displays)
        } else {
            None
        }
    }

    pub fn app_change_since(&self, before: &Self) -> Option<(String, bool)> {
        self.apps
            .iter()
            .find(|(name, running)| before.apps.get(*name).is_some_and(|then| then != *running))
            .map(|(name, running)| (name.clone(), *running))
    }

    pub fn is_locked(&self) -> Option<bool> {
        match (self.locked, self.locker) {
            (_, Some(true)) => Some(true),
            (None, locker) => locker,
            (locked, _) => locked,
        }
    }

    pub fn game(&self) -> Option<bool> {
        match (self.gamemode, self.steam_game) {
            (Some(true), _) => Some(true),
            (_, steam) => steam,
        }
    }

    pub fn preset_in_use(&self, preset: &str) -> Option<bool> {
        if self.power_mode.as_ref()? != "godmode" {
            return Some(false);
        }
        Some(self.active_preset.as_ref()? == preset)
    }

    pub fn any_running(&self, apps: &[String]) -> Option<bool> {
        let known: Vec<_> = apps.iter().map(|app| self.apps.get(app)).collect();
        if known.contains(&Some(&true)) {
            Some(true)
        } else if known.contains(&None) {
            None
        } else {
            Some(false)
        }
    }
}
