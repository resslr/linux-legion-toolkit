import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "Battery.js" as Battery
import "Labels.js" as Labels

ScrollPage {
    id: root

    readonly property var battery: backend.battery
    readonly property var powerFeatures: ["power-mode", "battery", "always-on-usb", "instant-boot", "flip-to-start"]

    function has(...names) {
        return names.some(name => backend.features[name] !== undefined)
    }

    function batteryDetails() {
        const parts = [Labels.batteryState(battery.status)]
        if (battery.health_percent)
            parts.push(qsTr("%1% health").arg(Math.round(battery.health_percent)))
        if (battery.cycles)
            parts.push(qsTr("%1 cycles").arg(battery.cycles))
        return parts.join(", ")
    }

    Kirigami.Heading {
        Layout.fillWidth: true
        text: root.backend.machine.model ?? ""
        textFormat: Text.PlainText
        elide: Text.ElideRight
    }

    Kirigami.InlineMessage {
        Layout.fillWidth: true
        type: Kirigami.MessageType.Warning
        visible: root.backend.problems.length > 0
        text: qsTr("Some settings could not be read and are missing here. To see why, run this in a terminal: llt status")
    }

    Notice {
        type: Kirigami.MessageType.Information
        message: root.backend.driver.message
        actions: [
            Kirigami.Action {
                text: qsTr("Copy command")
                icon.name: "edit-copy"
                visible: root.backend.driver.command.length > 0
                onTriggered: root.backend.copy(root.backend.driver.command)
            },
            Kirigami.Action {
                text: qsTr("Open its page")
                icon.name: "internet-services"
                onTriggered: Qt.openUrlExternally("https://github.com/johnfanv2/LenovoLegionLinux")
            },
            DismissAction {
                onTriggered: root.backend.driver.hide()
            }
        ]
    }

    Notice {
        type: Kirigami.MessageType.Warning
        message: Battery.weakCharger(root.battery)
    }

    Group {
        visible: root.backend.temperatures.length > 0 || root.backend.fans.length > 0 || root.battery.percent !== undefined

        GridLayout {
            Layout.fillWidth: true
            columns: root.steadyWidth < Kirigami.Units.gridUnit * 34 ? 3 : 6
            columnSpacing: Kirigami.Units.gridUnit
            rowSpacing: Kirigami.Units.largeSpacing

            Repeater {
                model: root.backend.temperatures.length

                Reading {
                    required property int index
                    readonly property var sensor: root.backend.temperatures[index] ?? { name: "", celsius: null }

                    label: Labels.sensorName(sensor.name)
                    warning: (sensor.celsius ?? 0) >= 95
                    value: typeof sensor.celsius === "number" ? qsTr("%1 °C").arg(Math.round(sensor.celsius)) : qsTr("Inactive")
                    level: (sensor.celsius ?? 0) / 105
                }
            }

            Repeater {
                model: root.backend.fans.length

                Reading {
                    required property int index
                    readonly property var fan: root.backend.fans[index] ?? { name: "", rpm: 0 }

                    label: Labels.sensorName(fan.name)
                    value: Labels.rpm(fan.rpm)
                    level: fan.max_rpm ? fan.rpm / fan.max_rpm : -1
                }
            }

            Reading {
                visible: root.battery.percent !== undefined
                label: qsTr("Battery")
                value: qsTr("%1%").arg(root.battery.percent ?? 0)
                level: (root.battery.percent ?? 0) / 100
                warning: root.battery.percent <= 15
            }
        }
    }

    SectionTitle {
        text: qsTr("Power")
        visible: root.has(...root.powerFeatures)
    }

    Group {
        visible: root.has(...root.powerFeatures)

        ChoiceRow {
            backend: root.backend
            feature: "power-mode"
            icon: "speedometer"
            title: Labels.featureName(feature)
            description: qsTr("You can also switch with Fn+Q. Custom uses the preset from the Custom Mode page.")
        }

        Kirigami.Separator {
            Layout.fillWidth: true
            visible: root.has("battery") && root.has("power-mode")
        }

        ChoiceRow {
            backend: root.backend
            feature: "battery"
            icon: "battery-good"
            title: Labels.featureName(feature)
            description: root.battery.percent === undefined ? "" : root.batteryDetails()
        }

        Kirigami.Separator {
            Layout.fillWidth: true
            visible: root.has("always-on-usb") && root.has("power-mode", "battery")
        }

        ToggleRow {
            backend: root.backend
            feature: "always-on-usb"
            icon: "drive-removable-media-usb-symbolic"
            title: Labels.featureName(feature)
            summary: qsTr("Charge USB devices while the laptop is off, asleep or hibernated.")
        }

        Kirigami.Separator {
            Layout.fillWidth: true
            visible: root.has("instant-boot") && root.has("power-mode", "battery", "always-on-usb")
        }

        ChoiceRow {
            backend: root.backend
            feature: "instant-boot"
            icon: "system-shutdown-symbolic"
            segmentWidth: Kirigami.Units.gridUnit * 7.5
            smallestSegmentWidth: segmentWidth
            title: Labels.featureName(feature)
            description: qsTr("Turn on the laptop when a charger is connected.")
        }

        Kirigami.Separator {
            Layout.fillWidth: true
            visible: root.has("flip-to-start") && root.has("power-mode", "battery", "always-on-usb", "instant-boot")
        }

        ToggleRow {
            backend: root.backend
            feature: "flip-to-start"
            icon: "computer-laptop-symbolic"
            title: Labels.featureName(feature)
            summary: qsTr("Turn on the laptop when you open the lid.")
        }
    }

    SectionTitle {
        text: qsTr("Graphics")
        visible: root.has("hybrid-mode", "over-drive")
    }

    Group {
        visible: root.has("hybrid-mode", "over-drive")

        ChoiceRow {
            backend: root.backend
            feature: "hybrid-mode"
            icon: "monitor-symbolic"
            title: Labels.featureName(feature)
            description: qsTr("Hybrid saves power. dGPU lets the NVIDIA GPU drive the screen directly, which is faster in games.")
            choose: value => value === "off" ? discreteDialog.open() : root.backend.setFeature("hybrid-mode", value)
        }

        Kirigami.Separator {
            Layout.fillWidth: true
            visible: root.has("over-drive") && root.has("hybrid-mode")
        }

        ToggleRow {
            backend: root.backend
            feature: "over-drive"
            icon: "speedometer"
            title: Labels.featureName(feature)
            summary: qsTr("Improve response time of the built-in display.")
        }
    }

    Question {
        id: discreteDialog

        title: qsTr("Switch to dGPU?")
        subtitle: qsTr("After the next restart only the NVIDIA GPU runs the screen, and the battery drains faster.\n\nIf the screen stays black after restarting, press F2 while the laptop starts and change Graphics Device in the BIOS away from discrete.")
        action: qsTr("Switch to dGPU")
        actionIcon: "monitor-symbolic"
        onConfirmed: root.backend.setFeature("hybrid-mode", "off")
    }

    SectionTitle {
        text: qsTr("Input")
        visible: root.has("fn-lock", "win-key", "touchpad-lock", "camera")
    }

    Group {
        visible: root.has("fn-lock", "win-key", "touchpad-lock", "camera")

        ToggleRow {
            backend: root.backend
            feature: "fn-lock"
            icon: "input-keyboard-symbolic"
            title: Labels.featureName(feature)
            summary: qsTr("Use the secondary functions of F1–F12 without holding Fn.")
        }

        Kirigami.Separator {
            Layout.fillWidth: true
            visible: root.has("win-key") && root.has("fn-lock")
        }

        ToggleRow {
            backend: root.backend
            feature: "win-key"
            icon: "lock"
            title: Labels.featureName(feature)
            summary: qsTr("Turns the Windows key off, on the built-in keyboard only.")
        }

        Kirigami.Separator {
            Layout.fillWidth: true
            visible: root.has("touchpad-lock") && root.has("fn-lock", "win-key")
        }

        ToggleRow {
            backend: root.backend
            feature: "touchpad-lock"
            icon: "input-touchpad-symbolic"
            title: Labels.featureName(feature)
            summary: qsTr("Turns the touchpad off. You need a mouse or the keyboard to turn it back on.")
        }

        Kirigami.Separator {
            Layout.fillWidth: true
            visible: root.has("camera") && root.has("fn-lock", "win-key", "touchpad-lock")
        }

        ToggleRow {
            backend: root.backend
            feature: "camera"
            icon: "camera-web-symbolic"
            title: Labels.featureName(feature)
            summary: qsTr("When off, no app can use the built-in camera. It is on again after a restart.")
        }
    }
}
