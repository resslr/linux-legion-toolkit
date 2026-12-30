import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "Fonts.js" as Fonts
import "MacroLabels.js" as MacroLabels

ColumnLayout {
    id: root

    required property var macros
    property string number
    property var draft: null
    property string untouched
    property string interrupted
    property string lastChange
    property var history: []
    property int place: 0
    readonly property bool canUndo: editing && place > 0
    readonly property bool canRedo: editing && place < history.length - 1
    readonly property bool fresh: complete && JSON.stringify(draft.events) !== JSON.stringify(JSON.parse(untouched).events)
    readonly property bool editing: draft !== null
    readonly property bool edited: editing && JSON.stringify(draft) !== untouched
    readonly property bool complete: editing && draft.events.length > 0
    readonly property var shown: editing ? MacroLabels.shown(draft.events) : []

    function begin(key, macro) {
        number = key
        draft = Object.assign(MacroLabels.empty(), macro)
        untouched = JSON.stringify(draft)
        interrupted = ""
        lastChange = ""
        history = [draft.events]
        place = 0
        recordButton.forceActiveFocus(Qt.TabFocusReason)
    }

    function remember(events, what) {
        const others = history.filter((_, index) => index !== place)
        const kept = [...others, history[place]].filter(other => other.length > 0)
        lastChange = kept.length > 0 ? what : ""
        history = [...kept, events]
        place = kept.length
        edit({ events: events })
    }

    function goTo(next) {
        lastChange = next < place ? qsTr("The earlier recording is back.") : qsTr("The newer recording is back.")
        interrupted = ""
        place = next
        edit({ events: history[next] })
        recordButton.forceActiveFocus(Qt.TabFocusReason)
    }

    function edit(values) {
        draft = Object.assign({}, draft, values)
    }

    function save() {
        macros.saveMacro(number, JSON.stringify(draft))
    }

    spacing: Kirigami.Units.largeSpacing

    Connections {
        target: root.macros.recorder

        function onFinished(text, reason) {
            const events = JSON.parse(text)
            root.interrupted = reason
            if (events.length > 0)
                root.remember(events, qsTr("The new recording replaced the earlier one."))
            recordButton.forceActiveFocus(Qt.TabFocusReason)
        }
    }

    Group {
        SettingRow {
            title: MacroLabels.names.options
            icon: "media-record"
            description: qsTr("Macros are saved as plain text, so don't record passwords. Recording only hears this window.")
            stacked: true

            Flow {
                Layout.fillWidth: true
                spacing: Kirigami.Units.largeSpacing

                Controls.ComboBox {
                    id: inputs

                    width: Math.min(parent.width, Kirigami.Units.gridUnit * 16)
                    textRole: "text"
                    valueRole: "value"
                    model: ["keyboard", "mouse", "everything"].map(value => ({ value: value, text: MacroLabels.names[value] }))
                    Accessible.name: MacroLabels.names.options
                }

                Controls.Button {
                    id: recordButton

                    text: MacroLabels.names.record
                    icon.name: "media-record"
                    enabled: !root.macros.busy
                    onClicked: root.macros.recorder.start(root.Window.window, inputs.currentValue)
                }
            }

            Hint {
                visible: inputs.currentValue === "everything"
                text: qsTr("Pointer acceleration of the desktop also applies to playing, so the pointer can end up somewhere else than in the recording.")
                font: Fonts.small(Kirigami.Theme)
            }
        }
    }

    Group {
        SettingRow {
            title: MacroLabels.names.repeat
            icon: "media-playlist-repeat"

            Controls.ComboBox {
                model: [MacroLabels.names.dontRepeat, "2", "3", "4", "5", "6", "7", "8", "9", "10"]
                currentIndex: (root.draft?.repeat ?? 1) - 1
                Accessible.name: MacroLabels.names.repeat
                onActivated: index => {
                    root.edit({ repeat: index + 1 })
                    currentIndex = Qt.binding(() => (root.draft?.repeat ?? 1) - 1)
                }
            }
        }

        Kirigami.Separator {
            Layout.fillWidth: true
        }

        SettingRow {
            title: MacroLabels.names.ignoreDelays
            icon: "chronometer"
            description: qsTr("Plays everything at once, without the pauses of the recording.")

            StateSwitch {
                on: root.draft?.ignore_delays ?? false
                Accessible.name: MacroLabels.names.ignoreDelays
                onSwitched: wanted => root.edit({ ignore_delays: wanted })
            }
        }
    }

    RowLayout {
        Layout.fillWidth: true
        Layout.topMargin: Kirigami.Units.gridUnit

        Kirigami.Heading {
            Layout.fillWidth: true
            level: 2
            text: qsTr("Recorded inputs")
        }

        Controls.Button {
            visible: root.complete
            text: qsTr("Clear")
            icon.name: "edit-clear-all"
            onClicked: {
                root.interrupted = ""
                root.remember([], qsTr("The recording was cleared."))
                recordButton.forceActiveFocus(Qt.TabFocusReason)
            }
        }
    }

    Group {
        Hint {
            visible: !root.complete
            text: qsTr("Nothing is recorded yet. Press Record, then type what this key should do.")
        }

        Hint {
            visible: root.complete
            text: qsTr("Keys are named as on a US keyboard.")
            font: Fonts.small(Kirigami.Theme)
        }

        ListView {
            id: list

            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(contentHeight, Kirigami.Units.gridUnit * 16)
            visible: root.complete
            clip: true
            model: root.shown.length
            boundsBehavior: Flickable.StopAtBounds
            activeFocusOnTab: contentHeight > height
            keyNavigationEnabled: true
            Accessible.role: Accessible.List
            Accessible.name: qsTr("Recorded inputs")
            Controls.ScrollBar.vertical: Controls.ScrollBar {
                id: bar
            }

            delegate: RowLayout {
                id: row

                required property int index
                readonly property var event: root.shown[index] ?? { type: "key", code: 0, pressed: false, delay: 0 }

                width: ListView.view.width - (bar.size < 1 ? bar.width + Kirigami.Units.largeSpacing : 0)
                height: Kirigami.Units.gridUnit * 1.75
                spacing: Kirigami.Units.largeSpacing
                Accessible.role: Accessible.ListItem
                Accessible.name: input.text + ", " + pause.text

                Kirigami.Icon {
                    source: MacroLabels.icon(row.event)
                    Layout.preferredWidth: Kirigami.Units.iconSizes.small
                    Layout.preferredHeight: Kirigami.Units.iconSizes.small
                }

                Controls.Label {
                    id: input

                    Layout.fillWidth: true
                    text: MacroLabels.describe(row.event)
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                }

                Controls.Label {
                    id: pause

                    text: row.index > 0 ? qsTr("after %1").arg(MacroLabels.duration(row.event.delay ?? 0)) : ""
                    opacity: root.draft?.ignore_delays ? 0.4 : 0.75
                }
            }
        }
    }
}
