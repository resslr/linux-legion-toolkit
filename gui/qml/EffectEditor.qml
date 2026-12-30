import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "Labels.js" as Labels

ColumnLayout {
    id: root

    required property var rules
    required property var selection
    required property var displaced
    property bool oneZone: false
    property string kind: "always"
    property int speed: 2
    property int direction: 4
    property int spin: 1
    property bool random: false
    property var colors: ["#ffffff"]
    readonly property var rule: rules.find(rule => rule.kind === kind) ?? rules[0]
    readonly property var shownColors: rule ? colors.slice(0, rule.max_colors) : []
    readonly property bool allLights: rule?.all_lights ?? false
    readonly property bool needsKeys: rule !== undefined && !rule.whole_keyboard && !allLights && selection.length === 0

    readonly property var effect: ({
        kind: kind,
        speed: speed,
        direction: direction,
        rotation: spin,
        color_mode: random ? "random" : "custom",
        colors: random ? [] : shownColors,
        keys: selection
    })

    function focusFirst() {
        first.forceActiveFocus(Qt.TabFocusReason)
    }

    function edit(effect) {
        kind = effect.kind
        speed = effect.speed || 2
        direction = effect.direction || 4
        spin = effect.rotation || 1
        random = effect.color_mode === "random"
        colors = effect.colors.length > 0 ? effect.colors : ["#ffffff"]
    }

    function reset() {
        edit({ kind: "always", speed: 2, direction: 4, rotation: 1, color_mode: "custom", colors: ["#ffffff"] })
    }

    function replaceColor(index, color) {
        const next = [...colors]
        next[index] = color.toString().slice(0, 7)
        colors = next
    }

    spacing: Kirigami.Units.largeSpacing

    ColorDialog {
        id: colorDialog

        property int index: 0

        title: qsTr("Choose a color")
        onAccepted: root.replaceColor(index, selectedColor)
    }

    GridLayout {
        Layout.fillWidth: true
        columns: 2
        columnSpacing: Kirigami.Units.largeSpacing
        rowSpacing: Kirigami.Units.largeSpacing

        Controls.Label {
            text: qsTr("Effect")
        }

        Controls.ComboBox {
            id: first

            Accessible.name: qsTr("Effect")
            model: root.rules.map(rule => Labels.effectName(rule.kind))
            currentIndex: root.rules.findIndex(rule => rule.kind === root.kind)
            onActivated: index => root.kind = root.rules[index].kind
        }

        Controls.Label {
            visible: root.rule?.speed ?? false
            text: qsTr("Speed")
        }

        Controls.ComboBox {
            visible: root.rule?.speed ?? false
            Accessible.name: qsTr("Speed")
            model: Labels.speeds
            currentIndex: root.speed - 1
            onActivated: index => root.speed = index + 1
        }

        Controls.Label {
            visible: root.rule?.direction ?? false
            text: qsTr("Direction")
        }

        Controls.ComboBox {
            visible: root.rule?.direction ?? false
            Accessible.name: qsTr("Direction")
            model: Labels.directions
            currentIndex: root.direction - 1
            onActivated: index => root.direction = index + 1
        }

        Controls.Label {
            visible: root.rule?.rotation ?? false
            text: qsTr("Direction")
        }

        Controls.ComboBox {
            visible: root.rule?.rotation ?? false
            Accessible.name: qsTr("Direction")
            model: Labels.rotations
            currentIndex: root.spin - 1
            onActivated: index => root.spin = index + 1
        }

        Controls.Label {
            visible: (root.rule?.max_colors ?? 0) > 0
            text: qsTr("Colors")
        }

        Flow {
            Layout.fillWidth: true
            visible: (root.rule?.max_colors ?? 0) > 0
            spacing: Kirigami.Units.smallSpacing

            Controls.CheckBox {
                text: qsTr("Random Color")
                checked: root.random
                onToggled: root.random = checked
            }

            Repeater {
                model: root.random ? 0 : root.shownColors.length

                ColorButton {
                    required property int index

                    shade: root.shownColors[index] ?? "#ffffff"
                    Accessible.name: qsTr("Color %1: %2").arg(index + 1).arg(shade)
                    onClicked: {
                        colorDialog.index = index
                        colorDialog.selectedColor = shade
                        colorDialog.open()
                    }
                }
            }

            IconButton {
                visible: !root.random && root.shownColors.length < (root.rule?.max_colors ?? 0)
                icon.name: "list-add"
                text: qsTr("Add color")
                onClicked: root.colors = [...root.shownColors, "#ffffff"]
            }

            IconButton {
                visible: !root.random && root.shownColors.length > 1
                icon.name: "list-remove"
                text: qsTr("Remove last color")
                onClicked: root.colors = root.shownColors.slice(0, -1)
            }
        }
    }

    Controls.Label {
        Layout.fillWidth: true
        visible: !root.oneZone
        text: root.allLights
            ? qsTr("This effect will be applied to the whole keyboard and will replace all other effects.")
            : root.rule?.whole_keyboard
            ? qsTr("This effect always covers every key.")
            : root.needsKeys
                ? qsTr("Select the zones to use on the keyboard above.")
                : qsTr("Applies to the selection: %1.").arg(Labels.zones(root.selection.length))
        wrapMode: Text.Wrap
    }

    Hint {
        visible: root.allLights
        text: qsTr("The keyboard itself has to hear the sound. It is not confirmed that this works on Linux.")
    }

    Controls.Label {
        Layout.fillWidth: true
        visible: root.displaced.length > 0 && !root.allLights
        text: qsTr("Applying deletes %1, which can't share zones with other effects.")
            .arg(root.displaced.map(effect => Labels.effectName(effect.kind)).join(", "))
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
        color: Kirigami.Theme.neutralTextColor
    }
}
