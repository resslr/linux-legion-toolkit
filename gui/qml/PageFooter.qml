import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

Controls.ToolBar {
    id: root

    required property string status
    default property alias buttons: row.data

    position: Controls.ToolBar.Footer
    contentItem: RowLayout {
        id: row

        Controls.Label {
            Layout.fillWidth: true
            Layout.leftMargin: Kirigami.Units.largeSpacing
            text: root.status
            textFormat: Text.PlainText
            elide: Text.ElideRight
            opacity: 0.75
        }
    }
}
