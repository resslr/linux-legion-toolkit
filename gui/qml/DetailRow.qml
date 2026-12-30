import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

RowLayout {
    id: root

    required property string label
    required property string value

    Layout.fillWidth: true
    spacing: Kirigami.Units.gridUnit
    Accessible.role: Accessible.StaticText
    Accessible.name: label + ": " + value

    Controls.Label {
        text: root.label
        textFormat: Text.PlainText
        opacity: 0.75
        Accessible.ignored: true
    }

    Controls.Label {
        Layout.fillWidth: true
        text: root.value
        textFormat: Text.PlainText
        horizontalAlignment: Text.AlignRight
        wrapMode: Text.Wrap
        font.features: { "tnum": 1 }
        Accessible.ignored: true
    }
}
