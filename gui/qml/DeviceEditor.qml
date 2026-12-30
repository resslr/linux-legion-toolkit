import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "AutomationLabels.js" as AutomationLabels

ColumnLayout {
    id: root

    required property var connected
    required property var chosen
    required property string owner
    property bool looking: false
    readonly property bool busy: looking || pause.running
    readonly property var devices: AutomationLabels.devices(connected, chosen)

    signal edited(var chosen)
    signal refreshed()

    spacing: 0

    Repeater {
        model: root.devices.length

        PlainCheckBox {
            required property int index
            readonly property var device: root.devices[index] ?? { value: "", label: "", chosen: false, absent: false }

            Layout.fillWidth: true
            label: device.absent ? qsTr("%1 (not connected)").arg(device.label) : device.label
            checked: device.chosen
            Accessible.name: root.owner + ": " + label
            onToggled: {
                root.edited(AutomationLabels.chooseDevice(root.chosen, device.value, checked))
                checked = Qt.binding(() => device.chosen)
            }
        }
    }

    Hint {
        visible: root.connected.length === 0
        text: root.busy ? qsTr("Looking for USB devices…") : qsTr("No USB devices found. Connect the device and it appears here.")
    }

    Controls.Button {
        Layout.topMargin: Kirigami.Units.smallSpacing
        text: qsTr("Look again")
        icon.name: "view-refresh"
        enabled: !root.busy
        Accessible.name: root.owner + ": " + text
        onClicked: {
            pause.restart()
            root.refreshed()
        }
    }

    Timer {
        id: pause

        interval: 600
    }
}
