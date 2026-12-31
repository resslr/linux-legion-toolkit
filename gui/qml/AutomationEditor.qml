import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "AutomationCatalog.js" as AutomationCatalog
import "AutomationLabels.js" as AutomationLabels

ColumnLayout {
    id: root

    required property var automation
    required property var pick
    property var draft: null
    property string original
    property string untouched
    readonly property bool editing: draft !== null
    readonly property bool edited: editing && JSON.stringify(draft) !== untouched
    readonly property string gap: editing ? AutomationLabels.missing(draft, automation.catalog) : ""
    readonly property string conflict: automation.notes.find(note => note.part === "match")?.text ?? ""
    readonly property bool usesDevices: (draft?.triggers ?? []).some(item => "devices" in item)
    readonly property var otherQuickActions: automation.quickActions.map(rule => rule.name).filter(name => name !== original)

    function begin(name, rule) {
        original = name
        untouched = JSON.stringify(rule)
        draft = rule
        automation.forgetNotes()
        automation.checkRule(finished())
        nameField.forceActiveFocus()
    }

    function change(values) {
        draft = Object.assign({}, draft, values)
        if (automation.error.length > 0)
            automation.dismissError()
        automation.checkRule(finished())
    }

    function finished() {
        return JSON.stringify(AutomationLabels.finished(draft, automation.catalog))
    }

    function chooseApp(then) {
        pick(
            qsTr("Search apps"),
            qsTr("No app found"),
            automation.installedApps().map(app => ({ name: app.name, value: app.command })),
            then
        )
    }

    function save() {
        automation.saveRule(original, finished())
    }

    Connections {
        target: root.automation

        function onDevicesChanged() {
            if (root.usesDevices)
                root.automation.loadCatalog()
        }

        function onSpecialKeyPressed(key) {
            const triggers = AutomationLabels.withPressedKey(root.draft?.triggers ?? [], key, root.automation.catalog)
            if (triggers && !root.automation.busy)
                root.change({ triggers: triggers })
        }
    }

    spacing: Kirigami.Units.largeSpacing

    Group {
        SettingRow {
            title: qsTr("Name")
            icon: "edit-rename"

            Controls.TextField {
                id: nameField

                Layout.preferredWidth: Kirigami.Units.gridUnit * 14
                text: root.draft?.name ?? ""
                maximumLength: 60
                placeholderText: root.draft?.quick ? qsTr("For example Movie") : qsTr("For example On battery")
                Accessible.name: qsTr("Name")
                onTextEdited: root.change({ name: text })
            }
        }
    }

    SectionTitle {
        visible: triggers.visible
        text: qsTr("When")
    }

    AutomationItems {
        id: triggers

        visible: !(root.draft?.quick ?? true)
        entries: root.automation.catalog.triggers
        groups: AutomationCatalog.triggers
        searchName: qsTr("Search triggers")
        pick: root.pick
        items: root.draft?.triggers ?? []
        quickActions: []
        addText: qsTr("Add trigger")
        emptyText: qsTr("Choose what starts this action.")
        runningApps: () => root.automation.runningApps()
        lookAgain: () => root.automation.loadCatalog()
        looking: root.automation.looking
        onEdited: items => root.change({ triggers: items })
    }

    Group {
        visible: triggers.visible && triggers.items.length > 1

        SettingRow {
            title: qsTr("Run when")
            icon: "view-filter"
            stacked: true

            Segmented {
                segmentWidth: Kirigami.Units.gridUnit * 9
                options: [
                    { value: "all", text: qsTr("All of them apply"), blocked: null },
                    { value: "any", text: qsTr("Any of them applies"), blocked: null }
                ]
                current: root.draft?.match ?? "all"
                onPicked: value => root.change({ match: value })
            }
        }

        Notice {
            type: Kirigami.MessageType.Warning
            message: (root.draft?.match ?? "all") === "all" ? root.conflict : ""
            actions: Kirigami.Action {
                text: qsTr("Switch to \"Any of them applies\"")
                icon.name: "dialog-ok-apply"
                onTriggered: root.change({ match: "any" })
            }
        }
    }

    SectionTitle {
        text: qsTr("Steps")
    }

    AutomationItems {
        ordered: true
        limit: 50
        entries: root.automation.catalog.steps
        groups: AutomationCatalog.steps
        searchName: qsTr("Search steps")
        pick: root.pick
        notes: root.automation.notes.filter(note => note.part === "steps")
        runningApps: () => root.automation.runningApps()
        items: root.draft?.steps ?? []
        quickActions: root.otherQuickActions
        addText: AutomationLabels.names.addStep
        chooseApp: then => root.chooseApp(then)
        emptyText: qsTr("Choose what happens. Steps run one after the other.")
        onEdited: items => root.change({ steps: items })
    }

    Group {
        Layout.topMargin: Kirigami.Units.gridUnit
        visible: triggers.visible

        SettingRow {
            title: AutomationLabels.names.exclusive
            icon: "object-locked"
            description: qsTr("Stops the actions below this one from running for the same change.")

            StateSwitch {
                on: root.draft?.exclusive ?? true
                Accessible.name: AutomationLabels.names.exclusive
                onSwitched: wanted => root.change({ exclusive: wanted })
            }
        }

        Kirigami.Separator {
            Layout.fillWidth: true
        }

        SettingRow {
            title: AutomationLabels.names.runOnStartup
            icon: "system-reboot"
            description: qsTr("Also runs when you log in, if it applies at that moment.")

            StateSwitch {
                on: root.draft?.run_on_startup ?? false
                Accessible.name: AutomationLabels.names.runOnStartup
                onSwitched: wanted => root.change({ run_on_startup: wanted })
            }
        }
    }
}
