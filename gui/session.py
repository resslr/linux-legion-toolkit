import os

from PySide6.QtCore import Property, QObject, Signal, Slot
from PySide6.QtDBus import QDBusConnection

import messages
from calls import CHANGE_TIMEOUT_MS, READ_TIMEOUT_MS, call, unwrapped

GNOME_SESSION = "org.gnome.SessionManager"
RESTART_DIALOGS = (
    (GNOME_SESSION, (GNOME_SESSION, "/org/gnome/SessionManager", GNOME_SESSION), "Reboot"),
    (
        "org.kde.ksmserver",
        ("org.kde.LogoutPrompt", "/LogoutPrompt", "org.kde.LogoutPrompt"),
        "promptReboot",
    ),
)
LOGIN_MANAGER = (
    "org.freedesktop.login1",
    "/org/freedesktop/login1",
    "org.freedesktop.login1.Manager",
)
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
    restartQuestion = Signal()
    failed = Signal(str)

    def __init__(self, bus=None, system_bus=None, parent=None):
        super().__init__(parent)
        self._bus = bus or QDBusConnection.sessionBus()
        self._system_bus = system_bus or QDBusConnection.systemBus()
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

    @Slot()
    def askToRestart(self):
        for owner, target, method in RESTART_DIALOGS:
            if self._is_running(owner):
                self._show_dialog(target, method)
                return
        self.restartQuestion.emit()

    def _show_dialog(self, target, method):
        def refused(name, _message):
            if name in messages.MISSING_SERVICE_ERRORS | messages.OUTDATED_SERVICE_ERRORS:
                self.restartQuestion.emit()

        call(
            self,
            self._bus,
            target,
            method,
            [],
            CHANGE_TIMEOUT_MS,
            lambda _arguments: None,
            refused,
        )

    @Slot()
    def restart(self):
        call(
            self,
            self._system_bus,
            LOGIN_MANAGER,
            "Reboot",
            [True],
            CHANGE_TIMEOUT_MS,
            lambda _arguments: None,
            lambda _name, _message: self.failed.emit(messages.restart_yourself()),
        )
