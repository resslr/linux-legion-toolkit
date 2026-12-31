import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "MacroLabels.js" as MacroLabels

ScrollPage {
    id: root

    readonly property var macros: backend.macros
    readonly property var status: macros.status
    readonly property bool ready: macros.state === "ready"
    readonly property bool editing: editor.editing
    readonly property bool edited: editor.edited
    readonly property bool listing: ready && !editing
    readonly property bool paused: ["not-allowed", "failed", "interrupted"].includes(status.state)
    readonly property bool refused: status.state === "not-allowed"
    readonly property bool working: status.state === "ready"
    readonly property string trouble: listing && working ? MacroLabels.trouble(status) : ""
    readonly property bool off: listing && !macros.enabled && numbers.length > 0
    readonly property var numbers: Object.keys(macros.recorded).sort()
    readonly property string example: numbers.includes(lastEdited) ? lastEdited : numbers[0] ?? ""
    property string lastEdited
    property real place: 0

    unsaved: edited ? qsTr("a macro") : ""

    function edit(number) {
        macros.dismissError()
        place = scrollY
        editor.begin(number, macros.recorded[number] ?? {})
        scrollTo(0)
    }

    function close() {
        const number = editor.number
        lastEdited = number
        editor.draft = null
        macros.dismissError()
        settled.then(() => {
            scrollTo(place)
            pad.focusKey(number)
        })
    }

    function leave() {
        if (edited)
            discardDialog.open()
        else
            close()
    }

    Keys.onEscapePressed: event => {
        event.accepted = editing
        if (editing && !macros.busy)
            leave()
    }

    onActiveChanged: {
        if (active && !editing)
            macros.load()
    }

    Connections {
        target: root.macros

        function onSaved() {
            if (root.editing)
                root.close()
        }
    }

    notices: [
        PageNotice {
            message: root.macros.state === "missing" ? "" : root.macros.problem
            actions: Kirigami.Action {
                visible: root.macros.state === "invalid"
                text: qsTr("Start with no macros")
                icon.name: "document-new"
                onTriggered: startOver.open()
            }
        },
        PageNotice {
            message: root.editing || root.macros.state === "missing" ? "" : root.macros.error
            actions: DismissAction {
                onTriggered: root.macros.dismissError()
            }
        },
        PageNotice {
            type: Kirigami.MessageType.Information
            message: root.off ? MacroLabels.off(root.numbers) : ""
            actions: Kirigami.Action {
                text: qsTr("Turn on")
                icon.name: "input-dialpad"
                enabled: !root.macros.busy
                onTriggered: root.macros.setEnabled(true)
            }
        },
        PageNotice {
            type: Kirigami.MessageType.Information
            message: root.listing && root.status.state === "asking" ? MacroLabels.questions.now + " " + MacroLabels.reason : ""
        },
        PageNotice {
            type: root.status.state === "failed" ? Kirigami.MessageType.Error : Kirigami.MessageType.Warning
            message: root.listing && root.paused ? root.status.message ?? "" : ""
            actions: Kirigami.Action {
                text: root.refused ? qsTr("Ask again") : qsTr("Try again")
                icon.name: root.refused ? "dialog-password" : "view-refresh"
                onTriggered: root.macros.allow()
            }
        },
        PageNotice {
            type: Kirigami.MessageType.Warning
            message: root.trouble
        },
        PageNotice {
            type: Kirigami.MessageType.Information
            message: root.macros.removed.length > 0 && !root.editing ? qsTr("Macro %1 was deleted.").arg(root.macros.removed) : ""
            actions: Kirigami.Action {
                text: qsTr("Undo")
                icon.name: "edit-undo"
                onTriggered: root.macros.undoRemove()
            }
        },
        PageNotice {
            type: Kirigami.MessageType.Information
            message: root.editing ? [editor.interrupted, editor.lastChange].join(" ").trim() : ""
            actions: [
                Kirigami.Action {
                    visible: editor.canUndo
                    text: qsTr("Undo")
                    icon.name: "edit-undo"
                    onTriggered: editor.goTo(editor.place - 1)
                },
                Kirigami.Action {
                    visible: editor.canRedo
                    text: qsTr("Redo")
                    icon.name: "edit-redo"
                    onTriggered: editor.goTo(editor.place + 1)
                }
            ]
        }
    ]

    Kirigami.Heading {
        Layout.fillWidth: true
        text: root.editing ? qsTr("Macro %1").arg(editor.number) : MacroLabels.names.page
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
    }

    ServiceHelp {
        Layout.fillWidth: true
        Layout.topMargin: Kirigami.Units.gridUnit * 2
        visible: root.macros.state === "missing"
        text: qsTr("The automation service isn't running")
        explanation: installs
            ? qsTr("Install the services of the toolkit, so that your macros can play.")
            : qsTr("Your macros are safe, but none of them plays. Start the service from a terminal with this command:")
        command: "llt-agent --start"
        services: root.backend.state === "missing" ? root.backend.services : null
        onCopied: text => root.backend.copy(text)
        onRetried: root.macros.load()
    }

    Hint {
        visible: root.listing
        text: MacroLabels.names.about
    }

    Group {
        visible: root.listing

        SettingRow {
            title: MacroLabels.names.enable
            icon: "input-dialpad"
            description: qsTr("While this is on, number pad keys with a macro play it instead of typing, also while this app is closed.")

            StateSwitch {
                on: root.macros.enabled
                enabled: !root.macros.busy
                Accessible.name: MacroLabels.names.enable
                onSwitched: wanted => root.macros.setEnabled(wanted)
            }
        }

        RowLayout {
            Layout.fillWidth: true
            visible: root.working && root.trouble.length === 0
            spacing: Kirigami.Units.largeSpacing

            Kirigami.Icon {
                source: root.status.listening ? "checkmark-symbolic" : "media-playback-pause-symbolic"
                Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
                Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
                Layout.alignment: Qt.AlignTop
            }

            Hint {
                text: MacroLabels.ready(root.status, root.example)
            }
        }
    }

    GridLayout {
        Layout.fillWidth: true
        Layout.topMargin: Kirigami.Units.gridUnit
        visible: root.listing
        columns: root.steadyWidth > Kirigami.Units.gridUnit * 34 ? 2 : 1
        columnSpacing: Kirigami.Units.gridUnit
        rowSpacing: Kirigami.Units.gridUnit

        MacroKeys {
            id: pad

            Layout.alignment: Qt.AlignTop | Qt.AlignLeft
            recorded: root.macros.recorded
            busy: root.macros.busy
            playing: root.status.playing ?? -1
            onChosen: number => root.edit(number)
        }

        Group {
            Layout.alignment: Qt.AlignTop
            opacity: root.macros.enabled ? 1 : 0.6

            Hint {
                visible: root.numbers.length === 0
                text: qsTr("There are none yet. Choose a key of the number pad to record what it plays.")
            }

            Repeater {
                model: root.numbers

                ColumnLayout {
                    id: row

                    required property int index
                    required property string modelData
                    readonly property var macro: root.macros.recorded[modelData] ?? MacroLabels.empty()

                    Layout.fillWidth: true
                    spacing: Kirigami.Units.largeSpacing

                    Kirigami.Separator {
                        Layout.fillWidth: true
                        visible: row.index > 0
                    }

                    SettingRow {
                        title: qsTr("Macro %1").arg(row.modelData)
                        icon: "input-dialpad"
                        description: MacroLabels.summary(row.macro)

                        RowLayout {
                            spacing: Kirigami.Units.smallSpacing

                            Controls.Button {
                                visible: String(root.status.playing ?? "") === row.modelData
                                text: qsTr("Stop")
                                icon.name: "media-playback-stop"
                                onClicked: root.macros.stop()
                            }

                            IconButton {
                                text: qsTr("Edit")
                                icon.name: "document-edit"
                                enabled: !root.macros.busy
                                Accessible.name: qsTr("Edit macro %1").arg(row.modelData)
                                onClicked: root.edit(row.modelData)
                            }

                            IconButton {
                                text: qsTr("Delete")
                                icon.name: "edit-delete"
                                enabled: !root.macros.busy
                                Accessible.name: qsTr("Delete macro %1").arg(row.modelData)
                                onClicked: {
                                    pad.focusKey(row.modelData)
                                    root.macros.remove(row.modelData)
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    MacroEditor {
        id: editor

        visible: editing
        macros: root.macros
    }

    footer: ColumnLayout {
        visible: root.editing
        spacing: 0

        PageNotice {
            Layout.bottomMargin: visible ? Kirigami.Units.largeSpacing : 0
            message: root.editing ? root.macros.error : ""
        }

        PageNotice {
            Layout.bottomMargin: visible ? Kirigami.Units.largeSpacing : 0
            type: Kirigami.MessageType.Information
            message: root.editing && editor.fresh && root.macros.enabled
                ? MacroLabels.questions.save + " " + MacroLabels.reason
                : ""
        }

        PageFooter {
            Layout.fillWidth: true
            status: {
                if (root.macros.busy)
                    return qsTr("Working…")
                if (!editor.complete)
                    return qsTr("Record something first")
                return root.edited ? qsTr("Unsaved changes") : ""
            }

            Controls.Button {
                text: root.edited ? qsTr("Discard") : qsTr("Back")
                icon.name: root.edited ? "edit-undo" : "go-previous"
                enabled: !root.macros.busy
                onClicked: root.leave()
            }

            Controls.Button {
                text: qsTr("Save")
                icon.name: "document-save"
                highlighted: enabled
                enabled: root.edited && editor.complete && !root.macros.busy
                onClicked: editor.save()
            }
        }
    }

    MacroRecordingDialog {
        recorder: root.macros.recorder
    }

    Question {
        id: discardDialog

        title: qsTr("Discard your changes?")
        subtitle: qsTr("This macro has not been saved.")
        action: qsTr("Discard")
        actionIcon: "edit-undo"
        onConfirmed: root.close()
    }

    Question {
        id: startOver

        title: qsTr("Start with no macros?")
        subtitle: qsTr("The old file is kept next to the new one with \"broken\" in its name, in case you want to repair it.")
        action: qsTr("Start with no macros")
        actionIcon: "document-new"
        onConfirmed: root.macros.startOver()
    }
}
