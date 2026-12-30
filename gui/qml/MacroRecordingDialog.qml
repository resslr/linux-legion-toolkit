import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "MacroLabels.js" as MacroLabels

Kirigami.Dialog {
    id: root

    required property var recorder
    readonly property bool preparing: recorder.state === "preparing"
    readonly property bool wanted: recorder.state !== "idle"

    onWantedChanged: wanted ? open() : close()
    parent: Controls.Overlay.overlay
    title: preparing ? MacroLabels.countdown(recorder.remaining) : MacroLabels.names.recording
    preferredWidth: Kirigami.Units.gridUnit * 22
    maximumWidth: preferredWidth
    closePolicy: Controls.Popup.NoAutoClose
    showCloseButton: false
    padding: Kirigami.Units.gridUnit
    standardButtons: Kirigami.Dialog.NoButton
    customFooterActions: Kirigami.Action {
        visible: root.recorder.inputs === "keyboard"
        text: qsTr("Stop")
        icon.name: "media-playback-stop"
        onTriggered: root.recorder.stop()
    }

    ColumnLayout {
        spacing: Kirigami.Units.largeSpacing

        Item {
            Layout.alignment: Qt.AlignHCenter
            Layout.preferredWidth: Kirigami.Units.iconSizes.huge
            Layout.preferredHeight: Kirigami.Units.iconSizes.huge

            Kirigami.Icon {
                anchors.centerIn: parent
                visible: !root.preparing
                width: Kirigami.Units.iconSizes.large
                height: width
                source: "media-record"
                color: Kirigami.Theme.negativeTextColor
                isMask: true
            }

            Controls.Label {
                anchors.centerIn: parent
                visible: root.preparing
                text: root.recorder.remaining
                font.pixelSize: parent.height * 0.8
                font.bold: true
            }
        }

        Kirigami.Heading {
            Layout.fillWidth: true
            level: 1
            text: qsTr("Press Escape to stop")
            font.bold: true
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
        }

        Controls.Label {
            Layout.fillWidth: true
            text: qsTr("Inputs: %1").arg(root.recorder.count)
            horizontalAlignment: Text.AlignHCenter
            opacity: root.preparing ? 0 : 0.75
        }

        Hint {
            Layout.preferredWidth: root.preferredWidth - root.padding * 2
            Layout.preferredHeight: lines.height * 3
            text: root.recorder.hint || qsTr("Shortcuts of the desktop, such as Alt+Tab, still do their work and end the recording.")
            horizontalAlignment: Text.AlignHCenter

            FontMetrics {
                id: lines
            }
        }
    }
}
