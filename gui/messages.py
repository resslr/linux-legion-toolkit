from PySide6.QtCore import QCoreApplication

MISSING_SERVICE_ERRORS = {
    "org.freedesktop.DBus.Error.ServiceUnknown",
    "org.freedesktop.DBus.Error.NameHasNoOwner",
    "org.freedesktop.DBus.Error.Spawn.ServiceNotFound",
}
UNANSWERED_ERRORS = {
    "org.freedesktop.DBus.Error.Disconnected",
    "org.freedesktop.DBus.Error.NoReply",
    "org.freedesktop.DBus.Error.Timeout",
    "org.freedesktop.DBus.Error.TimedOut",
}
OUTDATED_SERVICE_ERRORS = {
    "org.freedesktop.DBus.Error.UnknownMethod",
    "org.freedesktop.DBus.Error.UnknownInterface",
    "org.freedesktop.DBus.Error.UnknownObject",
}


def explain(name, message):
    if name in MISSING_SERVICE_ERRORS:
        return QCoreApplication.translate(
            "Messages",
            "Nothing was changed, because the toolkit service isn't running. "
            "Start it with: sudo systemctl start lltd",
        )
    if name in UNANSWERED_ERRORS:
        return QCoreApplication.translate(
            "Messages",
            "The toolkit service didn't answer in time. Check here whether the change was made "
            "before you try again.",
        )
    if name in OUTDATED_SERVICE_ERRORS:
        return QCoreApplication.translate(
            "Messages",
            "Nothing was changed, because the toolkit service is older than this app. "
            "Install the current version again.",
        )
    return message or QCoreApplication.translate(
        "Messages", "The toolkit service reported a problem without a reason. Try again."
    )


def unreadable():
    return QCoreApplication.translate(
        "Messages",
        "The toolkit service sent an answer this app can't read. "
        "Install the current version again.",
    )


def restart_yourself():
    return QCoreApplication.translate("Messages", "Restart the laptop from your system menu.")
