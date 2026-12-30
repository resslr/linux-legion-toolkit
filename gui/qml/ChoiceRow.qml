import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "Fonts.js" as Fonts
import "Labels.js" as Labels

SettingRow {
    id: root

    required property var backend
    required property string feature
    readonly property var current: backend.features[feature]
    readonly property var choices: current ? Labels.sorted(feature, current.choices) : []
    readonly property string pendingValue: backend.pending[feature] ?? ""
    readonly property string requested: current?.requested ?? ""
    property var choose: value => backend.setFeature(feature, value)
    property alias segmentWidth: segments.segmentWidth
    property alias smallestSegmentWidth: segments.smallestWidth
    readonly property string blockedText: Labels.blockedReasons(feature, choices)

    visible: current !== undefined
    stacked: true

    RowLayout {
        Layout.fillWidth: true
        spacing: Kirigami.Units.largeSpacing

        Segmented {
            id: segments

            Layout.fillWidth: true
            Layout.maximumWidth: implicitWidth
            enabled: !root.pendingValue
            options: root.choices.map(choice => ({ value: choice.value, text: Labels.value(root.feature, choice.value), blocked: choice.blocked }))
            current: root.pendingValue || root.requested || (root.current?.value ?? "")
            Accessible.name: root.title
            onPicked: value => root.choose(value)
        }

        Controls.BusyIndicator {
            running: root.pendingValue.length > 0
            opacity: running ? 1 : 0
            implicitWidth: Kirigami.Units.iconSizes.medium
            implicitHeight: Kirigami.Units.iconSizes.medium
        }
    }

    RowLayout {
        Layout.fillWidth: true
        visible: root.requested.length > 0 && root.requested !== root.current?.value

        Controls.Label {
            Layout.fillWidth: true
            text: qsTr("Restart to switch from %1 to %2.").arg(Labels.value(root.feature, root.current?.value ?? "")).arg(Labels.value(root.feature, root.requested))
            wrapMode: Text.Wrap
        }

        Controls.Button {
            text: qsTr("Restart…")
            icon.name: "system-reboot"
            onClicked: root.backend.session.askToRestart()
        }
    }

    Hint {
        text: root.blockedText
        visible: text.length > 0
        font: Fonts.small(Kirigami.Theme)
    }
}
