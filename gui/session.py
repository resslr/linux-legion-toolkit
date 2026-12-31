import os

from PySide6.QtCore import Property, QObject, Signal, Slot
from PySide6.QtDBus import QDBusConnection

from calls import READ_TIMEOUT_MS, call, unwrapped

GNOME_SESSION = "org.gnome.SessionManager"
AUTOSTART_TARGET = (
    "org.freedesktop.systemd1",
    "/org/freedesktop/systemd1/unit/xdg_2ddesktop_2dautostart_2etarget",
    "org.freedesktop.DBus.Properties",
)
SESSIONS_WITH_AUTOSTART = (
    GNOME_SESSION,
    "org.kde.ksmserver",
    "org.xfce.SessionManager",
    "org.lxqt.session",
)


class Session(QObject):
    changed = Signal()

    def __init__(self, bus=None, parent=None):
        super().__init__(parent)
        self._bus = bus or QDBusConnection.sessionBus()
        self._has_tray = False
        self._starts_apps = any(map(self._is_running, SESSIONS_WITH_AUTOSTART))

    hasTray = Property(bool, lambda self: self._has_tray, notify=changed)
    startsApps = Property(bool, lambda self: self._starts_apps, notify=changed)
    isGnome = Property(
        bool,
        lambda self: "GNOME" in os.environ.get("XDG_CURRENT_DESKTOP", "").split(":"),
        constant=True,
    )

    def _is_running(self, name):
        if not self._bus.isConnected():
            return False
        answer = self._bus.interface().isServiceRegistered(name)
        return answer.isValid() and answer.value()

    @Slot(bool)
    def set_tray(self, available):
        if available != self._has_tray:
            self._has_tray = available
            self.changed.emit()

    @Slot()
    def refresh(self):
        if self._starts_apps:
            return

        def succeeded(arguments):
            if unwrapped(arguments[0]) == "active":
                self._starts_apps = True
                self.changed.emit()

        call(
            self,
            self._bus,
            AUTOSTART_TARGET,
            "Get",
            ["org.freedesktop.systemd1.Unit", "ActiveState"],
            READ_TIMEOUT_MS,
            succeeded,
            lambda _name, _message: None,
        )
