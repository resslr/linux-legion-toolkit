import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "Labels.js" as Labels

SettingRow {
    id: root

    required property var effect
    required property bool editable
    required property bool busy
    readonly property alias editButton: edit

    signal edited()
    signal deleted()

    title: Labels.effectName(effect.kind)
    description: Labels.effectDetails(effect)
    icon: "draw-brush"

    RowLayout {
        spacing: Kirigami.Units.smallSpacing

        Controls.Label {
            visible: root.effect.color_mode === "random"
            text: qsTr("Random Color")
        }

        Repeater {
            model: root.effect.colors

            Rectangle {
                required property string modelData

                implicitWidth: Kirigami.Units.iconSizes.smallMedium
                implicitHeight: Kirigami.Units.iconSizes.smallMedium
                radius: Kirigami.Units.cornerRadius
                color: modelData
                border.width: 1
                border.color: Kirigami.ColorUtils.linearInterpolation(Kirigami.Theme.backgroundColor, Kirigami.Theme.textColor, 0.3)
                Accessible.role: Accessible.Graphic
                Accessible.name: modelData
            }
        }

        Controls.ToolButton {
            id: edit

            text: qsTr("Edit")
            Accessible.name: qsTr("Edit %1").arg(root.title)
            icon.name: "document-edit"
            enabled: !root.busy && root.editable
            onClicked: root.edited()
        }

        Controls.ToolButton {
            text: qsTr("Delete")
            Accessible.name: qsTr("Delete %1").arg(root.title)
            icon.name: "edit-delete"
            enabled: !root.busy
            onClicked: root.deleted()
        }
    }
}
