import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

ScrollPage {
    id: root

    readonly property var settings: backend.settings
    readonly property var autostart: backend.autostart
    readonly property var about: backend.about
    readonly property var session: backend.session
    readonly property var services: backend.services

    function autorunText() {
        if (!autostart.available)
            return qsTr("Needs the installed app. This copy runs from a folder.")
        const what = session.hasTray
            ? qsTr("Start in the system tray when you log in. Closing the window then keeps the app running there.")
            : qsTr("Start without a window when you log in, so you get notifications. Closing the window then keeps the app running. To quit it, turn this off first.")
        return session.startsApps ? what : what + " " + qsTr("If that does not happen, add this command to the startup file of your desktop:") + " " + autostart.command
    }

    function minimizeText() {
        if (session.hasTray)
            return qsTr("Closing the window keeps the app running in the system tray. Quit from the menu of its icon.")
        const why = qsTr("Needs a system tray, and this desktop shows none.")
        return session.isGnome ? why + " " + qsTr("The GNOME extension AppIndicator Support adds one.") : why
    }

    component SettingSwitch: StateSwitch {
        required property string setting
        required property string title

        on: root.settings.values[setting]
        Accessible.name: title
        onSwitched: wanted => root.settings.set(setting, wanted)
    }

    component Fact: Controls.Label {
        textFormat: Text.PlainText
        opacity: 0.75
    }

    component Divider: Kirigami.Separator {
        Layout.fillWidth: true
    }

    onActiveChanged: {
        if (active) {
            autostart.refresh()
            about.refresh()
            session.refresh()
        }
    }

    notices: [
        PageNotice {
            message: root.settings.problem
        },
        PageNotice {
            message: root.autostart.problem
        }
    ]

    Kirigami.Heading {
        text: qsTr("Settings")
    }

    Kirigami.Heading {
        level: 2
        text: qsTr("App behavior")
    }

    Group {
        SettingRow {
            icon: "system-run"
            title: qsTr("Autorun")
            description: root.autorunText()

            StateSwitch {
                on: root.autostart.enabled
                enabled: root.autostart.available
                Accessible.name: qsTr("Autorun")
                onSwitched: wanted => root.autostart.set(wanted)
            }
        }

        Divider {}

        SettingRow {
            icon: "window"
            title: qsTr("Minimize on Close")
            description: root.minimizeText()

            SettingSwitch {
                setting: "keep-in-tray"
                enabled: root.session.hasTray
                title: qsTr("Minimize on Close")
            }
        }
    }

    SectionTitle {
        text: qsTr("Notifications")
    }

    Group {
        SettingRow {
            icon: "speedometer"
            title: qsTr("Power Mode")
            description: qsTr("When it changes outside this window, for example with Fn+Q.")

            SettingSwitch {
                setting: "notify-power-mode"
                title: qsTr("Power Mode notifications")
            }
        }

        Divider {}

        SettingRow {
            icon: "battery-full-charging"
            title: qsTr("AC Adapter")
            description: qsTr("When it is connected or removed.")

            SettingSwitch {
                setting: "notify-charger"
                title: qsTr("AC Adapter notifications")
            }
        }

        Divider {}

        SettingRow {
            icon: "battery-low"
            title: qsTr("Low wattage charger")
            description: qsTr("When a connected charger is too weak for full performance.")

            SettingSwitch {
                setting: "notify-weak-charger"
                title: qsTr("Low wattage charger notifications")
            }
        }
    }

    SectionTitle {
        text: qsTr("About")
    }

    Group {
        SettingRow {
            icon: root.about.logo
            title: qsTr("Linux Legion Toolkit")
            description: qsTr("Based on Lenovo Legion Toolkit for Windows.")
        }

        Divider {}

        SettingRow {
            title: qsTr("Version")

            Fact {
                text: root.about.version
            }
        }

        Divider {}

        SettingRow {
            title: qsTr("Service version")

            Fact {
                text: root.about.serviceVersion || qsTr("Unknown")
            }
        }

        Divider {
            visible: servicesRow.visible
        }

        SettingRow {
            id: servicesRow

            readonly property bool custom: root.backend.features["power-mode"]?.value === "godmode"

            visible: root.services.bundled && root.about.serviceVersion.length > 0
            title: qsTr("System services")
            description: custom
                ? qsTr("To remove them, first choose a power mode other than Custom, so the laptop gets Lenovo's fan curve back.")
                : qsTr("Remove them before you delete the app. Your presets and actions are kept.")

            Controls.Button {
                text: qsTr("Remove")
                icon.name: "edit-delete"
                enabled: !servicesRow.custom && !root.services.busy
                Accessible.name: qsTr("Remove the system services")
                onClicked: removeDialog.open()
            }
        }

        Divider {}

        SettingRow {
            title: qsTr("License")

            Fact {
                text: "GPL-3.0"
            }
        }

        Divider {}

        SettingRow {
            title: qsTr("Report this laptop")
            description: qsTr("Tell what works on your model, so that it can be supported better. You see the report before you share it.")

            Controls.Button {
                text: qsTr("Create report")
                icon.name: "document-edit"
                enabled: root.backend.state === "ready"
                onClicked: reportDialog.show()
            }
        }
    }

    ReportDialog {
        id: reportDialog

        backend: root.backend
    }

    Question {
        id: removeDialog

        title: qsTr("Remove the system services?")
        subtitle: qsTr("Settings can't be changed, and actions and macros stop, until you install the services again.")
        action: qsTr("Remove")
        actionIcon: "edit-delete"
        onConfirmed: root.services.remove()
    }
}
