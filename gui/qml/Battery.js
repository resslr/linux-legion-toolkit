.pragma library

const none = "–"
const shortFormat = 1
const statuses = {
    Charging: qsTr("Charging"),
    Discharging: qsTr("Running on battery"),
    Full: qsTr("Fully charged"),
    "Not charging": qsTr("Not charging")
}

function known(value) {
    return value !== undefined && value !== null
}

function number(value, digits) {
    return Number(value).toLocaleString(Qt.locale(), "f", digits)
}

function unit(value, digits, name) {
    return known(value) ? number(value, digits) + " " + name : ""
}

function power(watts) {
    if (!known(watts))
        return none
    const size = Math.abs(watts)
    if (size < 0.05)
        return number(0, 0) + " W"
    return (watts > 0 ? "+" : "−") + number(size, 1) + " W"
}

function use(watts) {
    return known(watts) ? number(watts, 1) + " W" : none
}

function duration(seconds) {
    const minutes = Math.max(0, Math.floor(seconds / 60))
    if (minutes < 1)
        return qsTr("less than a minute")
    const hours = Math.floor(minutes / 60)
    const days = Math.floor(hours / 24)
    if (days > 0)
        return qsTr("%1 d %2 h").arg(days).arg(hours % 24)
    return hours > 0 ? qsTr("%1 h %2 min").arg(hours).arg(minutes % 60) : qsTr("%1 min").arg(minutes)
}

function estimate(seconds) {
    if (!known(seconds))
        return none
    const step = seconds < 3600 ? 60 : 300
    return duration(Math.max(60, Math.round(seconds / step) * step))
}

function status(battery) {
    if (battery.status === "Discharging" && battery.adapter?.connected)
        return qsTr("Using more power than the charger gives")
    return statuses[battery.status] ?? qsTr("Status unknown")
}

function onBattery(stretch, now) {
    if (!stretch)
        return qsTr("Not on battery")
    const length = duration(now / 1000 - stretch.since)
    if (!stretch.unplugged_then)
        return qsTr("At least %1").arg(length)
    const start = new Date(stretch.since * 1000)
    const sameDay = start.toDateString() === new Date(now).toDateString()
    const time = sameDay
        ? start.toLocaleTimeString(Qt.locale(), shortFormat)
        : start.toLocaleString(Qt.locale(), shortFormat)
    return qsTr("%1, since %2").arg(length).arg(time)
}

function adapter(adapter) {
    if (!adapter)
        return ""
    if (!adapter.connected)
        return qsTr("Not connected")
    return known(adapter.usb_watts) ? qsTr("USB-C, up to %1 W").arg(number(adapter.usb_watts, 0)) : qsTr("Connected")
}

function weakCharger(battery) {
    return battery.adapter?.weak ? qsTr("Low wattage charger connected. It is too weak for full performance.") : ""
}

function modes(generation) {
    const limit = generation >= 7 ? qsTr("at about 80%")
        : generation > 0 ? qsTr("at about 60%")
        : qsTr("at 60% or 80%, depending on the model")
    return [
        qsTr("Conservation stops charging %1, so the battery lasts more years.").arg(limit),
        qsTr("Normal charges to 100%."),
        qsTr("Rapid charge fills the battery sooner, but heats and wears it more.")
    ].join("\n")
}

function details(pack) {
    const made = known(pack.made) ? new Date(pack.made + "T00:00:00").toLocaleDateString(Qt.locale(), shortFormat) : ""
    return [
        [qsTr("Energy now"), unit(pack.energy_wh, 1, "Wh")],
        [qsTr("Capacity when full"), unit(pack.full_wh, 1, "Wh")],
        [qsTr("Capacity when new"), unit(pack.design_wh, 1, "Wh")],
        [qsTr("Charge cycles"), known(pack.cycles) ? number(pack.cycles, 0) : ""],
        [qsTr("Voltage"), unit(pack.volts, 1, "V")],
        [qsTr("Temperature"), unit(pack.celsius, 0, "°C")],
        [qsTr("Manufacturer"), pack.manufacturer ?? ""],
        [qsTr("Model"), pack.model ?? ""],
        [qsTr("Type"), pack.technology ?? ""],
        [qsTr("Made on"), made]
    ].filter(([, value]) => value.length > 0).map(([label, value]) => ({ label, value }))
}
