import json

from PySide6.QtCore import SLOT, Property, QObject, Signal, Slot
from PySide6.QtDBus import QDBusServiceWatcher

import messages
from automation import CHANGE_TIMEOUT_MS, PATH, READ_TIMEOUT_MS, SERVICE
from calls import call
from macro_recorder import Recorder

INTERFACE = "io.github.LinuxLegionToolkit.Macros1"
MACROS = (SERVICE, PATH, INTERFACE)
NOTHING = {"version": 1, "enabled": False, "macros": {}}
UNKNOWN_STATUS = {
    "state": "off",
    "message": None,
    "listening": False,
    "keyboards": 0,
    "occupied": 0,
    "unusable": 0,
    "playing": None,
}


class Macros(QObject):
    changed = Signal()
    statusChanged = Signal()
    saved = Signal()

    def __init__(self, bus, parent=None):
        super().__init__(parent)
        self._bus = bus
        self._listening = None
        self._state = "loading"
        self._problem = ""
        self._error = ""
        self._busy = False
        self._document = NOTHING
        self._removed = None
        self._status = UNKNOWN_STATUS
        self._recorder = Recorder(parent=self)
        self._recorder.recordingChanged.connect(self._tell_recording)

    state = Property(str, lambda self: self._state, notify=changed)
    problem = Property(str, lambda self: self._problem, notify=changed)
    error = Property(str, lambda self: self._error, notify=changed)
    busy = Property(bool, lambda self: self._busy, notify=changed)
    enabled = Property(bool, lambda self: self._document["enabled"], notify=changed)
    recorded = Property("QVariant", lambda self: self._document["macros"], notify=changed)
    removed = Property(
        str, lambda self: self._removed[0] if self._removed else "", notify=changed
    )
    status = Property("QVariant", lambda self: self._status, notify=statusChanged)
    recorder = Property(QObject, lambda self: self._recorder, constant=True)

    def _call(self, method, arguments, timeout, on_success, on_error):
        call(self, self._bus, MACROS, method, arguments, timeout, on_success, on_error)

    def _listen(self):
        if self._listening is not None or self._bus is None:
            return
        for name, slot in (
            ("StatusChanged", "status_changed(QString)"),
            ("MacrosChanged", "macros_changed()"),
        ):
            self._bus.connect(*MACROS, name, self, SLOT(slot))
        self._listening = QDBusServiceWatcher(
            SERVICE, self._bus, QDBusServiceWatcher.WatchModeFlag.WatchForRegistration, self
        )
        self._listening.serviceRegistered.connect(self.load)

    def _explain(self, name, message):
        if name in messages.MISSING_SERVICE_ERRORS:
            return self.tr("The automation service isn't running, so macros don't play.")
        return messages.explain(name, message)

    @Slot()
    def load(self):
        self._listen()
        self._load_macros()
        self._call(
            "GetStatus",
            [],
            READ_TIMEOUT_MS,
            lambda arguments: self.status_changed(*arguments[:1]),
            lambda *_: None,
        )

    def _load_macros(self):
        def succeeded(arguments):
            if self._busy:
                return
            try:
                document = json.loads(arguments[0])
                self._document = {**NOTHING, **document, "macros": dict(document["macros"])}
                self._state, self._problem = "ready", ""
            except (IndexError, KeyError, TypeError, ValueError):
                self._state, self._problem = "failed", messages.unreadable()
            self.changed.emit()

        def failed(name, message):
            missing = name in messages.MISSING_SERVICE_ERRORS
            invalid = name == "org.freedesktop.DBus.Error.Failed"
            self._state = "missing" if missing else "invalid" if invalid else "failed"
            self._problem = self._explain(name, message)
            self.changed.emit()

        self._call("GetMacros", [], READ_TIMEOUT_MS, succeeded, failed)

    @Slot(str)
    def status_changed(self, text):
        try:
            status = json.loads(text)
            self._status = {name: status[name] for name in UNKNOWN_STATUS}
        except (KeyError, TypeError, ValueError):
            return
        self.statusChanged.emit()

    @Slot()
    def macros_changed(self):
        if not self._busy:
            self._load_macros()

    def _change(self, document, method, arguments, removed=None, saved=False):
        if self._busy:
            return
        before = self._document
        self._document = document
        self._busy = True
        self._error = ""

        def succeeded(_):
            self._busy = False
            self._removed = removed
            self._state, self._problem = "ready", ""
            self.changed.emit()
            self._load_macros()
            if saved:
                self.saved.emit()

        def failed(name, message):
            self._busy = False
            self._document = before
            self._error = self._explain(name, message)
            self.changed.emit()
            self._load_macros()

        self.changed.emit()
        self._call(method, arguments, CHANGE_TIMEOUT_MS, succeeded, failed)

    def _save(self, macros, **outcome):
        document = {**self._document, "macros": macros}
        self._change(document, "SaveMacros", [json.dumps(document)], **outcome)

    @Slot(bool)
    def setEnabled(self, enabled):
        self._change(
            {**self._document, "enabled": enabled}, "SetEnabled", [enabled], removed=self._removed
        )

    @Slot(str, str)
    def saveMacro(self, number, text):
        self._save({**self._document["macros"], number: json.loads(text)}, saved=True)

    @Slot(str)
    def remove(self, number):
        macros = dict(self._document["macros"])
        if number in macros:
            removed = (number, macros.pop(number))
            self._save(macros, removed=removed)

    @Slot()
    def undoRemove(self):
        if self._removed:
            number, macro = self._removed
            self._save({**self._document["macros"], number: macro})

    @Slot()
    def startOver(self):
        self._document = NOTHING
        self._save({})

    def _ask(self, method, arguments=()):
        def failed(name, message):
            self._error = self._explain(name, message)
            self.changed.emit()

        self._error = ""
        self.changed.emit()
        self._call(method, list(arguments), CHANGE_TIMEOUT_MS, lambda _: None, failed)

    @Slot()
    def allow(self):
        self._ask("Allow")

    @Slot()
    def stop(self):
        self._ask("StopMacro")

    @Slot()
    def dismissError(self):
        self._error = ""
        self.changed.emit()

    @Slot(bool)
    def _tell_recording(self, recording):
        self._call(
            "SetRecording", [recording], CHANGE_TIMEOUT_MS, lambda _: None, lambda *_: None
        )
