import QtQuick
import org.kde.kirigami as Kirigami

SettingRow {
    id: root

    required property var backend
    required property string feature
    readonly property var current: backend.features[feature]
    readonly property var choices: current?.choices ?? []
    readonly property string value: backend.pending[feature] ?? current?.value ?? ""

    function pick(index) {
        if (choices[index].value !== value)
            backend.setFeature(feature, choices[index].value)
    }

    visible: current !== undefined

    PlainComboBox {
        implicitWidth: Kirigami.Units.gridUnit * 9
        enabled: Object.keys(root.backend.pending).length === 0
        model: root.choices.map(choice => choice.label)
        currentIndex: root.choices.findIndex(choice => choice.value === root.value)
        Accessible.name: root.title
        Accessible.description: root.description
        onActivated: index => {
            root.pick(index)
            currentIndex = Qt.binding(() => root.choices.findIndex(choice => choice.value === root.value))
        }
    }
}
