import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "AutomationCatalog.js" as AutomationCatalog
import "AutomationLabels.js" as AutomationLabels
import "Fonts.js" as Fonts

Group {
    id: root

    required property var entries
    required property var groups
    required property var items
    required property var quickActions
    required property string addText
    required property string emptyText
    required property string searchName
    required property var pick
    property var notes: []
    property bool ordered: false
    property bool looking: false
    property int limit: 10
    property var runningApps: () => []
    property var chooseApp: then => {}
    property var lookAgain: () => {}

    signal edited(var items)

    function entry(type) {
        return entries.find(entry => entry.type === type) ?? { type: type, label: type, fields: [], unavailable: null }
    }

    function change(index, field, value) {
        edited(items.map((item, i) => i === index ? Object.assign({}, item, { [field]: value }) : item))
    }

    function add(entry) {
        const index = items.length
        edited([...items, AutomationLabels.create(entry, quickActions)])
        Qt.callLater(focusFirstField, index)
    }

    function remove(index) {
        edited(items.filter((_, i) => i !== index))
        Qt.callLater(focusAfterRemoving, index)
    }

    function move(index, step) {
        const next = [...items]
        next.splice(index + step, 0, ...next.splice(index, 1))
        edited(next)
        Qt.callLater(focusMoved, index + step, step)
    }

    function focusFirstField(index) {
        rows.itemAt(index)?.removeButton.nextItemInFocusChain().forceActiveFocus(Qt.TabFocusReason)
    }

    function focusAfterRemoving(index) {
        const target = rows.itemAt(index)?.removeButton ?? addButton
        target.forceActiveFocus(Qt.TabFocusReason)
    }

    function focusMoved(index, step) {
        const row = rows.itemAt(index)
        const [wanted, opposite] = step < 0 ? [row.upButton, row.downButton] : [row.downButton, row.upButton]
        const target = wanted.enabled ? wanted : opposite
        target.forceActiveFocus(Qt.TabFocusReason)
    }

    Hint {
        visible: root.items.length === 0
        text: root.emptyText
    }

    Repeater {
        id: rows

        model: root.items.length

        ColumnLayout {
            id: row

            required property int index
            readonly property alias upButton: up
            readonly property alias downButton: down
            readonly property alias removeButton: remove
            readonly property var item: root.items[index] ?? { type: "" }
            readonly property var entry: root.entry(item.type)
            readonly property string title: root.ordered ? qsTr("%1. %2").arg(index + 1).arg(entry.label) : entry.label

            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing

            Kirigami.Separator {
                Layout.fillWidth: true
                Layout.bottomMargin: Kirigami.Units.smallSpacing
                visible: row.index > 0
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 0

                    Controls.Label {
                        Layout.fillWidth: true
                        text: row.title
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                    }

                    Hint {
                        visible: text.length > 0
                        text: AutomationCatalog.about(root.groups, row.item.type)
                        font: Fonts.small(Kirigami.Theme)
                    }
                }

                IconButton {
                    id: up

                    visible: root.ordered && root.items.length > 1
                    enabled: row.index > 0
                    text: qsTr("Move up")
                    icon.name: "go-up"
                    Accessible.name: row.title + ": " + text
                    onClicked: root.move(row.index, -1)
                }

                IconButton {
                    id: down

                    visible: root.ordered && root.items.length > 1
                    enabled: row.index < root.items.length - 1
                    text: qsTr("Move down")
                    icon.name: "go-down"
                    Accessible.name: row.title + ": " + text
                    onClicked: root.move(row.index, 1)
                }

                IconButton {
                    id: remove

                    text: qsTr("Delete")
                    icon.name: "edit-delete"
                    Accessible.name: row.title + ": " + text
                    onClicked: root.remove(row.index)
                }
            }

            Repeater {
                model: row.entry.fields.length

                AutomationField {
                    required property int index

                    Layout.fillWidth: true
                    field: row.entry.fields[index] ?? { id: "", label: "", input: "" }
                    value: row.item[field.id]
                    quickActions: root.quickActions
                    owner: row.title
                    runningApps: root.runningApps
                    pick: root.pick
                    chooseApp: root.chooseApp
                    lookAgain: root.lookAgain
                    looking: root.looking
                    onEdited: value => root.change(row.index, field.id, value)
                }
            }

            Controls.Label {
                Layout.fillWidth: true
                visible: text.length > 0
                text: [
                    row.entry.unavailable ?? "",
                    !row.entry.unavailable && AutomationLabels.choiceIsGone(row.entry, row.item)
                        ? qsTr("The saved choice is not available on this laptop.") : "",
                    ...root.notes.filter(note => note.place === row.index).map(note => note.text)
                ].filter(note => note.length > 0).join("\n")
                textFormat: Text.PlainText
                wrapMode: Text.Wrap
                color: Kirigami.Theme.neutralTextColor
                font: Fonts.small(Kirigami.Theme)
            }
        }
    }

    Controls.Button {
        id: addButton

        text: root.addText
        icon.name: "list-add"
        enabled: root.items.length < root.limit
        onClicked: root.pick(
            root.searchName,
            qsTr("Nothing found. Try another word."),
            AutomationCatalog.choices(root.groups, root.entries, root.quickActions),
            entry => root.add(entry)
        )
    }
}
