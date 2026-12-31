import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "AutomationLabels.js" as AutomationLabels
import "MacroLabels.js" as MacroLabels

RowLayout {
    id: root

    required property var field
    required property var value
    required property var quickActions
    required property string owner
    property var runningApps: () => []
    property var pick: (name, empty, choices, then) => {}
    property var chooseApp: then => {}
    property var lookAgain: () => {}
    property bool looking: false
    readonly property string control: AutomationLabels.control(field)
    readonly property string spokenName: owner + ": " + field.label
    readonly property var choices: field.input === "quick-action"
        ? quickActions.map(name => ({ value: name, label: name, blocked: null }))
        : field.choices ?? []

    signal edited(var value)

    spacing: Kirigami.Units.largeSpacing

    Controls.Label {
        Layout.minimumWidth: Kirigami.Units.gridUnit * 2.5
        visible: root.control === "time"
        text: root.field.label
        textFormat: Text.PlainText
    }

    Segmented {
        Layout.fillWidth: true
        Layout.maximumWidth: implicitWidth
        visible: root.control === "segments"
        segmentWidth: Kirigami.Units.gridUnit * (options.some(option => option.text.length > 14) ? 7.5 : 6)
        smallestWidth: segmentWidth - Kirigami.Units.gridUnit
        options: root.control === "segments"
            ? root.choices.map(choice => ({ value: String(choice.value), text: choice.label, blocked: choice.blocked }))
            : []
        current: String(root.value ?? "")
        onPicked: value => root.edited(root.choices.find(choice => String(choice.value) === value).value)
    }

    PlainComboBox {
        Layout.fillWidth: true
        Layout.maximumWidth: Kirigami.Units.gridUnit * 16
        visible: root.control === "combo"
        model: root.choices.map(choice => choice.label)
        currentIndex: root.choices.findIndex(choice => choice.value === root.value)
        displayText: currentIndex >= 0
            ? currentText
            : root.value ? (root.field.id === "action" ? MacroLabels.choiceName(root.value) : qsTr("%1 (missing)").arg(root.value)) : qsTr("There is none yet")
        Accessible.name: root.spokenName
        onActivated: index => {
            root.edited(root.choices[index].value)
            currentIndex = Qt.binding(() => root.choices.findIndex(choice => choice.value === root.value))
        }
    }

    Controls.Label {
        visible: root.field.id === "key"
        text: qsTr("or press the key now")
        textFormat: Text.PlainText
        opacity: 0.75
    }

    Controls.SpinBox {
        visible: root.control === "number"
        editable: true
        from: root.field.min ?? 0
        to: root.field.max ?? 0
        value: root.control === "number" ? root.value ?? 0 : 0
        Accessible.name: root.spokenName
        onValueModified: root.edited(value)
    }

    Controls.Label {
        visible: root.control === "number" && text.length > 0
        text: root.field.unit ?? ""
        textFormat: Text.PlainText
    }

    Controls.TextField {
        Layout.preferredWidth: Kirigami.Units.gridUnit * 4
        visible: root.control === "time"
        text: root.control === "time" ? root.value ?? "" : ""
        maximumLength: 5
        placeholderText: "08:30"
        inputMethodHints: Qt.ImhTime
        color: activeFocus || AutomationLabels.timeOf(text) ? Kirigami.Theme.textColor : Kirigami.Theme.negativeTextColor
        Accessible.name: root.spokenName
        onTextEdited: root.edited(text)
        onEditingFinished: {
            const time = AutomationLabels.timeOf(text)
            if (time && time !== root.value)
                root.edited(time)
        }
    }

    Controls.TextField {
        id: textField

        Layout.fillWidth: true
        visible: ["text", "list", "file"].includes(root.control)
        text: visible ? root.value ?? "" : ""
        maximumLength: root.field.max_length ?? 32767
        placeholderText: AutomationLabels.hint(root.field)
        Accessible.name: root.spokenName
        Accessible.description: placeholderText
        onTextEdited: root.edited(text)
    }

    Loader {
        active: root.control === "duration"
        visible: active
        sourceComponent: DurationEditor {
            seconds: root.value ?? 0
            smallest: root.field.min
            largest: root.field.max
            spokenName: root.spokenName
            onEdited: seconds => root.edited(seconds)
        }
    }

    Loader {
        Layout.fillWidth: true
        active: root.control === "devices"
        visible: active
        sourceComponent: DeviceEditor {
            connected: root.choices
            chosen: root.value ?? []
            owner: root.owner
            looking: root.looking
            onEdited: chosen => root.edited(chosen)
            onRefreshed: root.lookAgain()
        }
    }

    IconButton {
        visible: (root.field.suggested ?? []).length > 0
        text: qsTr("Add current network")
        icon.name: "list-add"
        Accessible.name: root.spokenName + ": " + text
        onClicked: {
            root.edited(AutomationLabels.addToList(root.value, root.field.suggested))
            textField.forceActiveFocus()
            textField.cursorPosition = textField.length
        }
    }

    IconButton {
        visible: root.field.id === "apps"
        text: qsTr("Choose a running app")
        icon.name: "list-add"
        Accessible.name: root.spokenName + ": " + text
        onClicked: root.pick(
            qsTr("Search open apps"),
            qsTr("No open apps found"),
            root.runningApps().map(name => ({ name: name, value: name })),
            name => root.edited(AutomationLabels.addToList(root.value, [name]))
        )
    }

    Controls.Button {
        visible: root.field.id === "command"
        text: qsTr("Choose an app…")
        icon.name: "applications-all"
        Accessible.name: root.spokenName + ": " + text
        onClicked: root.chooseApp(command => root.edited(command))
    }

    Controls.Button {
        visible: root.control === "file"
        text: qsTr("Choose a file…")
        icon.name: "document-open"
        Accessible.name: root.spokenName + ": " + text
        onClicked: {
            fileDialog.active = true
            fileDialog.item.open()
        }
    }

    Loader {
        id: fileDialog

        active: false
        visible: false
        sourceComponent: Dialogs.FileDialog {
            title: root.field.label
            nameFilters: [
                root.field.content === "lighting"
                    ? qsTr("Lighting files (*.json)")
                    : qsTr("Sounds (*.wav *.mp3 *.ogg *.oga *.opus *.flac)"),
                qsTr("All files (*)")
            ]
            onAccepted: root.edited(AutomationLabels.localPath(selectedFile))
        }
    }

    Flow {
        Layout.fillWidth: true
        visible: root.control === "days"
        spacing: Kirigami.Units.smallSpacing

        Repeater {
            model: root.control === "days" ? root.choices : []

            Controls.Button {
                required property var modelData

                width: Kirigami.Units.gridUnit * 3
                text: modelData.label.slice(0, 3)
                checkable: true
                checked: (root.value ?? []).includes(modelData.value)
                Accessible.name: root.owner + ": " + modelData.label
                onToggled: {
                    const others = (root.value ?? []).filter(day => day !== modelData.value)
                    const chosen = checked ? [...others, modelData.value] : others
                    root.edited(root.choices.map(choice => choice.value).filter(day => chosen.includes(day)))
                }
            }
        }

        Controls.Label {
            height: Kirigami.Units.gridUnit * 2
            visible: (root.value ?? []).length === 0
            text: qsTr("Every day")
            verticalAlignment: Text.AlignVCenter
            opacity: 0.75
        }
    }
}
