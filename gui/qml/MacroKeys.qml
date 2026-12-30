import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "MacroLabels.js" as MacroLabels

GridLayout {
    id: root

    required property var recorded
    required property bool busy
    required property int playing
    readonly property real keySize: Kirigami.Units.gridUnit * 2.5

    signal chosen(string number)

    function keyAt(place) {
        return keys.itemAt(place)
    }

    function focusKey(number) {
        keyAt(MacroLabels.numberPad.indexOf(number))?.forceActiveFocus(Qt.TabFocusReason)
    }

    columns: 3
    columnSpacing: Kirigami.Units.smallSpacing
    rowSpacing: Kirigami.Units.smallSpacing

    Repeater {
        id: keys

        model: MacroLabels.numberPad

        Controls.Button {
            required property string modelData
            readonly property bool used: root.recorded[modelData] !== undefined
            readonly property bool plays: String(root.playing) === modelData
            readonly property bool lit: plays || light.running

            onPlaysChanged: {
                if (plays)
                    light.restart()
            }

            Layout.columnSpan: modelData === "0" ? 2 : 1
            implicitWidth: root.keySize * (modelData === "0" ? 2 : 1) + (modelData === "0" ? root.columnSpacing : 0)
            implicitHeight: root.keySize
            text: modelData
            font.bold: used
            enabled: !root.busy
            Accessible.name: used ? qsTr("Edit macro %1").arg(modelData) : qsTr("Record macro %1").arg(modelData)
            Controls.ToolTip.text: Accessible.name
            Controls.ToolTip.visible: hovered
            Controls.ToolTip.delay: Kirigami.Units.toolTipDelay
            onClicked: root.chosen(modelData)

            Timer {
                id: light

                interval: 700
            }

            Rectangle {
                anchors.fill: parent
                visible: parent.lit
                radius: Kirigami.Units.cornerRadius
                color: Qt.alpha(Kirigami.Theme.highlightColor, 0.3)
                border.color: Kirigami.Theme.highlightColor
                border.width: 2
            }

            Rectangle {
                anchors.horizontalCenter: parent.horizontalCenter
                anchors.bottom: parent.bottom
                anchors.bottomMargin: Kirigami.Units.smallSpacing
                visible: parent.used
                width: Kirigami.Units.gridUnit
                height: 3
                radius: 1.5
                color: Kirigami.Theme.highlightColor
            }
        }
    }
}
