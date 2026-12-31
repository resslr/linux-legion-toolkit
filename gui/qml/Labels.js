.pragma library

const values = {
    "power-mode": {
        quiet: qsTr("Quiet"),
        balance: qsTr("Balance"),
        performance: qsTr("Performance"),
        extreme: qsTr("Extreme"),
        godmode: qsTr("Custom")
    },
    "battery": {
        conservation: qsTr("Conservation"),
        normal: qsTr("Normal"),
        rapidcharge: qsTr("Rapid Charge")
    },
    "hybrid-mode": {
        on: qsTr("Hybrid"),
        onigpuonly: qsTr("Hybrid-iGPU"),
        onauto: qsTr("Hybrid-Auto"),
        off: qsTr("dGPU")
    },
    "white-keyboard-backlight": {
        off: qsTr("Off"),
        low: qsTr("Low"),
        high: qsTr("High"),
        on: qsTr("On")
    },
    "instant-boot": {
        off: qsTr("Off"),
        acadapter: qsTr("AC Adapter"),
        usbpowerdelivery: qsTr("USB Power Delivery"),
        acadapterandusbpowerdelivery: qsTr("AC and USB PD")
    }
}

const features = {
    "power-mode": qsTr("Power Mode"),
    "battery": qsTr("Battery Mode"),
    "hybrid-mode": qsTr("GPU Working Mode"),
    "always-on-usb": qsTr("Always on USB"),
    "instant-boot": qsTr("Instant Boot"),
    "flip-to-start": qsTr("Flip To Start"),
    "over-drive": qsTr("Over Drive"),
    "fn-lock": qsTr("Fn Lock"),
    "win-key": qsTr("Windows Key Lock"),
    "touchpad-lock": qsTr("Touchpad Lock"),
    "camera": qsTr("Camera"),
    "panel-logo-backlight": qsTr("Panel logo backlight"),
    "ports-backlight": qsTr("Ports backlight"),
    "white-keyboard-backlight": qsTr("Keyboard backlight")
}

const effects = {
    "always": qsTr("Always"),
    "spiral-rainbow": qsTr("Spiral Rainbow"),
    "rainbow-wave": qsTr("Rainbow Wave"),
    "color-change": qsTr("Color Change"),
    "color-pulse": qsTr("Color Pulse"),
    "color-wave": qsTr("Color Wave"),
    "smooth": qsTr("Smooth"),
    "raining": qsTr("Raining"),
    "ripples": qsTr("Ripples"),
    "lighting": qsTr("Lighting"),
    "audio-bounce": qsTr("Audio Bounce"),
    "audio-ripple": qsTr("Audio Ripple"),
    "aurora-sync": qsTr("Aurora Sync"),
    "horse-race-lamp": qsTr("Horse Race Lamp"),
    "breath": qsTr("Breath"),
    "wave": qsTr("Wave")
}

const speeds = [qsTr("Slow"), qsTr("Medium"), qsTr("Fast")]
const directions = [qsTr("Bottom to Top"), qsTr("Top to Bottom"), qsTr("Right to Left"), qsTr("Left to Right")]
const rotations = [qsTr("Clockwise"), qsTr("Counter Clockwise")]

const rgbPresets = {
    0: qsTr("Off"),
    1: qsTr("Preset 1"),
    2: qsTr("Preset 2"),
    3: qsTr("Preset 3"),
    4: qsTr("Preset 4")
}

const rgbEffects = {
    "static": qsTr("Static"),
    "breath": qsTr("Breath"),
    "smooth": qsTr("Smooth"),
    "wave-rtl": qsTr("Wave Right"),
    "wave-ltr": qsTr("Wave Left")
}

const rgbColorful = ["static", "breath"]

const rgbSpeeds = {
    "slowest": qsTr("Slowest"),
    "slow": qsTr("Slow"),
    "fast": qsTr("Fast"),
    "fastest": qsTr("Fastest")
}

const rgbBrightness = {
    "low": qsTr("Low"),
    "high": qsTr("High")
}

const sensors = {
    "Fan 1": qsTr("CPU Fan"),
    "Fan 2": qsTr("GPU Fan"),
    "Fan 4": qsTr("System Fan"),
    "IC": qsTr("Motherboard")
}

const batteryStates = {
    "Charging": qsTr("Charging"),
    "Discharging": qsTr("Discharging"),
    "Not charging": qsTr("Not charging"),
    "Full": qsTr("Full")
}

const order = {
    "battery": ["conservation", "normal", "rapidcharge"]
}

function value(feature, name) {
    const known = values[feature]
    if (known && known[name])
        return known[name]
    if (name === "on")
        return qsTr("On")
    return name === "off" ? qsTr("Off") : name
}

function featureName(feature) {
    return features[feature] ?? feature
}

function sensorName(name) {
    return sensors[name] ?? name
}

function batteryState(name) {
    return batteryStates[name] ?? qsTr("Unknown state")
}

function rpm(speed) {
    return qsTr("%1 RPM").arg(speed)
}

function zones(count) {
    return count === 1 ? qsTr("1 zone") : qsTr("%1 zones").arg(count)
}

function effectName(kind) {
    return effects[kind] || qsTr("Unknown effect")
}

function isRainbow(effect) {
    return effect.color_mode === "random" || ["spiral-rainbow", "rainbow-wave", "wave", "audio-bounce", "audio-ripple"].includes(effect.kind)
}

function effectDetails(effect) {
    const parts = [effect.keys.length > 0 ? zones(effect.keys.length) : qsTr("All keys")]
    if (effect.speed > 0)
        parts.push(speeds[effect.speed - 1])
    if (effect.direction > 0)
        parts.push(directions[effect.direction - 1])
    if (effect.rotation > 0)
        parts.push(rotations[effect.rotation - 1])
    return parts.join(", ")
}

function sorted(feature, choices) {
    const wanted = order[feature]
    if (!wanted)
        return choices
    return [...choices].sort((a, b) => wanted.indexOf(a.value) - wanted.indexOf(b.value))
}

function blockedReasons(feature, choices) {
    const reasons = new Map()
    for (const choice of choices) {
        if (choice.blocked)
            reasons.set(choice.blocked, [...(reasons.get(choice.blocked) || []), value(feature, choice.value)])
    }
    return [...reasons].map(([reason, names]) => names.join(", ") + ": " + reason).join("\n")
}

const limits = {
    ppt_pl1_spl: [qsTr("Long Term Power Limit"), qsTr("What the CPU may use for as long as it needs.")],
    ppt_pl2_sppt: [qsTr("Short Term Power Limit"), qsTr("What the CPU may use in short bursts.")],
    ppt_pl3_fppt: [qsTr("Peak Power Limit"), qsTr("What the CPU may use for a moment.")],
    ppt_cpu_cl: [qsTr("Long Term Power Limit (Cross Loading)"), qsTr("What the CPU may use while the GPU is busy. Lower leaves more cooling for the GPU.")],
    ppt_pl1_tau: [qsTr("Short Term Power Limit Duration"), qsTr("How long a short burst of the CPU may last.")],
    ppt_pl1_apu_spl: [qsTr("APU sPPT Power Limit"), qsTr("What the processor and its built-in graphics may use together.")],
    cpu_temp: [qsTr("CPU Temperature Limit"), qsTr("The CPU slows down when it gets this hot.")],
    gpu_nv_ppab: [qsTr("Dynamic Boost"), qsTr("Extra power the GPU may take over from the CPU.")],
    gpu_nv_ctgp: [qsTr("Configurable TGP"), qsTr("What the GPU may use without any boost.")],
    gpu_temp: [qsTr("GPU Temperature Limit"), qsTr("The GPU slows down when it gets this hot.")],
    gpu_nv_ac_offset: [qsTr("Total Processing Power Target on AC"), qsTr("Extra power on top of the GPU's base limit while the power adapter is connected.")],
    gpu_nv_cpu_boost: [qsTr("GPU to CPU Dynamic Boost"), qsTr("Extra power the CPU may take over from the GPU.")]
}

function limitName(limit) {
    if (limits[limit.id])
        return limits[limit.id][0]
    const text = limit.description.replace(/^Set the /, "") || qsTr("Unnamed limit")
    return text.charAt(0).toUpperCase() + text.slice(1)
}

function limitDetails(limit) {
    return limits[limit.id]?.[1] ?? ""
}

function limitGroup(id) {
    return /^d?gpu_/.test(id) ? qsTr("GPU") : qsTr("CPU")
}

function sortedLimits(list) {
    const known = Object.keys(limits)
    const place = limit => (/^d?gpu_/.test(limit.id) ? 100 : 0) + (known.includes(limit.id) ? known.indexOf(limit.id) : known.length)
    return [...list].sort((a, b) => place(a) - place(b))
}

function limitUnit(id) {
    if (id.endsWith("_temp"))
        return "°C"
    if (id.endsWith("_tau"))
        return "s"
    return /^(ppt|gpu_nv)_/.test(id) ? "W" : ""
}

function plain(name) {
    return name.replace(/</g, "&lt;")
}
