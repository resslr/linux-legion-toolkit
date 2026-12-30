import QtQuick
import QtQuick.Controls as Controls
import "Labels.js" as Labels

SettingRow {
    id: root

    required property var backend
    required property string feature
    property string summary
    readonly property var current: backend.features[feature]
    readonly property bool pending: backend.pending[feature] !== undefined
    readonly property string blockedText: current?.choices.find(c => c.blocked)?.blocked ?? ""
    readonly property bool on: pending ? backend.pending[feature] === "on" : current?.value === "on"

    visible: current !== undefined
    description: [summary, blockedText].filter(text => text.length > 0).join("\n")

    StateSwitch {
        visible: root.blockedText.length === 0
        on: root.on
        enabled: !root.pending
        Accessible.name: root.title
        Accessible.description: root.summary
        onSwitched: wanted => root.backend.setFeature(root.feature, wanted ? "on" : "off")
    }

    Controls.Label {
        visible: root.blockedText.length > 0
        text: Labels.value(root.feature, root.current?.value ?? "")
        textFormat: Text.PlainText
    }
}
