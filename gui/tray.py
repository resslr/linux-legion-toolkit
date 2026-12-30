from PySide6.QtCore import QObject, QTimer, Signal, Slot
from PySide6.QtDBus import QDBusConnection, QDBusServiceWatcher
from PySide6.QtGui import QAction, QActionGroup, QGuiApplication, QIcon
from PySide6.QtWidgets import QMenu, QSystemTrayIcon

from identity import APP_NAME

HOST = "org.kde.StatusNotifierWatcher"
X11_TRAY_INTERVAL_MS = 5000
X11_TRAY_ATTEMPTS = 12


def plain(text):
    return text.replace("&", "&&")


class ChoiceMenu(QMenu):
    picked = Signal(str)

    def __init__(self, parent=None):
        super().__init__(parent)
        self._group = QActionGroup(self)
        self._group.setExclusionPolicy(QActionGroup.ExclusionPolicy.ExclusiveOptional)
        self._group.triggered.connect(self._triggered)
        self._shown = None
        self._current = ""

    def display(self, title, choices, current, reasons):
        self.setTitle(plain(title))
        self._current = current
        shown = [(value, text) for value, text, _blocked in choices], reasons
        if shown != self._shown:
            self._shown = shown
            self._rebuild(choices, reasons)
        for action, (_value, _text, blocked) in zip(self._group.actions(), choices):
            action.setEnabled(not blocked)
        self._check_current()

    def _rebuild(self, choices, reasons):
        for action in self.actions():
            self.removeAction(action)
            action.deleteLater()
        for value, text, _blocked in choices:
            action = QAction(plain(text), self, checkable=True)
            action.setData(value)
            self._group.addAction(action)
            self.addAction(action)
        if reasons:
            self.addSeparator()
        for reason in reasons:
            self.addAction(plain(reason)).setEnabled(False)

    def _check_current(self):
        for action in self._group.actions():
            action.setChecked(action.data() == self._current)

    def _triggered(self, action):
        value = action.data()
        self._check_current()
        if value != self._current:
            self.picked.emit(value)


class Tray(QObject):
    availability_changed = Signal(bool)
    problem = Signal(str)
    open_requested = Signal()
    toggle_requested = Signal()
    quit_requested = Signal()

    def __init__(self, backend, labels, icon, bus=None, parent=None):
        super().__init__(parent)
        self._backend = backend
        self._labels = labels
        self._icon_image = icon
        self._bus = bus or QDBusConnection.sessionBus()
        self._icon = None
        self._applying = False
        self._waiting = ""
        self._menu = QMenu()
        self._unavailable = self._menu.addAction("")
        self._unavailable.setEnabled(False)
        self._modes = self._add_choices(lambda value: backend.setFeature("power-mode", value))
        self._presets = self._add_choices(self._apply_preset)
        self._battery = self._add_choices(lambda value: backend.setFeature("battery", value))
        self._quick_actions = self._menu.addMenu("")
        self._quick_actions.triggered.connect(self._run_quick_action)
        self._menu.addSeparator()
        open_action = self._menu.addAction(self.tr("Open"))
        open_action.triggered.connect(lambda: self.open_requested.emit())
        quit_action = self._menu.addAction(QIcon.fromTheme("application-exit"), self.tr("Quit"))
        quit_action.triggered.connect(lambda: self.quit_requested.emit())
        self._menu.aboutToShow.connect(self.refresh)
        for changed in (
            backend.featuresChanged,
            backend.pendingChanged,
            backend.customMode.stateChanged,
            backend.stateChanged,
            backend.automation.changed,
        ):
            changed.connect(self.update)
        backend.customMode.busyChanged.connect(self._custom_finished)
        self._watcher = QDBusServiceWatcher(
            HOST, self._bus, QDBusServiceWatcher.WatchModeFlag.WatchForOwnerChange, self
        )
        self._watcher.serviceRegistered.connect(self._host_appeared)
        self._watcher.serviceUnregistered.connect(self._host_vanished)
        self._has_host = False
        self._x11_attempts = 0
        self._x11_search = QTimer(self, interval=X11_TRAY_INTERVAL_MS)
        self._x11_search.timeout.connect(self._look_for_x11_tray)
        self.update()

    def _add_choices(self, choose):
        choices = ChoiceMenu(self._menu)
        choices.picked.connect(choose)
        self._menu.addMenu(choices)
        return choices

    def start(self):
        registered = self._bus.interface().isServiceRegistered(HOST)
        if registered.isValid() and registered.value():
            self._host_appeared()
        elif QGuiApplication.platformName() == "xcb":
            self._x11_search.start()

    def is_available(self):
        return self._has_host and QSystemTrayIcon.isSystemTrayAvailable()

    @Slot()
    def _host_appeared(self):
        self._x11_search.stop()
        self._has_host = True
        self._attach()
        self.availability_changed.emit(self.is_available())

    @Slot()
    def _host_vanished(self):
        self._has_host = False
        self.availability_changed.emit(False)

    def _look_for_x11_tray(self):
        self._x11_attempts += 1
        if QSystemTrayIcon.isSystemTrayAvailable():
            self._host_appeared()
        elif self._x11_attempts == X11_TRAY_ATTEMPTS:
            self._x11_search.stop()

    def show_message(self, title, text):
        if self._icon is not None:
            self._icon.showMessage(title, text, self._icon_image)

    @Slot()
    def _attach(self):
        if self._icon is None:
            self._icon = QSystemTrayIcon(self._icon_image, self)
            self._icon.setContextMenu(self._menu)
            self._icon.activated.connect(self._activated)
        self._icon.hide()
        self._icon.show()
        self.update()

    def _activated(self, reason):
        if reason == QSystemTrayIcon.ActivationReason.Trigger:
            self.toggle_requested.emit()

    @Slot()
    def refresh(self):
        self._backend.refresh()
        self._backend.automation.load_rules()
        if self._has_custom_mode():
            self._backend.customMode.load()

    def _has_custom_mode(self):
        choices = self._backend.features.get("power-mode", {}).get("choices", [])
        return any(choice["value"] == "godmode" for choice in choices)

    def _apply_preset(self, name):
        if self._backend.customMode.busy:
            self._waiting = name
            return
        self._applying = True
        self._backend.customMode.apply(name)

    def _custom_finished(self):
        if self._backend.customMode.busy:
            return
        if self._applying:
            self._applying = False
            if self._backend.customMode.error:
                self.problem.emit(self._backend.customMode.error)
        if self._waiting:
            name, self._waiting = self._waiting, ""
            self._apply_preset(name)

    @Slot()
    def update(self):
        ready = self._backend.state == "ready"
        self._unavailable.setVisible(not ready)
        self._unavailable.setText(
            self.tr("Connecting to the toolkit service…")
            if self._backend.state == "loading"
            else self.tr("The toolkit service isn't available")
        )
        mode = self._show_feature(self._modes, "power-mode", ready)
        self._show_feature(self._battery, "battery", ready)
        self._show_presets(ready)
        self._show_quick_actions()
        if self._icon is not None:
            self._icon.setToolTip(f"{APP_NAME}: {mode}" if mode else APP_NAME)

    def _show_feature(self, menu, feature, ready):
        known = self._backend.features.get(feature)
        shown = ready and known is not None
        menu.menuAction().setVisible(shown)
        if not shown:
            return ""
        current = self._backend.pending.get(feature) or known["value"]
        name = self._labels.value(feature, current)
        menu.display(
            f"{self._labels.feature(feature)}: {name}",
            [
                (choice["value"], self._labels.value(feature, choice["value"]), choice["blocked"])
                for choice in self._labels.sorted(feature, known["choices"])
            ],
            current,
            self._labels.blocked_reasons(feature, known["choices"]),
        )
        return name

    def _show_quick_actions(self):
        automation = self._backend.automation
        names = [rule["name"] for rule in automation.quickActions]
        shown = automation.state == "ready" and bool(names)
        self._quick_actions.menuAction().setVisible(shown)
        self._quick_actions.setTitle(self.tr("Quick Actions"))
        if names == [action.data() for action in self._quick_actions.actions()]:
            return
        for action in self._quick_actions.actions():
            self._quick_actions.removeAction(action)
            action.deleteLater()
        for name in names:
            self._quick_actions.addAction(plain(name)).setData(name)

    def _run_quick_action(self, action):
        self._backend.automation.start(action.data(), True)

    def _show_presets(self, ready):
        custom = self._backend.customMode.state
        presets = [preset["name"] for preset in custom.get("presets", [])]
        shown = ready and bool(presets) and self._has_custom_mode()
        self._presets.menuAction().setVisible(shown)
        if not shown:
            return
        blocked = custom.get("blocked")
        active = custom["active"] if custom.get("on") else ""
        title = self.tr("Custom Mode preset")
        self._presets.display(
            f"{title}: {active}" if active else title,
            [(name, name, blocked) for name in presets],
            active,
            [blocked] if blocked else [],
        )
