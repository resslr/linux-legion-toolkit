.pragma library

const names = {
    page: qsTr("Automation"),
    enable: qsTr("Enable"),
    actions: qsTr("Actions"),
    quickActions: qsTr("Quick Actions"),
    add: qsTr("Add new"),
    addStep: qsTr("Add step"),
    runNow: qsTr("Run now"),
    exclusive: qsTr("Exclusive"),
    runOnStartup: qsTr("Run on startup"),
    minutes: qsTr("Minutes"),
    seconds: qsTr("Seconds")
}

const growing = ["preset", "hertz", "size", "action", "key"]

function empty(quick) {
    return {
        name: "",
        enabled: true,
        match: "all",
        triggers: [],
        steps: [],
        exclusive: true,
        run_on_startup: false,
        quick: quick
    }
}

function initial(field, quickActions) {
    switch (field.input) {
    case "choice":
        return (field.choices.find(choice => !choice.blocked) ?? field.choices[0])?.value ?? ""
    case "number":
    case "time":
    case "days":
    case "duration":
    case "devices":
        return field.default
    case "quick-action":
        return quickActions[0] ?? ""
    default:
        return ""
    }
}

function create(entry, quickActions) {
    const item = { type: entry.type }
    for (const field of entry.fields)
        item[field.id] = initial(field, quickActions)
    return item
}

function control(field) {
    if (field.input === "choice")
        return growing.includes(field.id) || field.choices.length > 6 ? "combo" : "segments"
    return field.input === "quick-action" ? "combo" : field.input
}

function hint(field) {
    if (field.hint)
        return field.hint
    if (field.id === "apps")
        return qsTr("Program names, for example steam, mpv")
    if (field.id === "command")
        return qsTr("App or command, for example steam")
    if (field.input === "file")
        return field.content === "lighting"
            ? qsTr("File exported from the Lighting page")
            : qsTr("Sound file, for example ~/Music/bell.wav")
    return field.label
}

function localPath(url) {
    return decodeURIComponent(String(url).replace(/^file:\/\//, ""))
}

function isEmpty(field, value) {
    if (field.input === "devices")
        return value.length === 0
    return !field.optional && typeof value === "string" && value.trim().length === 0
}

function timeOf(text) {
    const [, hours, minutes] = /^\s*(\d{1,2}):(\d{2})\s*$/.exec(text ?? "") ?? []
    return hours !== undefined && Number(hours) < 24 && Number(minutes) < 60 ? hours.padStart(2, "0") + ":" + minutes : ""
}

function withPressedKey(triggers, key, catalog) {
    const index = triggers.map(item => item.type).lastIndexOf("special-key")
    const choices = catalog.triggers.find(entry => entry.type === "special-key")?.fields[0].choices ?? []
    if (index < 0 || triggers[index].key === key || !choices.some(choice => choice.value === key))
        return null
    return triggers.map((item, i) => i === index ? Object.assign({}, item, { key: key }) : item)
}

function duration(seconds, unit, before, smallest, largest) {
    if (unit === 1)
        return before && before.shown === seconds ? before.exact : seconds
    const minutes = Math.round(seconds / 60)
    return 60 * Math.max(Math.ceil(smallest / 60), Math.min(Math.floor(largest / 60), minutes))
}

function deviceId(device) {
    return device.slice(0, 9)
}

function devices(connected, chosen) {
    const ids = chosen.map(deviceId)
    const known = connected.map(choice => deviceId(choice.value))
    const absent = chosen.filter(device => !known.includes(deviceId(device)))
    return [
        ...connected.map(choice => ({
            value: choice.value,
            label: choice.label,
            chosen: ids.includes(deviceId(choice.value)),
            absent: false
        })),
        ...absent.map(device => ({ value: device, label: device.slice(10) || qsTr("Unnamed device (%1)").arg(device), chosen: true, absent: true }))
    ]
}

function chooseDevice(chosen, device, wanted) {
    const others = chosen.filter(other => deviceId(other) !== deviceId(device))
    return wanted ? [...others, device] : others
}

function listText(names) {
    return names.map(name => /[",]/.test(name) ? `"${name.replace(/"/g, '""')}"` : name).join(", ")
}

function listItems(text) {
    const parts = (text ?? "").match(/\s*"(?:[^"]|"")*"[^,]*|[^,]+/g) ?? []
    return parts
        .map(part => part.trim())
        .map(part => part.startsWith('"') ? part.replace(/^"((?:[^"]|"")*)"/, "$1").replace(/""/g, '"').trim() : part)
        .filter(part => part.length > 0)
}

function addToList(text, names) {
    const known = listItems(text)
    const added = names.filter(name => !known.includes(name))
    const kept = (text ?? "").replace(/[\s,]+$/, "")
    return added.length === 0 ? text : [kept, listText(added)].filter(part => part.length > 0).join(", ")
}

function choiceIsGone(entry, item) {
    return entry.fields.some(field => control(field) === "segments" && !field.choices.some(choice => choice.value === item[field.id]))
}

function gapOf(field, value) {
    if (field.input === "time" && !timeOf(value))
        return qsTr("Enter a time such as 08:30")
    if (!isEmpty(field, value))
        return ""
    if (field.input === "devices")
        return qsTr("Choose at least one device")
    if (field.id === "command")
        return qsTr("Choose an app or a command")
    return qsTr("Fill in %1").arg(field.label)
}

function gapIn(items, entries) {
    for (let i = 0; i < items.length; ++i) {
        const item = items[i]
        const fields = entries.find(entry => entry.type === item.type)?.fields ?? []
        const text = fields.map(field => gapOf(field, item[field.id])).find(gap => gap.length > 0)
            ?? (item.type === "time-range" && timeOf(item.from) === timeOf(item.to) ? qsTr("Choose two different times") : "")
        if (text)
            return { number: i + 1, text: text }
    }
    return null
}

function missing(draft, catalog) {
    if (draft.name.trim().length === 0)
        return qsTr("Give it a name first")
    if (!draft.quick && draft.triggers.length === 0)
        return qsTr("Choose when it runs")
    const trigger = gapIn(draft.triggers, catalog.triggers)
    if (trigger)
        return trigger.text
    if (draft.steps.length === 0)
        return qsTr("Add at least one step")
    const step = gapIn(draft.steps, catalog.steps)
    return step ? qsTr("Step %1: %2").arg(step.number).arg(step.text) : ""
}

function finished(draft, catalog) {
    const tidy = (item, entries) => {
        const times = (entries.find(entry => entry.type === item.type)?.fields ?? []).filter(field => field.input === "time")
        return Object.assign({}, item, ...times.map(field => ({ [field.id]: timeOf(item[field.id]) || item[field.id] })))
    }
    const rule = Object.assign({}, draft, {
        triggers: draft.triggers.map(item => tidy(item, catalog.triggers)),
        steps: draft.steps.map(item => tidy(item, catalog.steps))
    })
    delete rule.quick
    return rule
}

function icon(state) {
    switch (state) {
    case "running":
        return "media-playback-start"
    case "done":
        return "dialog-ok-apply"
    case "failed":
        return "dialog-error"
    case "stopped":
        return "media-playback-stop"
    default:
        return "media-skip-forward"
    }
}
