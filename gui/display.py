import json

from PySide6.QtCore import Signal, Slot

import messages
from automation import AGENT, CHANGE_TIMEOUT_MS, READ_TIMEOUT_MS
from calls import call
from values import Values, value

TURN_OFF = "turn-off"
NOTHING = {"features": [], "turns_off": False, "problem": None}


class Display(Values):
    featuresChanged = Signal()
    pendingChanged = Signal()
    turnsOffChanged = Signal()
    problemChanged = Signal()
    refused = Signal(str)

    def __init__(self, bus, parent=None):
        super().__init__({"features": {}, "pending": {}, "turnsOff": False, "problem": ""}, parent)
        self._bus = bus
        self._loading = False
        self._changing = False
        self._outdated = False

    features = value("QVariant", "features", featuresChanged)
    pending = value("QVariant", "pending", pendingChanged)
    turnsOff = value(bool, "turnsOff", turnsOffChanged)
    problem = value(str, "problem", problemChanged)

    def _call(self, method, arguments, timeout, on_success, on_error):
        call(self, self._bus, AGENT, method, arguments, timeout, on_success, on_error)

    @Slot()
    def load(self):
        if self._loading or self._changing:
            self._outdated = True
            return
        self._loading = True
        self._outdated = False

        def finished(shown):
            self._loading = False
            if self._changing:
                return
            if self._outdated:
                self.load()
                return
            self._show(shown)

        def succeeded(arguments):
            try:
                shown = json.loads(arguments[0])
                known = {name: shown[name] for name in NOTHING}
            except (IndexError, KeyError, TypeError, ValueError):
                known = NOTHING
            finished(known)

        self._call("GetDisplay", [], READ_TIMEOUT_MS, succeeded, lambda *_: finished(NOTHING))

    def _show(self, shown):
        self._set("features", {feature["id"]: feature for feature in shown["features"]})
        self._set("turnsOff", shown["turns_off"])
        self._set("problem", shown["problem"] or "")
        self._set("pending", {})

    def _change(self, name, new, method, arguments):
        if self._get("pending"):
            return
        self._set("pending", {name: new})
        self._changing = True

        def finished():
            self._changing = False
            self.load()

        def failed(error, message):
            self.refused.emit(self._explain(error, message))
            finished()

        self._call(method, arguments, CHANGE_TIMEOUT_MS, lambda _: finished(), failed)

    def _explain(self, name, message):
        if name in messages.MISSING_SERVICE_ERRORS:
            return self.tr("Nothing was changed, because the automation service isn't running.")
        return messages.explain(name, message)

    @Slot(str, str)
    def setFeature(self, feature, new):
        self._change(feature, new, "SetDisplay", [feature, new])

    @Slot()
    def turnOff(self):
        self._change(TURN_OFF, "on", "TurnOffDisplays", [])
