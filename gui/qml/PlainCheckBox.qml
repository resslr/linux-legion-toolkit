import QtQuick
import QtQuick.Controls as Controls
import org.kde.kirigami as Kirigami

Controls.CheckBox {
    id: root

    required property string label

    Accessible.name: label

    contentItem: Controls.Label {
        leftPadding: root.mirrored ? 0 : root.indicator.width + Kirigami.Units.smallSpacing
        rightPadding: root.mirrored ? root.indicator.width + Kirigami.Units.smallSpacing : 0
        text: root.label
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
        verticalAlignment: Text.AlignVCenter
        Accessible.ignored: true
    }

    background: Rectangle {
        color: "transparent"
        radius: Kirigami.Units.cornerRadius
        border.width: root.visualFocus ? 1 : 0
        border.color: Kirigami.Theme.focusColor
    }
}
