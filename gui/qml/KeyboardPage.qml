import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "Labels.js" as Labels

ScrollPage {
    id: root

    readonly property var lighting: backend.keyboard.lighting
    readonly property bool loaded: lighting.profile !== undefined
    readonly property bool hasPresets: lighting.kind === "rgb"
    readonly property bool oneZone: lighting.layout === "1-zone"
    readonly property bool hasZones: loaded && !oneZone
    readonly property bool hasLogo: typeof lighting.logo === "boolean"
    readonly property bool hasWhiteLight: backend.features["white-keyboard-backlight"] !== undefined
    readonly property bool busy: backend.keyboard.locked
    property var selection: []
    property int editing: -1
    property bool editorOpen: false
    property var removed: null
    property var undoable: null
    property var wantedLogo: null
    property string untouched
    readonly property bool edited: editorOpen && JSON.stringify(editor.effect) !== untouched
    readonly property bool narrow: steadyWidth < Kirigami.Units.gridUnit * 32
    readonly property var displaced: (lighting.effects ?? []).filter((effect, index) =>
        index !== editing && cannotStay(ruleFor(effect.kind), effect))

    function ruleFor(kind) {
        return (lighting.rules ?? []).find(rule => rule.kind === kind)
    }

    function cannotStay(rule, effect) {
        if (editor.allLights || rule?.all_lights)
            return true
        return !editor.rule?.whole_keyboard && rule?.whole_keyboard && effect.keys.some(key => selection.includes(key))
    }

    unsaved: edited ? qsTr("a keyboard effect") : presets.edited ? qsTr("a keyboard preset") : ""

    function openEditor(index) {
        editing = index
        if (index >= 0) {
            const effect = lighting.effects[index]
            selection = effect.keys
            editor.edit(effect)
        } else {
            editor.reset()
            if (oneZone)
                selection = lighting.keys
        }
        untouched = JSON.stringify(editor.effect)
        editorOpen = true
        settled.then(() => {
            reveal(editor)
            editor.focusFirst()
        })
    }

    function closeEditor() {
        const row = editing
        editorOpen = false
        editing = -1
        selection = []
        settled.then(() => (effectRows.itemAt(row)?.editButton ?? addButton).forceActiveFocus(Qt.TabFocusReason))
    }

    function close() {
        if (hasPresets)
            presets.draft = null
        else
            closeEditor()
    }

    function leave() {
        if (busy)
            return
        if (edited || presets.edited)
            discardDialog.open()
        else
            close()
    }

    function sendEffects(effects, before) {
        undoable = before
        backend.keyboard.setEffects(lighting.profile, JSON.stringify(effects))
    }

    function saveEffect(effect) {
        const effects = [...lighting.effects]
        if (editing >= 0)
            effects[editing] = effect
        else
            effects.push(effect)
        const covers = other => ruleFor(other.kind)?.all_lights ?? false
        sendEffects(effects.filter(other => other === effect || (!editor.allLights && !covers(other))), null)
    }

    function savePreset() {
        backend.keyboard.editRgbPreset(presets.selected, JSON.stringify(presets.draft))
    }

    function removeEffect(index) {
        sendEffects(lighting.effects.filter((_, i) => i !== index), { profile: lighting.profile, effects: lighting.effects })
    }

    Keys.onEscapePressed: event => {
        event.accepted = editorOpen || presets.edited
        if (event.accepted)
            leave()
    }

    onBusyChanged: {
        if (!busy)
            wantedLogo = null
    }

    onActiveChanged: {
        if (active && !editorOpen && backend.lightingSupported)
            backend.keyboard.load()
    }

    Connections {
        target: root.backend.keyboard

        function onApplied(method) {
            if (method === "EditRgbPreset")
                presets.draft = null
            if (method === "RestoreProfile")
                root.removed = null
            if (method !== "SetEffects")
                return
            root.removed = root.undoable
            root.closeEditor()
        }
    }

    notices: [
        PageNotice {
            message: root.backend.keyboard.error
            actions: DismissAction {
                onTriggered: root.backend.keyboard.dismissError()
            }
        },
        PageNotice {
            type: Kirigami.MessageType.Information
            message: root.removed && root.removed.profile === root.lighting.profile && !root.busy && !root.editorOpen && root.backend.keyboard.error.length === 0
                ? qsTr("Effect deleted.") : ""
            actions: Kirigami.Action {
                text: qsTr("Undo")
                icon.name: "edit-undo"
                onTriggered: root.sendEffects(root.removed.effects, null)
            }
        }
    ]

    RowLayout {
        Layout.fillWidth: true
        visible: root.backend.lightingSupported || root.hasWhiteLight

        Kirigami.Heading {
            Layout.fillWidth: true
            text: qsTr("Keyboard Backlight")
        }

        Controls.BusyIndicator {
            running: opacity > 0
            opacity: root.backend.keyboard.loading ? 1 : 0
            implicitWidth: Kirigami.Units.iconSizes.medium
            implicitHeight: Kirigami.Units.iconSizes.medium
        }

        Controls.Button {
            text: qsTr("Refresh")
            icon.name: "view-refresh"
            visible: root.backend.lightingSupported
            enabled: !root.busy && !root.editorOpen
            onClicked: root.backend.keyboard.load()
        }
    }

    Group {
        visible: root.hasWhiteLight

        ChoiceRow {
            backend: root.backend
            feature: "white-keyboard-backlight"
            icon: "input-keyboard-symbolic"
            title: canDim ? qsTr("Brightness") : Labels.featureName(feature)
            description: canDim ? qsTr("You can change brightness with Fn+Space.") : qsTr("You can turn backlight on or off with Fn+Space.")

            readonly property bool canDim: choices.length > 2
        }
    }

    RgbKeyboard {
        id: presets

        Layout.fillWidth: true
        visible: root.hasPresets
        keyboard: root.hasPresets ? root.lighting : ({})
        busy: root.busy
        narrow: root.narrow
        onChosen: preset => root.backend.keyboard.selectRgbPreset(preset)
    }

    Group {
        visible: root.loaded

        SettingRow {
            title: qsTr("Brightness")
            icon: "brightness-high"
            stacked: root.narrow

            BrightnessSlider {
                level: root.lighting.brightness ?? 0
                maximum: root.lighting.max_brightness ?? 9
                loading: root.backend.keyboard.loading
                onChosen: level => root.backend.keyboard.setBrightness(level)
            }
        }

        Kirigami.Separator {
            Layout.fillWidth: true
        }

        SettingRow {
            title: qsTr("Profile")
            icon: "input-keyboard-symbolic"
            stacked: true

            Segmented {
                Layout.fillWidth: true
                Layout.maximumWidth: implicitWidth
                segmentWidth: Kirigami.Units.gridUnit * 3
                enabled: !root.busy && !root.editorOpen
                options: (root.lighting.profiles ?? []).map(number => ({ value: String(number), text: String(number), name: qsTr("Profile %1").arg(number), blocked: null }))
                current: String(root.lighting.profile ?? "")
                Accessible.name: qsTr("Profile")
                onPicked: value => {
                    root.selection = []
                    root.backend.keyboard.setProfile(Number(value))
                }
            }
        }

        Kirigami.Separator {
            Layout.fillWidth: true
            visible: root.hasLogo
        }

        SettingRow {
            visible: root.hasLogo
            title: qsTr("Panel logo backlight")
            description: qsTr("The Legion logo on the back of the lid.")
            icon: "computer-laptop-symbolic"

            StateSwitch {
                on: root.wantedLogo ?? root.lighting.logo ?? false
                enabled: !root.busy && !root.editorOpen
                Accessible.name: qsTr("Panel logo backlight")
                onSwitched: wanted => {
                    root.wantedLogo = wanted
                    root.backend.keyboard.setLogo(wanted)
                }
            }
        }
    }

    KeyboardView {
        Layout.fillWidth: true
        Layout.topMargin: Kirigami.Units.largeSpacing
        visible: root.hasZones
        lighting: root.lighting
        selection: root.selection
        onToggled: keys => {
            const next = new Set(root.selection)
            const remove = keys.every(key => next.has(key))
            keys.forEach(key => remove ? next.delete(key) : next.add(key))
            root.selection = [...next]
        }
        onSwept: keys => root.selection = [...new Set([...root.selection, ...keys])]
    }

    Flow {
        Layout.fillWidth: true
        visible: root.hasZones
        spacing: Kirigami.Units.smallSpacing

        Controls.Button {
            text: qsTr("Select all zones")
            icon.name: "edit-select-all"
            onClicked: root.selection = [...root.lighting.keys]
        }

        Controls.Button {
            text: qsTr("Deselect all zones")
            icon.name: "edit-select-none"
            enabled: root.selection.length > 0
            onClicked: root.selection = []
        }
    }

    GridLayout {
        Layout.fillWidth: true
        Layout.topMargin: Kirigami.Units.gridUnit
        visible: root.loaded
        columns: root.narrow ? 2 : 4

        Kirigami.Heading {
            Layout.fillWidth: true
            Layout.columnSpan: root.narrow ? 2 : 1
            level: 2
            text: root.editorOpen
                ? (root.editing >= 0 ? qsTr("Edit effect") : qsTr("Add effect"))
                : qsTr("Effects in profile %1").arg(root.lighting.profile ?? "")
        }

        Controls.Button {
            visible: !root.editorOpen && (root.lighting.restorable ?? false)
            text: qsTr("Restore original…")
            icon.name: "edit-undo"
            enabled: !root.busy
            onClicked: restoreDialog.open()
        }

        Controls.Button {
            visible: !root.editorOpen && root.loaded && root.lighting.effects.length > 0
            text: qsTr("Export…")
            icon.name: "document-export"
            enabled: !root.busy
            onClicked: {
                exportDialog.active = true
                exportDialog.item.open()
            }
        }

        Controls.Button {
            id: addButton

            visible: !root.editorOpen && !(root.oneZone && root.lighting.effects.length > 0)
            text: qsTr("Add effect")
            icon.name: "list-add"
            enabled: !root.busy
            onClicked: root.openEditor(-1)
        }
    }

    EffectEditor {
        id: editor

        Layout.fillWidth: true
        visible: root.editorOpen
        rules: root.lighting.rules ?? []
        selection: root.selection
        displaced: root.displaced
        oneZone: root.oneZone
    }

    Controls.Label {
        Layout.fillWidth: true
        visible: root.loaded && !root.editorOpen && root.lighting.effects.length === 0
        text: qsTr("This profile has no effects, so the keyboard stays dark. Add one to light it up.")
        wrapMode: Text.Wrap
    }

    Group {
        visible: root.loaded && !root.editorOpen && root.lighting.effects.length > 0

        Repeater {
            id: effectRows

            model: root.editorOpen ? 0 : (root.lighting.effects ?? []).length

            EffectRow {
                required property int index

                effect: root.lighting.effects?.[index] ?? { kind: "", keys: [], colors: [], color_mode: "none" }
                editable: root.ruleFor(effect.kind) !== undefined
                busy: root.busy
                onEdited: root.openEditor(index)
                onDeleted: root.removeEffect(index)
            }
        }
    }

    footer: hasPresets ? presetFooter : effectFooter

    property Item presetFooter: PageFooter {
        visible: presets.edited
        status: root.busy ? qsTr("Working…") : qsTr("Unsaved changes")

        Controls.Button {
            text: qsTr("Discard")
            icon.name: "edit-undo"
            enabled: !root.busy
            onClicked: root.leave()
        }

        Controls.Button {
            text: qsTr("Apply")
            icon.name: "dialog-ok-apply"
            highlighted: enabled
            enabled: !root.busy
            onClicked: root.savePreset()
        }
    }

    property Item effectFooter: PageFooter {
        visible: root.editorOpen
        status: root.busy
            ? qsTr("Working…")
            : editor.needsKeys
                ? qsTr("Select zones on the keyboard first")
                : root.edited ? qsTr("Unsaved changes") : ""

        Controls.Button {
            text: root.edited ? qsTr("Discard") : qsTr("Back")
            icon.name: root.edited ? "edit-undo" : "go-previous"
            enabled: !root.busy
            onClicked: root.leave()
        }

        Controls.Button {
            text: qsTr("Apply")
            icon.name: "dialog-ok-apply"
            highlighted: enabled
            enabled: !root.busy && !editor.needsKeys && (root.edited || root.editing < 0)
            onClicked: root.saveEffect(editor.effect)
        }
    }

    Loader {
        id: exportDialog

        active: false
        visible: false
        sourceComponent: Dialogs.FileDialog {
            title: qsTr("Export the effects of this profile")
            fileMode: Dialogs.FileDialog.SaveFile
            defaultSuffix: "json"
            nameFilters: [qsTr("Lighting files (*.json)"), qsTr("All files (*)")]
            onAccepted: root.backend.keyboard.exportEffects(selectedFile)
        }
    }

    Question {
        id: discardDialog

        title: qsTr("Discard your changes?")
        subtitle: root.hasPresets
            ? qsTr("This preset has not been applied to the keyboard.")
            : qsTr("This effect has not been applied to the keyboard.")
        action: qsTr("Discard")
        actionIcon: "edit-undo"
        onConfirmed: root.close()
    }

    Question {
        id: restoreDialog

        title: qsTr("Restore profile %1?").arg(root.lighting.profile ?? "")
        subtitle: qsTr("This brings back the effects from before your first edit here and discards your changes to this profile.")
        action: qsTr("Restore")
        actionIcon: "edit-undo"
        onConfirmed: root.backend.keyboard.restoreProfile(root.lighting.profile)
    }
}
