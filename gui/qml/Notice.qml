import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

Kirigami.InlineMessage {
    property string message

    Layout.fillWidth: true
    type: Kirigami.MessageType.Error
    text: message.replace(/&/g, "&amp;").replace(/</g, "&lt;")
    visible: message.length > 0
}
