import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "AutomationLabels.js" as AutomationLabels

ScrollPage {
    id: root

    readonly property var automation: backend.automation
    readonly property bool ready: automation.state === "ready"
    readonly property bool editing: editor.editing
    readonly property bool edited: editor.edited
    property real place: 0
    property var emptied: null
    readonly property string removed: automation.removed

    unsaved: edited ? qsTr("an action") : ""

    function edit(name) {
        automation.dismissError()
        const found = JSON.parse(automation.draft(name))
        open(name, Object.assign(found, { quick: found.triggers.length === 0 }))
    }

    function create(quick) {
        automation.dismissError()
        open("", AutomationLabels.empty(quick))
    }

    function open(name, rule) {
        place = scrollY
        editor.begin(name, rule)
        scrollTo(0)
    }

    function close(name) {
        const shown = name ?? editor.original
        editor.draft = null
        automation.dismissError()
        settled.then(() => {
            scrollTo(place)
            if (!actionRules.focusRule(shown))
                quickRules.focusRule(shown)
        })
    }

    onRemovedChanged: {
        const place = emptied
        if (removed && place)
            settled.then(() => place.rules.focusNear(place.index))
        emptied = null
    }

    function leave() {
        if (edited)
            discardDialog.open()
        else
            close()
    }

    Keys.onEscapePressed: event => {
        event.accepted = editing
        if (editing && !automation.busy)
            leave()
    }

    onActiveChanged: {
        if (active && !editing)
            automation.load()
    }

    Connections {
        target: root.automation

        function onSaved(name) {
            if (root.editing)
                root.close(name)
        }
    }

    notices: [
        PageNotice {
            message: root.automation.state === "missing" ? "" : root.automation.problem
            actions: Kirigami.Action {
                visible: root.automation.state === "invalid"
                text: qsTr("Start with no actions")
                icon.name: "document-new"
                onTriggered: startOver.open()
            }
        },
        PageNotice {
            message: root.editing || root.automation.state === "missing" ? "" : root.automation.error
            actions: DismissAction {
                onTriggered: root.automation.dismissError()
            }
        },
        PageNotice {
            type: Kirigami.MessageType.Information
            message: root.automation.removed.length > 0 && !root.editing ? qsTr("%1 was deleted.").arg(root.automation.removed) : ""
            actions: Kirigami.Action {
                text: qsTr("Undo")
                icon.name: "edit-undo"
                onTriggered: root.automation.undoRemove()
            }
        }
    ]

    Kirigami.Heading {
        Layout.fillWidth: true
        text: !root.editing
            ? AutomationLabels.names.page
            : editor.original.length > 0
                ? qsTr("Edit %1").arg(editor.original)
                : editor.draft.quick ? qsTr("New Quick Action") : qsTr("New Action")
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
    }

    ServiceHelp {
        Layout.fillWidth: true
        Layout.topMargin: Kirigami.Units.gridUnit * 2
        visible: root.automation.state === "missing"
        text: qsTr("The automation service isn't running")
        explanation: installs
            ? qsTr("Install the services of the toolkit, so that your actions can run.")
            : qsTr("Your actions are safe, but none of them runs. Start the service from a terminal with this command:")
        command: "llt-agent --start"
        services: root.backend.state === "missing" ? root.backend.services : null
        onCopied: text => root.backend.copy(text)
        onRetried: root.automation.load()
    }

    Group {
        visible: root.ready && !root.editing

        SettingRow {
            title: AutomationLabels.names.enable
            icon: "system-run"
            description: qsTr("Actions run by themselves, also while this app is closed. Quick Actions work either way.")

            StateSwitch {
                on: root.automation.enabled
                enabled: !root.automation.busy
                Accessible.name: AutomationLabels.names.enable
                onSwitched: wanted => root.automation.setEnabled(wanted)
            }
        }
    }

    AutomationRules {
        id: actionRules

        visible: root.ready && !root.editing
        automation: root.automation
        automatic: true
        entries: root.automation.actions
        title: AutomationLabels.names.actions
        about: qsTr("They run when something changes, and are checked from top to bottom.")
        addName: qsTr("Add new Action")
        emptyText: qsTr("There are none yet. For example, switch to Quiet when the power adapter is disconnected.")
        onAdded: root.create(false)
        onEdited: name => root.edit(name)
        onRemoving: index => root.emptied = { rules: actionRules, index: index }
    }

    AutomationRules {
        id: quickRules

        visible: root.ready && !root.editing
        automation: root.automation
        entries: root.automation.quickActions
        title: AutomationLabels.names.quickActions
        about: root.backend.session.hasTray
            ? qsTr("Steps you start yourself, here or from the menu of the tray icon.")
            : qsTr("Steps you start yourself. The command llt automation run and the name does the same, for example from a keyboard shortcut.")
        addName: qsTr("Add new Quick Action")
        emptyText: qsTr("There are none yet. For example, dim the display and turn off the keyboard backlight.")
        onAdded: root.create(true)
        onEdited: name => root.edit(name)
        onRemoving: index => root.emptied = { rules: quickRules, index: index }
    }

    SectionTitle {
        visible: history.visible
        text: qsTr("Recent runs")
    }

    Group {
        id: history

        visible: root.ready && !root.editing && root.automation.runs.length > 0

        Repeater {
            model: root.automation.runs.length

            SettingRow {
                id: entry

                required property int index
                readonly property var run: root.automation.runs[index] ?? { rule: "", state: "", status: "", about: "", outcome: "" }

                title: run.rule
                icon: AutomationLabels.icon(run.state)
                description: [run.about, run.outcome].filter(text => text.length > 0).join("\n")

                Controls.Label {
                    text: entry.run.status
                    textFormat: Text.PlainText
                }
            }
        }
    }

    AutomationEditor {
        id: editor

        visible: editing
        automation: root.automation
        pick: (name, empty, choices, then) => pickDialog.ask(name, empty, choices, then)
    }

    footer: ColumnLayout {
        visible: root.editing
        spacing: 0

        PageNotice {
            Layout.bottomMargin: visible ? Kirigami.Units.largeSpacing : 0
            message: root.editing ? root.automation.error : ""
        }

        PageFooter {
            Layout.fillWidth: true
            status: root.automation.busy ? qsTr("Working…") : editor.gap || (root.edited ? qsTr("Unsaved changes") : "")

            Controls.Button {
                text: root.edited ? qsTr("Discard") : qsTr("Back")
                icon.name: root.edited ? "edit-undo" : "go-previous"
                enabled: !root.automation.busy
                onClicked: root.leave()
            }

            Controls.Button {
                text: qsTr("Save")
                icon.name: "document-save"
                highlighted: enabled
                enabled: root.edited && editor.gap.length === 0 && !root.automation.busy
                onClicked: editor.save()
            }
        }
    }

    PickDialog {
        id: pickDialog
    }

    Question {
        id: discardDialog

        title: qsTr("Discard your changes?")
        subtitle: qsTr("This action has not been saved.")
        action: qsTr("Discard")
        actionIcon: "edit-undo"
        onConfirmed: root.close()
    }

    Question {
        id: startOver

        title: qsTr("Start with no actions?")
        subtitle: qsTr("The old file is kept next to the new one with \"broken\" in its name, in case you want to repair it.")
        action: qsTr("Start with no actions")
        actionIcon: "document-new"
        onConfirmed: root.automation.startOver()
    }
}
