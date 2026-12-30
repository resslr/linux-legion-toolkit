import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "Battery.js" as Battery
import "Labels.js" as Labels

ScrollPage {
    id: root

    readonly property var battery: backend.battery
    readonly property bool present: battery.percent !== undefined
    readonly property var packs: battery.packs ?? []
    property double now: Date.now()

    onBatteryChanged: now = Date.now()

    Timer {
        interval: 30000
        running: root.active && root.backend.polling
        repeat: true
        triggeredOnStart: true
        onTriggered: root.now = Date.now()
    }

    Kirigami.Heading {
        Layout.fillWidth: true
        text: qsTr("Battery")
    }

    Kirigami.PlaceholderMessage {
        Layout.fillWidth: true
        Layout.topMargin: Kirigami.Units.gridUnit * 4
        visible: !root.present
        icon.name: "battery-missing"
        text: qsTr("No battery found")
    }

    Notice {
        type: Kirigami.MessageType.Warning
        message: Battery.weakCharger(root.battery)
    }

    Group {
        visible: root.present

        GridLayout {
            Layout.fillWidth: true
            columns: root.steadyWidth < Kirigami.Units.gridUnit * 34 ? 2 : 4
            columnSpacing: Kirigami.Units.gridUnit
            rowSpacing: Kirigami.Units.largeSpacing

            Reading {
                label: qsTr("Charge")
                value: (root.battery.percent ?? 0) + "%"
                level: (root.battery.percent ?? 0) / 100
                warning: root.battery.percent <= 15
            }

            Reading {
                visible: root.battery.health_percent !== null
                label: qsTr("Health")
                value: Math.round(root.battery.health_percent ?? 0) + "%"
                level: (root.battery.health_percent ?? 0) / 100
            }

            Reading {
                label: qsTr("Power in or out")
                value: Battery.power(root.battery.watts)
            }

            Reading {
                label: root.battery.status === "Charging" ? qsTr("Time until full") : qsTr("Time left")
                value: Battery.estimate(root.battery.seconds_left)
            }
        }

        DetailRow {
            label: qsTr("Status")
            value: Battery.status(root.battery)
        }

        DetailRow {
            visible: value.length > 0
            label: qsTr("Power adapter")
            value: Battery.adapter(root.battery.adapter)
        }
    }

    Group {
        visible: root.present && root.backend.features["battery"] !== undefined

        ChoiceRow {
            backend: root.backend
            feature: "battery"
            icon: "battery-good"
            title: Labels.featureName("battery")
            description: Battery.modes(root.backend.machine.generation ?? 0)
        }
    }

    SectionTitle {
        visible: root.present
        text: qsTr("Since unplugged")
    }

    Group {
        visible: root.present

        DetailRow {
            label: qsTr("Time on battery")
            value: Battery.onBattery(root.battery.on_battery, root.now)
        }

        DetailRow {
            label: qsTr("Lowest power use")
            value: Battery.use(root.battery.on_battery?.lowest_watts)
        }

        DetailRow {
            label: qsTr("Highest power use")
            value: Battery.use(root.battery.on_battery?.highest_watts)
        }
    }

    Repeater {
        model: root.packs.length

        ColumnLayout {
            id: section

            required property int index
            readonly property var pack: root.packs[index] ?? {}
            readonly property var details: Battery.details(pack)

            Layout.fillWidth: true
            spacing: Kirigami.Units.largeSpacing

            SectionTitle {
                text: root.packs.length > 1
                    ? qsTr("Battery %1, %2% charged").arg(section.index + 1).arg(section.pack.percent ?? 0)
                    : qsTr("Details")
            }

            Group {
                Repeater {
                    model: section.details.length

                    DetailRow {
                        required property int index

                        label: section.details[index]?.label ?? ""
                        value: section.details[index]?.value ?? ""
                    }
                }
            }
        }
    }
}
