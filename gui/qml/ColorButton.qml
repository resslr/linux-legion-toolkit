import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

Controls.Button {
    id: root

    required property string shade

    horizontalPadding: Kirigami.Units.largeSpacing
    implicitWidth: implicitContentWidth + leftPadding + rightPadding
    Accessible.name: shade

    contentItem: RowLayout {
        spacing: Kirigami.Units.smallSpacing

        Rectangle {
            implicitWidth: Kirigami.Units.iconSizes.small
            implicitHeight: Kirigami.Units.iconSizes.small
            radius: Kirigami.Units.cornerRadius / 2
            color: root.shade
            border.width: 1
            border.color: Kirigami.ColorUtils.linearInterpolation(Kirigami.Theme.backgroundColor, Kirigami.Theme.textColor, 0.3)
        }

        Controls.Label {
            Layout.fillWidth: true
            text: root.shade
            textFormat: Text.PlainText
        }
    }
}
