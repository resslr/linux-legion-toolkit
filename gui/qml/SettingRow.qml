import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "Fonts.js" as Fonts

GridLayout {
    id: root

    required property string title
    property string description
    property string icon
    property bool stacked: false
    default property alias control: holder.data

    Layout.fillWidth: true
    columns: stacked ? 2 : 3
    columnSpacing: Kirigami.Units.largeSpacing
    rowSpacing: Kirigami.Units.largeSpacing

    Kirigami.Icon {
        source: root.icon
        Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
        Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
        Layout.alignment: Qt.AlignTop
    }

    ColumnLayout {
        Layout.fillWidth: true
        spacing: 0

        Controls.Label {
            Layout.fillWidth: true
            text: root.title
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
        }

        Hint {
            text: root.description
            visible: text.length > 0
            font: Fonts.small(Kirigami.Theme)
        }
    }

    ColumnLayout {
        id: holder

        Layout.column: root.stacked ? 1 : 2
        Layout.row: root.stacked ? 1 : 0
        Layout.fillWidth: root.stacked
        Layout.alignment: root.stacked ? Qt.AlignLeft : (Qt.AlignRight | Qt.AlignVCenter)
        spacing: Kirigami.Units.smallSpacing
    }
}
