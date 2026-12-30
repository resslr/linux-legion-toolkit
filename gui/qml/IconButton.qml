import QtQuick.Controls as Controls

Controls.ToolButton {
    display: Controls.AbstractButton.IconOnly
    Controls.ToolTip.text: text
    Controls.ToolTip.visible: hovered || visualFocus
}
