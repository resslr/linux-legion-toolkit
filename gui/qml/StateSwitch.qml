import QtQuick
import QtQuick.Controls as Controls

Controls.Switch {
    id: root

    required property bool on

    signal switched(bool wanted)

    checked: on
    onToggled: {
        switched(checked)
        checked = Qt.binding(() => root.on)
    }
}
