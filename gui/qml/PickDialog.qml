import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "Fonts.js" as Fonts
import "Search.js" as Search

Kirigami.Dialog {
    id: root

    property var entries: []
    property string searchName
    property string emptyText
    property var chosen: () => {}
    property var picked: null
    property bool settled: false
    readonly property alias searchText: search.text
    readonly property bool searching: search.text.trim().length > 0
    readonly property var found: Search.matching(entries, search.text)

    function ask(name, empty, choices, then) {
        searchName = name
        emptyText = empty
        entries = choices
        chosen = then
        picked = null
        settled = false
        search.clear()
        open()
        list.positionViewAtBeginning()
        search.forceActiveFocus()
        doubleClick.restart()
    }

    function pick(entry) {
        if (!entry || entry.blocked)
            return
        picked = entry
        close()
    }

    function move(index) {
        list.currentIndex = Math.max(0, Math.min(index, list.count - 1))
    }

    function enterList() {
        if (list.count === 0)
            return
        if (searching && !list.activeFocus)
            move(list.currentIndex + 1)
        list.forceActiveFocus(Qt.TabFocusReason)
    }

    parent: Controls.Overlay.overlay
    title: searchName
    preferredWidth: Kirigami.Units.gridUnit * 26
    preferredHeight: Kirigami.Units.gridUnit * 34
    maximumHeight: preferredHeight
    standardButtons: Kirigami.Dialog.Cancel
    closePolicy: settled ? Controls.Popup.CloseOnEscape | Controls.Popup.CloseOnReleaseOutside : Controls.Popup.CloseOnEscape
    onFoundChanged: list.currentIndex = 0
    onClosed: {
        const entry = picked
        picked = null
        if (entry)
            chosen(entry.value)
    }

    property Timer doubleClick: Timer {
        interval: Application.styleHints.mouseDoubleClickInterval
        onTriggered: root.settled = true
    }

    header: Kirigami.SearchField {
        id: search

        autoAccept: false
        placeholderText: root.searchName
        Accessible.name: root.searchName
        Keys.onDownPressed: root.enterList()
        onAccepted: {
            if (root.searching)
                root.pick(root.found[list.currentIndex])
        }
    }

    ListView {
        id: list

        implicitHeight: Kirigami.Units.gridUnit * 34
        clip: true
        model: root.found.length
        keyNavigationEnabled: true
        highlightMoveDuration: 0
        Keys.onUpPressed: event => {
            event.accepted = currentIndex === 0
            if (event.accepted)
                search.forceActiveFocus(Qt.BacktabFocusReason)
        }
        Keys.onPressed: event => {
            const page = Math.max(1, Math.floor(count * visibleArea.heightRatio) - 1)
            const target = {
                [Qt.Key_Home]: 0,
                [Qt.Key_End]: count - 1,
                [Qt.Key_PageUp]: currentIndex - page,
                [Qt.Key_PageDown]: currentIndex + page
            }[event.key]
            if (target !== undefined) {
                root.move(target)
                event.accepted = true
            } else if (/^[^\s\x00-\x1f\x7f]$/.test(event.text) && !(event.modifiers & (Qt.ControlModifier | Qt.AltModifier))) {
                search.forceActiveFocus()
                search.text += event.text
                event.accepted = true
            }
        }

        delegate: FocusScope {
            id: row

            required property int index
            readonly property var entry: root.found[index] ?? { name: "" }
            readonly property string group: entry.group ?? ""
            readonly property string about: entry.about ?? ""
            readonly property string blocked: entry.blocked ?? ""
            readonly property bool startsGroup: !root.searching && group.length > 0 && group !== root.found[index - 1]?.group

            width: ListView.view.width
            implicitHeight: column.implicitHeight

            ColumnLayout {
                id: column

                anchors.left: parent.left
                anchors.right: parent.right
                spacing: 0

                Kirigami.Heading {
                    Layout.fillWidth: true
                    Layout.margins: Kirigami.Units.largeSpacing
                    Layout.topMargin: row.index > 0 ? Kirigami.Units.gridUnit : Kirigami.Units.largeSpacing
                    Layout.bottomMargin: Kirigami.Units.smallSpacing
                    visible: row.startsGroup
                    level: 4
                    font.weight: Font.DemiBold
                    text: row.group
                    textFormat: Text.PlainText
                }

                Controls.ItemDelegate {
                    id: button

                    readonly property color textColor: highlighted ? Kirigami.Theme.highlightedTextColor : Kirigami.Theme.textColor

                    Layout.fillWidth: true
                    focus: true
                    highlighted: row.ListView.isCurrentItem && (root.searching || row.ListView.view.activeFocus)
                    Accessible.name: row.entry.name
                    Accessible.description: [row.about, row.blocked].filter(text => text.length > 0).join(" ")
                    Keys.onReturnPressed: root.pick(row.entry)
                    Keys.onEnterPressed: root.pick(row.entry)
                    onClicked: {
                        if (root.settled)
                            root.pick(row.entry)
                    }

                    contentItem: RowLayout {
                        spacing: Kirigami.Units.largeSpacing

                        Kirigami.Icon {
                            Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
                            Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
                            Layout.alignment: Qt.AlignTop
                            visible: valid
                            source: row.entry.icon ?? ""
                            color: button.textColor
                            opacity: row.blocked && !button.highlighted ? 0.5 : 1
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 0

                            Controls.Label {
                                Layout.fillWidth: true
                                text: row.entry.name
                                textFormat: Text.PlainText
                                wrapMode: Text.Wrap
                                color: button.textColor
                                opacity: row.blocked && !button.highlighted ? 0.6 : 1
                            }

                            Hint {
                                visible: text.length > 0
                                text: row.about
                                font: Fonts.small(Kirigami.Theme)
                                color: button.textColor
                                opacity: button.highlighted ? 0.9 : row.blocked ? 0.6 : 0.75
                            }

                            Controls.Label {
                                Layout.fillWidth: true
                                visible: text.length > 0
                                text: row.blocked
                                textFormat: Text.PlainText
                                wrapMode: Text.Wrap
                                color: button.highlighted ? button.textColor : Kirigami.Theme.neutralTextColor
                                font: Fonts.small(Kirigami.Theme)
                            }
                        }
                    }
                }
            }
        }

        Controls.Label {
            anchors.centerIn: parent
            width: parent.width - Kirigami.Units.gridUnit * 2
            visible: list.count === 0
            text: root.emptyText
            textFormat: Text.PlainText
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            opacity: 0.75
        }
    }
}
