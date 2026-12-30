import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as Templates
import org.kde.kirigami as Kirigami

Templates.Control {
    default property alias content: column.data

    Layout.fillWidth: true
    padding: Kirigami.Units.largeSpacing * 1.5
    implicitWidth: implicitContentWidth + leftPadding + rightPadding
    implicitHeight: implicitContentHeight + topPadding + bottomPadding
    Kirigami.Theme.inherit: false
    Kirigami.Theme.colorSet: Kirigami.Theme.View

    background: Rectangle {
        color: Kirigami.Theme.backgroundColor
        radius: Kirigami.Units.cornerRadius
        border.width: 1
        border.color: Kirigami.ColorUtils.linearInterpolation(Kirigami.Theme.backgroundColor, Kirigami.Theme.textColor, 0.15)
    }

    contentItem: ColumnLayout {
        id: column

        spacing: Kirigami.Units.largeSpacing
    }
}
