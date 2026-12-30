import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

Controls.Page {
    id: root

    required property var backend
    required property bool active
    default property alias content: column.data
    property alias notices: top.data
    property string unsaved
    property real maximumWidth: Kirigami.Units.gridUnit * 44
    readonly property real scrollY: view.contentItem.contentY
    readonly property real steadyWidth: width - view.Controls.ScrollBar.vertical.implicitWidth

    function scrollTo(y) {
        const flickable = view.contentItem
        flickable.contentY = Math.max(0, Math.min(y, flickable.contentHeight - flickable.height))
    }

    function reveal(item) {
        const flickable = view.contentItem
        const start = item.mapToItem(flickable.contentItem, 0, 0).y - Kirigami.Units.gridUnit
        const end = start + item.height + Kirigami.Units.gridUnit * 2
        if (start < flickable.contentY || end - start > flickable.height)
            scrollTo(start)
        else if (end > flickable.contentY + flickable.height)
            scrollTo(end - flickable.height)
    }

    function revealFocus() {
        const item = root.Window.activeFocusItem
        if (!active || !item)
            return
        for (let parent = item; parent; parent = parent.parent) {
            if (parent === column) {
                reveal(item)
                return
            }
        }
    }

    property QtObject settled: Timer {
        property var action: null

        function then(next) {
            action = next
            restart()
        }

        interval: 50
        onTriggered: action()
    }

    padding: 0
    background: null

    Connections {
        target: root.Window.window

        function onActiveFocusItemChanged() {
            Qt.callLater(root.revealFocus)
        }
    }

    header: ColumnLayout {
        id: top

        spacing: 0
    }

    Controls.ScrollView {
        id: view

        anchors.fill: parent
        contentWidth: root.steadyWidth
        Controls.ScrollBar.horizontal.policy: Controls.ScrollBar.AlwaysOff

        Item {
            width: root.steadyWidth
            implicitHeight: column.implicitHeight + Kirigami.Units.gridUnit * 2

            ColumnLayout {
                id: column

                anchors.top: parent.top
                anchors.topMargin: Kirigami.Units.gridUnit
                anchors.horizontalCenter: parent.horizontalCenter
                width: Math.min(parent.width - Kirigami.Units.gridUnit * 2, root.maximumWidth)
                spacing: Kirigami.Units.largeSpacing
            }

            MouseArea {
                anchors.fill: parent
                acceptedButtons: Qt.NoButton
                onWheel: wheel => {
                    if (wheel.pixelDelta.y !== 0)
                        root.scrollTo(view.contentItem.contentY - wheel.pixelDelta.y)
                    else if (wheel.angleDelta.y > 0)
                        wheelHandler.scrollUp()
                    else if (wheel.angleDelta.y < 0)
                        wheelHandler.scrollDown()
                }
            }
        }
    }

    Kirigami.WheelHandler {
        id: wheelHandler

        target: view.contentItem
        filterMouseEvents: false
    }
}
