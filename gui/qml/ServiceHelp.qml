import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

Kirigami.PlaceholderMessage {
    id: root

    required property string command

    property var services: null
    readonly property bool installs: services?.bundled ?? false

    signal copied(string text)
    signal retried()

    icon.name: "network-disconnect"

    RowLayout {
        Layout.alignment: Qt.AlignHCenter
        visible: !root.installs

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
        visible: root.installs
        enabled: !(root.services?.busy ?? false)
        text: enabled ? qsTr("Install services") : qsTr("Installing…")
        icon.name: "run-install"
        onClicked: root.services.install()
    }

    Controls.Button {
        Layout.alignment: Qt.AlignHCenter
        visible: !root.installs
        text: qsTr("Try again")
        icon.name: "view-refresh"
        onClicked: root.retried()
    }
}
