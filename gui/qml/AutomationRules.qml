import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "AutomationLabels.js" as AutomationLabels

ColumnLayout {
    id: root

    required property var automation
    required property var entries
    required property string title
    required property string about
    required property string addName
    required property string emptyText
    property bool automatic: false

    signal added()
    signal edited(string name)
    signal removing(int index)

    function focusNear(index) {
        const row = list.itemAt(Math.min(index, entries.length - 1))
        const target = row?.editButton ?? addButton
        target.forceActiveFocus(Qt.TabFocusReason)
    }

    function focusRule(name) {
        const row = list.itemAt(entries.findIndex(rule => rule.name === name))
        row?.editButton.forceActiveFocus(Qt.TabFocusReason)
        return row !== null
    }

    Layout.fillWidth: true
    Layout.topMargin: Kirigami.Units.gridUnit
    spacing: Kirigami.Units.largeSpacing

    RowLayout {
        Layout.fillWidth: true
        spacing: Kirigami.Units.largeSpacing

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 0

            Kirigami.Heading {
                Layout.fillWidth: true
                level: 2
                text: root.title
            }

            Hint {
                text: root.about
            }
        }

        Controls.Button {
            id: addButton

            text: AutomationLabels.names.add
            icon.name: "list-add"
            Accessible.name: root.addName
            onClicked: root.added()
        }
    }

    Group {
        opacity: root.automatic && !root.automation.enabled ? 0.6 : 1

        Hint {
            visible: root.entries.length === 0
            text: root.emptyText
        }

        Repeater {
            id: list

            model: root.entries.length

            ColumnLayout {
                id: row

                required property int index
                readonly property alias editButton: edit
                readonly property var rule: root.entries[index] ?? { name: "", enabled: true, when: "", does: "", running: false, warnings: [] }

                Layout.fillWidth: true
                spacing: Kirigami.Units.largeSpacing

                Kirigami.Separator {
                    Layout.fillWidth: true
                    visible: row.index > 0
                }

                SettingRow {
                    title: row.rule.name
                    icon: root.automatic ? "chronometer" : "media-playback-start"
                    description: [row.rule.when, row.rule.does].filter(text => text.length > 0).join("\n")

                    RowLayout {
                        spacing: Kirigami.Units.smallSpacing

                        Controls.Button {
                            visible: !root.automatic || row.rule.running
                            text: row.rule.running ? qsTr("Stop") : qsTr("Run")
                            icon.name: row.rule.running ? "media-playback-stop" : "media-playback-start"
                            Accessible.name: text + " " + row.rule.name
                            onClicked: row.rule.running ? root.automation.stop(row.rule.name) : root.automation.run(row.rule.name)
                        }

                        StateSwitch {
                            visible: root.automatic
                            on: row.rule.enabled
                            enabled: !root.automation.busy
                            Accessible.name: row.rule.name
                            Accessible.description: row.rule.when
                            onSwitched: wanted => root.automation.setRuleEnabled(row.rule.name, wanted)
                        }

                        IconButton {
                            id: edit

                            text: qsTr("Edit")
                            icon.name: "document-edit"
                            enabled: !root.automation.busy
                            Accessible.name: text + " " + row.rule.name
                            onClicked: root.edited(row.rule.name)
                        }

                        IconButton {
                            id: more

                            text: qsTr("More actions")
                            icon.name: "overflow-menu"
                            enabled: !root.automation.busy
                            Accessible.name: row.rule.name + ": " + text
                            Accessible.role: Accessible.ButtonMenu
                            Controls.ToolTip.visible: (hovered || visualFocus) && !menu.visible
                            onClicked: menu.popup(more, 0, more.height)

                            Controls.Menu {
                                id: menu

                                Controls.MenuItem {
                                    text: AutomationLabels.names.runNow
                                    icon.name: "media-playback-start"
                                    onTriggered: root.automation.run(row.rule.name)
                                }

                                Controls.MenuItem {
                                    text: qsTr("Move up")
                                    icon.name: "go-up"
                                    enabled: row.index > 0
                                    onTriggered: root.automation.move(row.rule.name, -1)
                                }

                                Controls.MenuItem {
                                    text: qsTr("Move down")
                                    icon.name: "go-down"
                                    enabled: row.index < root.entries.length - 1
                                    onTriggered: root.automation.move(row.rule.name, 1)
                                }

                                Controls.MenuItem {
                                    text: qsTr("Delete")
                                    icon.name: "edit-delete"
                                    onTriggered: {
                                        root.removing(row.index)
                                        root.automation.remove(row.rule.name)
                                    }
                                }
                            }
                        }
                    }
                }

                Notice {
                    type: Kirigami.MessageType.Warning
                    message: row.rule.warnings.join(" ")
                }
            }
        }
    }
}
