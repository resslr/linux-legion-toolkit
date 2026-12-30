import json

from PySide6.QtCore import Signal, Slot

import messages
from calls import CHANGE_TIMEOUT_MS
from values import Values, value


class CustomMode(Values):
    stateChanged = Signal()
    errorChanged = Signal()
    busyChanged = Signal()
    saved = Signal(str)
    requested = Signal()
    changeFinished = Signal()

    def __init__(self, call, parent=None):
        super().__init__({"state": {}, "error": "", "busy": False}, parent)
        self._call = call

    state = value("QVariant", "state", stateChanged)
    error = value(str, "error", errorChanged)
    busy = value(bool, "busy", busyChanged)

    @Slot()
    def load(self):
        self._request("GetCustomMode", [])

    @Slot(str)
    def apply(self, name):
        self._request("ApplyPreset", [name])

    @Slot(str, str, bool)
    def save(self, original, preset, apply):
        name = json.loads(preset)["name"]
        self._request("SavePreset", [original, preset, apply], name)

    @Slot(str)
    def delete(self, name):
        self._request("DeletePreset", [name])

    @Slot()
    def dismissError(self):
        self._set("error", "")

    def reload(self):
        self._request("GetCustomMode", [], keep_error=True)

    def _request(self, method, arguments, saved=None, keep_error=False):
        if self._get("busy"):
            return
        self._set("busy", True)
        changes = method != "GetCustomMode"
        if method == "ApplyPreset" or (method == "SavePreset" and arguments[-1]):
            self.requested.emit()

        def finished():
            self._set("busy", False)
            if changes:
                self.changeFinished.emit()

        def succeeded(arguments):
            try:
                self._set("state", json.loads(arguments[0]))
                if not keep_error:
                    self._set("error", "")
                if saved is not None:
                    self.saved.emit(saved)
            except (IndexError, TypeError, ValueError):
                self._set("error", messages.unreadable())
            finished()

        def failed(name, message):
            self._set("error", messages.explain(name, message))
            finished()
            if changes:
                self.reload()

        self._call(method, arguments, CHANGE_TIMEOUT_MS, succeeded, failed)
