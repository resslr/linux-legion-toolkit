use crate::{
    FeatureId,
    lighting::{EffectKind, RgbBrightness, RgbEffect, RgbSpeed},
};

pub fn feature(id: FeatureId) -> &'static str {
    match id {
        FeatureId::PowerMode => "Power Mode",
        FeatureId::Battery => "Battery Mode",
        FeatureId::HybridMode => "GPU Working Mode",
        FeatureId::AlwaysOnUsb => "Always on USB",
        FeatureId::InstantBoot => "Instant Boot",
        FeatureId::FlipToStart => "Flip To Start",
        FeatureId::OverDrive => "Over Drive",
        FeatureId::FnLock => "Fn Lock",
        FeatureId::WinKey => "Windows Key Lock",
        FeatureId::TouchpadLock => "Touchpad Lock",
        FeatureId::Camera => "Camera",
        FeatureId::PanelLogoBacklight => "Panel logo backlight",
        FeatureId::PortsBacklight => "Ports backlight",
        FeatureId::WhiteKeyboardBacklight => "Keyboard backlight",
    }
}

pub fn value(id: FeatureId, value: &str) -> &str {
    match (id, value) {
        (FeatureId::HybridMode, "on") => "Hybrid",
        (FeatureId::HybridMode, "onigpuonly") => "Hybrid-iGPU",
        (FeatureId::HybridMode, "onauto") => "Hybrid-Auto",
        (FeatureId::HybridMode, "off") => "dGPU",
        (_, "quiet") => "Quiet",
        (_, "balance") => "Balance",
        (_, "performance") => "Performance",
        (_, "extreme") => "Extreme",
        (_, "godmode") => "Custom",
        (_, "conservation") => "Conservation",
        (_, "normal") => "Normal",
        (_, "rapidcharge") => "Rapid Charge",
        (_, "acadapter") => "AC Adapter",
        (_, "usbpowerdelivery") => "USB Power Delivery",
        (_, "acadapterandusbpowerdelivery") => "AC and USB PD",
        (_, "on") => "On",
        (_, "off") => "Off",
        (_, "low") => "Low",
        (_, "high") => "High",
        _ => value,
    }
}

const LIMITS: [(&str, &str); 12] = [
    ("ppt_pl1_spl", "Long Term Power Limit"),
    ("ppt_pl2_sppt", "Short Term Power Limit"),
    ("ppt_pl3_fppt", "Peak Power Limit"),
    ("ppt_cpu_cl", "Long Term Power Limit (Cross Loading)"),
    ("ppt_pl1_tau", "Short Term Power Limit Duration"),
    ("ppt_pl1_apu_spl", "APU sPPT Power Limit"),
    ("cpu_temp", "CPU Temperature Limit"),
    ("gpu_nv_ppab", "Dynamic Boost"),
    ("gpu_nv_ctgp", "Configurable TGP"),
    ("gpu_temp", "GPU Temperature Limit"),
    ("gpu_nv_ac_offset", "Total Processing Power Target on AC"),
    ("gpu_nv_cpu_boost", "GPU to CPU Dynamic Boost"),
];

pub fn limit<'a>(id: &str, driver_text: &'a str) -> &'a str {
    LIMITS
        .iter()
        .find(|(known, _)| *known == id)
        .map_or(driver_text.trim_start_matches("Set the "), |(_, name)| name)
}

pub(crate) fn is_limit(id: &str) -> bool {
    LIMITS.iter().any(|(known, _)| *known == id)
}

pub fn unit(limit: &str) -> &'static str {
    if limit.ends_with("_temp") {
        " °C"
    } else if limit.ends_with("_tau") {
        " s"
    } else if limit.starts_with("ppt_") || limit.starts_with("gpu_nv_") {
        " W"
    } else {
        ""
    }
}

pub fn sensor(name: &str) -> &str {
    match name {
        "Fan 1" => "CPU Fan",
        "Fan 2" => "GPU Fan",
        "Fan 4" => "System Fan",
        "IC" => "Motherboard",
        _ => name,
    }
}

pub fn effect(kind: EffectKind) -> &'static str {
    match kind {
        EffectKind::Always => "Always",
        EffectKind::SpiralRainbow => "Spiral Rainbow",
        EffectKind::RainbowWave => "Rainbow Wave",
        EffectKind::ColorChange => "Color Change",
        EffectKind::ColorPulse => "Color Pulse",
        EffectKind::ColorWave => "Color Wave",
        EffectKind::Smooth => "Smooth",
        EffectKind::Raining => "Raining",
        EffectKind::Ripples => "Ripples",
        EffectKind::AudioRipple => "Audio Ripple",
        EffectKind::AudioBounce => "Audio Bounce",
        EffectKind::Lighting => "Lighting",
        EffectKind::AuroraSync => "Aurora Sync",
        EffectKind::HorseRaceLamp => "Horse Race Lamp",
        EffectKind::Breath => "Breath",
        EffectKind::Wave => "Wave",
        EffectKind::Other(_) => "Unknown effect",
    }
}

pub fn rgb_effect(effect: RgbEffect) -> &'static str {
    match effect {
        RgbEffect::Static => "Static",
        RgbEffect::Breath => "Breath",
        RgbEffect::Smooth => "Smooth",
        RgbEffect::WaveRtl => "Wave Right",
        RgbEffect::WaveLtr => "Wave Left",
    }
}

pub fn rgb_speed(speed: RgbSpeed) -> &'static str {
    match speed {
        RgbSpeed::Slowest => "Slowest",
        RgbSpeed::Slow => "Slow",
        RgbSpeed::Fast => "Fast",
        RgbSpeed::Fastest => "Fastest",
    }
}

pub fn rgb_brightness(brightness: RgbBrightness) -> &'static str {
    match brightness {
        RgbBrightness::Low => "Low",
        RgbBrightness::High => "High",
    }
}
