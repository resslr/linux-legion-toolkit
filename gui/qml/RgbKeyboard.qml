import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "Fonts.js" as Fonts
import "Labels.js" as Labels

ColumnLayout {
    id: root

    required property var keyboard
    required property bool busy
    required property bool narrow
    property var draft: null
    readonly property int selected: keyboard.selected ?? 0
    readonly property bool sent: keyboard.sent ?? false
    readonly property var stored: keyboard.presets?.[selected - 1] ?? null
    readonly property var preset: draft ?? stored
    readonly property bool edited: draft !== null && JSON.stringify(draft) !== JSON.stringify(stored)
    readonly property bool colorful: Labels.rgbColorful.includes(preset?.effect)

    signal chosen(int preset)

    function change(field, value) {
        draft = Object.assign({}, preset, { [field]: value })
    }

    function setZone(index, color) {
        const zones = [...preset.zones]
        zones[index] = color.toString().slice(0, 7)
        change("zones", zones)
    }

    function options(names) {
        return Object.keys(names).map(value => ({ value: value, text: names[value], blocked: null }))
    }

    spacing: Kirigami.Units.largeSpacing

    ColorDialog {
        id: colorDialog

        property int zone: 0

        title: qsTr("Choose a color")
        onAccepted: root.setZone(zone, selectedColor)
    }

    Group {
        SettingRow {
            title: qsTr("Preset")
            icon: "input-keyboard-symbolic"
            stacked: true

            Segmented {
                Layout.fillWidth: true
                Layout.maximumWidth: implicitWidth
                enabled: !root.busy && !root.edited
                options: root.options(Labels.rgbPresets)
                current: root.sent ? String(root.selected) : ""
                Accessible.name: qsTr("Preset")
                onPicked: value => root.chosen(Number(value))
            }

            Hint {
                text: root.edited
                    ? qsTr("Apply or discard your changes to switch presets.")
                    : root.sent
                        ? qsTr("A preset is applied at once. This one was sent last; the keyboard can't report changes made with Fn+Space.")
                        : qsTr("Choose a preset to start. It is applied at once. The keyboard can't report what it shows now.")
                font: Fonts.small(Kirigami.Theme)
            }
        }
    }

    Group {
        visible: root.preset !== null

        SettingRow {
            title: qsTr("Effect")
            icon: "draw-brush"
            stacked: root.narrow

            Controls.ComboBox {
                readonly property var kinds: Object.keys(Labels.rgbEffects)

                enabled: !root.busy
                Accessible.name: qsTr("Effect")
                model: kinds.map(kind => Labels.rgbEffects[kind])
                currentIndex: kinds.indexOf(root.preset?.effect)
                onActivated: index => root.change("effect", kinds[index])
            }
        }

        SettingRow {
            title: qsTr("Brightness")
            icon: "brightness-high"
            stacked: true

            Segmented {
                Layout.fillWidth: true
                Layout.maximumWidth: implicitWidth
                enabled: !root.busy
                options: root.options(Labels.rgbBrightness)
                current: root.preset?.brightness ?? ""
                Accessible.name: qsTr("Brightness")
                onPicked: value => root.change("brightness", value)
            }
        }

        SettingRow {
            title: qsTr("Speed")
            icon: "speedometer"
            stacked: true
            visible: root.preset?.effect !== "static"

            Segmented {
                Layout.fillWidth: true
                Layout.maximumWidth: implicitWidth
                enabled: !root.busy
                options: root.options(Labels.rgbSpeeds)
                current: root.preset?.speed ?? ""
                Accessible.name: qsTr("Speed")
                onPicked: value => root.change("speed", value)
            }
        }

        SettingRow {
            title: qsTr("Colors")
            icon: "color-picker"
            stacked: true
            visible: root.colorful

            GridLayout {
                Layout.fillWidth: true
                columns: root.narrow ? 2 : 4
                uniformCellWidths: true
                columnSpacing: Kirigami.Units.smallSpacing
                rowSpacing: Kirigami.Units.largeSpacing

                Repeater {
                    model: 4

                    ColumnLayout {
                        id: zone

                        required property int index
                        readonly property string name: qsTr("Zone %1").arg(index + 1)

                        spacing: Kirigami.Units.smallSpacing

                        Controls.Label {
                            text: zone.name
                        }

                        ColorButton {
                            Layout.fillWidth: true
                            enabled: !root.busy
                            shade: root.preset?.zones[zone.index] ?? "#ffffff"
                            Accessible.name: qsTr("%1: %2").arg(zone.name).arg(shade)
                            onClicked: {
                                colorDialog.zone = zone.index
                                colorDialog.selectedColor = shade
                                colorDialog.open()
                            }
                        }
                    }
                }
            }

            Controls.Button {
                text: qsTr("Use the color of zone 1 everywhere")
                icon.name: "edit-copy"
                enabled: !root.busy && (root.preset?.zones ?? []).some(color => color !== root.preset.zones[0])
                onClicked: root.change("zones", Array(4).fill(root.preset.zones[0]))
            }
        }
    }
}
