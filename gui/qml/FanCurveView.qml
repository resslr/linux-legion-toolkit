import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "Fonts.js" as Fonts
import "Labels.js" as Labels

ColumnLayout {
    id: root

    required property var curve
    property var levels: []
    readonly property var speeds: curve.rpm[0] ?? []
    readonly property var temperatures: curve.temperatures ?? []
    readonly property real gap: Kirigami.Units.gridUnit

    signal edited(var levels)

    function change(index, level) {
        const wanted = Math.max(curve.minimum[index], Math.min(curve.max_level, level))
        if (wanted === levels[index])
            return
        edited(levels.map((old, i) => i < index ? Math.min(old, wanted)
                                    : i > index ? Math.max(old, wanted)
                                    : wanted))
    }

    function speed(level) {
        const rpm = speeds[level - 1]
        return rpm ? Labels.rpm(rpm) : qsTr("Level %1").arg(level)
    }

    function heat(index) {
        return temperatures.map(row => qsTr("%1 %2 °C").arg(row.sensor).arg(row.celsius[index])).join(", ")
    }

    function describe(index, level) {
        const text = level === curve.minimum[index] && level > 1
            ? qsTr("%1, the safe minimum here").arg(speed(level))
            : speed(level)
        return temperatures.length > 0 ? qsTr("%1 at %2").arg(text).arg(heat(index)) : text
    }

    spacing: Kirigami.Units.smallSpacing

    Item {
        id: plot

        readonly property real axis: Kirigami.Units.gridUnit * 4
        readonly property real step: (width - axis) / root.levels.length

        function middleOf(index) {
            return axis + step * (index + 0.5)
        }

        function heightOf(level) {
            const room = height - root.gap * 2
            return root.gap + room * (1 - (level - 1) / Math.max(1, root.curve.max_level - 1))
        }

        Layout.fillWidth: true
        Layout.preferredHeight: Kirigami.Units.gridUnit * 13

        Repeater {
            model: [1, 4, 7, 10]

            Item {
                id: line

                required property int modelData

                y: plot.heightOf(modelData)
                width: plot.width

                Kirigami.Separator {
                    width: parent.width
                    opacity: 0.5
                }

                Controls.Label {
                    anchors.bottom: parent.top
                    text: root.speed(line.modelData)
                    font: Fonts.small(Kirigami.Theme)
                    opacity: 0.75
                }
            }
        }

        Canvas {
            readonly property color stroke: Kirigami.Theme.highlightColor
            readonly property var points: root.levels

            anchors.fill: parent
            onPointsChanged: requestPaint()
            onStrokeChanged: requestPaint()
            onWidthChanged: requestPaint()
            onPaint: {
                const context = getContext("2d")
                context.reset()
                if (points.length === 0)
                    return
                context.beginPath()
                context.moveTo(plot.middleOf(0), plot.heightOf(points[0]))
                for (let i = 1; i < points.length; ++i)
                    context.lineTo(plot.middleOf(i), plot.heightOf(points[i]))
                context.lineWidth = 2
                context.strokeStyle = stroke
                context.stroke()
                context.lineTo(plot.middleOf(points.length - 1), height)
                context.lineTo(plot.middleOf(0), height)
                context.closePath()
                context.fillStyle = Qt.alpha(stroke, 0.15)
                context.fill()
            }
        }

        Repeater {
            model: root.levels.length

            Item {
                id: point

                required property int index
                readonly property int level: root.levels[index] ?? 1
                readonly property bool active: drag.pressed || drag.containsMouse || activeFocus

                x: plot.axis + plot.step * index
                width: plot.step
                height: plot.height
                activeFocusOnTab: true
                Accessible.role: Accessible.Slider
                Accessible.name: qsTr("Fan speed at step %1 of %2: %3").arg(index + 1).arg(root.levels.length).arg(root.describe(index, level))
                Accessible.focusable: true
                Accessible.onIncreaseAction: root.change(index, level + 1)
                Accessible.onDecreaseAction: root.change(index, level - 1)
                Keys.onUpPressed: root.change(index, level + 1)
                Keys.onDownPressed: root.change(index, level - 1)

                Rectangle {
                    x: point.width / 2 - width / 2
                    y: plot.heightOf(point.level) - height / 2
                    width: Kirigami.Units.gridUnit * (point.active ? 1 : 0.75)
                    height: width
                    radius: width / 2
                    color: point.active ? Kirigami.Theme.highlightColor : Kirigami.Theme.backgroundColor
                    border.width: 2
                    border.color: Kirigami.Theme.highlightColor
                }

                MouseArea {
                    id: drag

                    function follow(y) {
                        const room = plot.height - root.gap * 2
                        const share = 1 - (y - root.gap) / room
                        root.change(point.index, Math.round(1 + share * (root.curve.max_level - 1)))
                    }

                    anchors.fill: parent
                    hoverEnabled: true
                    preventStealing: true
                    cursorShape: Qt.SizeVerCursor
                    onPressed: event => {
                        point.forceActiveFocus()
                        follow(event.y)
                    }
                    onPositionChanged: event => {
                        if (pressed)
                            follow(event.y)
                    }
                }

                Controls.ToolTip.visible: active
                Controls.ToolTip.text: root.describe(index, level)
            }
        }
    }

    Repeater {
        model: root.temperatures

        Item {
            id: row

            required property var modelData

            Layout.fillWidth: true
            implicitHeight: name.implicitHeight
            Accessible.ignored: true

            Controls.Label {
                id: name

                text: qsTr("%1 °C").arg(row.modelData.sensor)
                font: Fonts.small(Kirigami.Theme)
                opacity: 0.75
            }

            Repeater {
                model: row.modelData.celsius

                Controls.Label {
                    required property int index
                    required property int modelData

                    x: plot.middleOf(index) - width / 2
                    text: modelData
                    font: Fonts.small(Kirigami.Theme)
                    opacity: 0.75
                }
            }
        }
    }

    RowLayout {
        Layout.fillWidth: true
        visible: root.temperatures.length === 0

        Controls.Label {
            Layout.fillWidth: true
            text: qsTr("Cooler")
            font: Fonts.small(Kirigami.Theme)
            opacity: 0.75
        }

        Controls.Label {
            text: qsTr("Hotter")
            font: Fonts.small(Kirigami.Theme)
            opacity: 0.75
        }
    }
}
