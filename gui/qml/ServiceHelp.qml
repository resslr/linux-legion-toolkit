import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

Kirigami.PlaceholderMessage {
    id: root

    required property string command

    signal copied(string text)
    signal retried()

    icon.name: "network-disconnect"

    RowLayout {
        Layout.alignment: Qt.AlignHCenter

        Kirigami.SelectableLabel {
            text: root.command
            font.family: Kirigami.Theme.fixedWidthFont?.family ?? "monospace"
        }

        Controls.ToolButton {
            text: qsTr("Copy")
            icon.name: "edit-copy"
            onClicked: root.copied(root.command)
        }
    }

    Controls.Button {
        Layout.alignment: Qt.AlignHCenter
        text: qsTr("Try again")
        icon.name: "view-refresh"
        onClicked: root.retried()
    }
}
