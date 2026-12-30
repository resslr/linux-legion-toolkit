import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

ColumnLayout {
    id: root

    required property string label
    required property string value
    property real level: -1
    property bool warning: false

    spacing: Kirigami.Units.smallSpacing
    Layout.fillWidth: true
    Layout.preferredWidth: 1
    Layout.alignment: Qt.AlignTop
    Accessible.role: Accessible.StaticText
    Accessible.name: label + ": " + value

    Controls.Label {
        Layout.fillWidth: true
        text: root.label
        textFormat: Text.PlainText
        elide: Text.ElideRight
        opacity: 0.75
    }

    Controls.Label {
        Layout.fillWidth: true
        text: root.value
        textFormat: Text.PlainText
        elide: Text.ElideRight
        color: root.warning ? Kirigami.Theme.neutralTextColor : Kirigami.Theme.textColor
        font.weight: Font.DemiBold
        font.features: { "tnum": 1 }
    }

    Rectangle {
        Layout.fillWidth: true
        implicitHeight: Kirigami.Units.smallSpacing
        visible: root.level >= 0
        radius: height / 2
        color: Qt.alpha(Kirigami.Theme.textColor, 0.12)

        Rectangle {
            width: parent.width * Math.min(1, Math.max(0, root.level))
            height: parent.height
            radius: height / 2
            color: root.warning ? Kirigami.Theme.neutralTextColor : Qt.alpha(Kirigami.Theme.textColor, 0.55)
        }
    }
}
