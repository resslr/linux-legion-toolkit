import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "Fonts.js" as Fonts

Kirigami.PromptDialog {
    id: root

    required property var names
    property string original
    readonly property string wanted: name.text.trim()
    readonly property bool taken: wanted !== original && names.includes(wanted)
    readonly property bool valid: wanted.length > 0 && !taken

    signal created(string name)
    signal renamed(string from, string to)

    function ask(from) {
        original = from
        name.text = from
        open()
        name.forceActiveFocus()
        name.selectAll()
    }

    function confirm() {
        if (!valid)
            return
        close()
        if (original)
            renamed(original, wanted)
        else
            created(wanted)
    }

    parent: Controls.Overlay.overlay
    title: original ? qsTr("Rename preset") : qsTr("New preset")
    standardButtons: Kirigami.Dialog.Cancel
    customFooterActions: Kirigami.Action {
        text: root.original ? qsTr("Rename") : qsTr("Create")
        icon.name: "dialog-ok-apply"
        enabled: root.valid
        onTriggered: root.confirm()
    }

    ColumnLayout {
        Controls.TextField {
            id: name

            Layout.fillWidth: true
            maximumLength: 40
            placeholderText: qsTr("Name, for example Gaming")
            Accessible.name: qsTr("Preset name")
            onAccepted: root.confirm()
        }

        Controls.Label {
            Layout.fillWidth: true
            text: root.taken
                ? qsTr("There already is a preset with this name.")
                : root.original ? "" : qsTr("Starts with the settings shown now.")
            wrapMode: Text.Wrap
            font: Fonts.small(Kirigami.Theme)
        }
    }
}
