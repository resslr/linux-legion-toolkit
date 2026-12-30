.pragma library

const everywhere = {
    1: "Esc", 2: "F1", 3: "F2", 4: "F3", 5: "F4", 6: "F5", 7: "F6", 8: "F7", 9: "F8", 10: "F9", 11: "F10",
    12: "F11", 13: "F12", 14: qsTr("Insert"), 15: qsTr("Print Screen"), 16: qsTr("Delete"), 17: qsTr("Home"),
    18: qsTr("End"), 19: qsTr("Page Up"), 20: qsTr("Page Down"), 56: qsTr("Backspace"), 64: qsTr("Tab"),
    85: qsTr("Caps Lock"), 119: qsTr("Enter"), 106: qsTr("Left Shift"), 141: qsTr("Right Shift"),
    127: qsTr("Left Ctrl"), 128: "Fn", 150: qsTr("Windows key"), 151: qsTr("Left Alt"), 152: qsTr("Space"),
    155: qsTr("Right Ctrl"), 157: qsTr("Up"), 156: qsTr("Left"), 159: qsTr("Down"), 161: qsTr("Right"),
    38: qsTr("Num Lock"), 39: qsTr("Numpad /"), 40: qsTr("Numpad *"), 41: qsTr("Numpad -"), 104: qsTr("Numpad +"),
    167: qsTr("Numpad Enter"), 165: qsTr("Numpad ."), 163: qsTr("Numpad 0"), 142: qsTr("Numpad 1"),
    144: qsTr("Numpad 2"), 146: qsTr("Numpad 3"), 121: qsTr("Numpad 4"), 123: qsTr("Numpad 5"),
    124: qsTr("Numpad 6"), 79: qsTr("Numpad 7"), 80: qsTr("Numpad 8"), 81: qsTr("Numpad 9"), 1501: qsTr("Logo")
}

const american = {
    22: "`", 23: "1", 24: "2", 25: "3", 26: "4", 27: "5", 28: "6", 29: "7", 30: "8", 31: "9", 32: "0", 33: "-",
    34: "=", 66: "Q", 67: "W", 68: "E", 69: "R", 70: "T", 71: "Y", 72: "U", 73: "I", 74: "O", 75: "P", 76: "[",
    77: "]", 78: "\\", 109: "A", 110: "S", 88: "D", 89: "F", 90: "G", 113: "H", 114: "J", 91: "K", 92: "L",
    93: ";", 95: "'", 130: "Z", 131: "X", 111: "C", 112: "V", 135: "B", 136: "N", 115: "M", 116: ",", 117: ".",
    118: "/", 154: qsTr("Right Alt")
}

function keyName(key, layout, arrangement) {
    if (layout === "24-zone")
        return qsTr("Zone %1").arg(key)
    if (key >= 1001 && key <= 1018 && arrangement === "full-alternative")
        return qsTr("Case lights, part %1").arg(key - 1000)
    if (key >= 1001 && key <= 1018)
        return qsTr("Case lights")
    if (key >= 501 && key <= 510)
        return qsTr("Light strip, part %1").arg(key - 500)
    return everywhere[key] ?? (layout === "ANSI" ? american[key] : undefined) ?? qsTr("Key %1").arg(key)
}
