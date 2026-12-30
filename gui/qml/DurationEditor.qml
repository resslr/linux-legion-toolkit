import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "AutomationLabels.js" as AutomationLabels

RowLayout {
    id: root

    required property int seconds
    required property int smallest
    required property int largest
    required property string spokenName
    property bool inSeconds: false
    property var before: null
    readonly property int unit: inSeconds || seconds % 60 !== 0 ? 1 : 60

    signal edited(int seconds)

    function changeUnit(wanted) {
        const converted = AutomationLabels.duration(seconds, wanted, before, smallest, largest)
        before = wanted === 60 ? { shown: converted, exact: seconds } : null
        inSeconds = wanted === 1
        if (converted !== seconds)
            edited(converted)
    }

    spacing: Kirigami.Units.largeSpacing

    Controls.SpinBox {
        editable: true
        from: Math.ceil(root.smallest / root.unit)
        to: Math.floor(root.largest / root.unit)
        value: root.seconds / root.unit
        Accessible.name: root.spokenName
        onValueModified: {
            root.before = null
            root.inSeconds = root.unit === 1
            root.edited(value * root.unit)
        }
    }

    Segmented {
        Layout.preferredWidth: implicitWidth
        segmentWidth: Kirigami.Units.gridUnit * 5
        options: [
            { value: "1", text: AutomationLabels.names.seconds, blocked: null },
            { value: "60", text: AutomationLabels.names.minutes, blocked: null }
        ]
        current: String(root.unit)
        onPicked: value => root.changeUnit(Number(value))
    }
}
