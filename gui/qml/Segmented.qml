import QtQuick
import QtQuick.Templates as Templates
import org.kde.kirigami as Kirigami

Templates.Control {
    id: root

    required property var options
    required property string current
    property real segmentWidth: Kirigami.Units.gridUnit * 6
    property real smallestWidth: Math.min(segmentWidth, Kirigami.Units.gridUnit * 5)
    readonly property int perRow: {
        const fitting = Math.max(1, Math.floor((width - padding * 2) / smallestWidth))
        return fitting >= options.length ? options.length : Math.min(fitting, Math.ceil(options.length / 2))
    }

    signal picked(string value)

    function move(index, step) {
        for (let i = index + step; i >= 0 && i < options.length; i += step) {
            if (!options[i].blocked) {
                segments.itemAt(i).forceActiveFocus()
                return
            }
        }
    }

    padding: 2
    implicitWidth: options.length * segmentWidth + padding * 2
    implicitHeight: implicitContentHeight + padding * 2
    Accessible.role: Accessible.Grouping

    background: Rectangle {
        radius: Kirigami.Units.cornerRadius
        color: Kirigami.ColorUtils.linearInterpolation(Kirigami.Theme.backgroundColor, Kirigami.Theme.textColor, 0.08)
    }

    contentItem: Grid {
        columns: root.perRow

        Repeater {
            id: segments

            model: root.options.length

            Templates.AbstractButton {
                id: segment

                required property int index
                readonly property var option: root.options[index] ?? { value: "", text: "", blocked: null }
                readonly property bool selected: option.value === root.current

                width: root.availableWidth / root.perRow
                height: Kirigami.Units.gridUnit * 1.75
                text: option.text
                enabled: !option.blocked
                hoverEnabled: true
                focusPolicy: Qt.StrongFocus
                Accessible.role: Accessible.RadioButton
                Accessible.name: option.name ?? option.text
                Accessible.checkable: true
                Accessible.checked: selected
                Accessible.description: option.blocked ?? ""
                Keys.onLeftPressed: root.move(index, -1)
                Keys.onRightPressed: root.move(index, 1)
                onClicked: {
                    if (!selected)
                        root.picked(option.value)
                }

                contentItem: Text {
                    text: segment.text
                    textFormat: Text.PlainText
                    font: Kirigami.Theme.defaultFont
                    color: segment.selected ? Kirigami.Theme.highlightedTextColor : Kirigami.Theme.textColor
                    opacity: segment.enabled ? 1 : 0.75
                    elide: Text.ElideRight
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                }

                background: Rectangle {
                    radius: Kirigami.Units.cornerRadius - 1
                    color: segment.selected
                        ? Kirigami.Theme.highlightColor
                        : Qt.alpha(Kirigami.Theme.textColor, segment.down ? 0.16 : segment.hovered && segment.enabled ? 0.08 : 0)
                    border.width: segment.visualFocus ? 2 : 0
                    border.color: segment.selected ? Kirigami.Theme.textColor : Kirigami.Theme.focusColor
                }
            }
        }
    }
}
