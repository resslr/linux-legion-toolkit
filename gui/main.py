import argparse
import json
import os
import signal
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import requirements

if __name__ == "__main__":
    requirements.require()

from PySide6.QtCore import Property, QObject, QTimer, QUrl, Signal, Slot
from PySide6.QtDBus import QDBusConnection
from PySide6.QtGui import QGuiApplication, QIcon
from PySide6.QtQml import QQmlApplicationEngine
from PySide6.QtQuickControls2 import QQuickStyle
from PySide6.QtWidgets import QApplication

import gpu
import messages
from about import About
from appearance import Appearance
from automation import Automation
from autostart import Autostart
from calls import CHANGE_TIMEOUT_MS, READ_TIMEOUT_MS, call
from custom_mode import CustomMode
from driver import Driver
from identity import APP_ID, APP_NAME, INTERFACE, OBJECT_PATH
from instance import Instance
from keyboard import Keyboard
from labels import Labels
from macros import Macros
from notifications import Notifier
from report import Report
from services import Services
from session import Session
from settings import Settings
from tray import Tray
from values import Values, value
from window import MainWindow

FOLDER = Path(__file__).resolve().parent
ICON_THEME = "breeze"
POLL_INTERVAL_MS = 2000
SERVICE = (APP_ID, OBJECT_PATH, INTERFACE)
AFTER_RESTART = ("hybrid-mode",)


class Backend(Values):
    machineChanged = Signal()
    featuresChanged = Signal()
    limitsChanged = Signal()
    fansChanged = Signal()
    temperaturesChanged = Signal()
    batteryChanged = Signal()
    problemsChanged = Signal()
    pendingChanged = Signal()
    stateChanged = Signal()
    noticeChanged = Signal()
    pollingChanged = Signal()
    powerModeRequested = Signal(str)
    lightingSupportedChanged = Signal()
    quitRequested = Signal()

    def __init__(self, bus, desktop=None, parent=None):
        super().__init__(
            {
                "machine": {},
                "features": {},
                "limits": [],
                "fans": [],
                "temperatures": [],
                "battery": {},
                "problems": [],
                "lightingSupported": True,
                "pending": {},
                "state": "loading",
                "notice": "",
            },
            parent,
        )
        self._bus = bus
        self._desktop = desktop or QDBusConnection.sessionBus()
        self._refreshing = False
        self._changes_finished = 0
        self.keeps_running = lambda: True
        self._timer = QTimer(self, interval=POLL_INTERVAL_MS)
        self._timer.timeout.connect(self.refresh)
        self._gpu = gpu.Gpu(self._call, parent=self)
        self._keyboard = Keyboard(self._call, self)
        self._custom_mode = CustomMode(self._call, self)
        self._custom_mode.requested.connect(lambda: self.powerModeRequested.emit("godmode"))
        self._custom_mode.changeFinished.connect(self._change_finished)
        self._settings = Settings(parent=self)
        self._autostart = Autostart(parent=self)
        self._automation = Automation(self._desktop, parent=self)
        self._macros = Macros(self._desktop, parent=self)
        self._about = About(bus, self)
        self._report = Report(self._about, self)
        self._driver = Driver(self._settings, parent=self)
        self._services = Services(parent=self)
        self._services.finished.connect(self._services_changed)
        self._session = Session(self._desktop, parent=self)
        self._session.failed.connect(lambda text: self._set("notice", text))

    machine = value("QVariant", "machine", machineChanged)
    features = value("QVariant", "features", featuresChanged)
    limits = value("QVariant", "limits", limitsChanged)
    fans = value("QVariant", "fans", fansChanged)
    temperatures = value("QVariant", "temperatures", temperaturesChanged)
    battery = value("QVariant", "battery", batteryChanged)
    problems = value("QVariant", "problems", problemsChanged)
    lightingSupported = value(bool, "lightingSupported", lightingSupportedChanged)
    pending = value("QVariant", "pending", pendingChanged)
    state = value(str, "state", stateChanged)
    notice = value(str, "notice", noticeChanged)

    gpu = Property(QObject, lambda self: self._gpu, constant=True)
    keyboard = Property(QObject, lambda self: self._keyboard, constant=True)
    customMode = Property(QObject, lambda self: self._custom_mode, constant=True)
    settings = Property(QObject, lambda self: self._settings, constant=True)
    autostart = Property(QObject, lambda self: self._autostart, constant=True)
    about = Property(QObject, lambda self: self._about, constant=True)
    report = Property(QObject, lambda self: self._report, constant=True)
    automation = Property(QObject, lambda self: self._automation, constant=True)
    macros = Property(QObject, lambda self: self._macros, constant=True)
    driver = Property(QObject, lambda self: self._driver, constant=True)
    session = Property(QObject, lambda self: self._session, constant=True)
    services = Property(QObject, lambda self: self._services, constant=True)

    def _is_polling(self):
        return self._timer.isActive()

    def _set_polling(self, polling):
        if polling == self._timer.isActive():
            return
        if polling:
            self._timer.start()
            self.refresh()
        else:
            self._timer.stop()
        self.pollingChanged.emit()

    polling = Property(bool, _is_polling, _set_polling, notify=pollingChanged)

    def _call(self, method, arguments, timeout, on_success, on_error):
        call(self, self._bus, SERVICE, method, arguments, timeout, on_success, on_error)

    @Slot()
    def refresh(self):
        if self._refreshing:
            return
        self._refreshing = True
        started_after = self._changes_finished

        def succeeded(arguments):
            self._refreshing = False
            if started_after != self._changes_finished:
                self.refresh()
                return
            try:
                self._show_status(json.loads(arguments[0]))
            except (IndexError, KeyError, TypeError, ValueError):
                self._set("state", "failed")

        def failed(name, _message):
            self._refreshing = False
            self._set("state", "missing" if name in messages.MISSING_SERVICE_ERRORS else "failed")

        self._call("GetStatus", [], READ_TIMEOUT_MS, succeeded, failed)

    def _show_status(self, status):
        self._set("machine", status["machine"])
        before = self._get("features").get("power-mode", {}).get("value")
        features = {feature["id"]: feature for feature in status["features"]}
        self._set("features", features)
        self._set("lightingSupported", status.get("lighting", True))
        if self._custom_mode.state and before != features.get("power-mode", {}).get("value"):
            self._custom_mode.reload()
        self._set("battery", status["battery"] or {})
        for name in ("limits", "fans", "temperatures", "problems"):
            self._set(name, status[name])
        self._driver.show(status.get("driver") or "")
        self._report.follow(status)
        if self._get("state") != "ready":
            self._about.refresh()
        self._set("state", "ready")

    def _services_changed(self):
        self._about.refresh()
        self._automation.load()
        self._macros.load()
        self._change_finished()

    def _change_finished(self):
        self._changes_finished += 1
        self.refresh()

    @Slot(str, str)
    def setFeature(self, feature, value):
        if feature in self._get("pending"):
            return
        self._set("pending", {**self._get("pending"), feature: value})
        self._set("notice", "")
        if feature == "power-mode":
            self.powerModeRequested.emit(value)

        def finished():
            self._set(
                "pending",
                {name: v for name, v in self._get("pending").items() if name != feature},
            )
            self._change_finished()

        def succeeded(_arguments):
            features = self._get("features")
            if feature in features:
                key = "requested" if feature in AFTER_RESTART else "value"
                changed = {**features[feature], key: value}
                self._set("features", {**features, feature: changed})
            finished()

        def failed(name, message):
            self._set("notice", messages.explain(name, message))
            finished()

        self._call("SetFeature", [feature, value], CHANGE_TIMEOUT_MS, succeeded, failed)

    @Slot(str)
    def copy(self, text):
        QGuiApplication.clipboard().setText(text)

    @Slot(result=bool)
    def keepsRunning(self):
        return self.keeps_running()

    @Slot()
    def quit(self):
        self.quitRequested.emit()

    @Slot()
    def dismissNotice(self):
        self._set("notice", "")


def load(backend, properties=None):
    engine = QQmlApplicationEngine()
    engine.setInitialProperties({"backend": backend, **(properties or {})})
    engine.load(QUrl.fromLocalFile(str(FOLDER / "qml" / "Main.qml")))
    return engine


def application_icon():
    installed = QIcon.fromTheme(APP_ID)
    return QIcon(str(FOLDER.parent / "data" / f"{APP_ID}.svg")) if installed.isNull() else installed


def use_own_icons():
    folders = os.environ.get("XDG_CONFIG_DIRS") or "/etc/xdg"
    os.environ["XDG_CONFIG_DIRS"] = f"{FOLDER / 'config'}:{folders}"


def create_application():
    if "QT_QUICK_CONTROLS_STYLE" not in os.environ:
        QQuickStyle.setStyle("org.kde.desktop")
    QApplication.setApplicationName("linux-legion-toolkit")
    use_own_icons()
    app = QApplication(sys.argv[:1])
    QIcon.setThemeName(ICON_THEME)
    app.setApplicationDisplayName(APP_NAME)
    app.setDesktopFileName(APP_ID)
    app.setWindowIcon(application_icon())
    Appearance(app)
    return app


def main():
    parser = argparse.ArgumentParser(prog="llt-gui", description=APP_NAME)
    parser.add_argument("--session", action="store_true", help="use the session bus")
    parser.add_argument("--background", action="store_true", help="start without a window")
    options = parser.parse_args()

    signal.signal(signal.SIGINT, signal.SIG_DFL)
    token = os.environ.get("XDG_ACTIVATION_TOKEN", "")
    app = create_application()
    app.setQuitOnLastWindowClosed(False)
    instance = Instance(f"{APP_ID}.{'SessionApp' if options.session else 'App'}")
    if not instance.claim():
        if options.background or instance.activate_running(token):
            return 0
        print("the running app does not answer", file=sys.stderr)
        return 1

    bus = QDBusConnection.sessionBus() if options.session else QDBusConnection.systemBus()
    backend = Backend(bus)
    labels = Labels(app)
    window = MainWindow(backend.settings, lambda size: load(backend, size), app)
    tray = Tray(backend, labels, application_icon(), parent=app)
    notifier = Notifier(backend, labels, window.is_open, tray.show_message, app)
    notifier.listen(bus)

    def keeps_running():
        if options.background and backend.autostart.enabled:
            return True
        wanted = options.background or backend.settings.get("keep-in-tray")
        return wanted and tray.is_available()

    def closed():
        if not keeps_running():
            app.quit()

    def show_failed_run(text, from_tray):
        if from_tray:
            notifier.show_problem(text)
        else:
            notifier.show_problem_when_closed(text)

    backend.keeps_running = keeps_running
    backend.quitRequested.connect(app.quit)
    instance.activated.connect(window.show)
    tray.open_requested.connect(window.show)
    tray.toggle_requested.connect(window.toggle)
    tray.quit_requested.connect(lambda: window.ask_to_quit() or app.quit())
    tray.problem.connect(notifier.show_problem)
    tray.availability_changed.connect(backend.session.set_tray)
    backend.automation.failed.connect(show_failed_run)
    window.closed.connect(closed)
    tray.start()
    if options.background:
        backend.refresh()
    elif not window.show(token):
        return 1
    status = app.exec()
    window.unload()
    return status


if __name__ == "__main__":
    sys.exit(main())
