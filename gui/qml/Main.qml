import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

Controls.ApplicationWindow {
    id: root

    required property var backend
    property int currentPage: 0
    readonly property bool compact: width < Kirigami.Units.gridUnit * 42
    readonly property bool ready: backend.state === "ready"
    readonly property string unsaved: {
        const found = []
        for (let i = 0; i < loaders.count; ++i)
            found.push(loaders.itemAt(i)?.item?.unsaved ?? "")
        return found.filter(name => name.length > 0).join(", ")
    }
    readonly property var pages: [
        { title: qsTr("Dashboard"), icon: "speedometer", source: "DashboardPage.qml", needsService: true },
        { title: qsTr("Custom Mode"), icon: "configure", source: "CustomPage.qml", needsService: true },
        { title: qsTr("Discrete GPU"), icon: "monitor-symbolic", source: "GpuPage.qml", needsService: true },
        { title: qsTr("Lighting"), icon: "input-keyboard-symbolic", source: "KeyboardPage.qml", needsService: true },
        { title: qsTr("Battery"), icon: "battery-good", source: "BatteryPage.qml", needsService: true },
        { title: qsTr("Automation"), icon: "chronometer", source: "AutomationPage.qml", needsService: false },
        { title: qsTr("Macro"), icon: "input-dialpad", source: "MacroPage.qml", needsService: false },
        { title: qsTr("Settings"), icon: "emblem-system-symbolic", source: "SettingsPage.qml", needsService: false }
    ]
    readonly property var offered: pages.map((_, index) => index).filter(index => isOffered(pages[index].source))
    readonly property bool blocked: !ready && pages[currentPage].needsService

    function isOffered(source) {
        switch (source) {
        case "GpuPage.qml":
            return backend.gpu.present
        case "CustomPage.qml":
            return !ready || (backend.features["power-mode"]?.choices ?? []).some(choice => choice.value === "godmode")
        case "KeyboardPage.qml":
            return !ready || backend.lightingSupported
                || ["panel-logo-backlight", "ports-backlight", "white-keyboard-backlight"].some(id => backend.features[id] !== undefined)
        default:
            return true
        }
    }

    function step(from, direction) {
        const next = offered[offered.indexOf(from) + direction]
        if (next === undefined)
            return
        currentPage = next
        entries.itemAt(next).forceActiveFocus(Qt.TabFocusReason)
    }

    function askToQuit() {
        quitDialog.open()
    }

    onOfferedChanged: {
        if (!offered.includes(currentPage))
            currentPage = 0
    }

    onClosing: event => {
        if (unsaved.length > 0 && !backend.keepsRunning()) {
            event.accepted = false
            askToQuit()
        }
    }

    title: qsTr("Linux Legion Toolkit")
    width: Kirigami.Units.gridUnit * 50
    height: Kirigami.Units.gridUnit * 40
    minimumWidth: Kirigami.Units.gridUnit * 28
    minimumHeight: Kirigami.Units.gridUnit * 22
    visible: true
    color: Kirigami.Theme.backgroundColor

    Binding {
        target: root.backend
        property: "polling"
        value: root.visible && root.visibility !== Window.Minimized
    }

    Repeater {
        model: root.offered.length

        Item {
            required property int index

            Shortcut {
                sequence: "Ctrl+" + (index + 1)
                onActivated: root.currentPage = root.offered[index]
            }
        }
    }

    RowLayout {
        anchors.fill: parent
        spacing: 0

        Rectangle {
            Layout.fillHeight: true
            Layout.preferredWidth: root.compact ? Kirigami.Units.gridUnit * 3 : Kirigami.Units.gridUnit * 10
            Kirigami.Theme.inherit: false
            Kirigami.Theme.colorSet: Kirigami.Theme.Window
            color: Kirigami.Theme.alternateBackgroundColor

            ColumnLayout {
                anchors.fill: parent
                anchors.margins: Kirigami.Units.smallSpacing
                spacing: Kirigami.Units.smallSpacing

                Repeater {
                    id: entries

                    model: root.pages

                    Controls.ItemDelegate {
                        id: entry

                        required property int index
                        required property var modelData

                        visible: root.offered.includes(index)
                        focusPolicy: root.currentPage === index ? Qt.StrongFocus : Qt.ClickFocus
                        Keys.onUpPressed: root.step(index, -1)
                        Keys.onDownPressed: root.step(index, 1)
                        Layout.fillWidth: true
                        Layout.preferredHeight: Kirigami.Units.gridUnit * 2.25
                        display: root.compact ? Controls.AbstractButton.IconOnly : Controls.AbstractButton.TextBesideIcon
                        icon.name: modelData.icon
                        icon.width: Kirigami.Units.iconSizes.smallMedium
                        icon.height: Kirigami.Units.iconSizes.smallMedium
                        text: modelData.title
                        Controls.ToolTip.text: qsTr("%1 (Ctrl+%2)").arg(text).arg(root.offered.indexOf(index) + 1)
                        Controls.ToolTip.visible: hovered
                        Controls.ToolTip.delay: root.compact ? 0 : Kirigami.Units.toolTipDelay
                        highlighted: root.currentPage === index
                        Accessible.role: Accessible.PageTab
                        Accessible.name: text
                        Accessible.selected: highlighted
                        onClicked: root.currentPage = index

                        Rectangle {
                            anchors.fill: parent
                            visible: entry.visualFocus
                            color: "transparent"
                            radius: Kirigami.Units.cornerRadius
                            border.width: 2
                            border.color: Kirigami.Theme.textColor
                        }
                    }
                }

                Item {
                    Layout.fillHeight: true
                }
            }
        }

        Kirigami.Separator {
            Layout.fillHeight: true
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 0

            Notice {
                Layout.margins: visible ? Kirigami.Units.largeSpacing : 0
                message: root.backend.notice
                actions: DismissAction {
                    onTriggered: root.backend.dismissNotice()
                }
            }

            Notice {
                Layout.margins: visible ? Kirigami.Units.largeSpacing : 0
                message: root.backend.services.problem
                actions: DismissAction {
                    onTriggered: root.backend.services.dismiss()
                }
            }

            Notice {
                Layout.margins: visible ? Kirigami.Units.largeSpacing : 0
                type: Kirigami.MessageType.Warning
                message: root.ready && root.backend.services.isOutdated(root.backend.about.serviceVersion)
                    ? qsTr("The installed services are version %1, but this app is version %2.").arg(root.backend.about.serviceVersion).arg(root.backend.about.version)
                    : ""
                actions: Kirigami.Action {
                    text: qsTr("Install version %1").arg(root.backend.about.version)
                    icon.name: "run-install"
                    enabled: !root.backend.services.busy
                    onTriggered: root.backend.services.install()
                }
            }

            StackLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: !root.blocked
                currentIndex: root.currentPage

                Repeater {
                    id: loaders

                    model: root.pages

                    Loader {
                        id: page

                        required property int index
                        required property var modelData

                        Component.onCompleted: setSource(modelData.source, { backend: root.backend, active: false })
                        onLoaded: item.active = Qt.binding(() => root.currentPage === page.index && (root.ready || !page.modelData.needsService))
                    }
                }
            }

            Item {
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: root.blocked

                Controls.BusyIndicator {
                    anchors.centerIn: parent
                    running: visible
                    visible: root.backend.state === "loading"
                }

                ServiceHelp {
                    anchors.centerIn: parent
                    width: parent.width - Kirigami.Units.gridUnit * 4
                    visible: root.backend.state === "missing" || root.backend.state === "failed"
                    services: root.backend.state === "missing" ? root.backend.services : null
                    text: installs
                        ? qsTr("One step is left")
                        : root.backend.state === "missing"
                        ? qsTr("The toolkit service isn't running")
                        : qsTr("The toolkit service didn't answer")
                    explanation: installs
                        ? qsTr("The app needs small system services to change settings, run actions and play macros. They keep working while the app is closed. You need an administrator's password.")
                        : root.backend.state === "missing"
                        ? qsTr("Start it from a terminal with this command:")
                        : qsTr("This command shows what went wrong:")
                    command: root.backend.state === "missing" ? "sudo systemctl start lltd" : "journalctl -u lltd -e"
                    onCopied: text => root.backend.copy(text)
                    onRetried: root.backend.refresh()
                }
            }
        }
    }

    Question {
        id: quitDialog

        title: qsTr("Quit without saving?")
        subtitle: qsTr("Your changes to %1 will be lost.").arg(root.unsaved)
        action: qsTr("Quit")
        actionIcon: "application-exit"
        onConfirmed: root.backend.quit()
    }

    Connections {
        target: root.backend.session

        function onRestartQuestion() {
            restartDialog.open()
        }
    }

    Question {
        id: restartDialog

        title: qsTr("Restart the laptop?")
        subtitle: qsTr("This closes all apps. Save your work first.")
        action: qsTr("Restart")
        actionIcon: "system-reboot"
        onConfirmed: root.backend.session.restart()
    }
}
