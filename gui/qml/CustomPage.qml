import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "Labels.js" as Labels

ScrollPage {
    id: root

    readonly property var custom: backend.customMode.state
    readonly property bool loaded: custom.presets !== undefined
    readonly property bool busy: backend.customMode.busy
    readonly property var adjustable: Labels.sortedLimits(custom.limits ?? [])
    readonly property var names: (custom.presets ?? []).map(preset => preset.name)
    readonly property var saved: (custom.presets ?? []).find(preset => preset.name === shown) ?? null
    readonly property bool running: (custom.on ?? false) && shown === custom.active
    readonly property bool edited: saved !== null && JSON.stringify(limits) !== JSON.stringify(savedLimits())
    property string shown
    property var limits: ({})
    property string untouched
    property string renaming
    readonly property bool applicable: running || !custom.blocked

    unsaved: edited ? qsTr("the preset %1").arg(shown) : ""

    function savedLimits() {
        const result = {}
        for (const limit of custom.limits ?? [])
            result[limit.id] = saved?.limits[limit.id] ?? limit.default ?? limit.value
        return result
    }

    function show(name) {
        shown = name
        limits = savedLimits()
        untouched = JSON.stringify(limits)
    }

    function preset(name) {
        return JSON.stringify({ name: name, limits: limits })
    }

    function setLimit(id, value) {
        limits = Object.assign({}, limits, { [id]: value })
    }

    onActiveChanged: {
        if (active)
            backend.customMode.load()
    }

    Connections {
        target: root.backend.customMode

        function onStateChanged() {
            if (!root.loaded)
                return
            if (root.renaming && root.names.includes(root.renaming)) {
                root.shown = root.renaming
                root.renaming = ""
            }
            if (!root.names.includes(root.shown))
                root.show(root.custom.active)
            else if (!root.edited || JSON.stringify(root.limits) === root.untouched)
                root.show(root.shown)
        }

        function onSaved(name) {
            if (name !== root.shown)
                root.show(name)
        }

        function onBusyChanged() {
            if (!root.busy)
                root.renaming = ""
        }
    }

    notices: PageNotice {
        message: root.backend.customMode.error
        actions: DismissAction {
            onTriggered: root.backend.customMode.dismissError()
        }
    }

    RowLayout {
        Layout.fillWidth: true

        Kirigami.Heading {
            Layout.fillWidth: true
            text: qsTr("Custom Mode")
        }

        Controls.BusyIndicator {
            running: opacity > 0
            opacity: root.busy ? 1 : 0
            implicitWidth: Kirigami.Units.iconSizes.medium
            implicitHeight: Kirigami.Units.iconSizes.medium
        }
    }

    Hint {
        visible: root.loaded
        text: root.custom.on
            ? qsTr("On, using %1. Choose another power mode on the dashboard to turn it off.").arg(root.custom.active)
            : root.custom.blocked
                ? qsTr("Off. %1.").arg(root.custom.blocked)
                : qsTr("Off. Apply a preset to turn it on. Fn+Q then uses the same preset.")
    }

    Group {
        visible: root.loaded

        SettingRow {
            title: qsTr("Preset")
            description: root.edited ? qsTr("Save or discard your changes to pick another preset.") : ""
            icon: "document-properties"

            RowLayout {
                PlainComboBox {
                    Layout.preferredWidth: Kirigami.Units.gridUnit * 11
                    enabled: !root.busy && !root.edited
                    model: root.names.map(name => root.custom.on && name === root.custom.active ? qsTr("%1 (in use)").arg(name) : name)
                    currentIndex: root.names.indexOf(root.shown)
                    Accessible.name: qsTr("Preset")
                    onActivated: index => {
                        root.show(root.names[index])
                        currentIndex = Qt.binding(() => root.names.indexOf(root.shown))
                    }
                }

                IconButton {
                    text: qsTr("New preset…")
                    icon.name: "list-add"
                    enabled: !root.busy
                    onClicked: nameDialog.ask("")
                }

                IconButton {
                    id: more

                    text: qsTr("More actions")
                    icon.name: "overflow-menu"
                    enabled: !root.busy
                    down: menu.visible
                    Controls.ToolTip.visible: hovered && !menu.visible
                    onClicked: menu.popup(more, 0, more.height)

                    Controls.Menu {
                        id: menu

                        Controls.MenuItem {
                            text: qsTr("Rename…")
                            icon.name: "edit-rename"
                            onTriggered: nameDialog.ask(root.shown)
                        }

                        Controls.MenuItem {
                            text: root.shown === root.custom.active ? qsTr("Delete (selected for Fn+Q)") : qsTr("Delete…")
                            icon.name: "edit-delete"
                            enabled: root.shown !== root.custom.active
                            onTriggered: deleteDialog.open()
                        }
                    }
                }
            }
        }
    }

    SectionTitle {
        visible: (root.custom.limits ?? []).length > 0
        text: qsTr("Power and temperature")
    }

    Hint {
        visible: (root.custom.limits ?? []).length > 0
        text: qsTr("The ranges and defaults come from Lenovo's firmware.")
    }

    Group {
        visible: root.adjustable.length > 0

        Repeater {
            model: root.adjustable.length

            LimitRow {
                required property int index
                readonly property var limit: root.adjustable[index] ?? { id: "", description: "", range: { min: 0, max: 1, step: 1 } }

                Layout.topMargin: Kirigami.Units.smallSpacing
                section: index === 0 || Labels.limitGroup(root.adjustable[index - 1]?.id ?? "") !== Labels.limitGroup(limit.id) ? Labels.limitGroup(limit.id) : ""
                title: Labels.limitName(limit)
                description: Labels.limitDetails(limit)
                range: limit.range
                value: root.limits[limit.id] ?? limit.value ?? 0
                unit: Labels.limitUnit(limit.id)
                standard: limit.default ?? undefined
                onEdited: value => root.setLimit(limit.id, value)
            }
        }
    }

    footer: PageFooter {
        visible: root.loaded
        status: root.busy
            ? qsTr("Working…")
            : [root.edited ? qsTr("Unsaved changes") : "", root.applicable ? "" : root.custom.blocked]
                .filter(part => part.length > 0).join(". ")

        Controls.Button {
            text: qsTr("Discard")
            icon.name: "edit-undo"
            visible: root.edited
            enabled: !root.busy
            onClicked: root.show(root.shown)
        }

        Controls.Button {
            text: root.running && !root.edited ? qsTr("In use") : !root.edited ? qsTr("Apply") : root.applicable ? qsTr("Save and apply") : qsTr("Save")
            icon.name: root.applicable ? "dialog-ok-apply" : "document-save"
            highlighted: enabled
            enabled: !root.busy && (root.edited || (!root.running && root.applicable))
            onClicked: root.edited
                ? root.backend.customMode.save(root.shown, root.preset(root.shown), root.applicable)
                : root.backend.customMode.apply(root.shown)
        }
    }

    PresetNameDialog {
        id: nameDialog

        names: root.names
        onCreated: name => root.backend.customMode.save("", root.preset(name), false)
        onRenamed: (from, to) => {
            root.renaming = to
            root.backend.customMode.save(from, JSON.stringify(Object.assign({}, root.saved, { name: to })), false)
        }
    }

    Question {
        id: deleteDialog

        title: qsTr("Delete %1?").arg(Labels.plain(root.shown))
        subtitle: qsTr("This can't be undone.")
        action: qsTr("Delete")
        actionIcon: "edit-delete"
        onConfirmed: root.backend.customMode.delete(root.shown)
    }
}
