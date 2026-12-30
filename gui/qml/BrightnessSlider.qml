import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

RowLayout {
    id: root

    required property int level
    required property int maximum
    required property bool loading

    signal chosen(int level)

    Controls.Slider {
        id: slider

        function step(change) {
            value = Math.max(from, Math.min(to, value + change))
            settle.restart()
        }

        Layout.preferredWidth: Kirigami.Units.gridUnit * 14
        from: 0
        to: root.maximum
        Accessible.name: qsTr("Brightness")
        Keys.onLeftPressed: step(-1)
        Keys.onRightPressed: step(1)
        onMoved: {
            value = Math.round(value)
            settle.restart()
        }

        Binding {
            target: slider
            property: "value"
            value: root.level
            when: !slider.pressed && !settle.running && !root.loading
            restoreMode: Binding.RestoreNone
        }

        Timer {
            id: settle

            interval: 250
            onTriggered: {
                if (slider.pressed || root.loading)
                    restart()
                else if (slider.value !== root.level)
                    root.chosen(slider.value)
            }
        }
    }

    Controls.Label {
        Layout.minimumWidth: Kirigami.Units.gridUnit * 1.5
        horizontalAlignment: Text.AlignRight
        text: Math.round(slider.value) || qsTr("Off")
        font.features: { "tnum": 1 }
    }
}
