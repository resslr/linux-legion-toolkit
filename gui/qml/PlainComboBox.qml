import QtQuick
import QtQuick.Controls as Controls

Controls.ComboBox {
    id: root

    delegate: Controls.ItemDelegate {
        id: choice

        required property int index

        width: ListView.view?.width ?? implicitWidth
        highlighted: root.highlightedIndex === index
        Accessible.name: root.textAt(index)

        contentItem: Controls.Label {
            text: choice.Accessible.name
            textFormat: Text.PlainText
            elide: Text.ElideRight
        }
    }
}
