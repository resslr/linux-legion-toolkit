.pragma library

const names = {
    page: qsTr("Macro"),
    about: qsTr("You can record series of key presses and invoke them using the number pad on your keyboard."),
    enable: qsTr("Enable"),
    options: qsTr("Recording options"),
    keyboard: qsTr("Keyboard only"),
    mouse: qsTr("Keyboard keys and mouse buttons"),
    everything: qsTr("All inputs"),
    record: qsTr("Record"),
    recording: qsTr("Recording..."),
    repeat: qsTr("Repeat"),
    dontRepeat: qsTr("Don't repeat"),
    ignoreDelays: qsTr("Ignore delays")
}

const reason = qsTr("The password makes sure that no other program can slip in a macro.")
const questions = {
    first: qsTr("New macros have to be allowed with your password once."),
    now: qsTr("Enter your password to allow the new macros."),
    save: qsTr("When you save, you are asked for your password to allow the new recording.")
}

const numberPad = ["7", "8", "9", "4", "5", "6", "1", "2", "3", "0"]
const shownKeys = 12

const rows = [[2, "1234567890-="], [16, "QWERTYUIOP[]"], [30, "ASDFGHJKL;'`"], [43, "\\ZXCVBNM,./"]]
const keys = {
    1: qsTr("Esc"), 14: qsTr("Backspace"), 15: qsTr("Tab"), 28: qsTr("Enter"), 29: qsTr("Left Ctrl"),
    42: qsTr("Left Shift"), 54: qsTr("Right Shift"), 55: qsTr("Numpad *"), 56: qsTr("Left Alt"),
    57: qsTr("Space"), 58: qsTr("Caps Lock"), 69: qsTr("Num Lock"), 70: qsTr("Scroll Lock"),
    74: qsTr("Numpad -"), 78: qsTr("Numpad +"), 83: qsTr("Numpad ."), 86: qsTr("Extra key"), 87: "F11", 88: "F12",
    96: qsTr("Numpad Enter"), 97: qsTr("Right Ctrl"), 98: qsTr("Numpad /"), 99: qsTr("Print Screen"),
    100: qsTr("Right Alt"), 102: qsTr("Home"), 103: qsTr("Up"), 104: qsTr("Page Up"), 105: qsTr("Left"),
    106: qsTr("Right"), 107: qsTr("End"), 108: qsTr("Down"), 109: qsTr("Page Down"), 110: qsTr("Insert"),
    111: qsTr("Delete"), 113: qsTr("Mute"), 114: qsTr("Volume down"), 115: qsTr("Volume up"), 119: qsTr("Pause"),
    125: qsTr("Windows key"), 127: qsTr("Menu"), 163: qsTr("Next track"), 164: qsTr("Play or pause"),
    165: qsTr("Previous track"), 166: qsTr("Stop playback")
}
const buttons = {
    272: qsTr("Left button"), 273: qsTr("Right button"), 274: qsTr("Middle button"), 275: qsTr("Back button"),
    276: qsTr("Forward button")
}

function keyName(code) {
    if (code >= 59 && code <= 68)
        return "F" + (code - 58)
    const row = rows.find(([first, letters]) => code >= first && code < first + letters.length)
    return keys[code] ?? (row ? row[1][code - row[0]] : qsTr("Key %1").arg(code))
}

function inputName(event) {
    return event.type === "key" ? keyName(event.code) : buttons[event.code] ?? qsTr("Button %1").arg(event.code - 271)
}

function wheel(event) {
    const count = Math.abs(event.steps)
    if (event.axis === "vertical")
        return event.steps > 0 ? qsTr("Wheel down, %1").arg(count) : qsTr("Wheel up, %1").arg(count)
    return event.steps > 0 ? qsTr("Wheel right, %1").arg(count) : qsTr("Wheel left, %1").arg(count)
}

function describe(event) {
    switch (event.type) {
    case "key":
    case "button":
        return (event.pressed ? qsTr("%1 pressed") : qsTr("%1 released")).arg(inputName(event))
    case "wheel":
        return wheel(event)
    default:
        return qsTr("Pointer moved by %1, %2").arg(event.x).arg(event.y)
    }
}

function icon(event) {
    switch (event.type) {
    case "key":
        return "input-keyboard-symbolic"
    case "move":
        return "transform-move"
    default:
        return "input-mouse-symbolic"
    }
}

function shown(events) {
    const found = []
    for (const event of events) {
        const last = found[found.length - 1]
        if (event.type === "move" && last?.type === "move") {
            last.x += event.x
            last.y += event.y
            last.delay += event.delay
        } else {
            found.push(Object.assign({}, event))
        }
    }
    return found
}

function duration(milliseconds) {
    if (milliseconds < 1000)
        return qsTr("%1 ms").arg(milliseconds)
    const seconds = Math.round(milliseconds / 100) / 10
    return seconds < 60 ? qsTr("%1 s").arg(seconds) : qsTr("%1 min %2 s").arg(Math.floor(seconds / 60)).arg(Math.round(seconds % 60))
}

function pressed(events) {
    const names = events.filter(event => event.pressed).map(inputName)
    return names.slice(0, shownKeys).join(", ") + (names.length > shownKeys ? ", …" : "")
}

function summary(macro) {
    const events = macro.events
    const length = events.reduce((sum, event) => sum + (event.delay ?? 0), 0)
    const parts = [macro.ignore_delays ? qsTr("without delays") : duration(length)]
    if ((macro.repeat ?? 1) > 1)
        parts.push(qsTr("repeated %1 times").arg(macro.repeat))
    if (events.some(event => event.type === "move"))
        parts.push(qsTr("moves the pointer"))
    return [pressed(events), parts.join(" · ")].filter(text => text.length > 0).join("\n")
}

function countdown(seconds) {
    return seconds === 1 ? qsTr("Recording will start in 1 second...") : qsTr("Recording will start in %1 seconds...").arg(seconds)
}

function off(numbers) {
    if (numbers.length === 0)
        return ""
    const still = numbers.length === 1
        ? qsTr("Macros are off, so %1 still types a %1.").arg(numbers[0])
        : qsTr("Macros are off, so the number pad still types numbers.")
    return still + " " + questions.first
}

function trouble(status) {
    if (status.message)
        return status.message
    if (!status.listening || status.keyboards > 0)
        return ""
    if (status.occupied > 0)
        return qsTr("Another program, for example one that remaps keys, keeps the keyboard to itself. Macro keys work once it lets go of the keyboard.")
    if (status.unusable > 0)
        return qsTr("The number pad of this keyboard can't be used for macros, because its driver doesn't let keys be changed.")
    return qsTr("No keyboard with a number pad is connected. Macro keys work as soon as you connect one. Actions can play macros without it.")
}

function ready(status, number) {
    if (!status.listening)
        return qsTr("Macros are paused.")
    const left = status.occupied > 0 ? qsTr("Another keyboard is left out, because another program keeps it to itself.")
        : status.unusable > 0 ? qsTr("Another keyboard is left out, because its driver doesn't let keys be changed.") : ""
    const how = qsTr("Ready. To try it, click into a text field and press %1 on the number pad. The key lights up here while its macro plays, and any macro key stops it.").arg(number)
    return [how, left].filter(text => text.length > 0).join(" ")
}

function choiceName(choice) {
    const number = /^play-([0-9])$/.exec(choice)?.[1]
    return number ? qsTr("Macro %1 (deleted)").arg(number) : qsTr("%1 (missing)").arg(choice)
}

function empty() {
    return { repeat: 1, ignore_delays: false, events: [] }
}
