import html
import time

from PySide6.QtCore import SLOT, QObject, QProcess, QStandardPaths, Slot
from PySide6.QtDBus import QDBusConnection
from PySide6.QtGui import QIcon

from identity import APP_ID, APP_NAME, INTERFACE, OBJECT_PATH

COMMAND = "notify-send"
OWN_CHANGE_SECONDS = 30
UPOWER = "org.freedesktop.UPower"
GNOME_SHELL = "org.gnome.Shell"


def desktop_icon(name):
    own_theme = QIcon.themeName()
    QIcon.setThemeName("")
    known = QIcon.hasThemeIcon(name)
    QIcon.setThemeName(own_theme)
    return name if known else APP_ID


def sender_hints(bus=None):
    bus = bus or QDBusConnection.sessionBus()
    if bus.isConnected() and bus.interface().isServiceRegistered(GNOME_SHELL).value():
        return []
    return [f"--hint=string:desktop-entry:{APP_ID}"]


class Popup(QObject):
    def __init__(self, icon, fallback, parent=None):
        super().__init__(parent)
        self._icon = desktop_icon(icon)
        self._fallback = fallback
        self._shown_id = ""
        self._following = None
        self._process = QProcess(self)
        self._process.finished.connect(self._sent)

    def show(self, title, text=""):
        program = QStandardPaths.findExecutable(COMMAND)
        if not program:
            self._fallback(title, text)
        elif self._process.state() != QProcess.ProcessState.NotRunning:
            self._following = (title, text)
        else:
            self._process.start(program, self._arguments(title, text))

    def _arguments(self, title, text):
        replace = [f"--replace-id={self._shown_id}"] if self._shown_id else []
        return [
            f"--app-name={APP_NAME}",
            f"--icon={self._icon}",
            *sender_hints(),
            "--transient",
            "--print-id",
            *replace,
            "--",
            title,
            html.escape(text, quote=False),
        ]

    def _sent(self, _code, _status):
        shown_id = bytes(self._process.readAllStandardOutput().data()).decode().strip()
        self._shown_id = shown_id if shown_id.isdigit() else ""
        if self._following:
            following, self._following = self._following, None
            self.show(*following)


class Notifier(QObject):
    def __init__(self, backend, labels, window_is_open, fallback, parent=None):
        super().__init__(parent)
        self._backend = backend
        self._settings = backend.settings
        self._labels = labels
        self._window_is_open = window_is_open
        self._own_mode = ""
        self._own_until = 0
        self._on_battery = None
        self._power_mode = Popup("speedometer", fallback, self)
        self._charger = Popup("battery-full-charging", fallback, self)
        self._problem = Popup("dialog-error", fallback, self)
        backend.powerModeRequested.connect(self._expect)
        backend.noticeChanged.connect(self._show_notice)
        backend.customMode.errorChanged.connect(self._forget_failed)

    def listen(self, service_bus, system_bus=None):
        system_bus = system_bus or QDBusConnection.systemBus()
        service_bus.connect(
            APP_ID,
            OBJECT_PATH,
            INTERFACE,
            "PowerModeChanged",
            self,
            SLOT("power_mode_changed(QString)"),
        )
        service_bus.connect(
            APP_ID,
            OBJECT_PATH,
            INTERFACE,
            "LowWattageChargerConnected",
            self,
            SLOT("low_wattage_charger_connected()"),
        )
        system_bus.connect(
            UPOWER,
            "/org/freedesktop/UPower",
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            self,
            SLOT("upower_changed(QString,QVariantMap,QStringList)"),
        )

    @Slot(str)
    def power_mode_changed(self, mode):
        own = mode == self._own_mode and time.monotonic() < self._own_until
        self._own_mode = ""
        self._backend.refresh()
        if self._settings.get("notify-power-mode") and not own:
            name = self._labels.value("power-mode", mode)
            self._power_mode.show(f"{self._labels.feature('power-mode')}: {name}")

    @Slot(str, "QVariantMap", "QStringList")
    def upower_changed(self, _interface, changed, _outdated):
        on_battery = changed.get("OnBattery")
        if not isinstance(on_battery, bool) or on_battery == self._on_battery:
            return
        self._on_battery = on_battery
        self._backend.refresh()
        if self._settings.get("notify-charger"):
            self._charger.show(
                self.tr("AC adapter disconnected")
                if on_battery
                else self.tr("AC adapter connected")
            )

    @Slot()
    def low_wattage_charger_connected(self):
        self._backend.refresh()
        if self._settings.get("notify-weak-charger"):
            self._charger.show(
                self.tr("AC adapter connected (Low wattage)"),
                self.tr("It is too weak for full performance."),
            )

    def show_problem(self, text):
        self._problem.show(APP_NAME, text)

    @Slot(str)
    def show_problem_when_closed(self, text):
        if not self._window_is_open():
            self.show_problem(text)

    def _expect(self, mode):
        self._own_mode = mode if self._window_is_open() else ""
        self._own_until = time.monotonic() + OWN_CHANGE_SECONDS

    def _forget_failed(self):
        if self._backend.customMode.error:
            self._own_mode = ""

    def _show_notice(self):
        notice = self._backend.notice
        if not notice:
            return
        self._own_mode = ""
        if self._window_is_open():
            return
        self.show_problem(notice)
