.pragma library

const names = {
    page: qsTr("Discrete GPU"),
    active: qsTr("Active"),
    programs: qsTr("Processes"),
    overclocking: qsTr("Overclocking"),
    core: qsTr("Core Frequency Offset"),
    memory: qsTr("Memory Frequency Offset")
}

function list(names) {
    if (names.length < 2)
        return names[0] ?? ""
    if (names.length > 3)
        return qsTr("%1 and %2 more").arg(names.slice(0, 2).join(", ")).arg(names.length - 2)
    return qsTr("%1 and %2").arg(names.slice(0, -1).join(", ")).arg(names[names.length - 1])
}

function reason(entry) {
    const names = list(entry.names)
    switch (entry.kind) {
    case "always-on":
        return qsTr("The system is set to never let it sleep.")
    case "screen":
        return qsTr("It drives a screen (%1), so it can't sleep.").arg(names)
    case "used":
        return qsTr("Kept awake by %1.").arg(names)
    case "maybe":
        return qsTr("Possibly kept awake by %1.").arg(names)
    case "sound":
        return qsTr("Its HDMI sound output is in use.")
    case "settling":
        return qsTr("Nothing is using it. It goes to sleep after a few idle seconds.")
    default:
        return qsTr("Something this app can't see keeps it awake, for example a system service.")
    }
}

function title(program) {
    return program.kept === "self" ? qsTr("Linux Legion Toolkit (this app)") : program.name
}

function use(program) {
    switch (program.use) {
    case "busy":
        return qsTr("Using it now, which keeps it awake.")
    case "compute":
        return qsTr("Runs computations on it, which keeps it awake.")
    case "idle":
        return qsTr("Has it open, but lets it sleep.")
    default:
        return qsTr("Has it open and may keep it awake.")
    }
}

function kept(reason) {
    switch (reason) {
    case "desktop":
        return qsTr("Part of the desktop, so it can't be closed here.")
    case "outside":
        return qsTr("This app was started from it, so it can't be closed here.")
    case "system":
        return qsTr("Runs as another user, so it can't be closed here.")
    default:
        return ""
    }
}

function notice(entry) {
    switch (entry.kind) {
    case "still-running":
        return qsTr("%1 is still running. It may be asking you to save something.").arg(entry.name)
    case "kept":
        return qsTr("%1 was not closed, because it belongs to the desktop or the system.").arg(entry.name)
    case "failed":
        return qsTr("%1 was not closed. The system refused the request.").arg(entry.name)
    default:
        return ""
    }
}

function memory(bytes) {
    const megabytes = bytes / 1048576
    return megabytes < 1024 ? qsTr("%1 MB").arg(Math.round(megabytes)) : qsTr("%1 GB").arg((megabytes / 1024).toFixed(1))
}
