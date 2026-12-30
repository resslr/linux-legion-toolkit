import QtQuick
import QtQuick.Controls as Controls
import org.kde.kirigami as Kirigami
import "KeyNames.js" as KeyNames
import "KeyboardLayouts.js" as Layouts
import "Labels.js" as Labels

Item {
    id: root

    required property var lighting
    property var selection: []
    readonly property var layout: Layouts.layoutOf(lighting.layout, lighting.arrangement)
    readonly property real ratio: width / layout.width
    readonly property var caseLights: lighting.arrangement === "full-alternative"
        ? [] : (lighting.keys ?? []).filter(key => key >= 1001 && key <= 1018)
    readonly property var selected: new Set(selection)
    readonly property var lit: {
        const result = new Map()
        for (const effect of lighting.effects ?? []) {
            for (const key of effect.keys.length > 0 ? effect.keys : lighting.keys)
                result.set(key, effect)
        }
        return result
    }

    signal toggled(var keys)
    signal swept(var keys)

    implicitHeight: layout.height * ratio
    property int cursor: 0
    property int hovered: -1

    Accessible.role: Accessible.Grouping
    Accessible.name: qsTr("Keyboard, selected: %1").arg(Labels.zones(selection.length))

    function shownFrom(start) {
        for (let i = 0; i < zones.count; ++i) {
            const index = (start + i) % zones.count
            if (zones.itemAt(index)?.visible)
                return index
        }
        return 0
    }

    function move(from, dx, dy) {
        const middle = item => Qt.point(item.x + item.width / 2, item.y + item.height / 2)
        const start = middle(zones.itemAt(from))
        let best = -1
        let shortest = Infinity
        for (let i = 0; i < zones.count; ++i) {
            const zone = zones.itemAt(i)
            const end = middle(zone)
            const ahead = (end.x - start.x) * dx + (end.y - start.y) * dy
            const aside = Math.abs((end.x - start.x) * dy) + Math.abs((end.y - start.y) * dx)
            if (i === from || !zone.visible || ahead < 1 || aside > ahead * 2)
                continue
            const distance = ahead + aside * 2
            if (distance < shortest) {
                shortest = distance
                best = i
            }
        }
        if (best >= 0)
            zones.itemAt(best).forceActiveFocus(Qt.TabFocusReason)
    }

    function group(key) {
        return caseLights.includes(key) ? caseLights : [key]
    }

    function zoneAt(x, y) {
        for (let i = 0; i < zones.count; ++i) {
            const zone = zones.itemAt(i)
            if (zone.visible && zone.contains(mouse.mapToItem(zone, x, y)))
                return i
        }
        return -1
    }

    function keysWithin(area) {
        const found = new Set()
        for (let i = 0; i < zones.count; ++i) {
            const zone = zones.itemAt(i)
            if (zone.visible && zone.x < area.x + area.width && zone.x + zone.width > area.x
                    && zone.y < area.y + area.height && zone.y + zone.height > area.y)
                group(zone.key).forEach(key => found.add(key))
        }
        return [...found]
    }

    MouseArea {
        id: mouse

        property point start
        property bool sweeping: false
        readonly property rect area: Qt.rect(Math.min(start.x, mouseX), Math.min(start.y, mouseY),
                                             Math.abs(mouseX - start.x), Math.abs(mouseY - start.y))

        anchors.fill: parent
        preventStealing: true
        hoverEnabled: true
        onExited: root.hovered = -1
        onPressed: event => {
            start = Qt.point(event.x, event.y)
            sweeping = false
        }
        onPositionChanged: {
            root.hovered = root.zoneAt(mouseX, mouseY)
            if (!pressed)
                return
            if (area.width > Kirigami.Units.gridUnit / 2 || area.height > Kirigami.Units.gridUnit / 2)
                sweeping = true
        }
        onReleased: {
            const keys = root.keysWithin(area)
            if (sweeping)
                root.swept(keys)
            else if (keys.length > 0)
                root.toggled(keys)
            sweeping = false
        }
        onCanceled: sweeping = false
    }

    Repeater {
        id: zones

        model: root.layout.zones

        Rectangle {
            id: zone

            required property int index
            required property var modelData
            readonly property int key: modelData[0]
            readonly property var effect: root.lit.get(key)
            readonly property bool chosen: root.selected.has(key)

            visible: (root.lighting.keys ?? []).includes(key)
            activeFocusOnTab: root.shownFrom(root.cursor) === index
            Accessible.role: Accessible.CheckBox
            Accessible.name: KeyNames.keyName(key, root.lighting.layout, root.lighting.arrangement)
            Accessible.checkable: true
            Accessible.checked: chosen
            Accessible.focusable: true
            Accessible.onToggleAction: root.toggled(root.group(key))
            Accessible.onPressAction: root.toggled(root.group(key))
            Controls.ToolTip.text: Accessible.name
            Controls.ToolTip.visible: activeFocus || (root.hovered === index && !mouse.sweeping)
            Controls.ToolTip.delay: activeFocus ? 0 : Kirigami.Units.toolTipDelay
            Keys.onLeftPressed: root.move(index, -1, 0)
            Keys.onRightPressed: root.move(index, 1, 0)
            Keys.onUpPressed: root.move(index, 0, -1)
            Keys.onDownPressed: root.move(index, 0, 1)
            Keys.onSpacePressed: root.toggled(root.group(key))
            onActiveFocusChanged: {
                if (activeFocus)
                    root.cursor = index
            }
            x: modelData[1] * root.ratio
            y: modelData[2] * root.ratio
            width: modelData[3] * root.ratio
            height: modelData[4] * root.ratio
            radius: Kirigami.Units.cornerRadius / 2
            border.width: chosen ? 3 : 1
            border.color: chosen
                ? Kirigami.Theme.highlightColor
                : Kirigami.ColorUtils.linearInterpolation(Kirigami.Theme.backgroundColor, Kirigami.Theme.textColor, 0.3)
            color: {
                if (!effect)
                    return Kirigami.Theme.alternateBackgroundColor
                if (Labels.isRainbow(effect))
                    return Qt.hsva(modelData[1] / root.layout.width, 0.8, 0.9, 1)
                return effect.colors[0] ?? Kirigami.Theme.alternateBackgroundColor
            }

            Rectangle {
                anchors.fill: parent
                anchors.margins: -3
                visible: zone.activeFocus
                color: "transparent"
                radius: zone.radius + 3
                border.width: 2
                border.color: Kirigami.Theme.textColor
            }

            Rectangle {
                anchors.centerIn: parent
                width: Kirigami.Units.smallSpacing * 1.5
                height: width
                radius: width / 2
                visible: parent.chosen
                color: Kirigami.Theme.highlightColor
                border.width: 1
                border.color: Kirigami.Theme.highlightedTextColor
            }
        }
    }

    Rectangle {
        visible: mouse.pressed && mouse.sweeping
        x: mouse.area.x
        y: mouse.area.y
        width: mouse.area.width
        height: mouse.area.height
        color: Qt.alpha(Kirigami.Theme.highlightColor, 0.2)
        border.width: 1
        border.color: Kirigami.Theme.highlightColor
    }
}
