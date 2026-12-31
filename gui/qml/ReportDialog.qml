import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

Kirigami.Dialog {
    id: root

    required property var backend
    readonly property var report: backend.report

    function show() {
        if (report.create())
            open()
    }

    parent: Controls.Overlay.overlay
    title: qsTr("Report this laptop")
    preferredWidth: Kirigami.Units.gridUnit * 34
    padding: Kirigami.Units.largeSpacing
    standardButtons: Kirigami.Dialog.Close
    onOpened: standardButton(Kirigami.Dialog.Close)?.forceActiveFocus(Qt.TabFocusReason)
    customFooterActions: Kirigami.Action {
        text: qsTr("Copy and open the form")
        icon.name: "edit-copy"
        onTriggered: {
            root.backend.copy(root.report.text)
            Qt.openUrlExternally(root.report.form)
        }
    }

    ColumnLayout {
        spacing: Kirigami.Units.largeSpacing

        Controls.Label {
            Layout.fillWidth: true
            text: qsTr("This text is all that is shared, and only when you paste it into the form on GitHub. Everybody can read it there. You need a GitHub account.")
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
        }

        Controls.ScrollView {
            Layout.fillWidth: true
            Layout.preferredHeight: Kirigami.Units.gridUnit * 18

            Controls.TextArea {
                text: root.report.text
                textFormat: TextEdit.PlainText
                font.family: "monospace"
                readOnly: true
                wrapMode: TextEdit.Wrap
                Accessible.name: qsTr("Report")
            }
        }
    }
}
