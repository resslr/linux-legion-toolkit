import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "Fonts.js" as Fonts
import "GpuLabels.js" as GpuLabels
import "Labels.js" as Labels

ScrollPage {
    id: root

    readonly property var gpu: backend.gpu
    readonly property var details: gpu.details
    readonly property var clocks: gpu.clocks
    readonly property var limits: gpu.limits
    readonly property bool overclockable: clocks.offsets !== undefined
    readonly property bool limitsKnown: limits.core !== undefined
    readonly property bool edited: overclockable && (core !== clocks.offsets.core || memory !== clocks.offsets.memory)
    readonly property bool nonzero: core !== 0 || memory !== 0
    readonly property bool inUse: clocks.in_use ?? false
    readonly property var actual: details.clocks?.offsets
    readonly property bool dropped: inUse && !edited && !gpu.clocksBusy && actual !== undefined
        && (actual.core !== clocks.offsets.core || actual.memory !== clocks.offsets.memory)
    property int core: 0
    property int memory: 0
    property var untouched: ({ core: 0, memory: 0 })

    unsaved: edited ? qsTr("the clock offsets") : ""

    function show() {
        untouched = gpu.clocks.offsets ?? { core: 0, memory: 0 }
        core = untouched.core
        memory = untouched.memory
    }

    function measured(value, unit) {
        return typeof value === "number" ? qsTr("%1 %2").arg(Math.round(value)).arg(unit) : "–"
    }

    Binding {
        target: root.gpu
        property: "active"
        value: root.active && root.backend.polling
    }

    Connections {
        target: root.gpu

        function onClocksApplied() {
            root.show()
        }

        function onClocksChanged() {
            if (root.core === root.untouched.core && root.memory === root.untouched.memory)
                root.show()
        }
    }

    notices: [
        PageNotice {
            message: root.overclockable ? root.gpu.clocksError : ""
        },
        PageNotice {
            type: Kirigami.MessageType.Warning
            message: GpuLabels.notice(root.gpu.notice)
            actions: DismissAction {
                onTriggered: root.gpu.dismissNotice()
            }
        }
    ]

    Kirigami.Heading {
        Layout.fillWidth: true
        text: GpuLabels.names.page
    }

    Notice {
        message: root.gpu.problem ? qsTr("The GPU's temperature, clocks and memory use could not be read. For details, run: llt-gpu status") : ""
    }

    Group {
        SettingRow {
            title: root.details.name ?? qsTr("NVIDIA GPU")
            icon: "monitor-symbolic"
            description: root.gpu.asleep
                ? qsTr("Switched off to save power. It wakes up when a program needs it.")
                : root.gpu.reasons.map(GpuLabels.reason).join(" ")

            Controls.Label {
                text: root.gpu.asleep ? qsTr("Asleep") : GpuLabels.names.active
                font.weight: Font.DemiBold
            }
        }

        Kirigami.Separator {
            Layout.fillWidth: true
        }

        GridLayout {
            Layout.fillWidth: true
            columns: root.steadyWidth < Kirigami.Units.gridUnit * 34 ? 3 : 6
            columnSpacing: Kirigami.Units.gridUnit
            rowSpacing: Kirigami.Units.largeSpacing

            Reading {
                label: qsTr("Temperature")
                value: root.measured(root.details.celsius, "°C")
                level: (root.details.celsius ?? 0) / 105
                warning: (root.details.celsius ?? 0) >= 95
            }

            Reading {
                label: qsTr("Load")
                value: typeof root.details.busy_percent === "number" ? root.details.busy_percent + "%" : "–"
                level: (root.details.busy_percent ?? 0) / 100
            }

            Reading {
                label: qsTr("Memory used")
                value: root.details.memory_used ? GpuLabels.memory(root.details.memory_used) : "–"
                level: root.details.memory_total ? root.details.memory_used / root.details.memory_total : 0
            }

            Reading {
                label: qsTr("Core clock")
                value: root.measured(root.details.core_mhz, "MHz")
            }

            Reading {
                label: qsTr("Memory clock")
                value: root.measured(root.details.memory_mhz, "MHz")
            }

            Reading {
                label: qsTr("Power")
                value: root.measured(root.details.watts, "W")
            }
        }

        Hint {
            text: qsTr("While the GPU is idle this is only measured every 30 seconds, so that it can fall asleep.")
            font: Fonts.small(Kirigami.Theme)
        }
    }

    SectionTitle {
        text: GpuLabels.names.programs
    }

    Group {
        Controls.Label {
            Layout.fillWidth: true
            visible: root.gpu.programs.length === 0
            text: qsTr("None of your programs has the NVIDIA GPU open.")
            wrapMode: Text.Wrap
        }

        Repeater {
            model: root.gpu.programs.length

            ColumnLayout {
                id: entry

                required property int index
                readonly property var program: root.gpu.programs[index] ?? { name: "", use: "", kept: "", memory: 0, closing: false }

                Layout.fillWidth: true
                spacing: Kirigami.Units.largeSpacing

                Kirigami.Separator {
                    Layout.fillWidth: true
                    visible: entry.index > 0
                }

                SettingRow {
                    title: entry.program.memory > 0
                        ? qsTr("%1 (%2)").arg(GpuLabels.title(entry.program)).arg(GpuLabels.memory(entry.program.memory))
                        : GpuLabels.title(entry.program)
                    description: [GpuLabels.use(entry.program), GpuLabels.kept(entry.program.kept)].join(" ").trim()
                    icon: entry.program.use === "busy" || entry.program.use === "compute" ? "media-playback-start" : "window"

                    Controls.Button {
                        visible: entry.program.kept === ""
                        enabled: !entry.program.closing
                        text: entry.program.closing ? qsTr("Closing…") : qsTr("Close…")
                        icon.name: "window-close"
                        Accessible.name: qsTr("Close %1").arg(entry.program.name)
                        onClicked: closeDialog.ask(entry.program)
                    }
                }
            }
        }
    }

    SectionTitle {
        text: GpuLabels.names.overclocking
        visible: root.overclockable
    }

    Notice {
        type: Kirigami.MessageType.Warning
        message: !root.overclockable
            ? ""
            : root.clocks.held_back
                ? qsTr("The offsets were not applied, because the laptop did not shut down normally the last time they were in use. Apply them again if you are sure they are stable.")
                : root.dropped
                    ? qsTr("The driver no longer uses these offsets. Apply them again to bring them back.")
                    : ""
    }

    Group {
        visible: root.overclockable

        Controls.Label {
            Layout.fillWidth: true
            text: qsTr("Raise the clocks in small steps and test each one with a game. Offsets that are too high freeze or crash the laptop. If that happens, the next start uses the normal clocks.")
            wrapMode: Text.Wrap
        }

        RowLayout {
            Layout.fillWidth: true
            visible: !root.limitsKnown
            spacing: Kirigami.Units.largeSpacing

            Controls.Label {
                Layout.fillWidth: true
                text: qsTr("The driver only tells the allowed range while the GPU is awake.")
                wrapMode: Text.Wrap
            }

            Controls.Button {
                text: qsTr("Wake it up")
                icon.name: "system-run"
                enabled: !root.gpu.reading
                onClicked: root.gpu.wakeAndRead()
            }
        }

        LimitRow {
            visible: root.limitsKnown && range.max > range.min
            enabled: !root.gpu.clocksBusy
            title: GpuLabels.names.core
            description: qsTr("Runs the GPU core faster or slower than Lenovo set it.")
            range: root.limits.core ?? { min: 0, max: 0, step: 1 }
            value: root.core
            unit: "MHz"
            standard: 0
            resetText: qsTr("Reset to 0 MHz")
            onEdited: value => root.core = value
        }

        LimitRow {
            visible: root.limitsKnown && range.max > range.min
            enabled: !root.gpu.clocksBusy
            title: GpuLabels.names.memory
            description: qsTr("Runs the graphics memory faster or slower.")
            range: root.limits.memory ?? { min: 0, max: 0, step: 1 }
            value: root.memory
            unit: "MHz"
            standard: 0
            resetText: qsTr("Reset to 0 MHz")
            onEdited: value => root.memory = value
        }

        Kirigami.Separator {
            Layout.fillWidth: true
        }

        SettingRow {
            title: qsTr("Apply after a restart")
            icon: "system-reboot"
            description: root.inUse || root.clocks.after_restart
                ? qsTr("Skipped if the laptop froze or lost power while the offsets were in use.")
                : qsTr("Available once offsets are applied.")

            StateSwitch {
                on: root.clocks.after_restart ?? false
                enabled: !root.gpu.clocksBusy && (root.inUse || checked)
                Accessible.name: qsTr("Apply after a restart")
                onSwitched: wanted => root.gpu.keepClocks(wanted)
            }
        }
    }

    footer: PageFooter {
        visible: root.overclockable && (root.edited || root.inUse || root.nonzero || root.gpu.clocksBusy)
        status: root.gpu.clocksBusy
            ? qsTr("Working…")
            : root.edited
                ? qsTr("Offsets not applied")
                : root.inUse ? qsTr("Offsets in use") : qsTr("Saved offsets, not in use")

        Controls.Button {
            text: qsTr("Reset to zero")
            icon.name: "edit-reset"
            visible: !root.edited && (root.inUse || root.nonzero)
            enabled: !root.gpu.clocksBusy
            onClicked: root.gpu.applyClocks(0, 0)
        }

        Controls.Button {
            text: qsTr("Discard")
            icon.name: "edit-undo"
            visible: root.edited
            enabled: !root.gpu.clocksBusy
            onClicked: root.show()
        }

        Controls.Button {
            text: root.inUse && !root.edited && !root.dropped ? qsTr("In use") : qsTr("Apply")
            icon.name: "dialog-ok-apply"
            highlighted: enabled
            enabled: !root.gpu.clocksBusy && root.limitsKnown && (root.edited || !root.inUse || root.dropped)
            onClicked: root.gpu.applyClocks(root.core, root.memory)
        }
    }

    Question {
        id: closeDialog

        property var program: ({ name: "", pid: 0, started: "" })

        function ask(chosen) {
            program = chosen
            open()
        }

        title: qsTr("Close %1?").arg(Labels.plain(program.name))
        subtitle: qsTr("It is asked to quit. Anything you have not saved in it may be lost.")
        action: qsTr("Close it")
        actionIcon: "window-close"
        onConfirmed: root.gpu.close(program.pid, program.started)
    }
}
