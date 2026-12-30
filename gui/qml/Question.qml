import QtQuick
import QtQuick.Controls as Controls
import org.kde.kirigami as Kirigami

Kirigami.PromptDialog {
    id: root

    required property string action
    property string actionIcon: "dialog-ok-apply"
    property bool agreed: false

    signal confirmed()

    parent: Controls.Overlay.overlay
    maximumWidth: Kirigami.Units.gridUnit * 28
    standardButtons: Kirigami.Dialog.Cancel
    onAboutToShow: agreed = false
    onClosed: {
        if (agreed)
            confirmed()
    }
    onOpened: standardButton(Kirigami.Dialog.Cancel)?.forceActiveFocus(Qt.TabFocusReason)
    customFooterActions: Kirigami.Action {
        text: root.action
        icon.name: root.actionIcon
        onTriggered: {
            root.agreed = true
            root.close()
        }
    }
}
