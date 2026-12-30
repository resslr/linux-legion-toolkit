import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "Fonts.js" as Fonts

GridLayout {
    id: root

    required property string title
    property string description
    required property var range
    required property int value
    required property string unit
    property string section
    property var standard
    property string resetText: qsTr("Reset to Lenovo's %1 %2").arg(standard ?? "").arg(unit)
    readonly property string spokenName: unit ? qsTr("%1 in %2").arg(title).arg(unit) : title

    signal edited(int value)

    function change(wanted) {
        const steps = Math.round((wanted - range.min) / range.step)
        const next = Math.max(range.min, Math.min(range.max, range.min + steps * range.step))
        if (next !== value)
            edited(next)
    }

    Layout.fillWidth: true
    columns: 3
    columnSpacing: Kirigami.Units.largeSpacing
    rowSpacing: Kirigami.Units.smallSpacing

    Kirigami.Heading {
        Layout.fillWidth: true
        Layout.columnSpan: 3
        visible: root.section.length > 0
        level: 3
        text: root.section
        textFormat: Text.PlainText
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
            visible: text.length > 0
            text: root.description
            font: Fonts.small(Kirigami.Theme)
        }
    }

    IconButton {
        text: root.resetText
        icon.name: "edit-reset"
        Accessible.name: root.title + ": " + text
        opacity: enabled ? 1 : 0
        enabled: (root.standard ?? root.value) !== root.value
        onClicked: root.edited(root.standard)
    }

    RowLayout {
        spacing: Kirigami.Units.smallSpacing

        Controls.SpinBox {
            Layout.preferredWidth: Kirigami.Units.gridUnit * 5
            from: root.range.min
            to: root.range.max
            stepSize: root.range.step
            editable: true
            Accessible.name: root.spokenName
            Accessible.description: root.description
            validator: IntValidator {
                bottom: root.range.min
                top: root.range.max
            }
            onValueModified: {
                root.change(value)
                value = root.value
            }

            Binding on value {
                value: root.value
            }
        }

        Controls.Label {
            Layout.preferredWidth: Math.max(implicitWidth, Kirigami.Units.gridUnit * 1.25)
            text: root.unit
            textFormat: Text.PlainText
        }
    }

    Controls.Slider {
        Layout.fillWidth: true
        Layout.columnSpan: 3
        from: root.range.min
        to: root.range.max
        value: root.value
        Accessible.name: root.spokenName
        Accessible.description: root.description
        Keys.onLeftPressed: root.change(root.value - root.range.step)
        Keys.onRightPressed: root.change(root.value + root.range.step)
        onMoved: root.change(value)
    }
}
