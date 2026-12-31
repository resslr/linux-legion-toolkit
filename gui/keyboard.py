import json

from PySide6.QtCore import QSaveFile, QUrl, Signal, Slot

import messages
from calls import CHANGE_TIMEOUT_MS
from values import Values, value

LOCKING_METHODS = (
    "SetLogo",
    "SetProfile",
    "SetEffects",
    "RestoreProfile",
    "SelectRgbPreset",
    "EditRgbPreset",
)


class Keyboard(Values):
    lightingChanged = Signal()
    errorChanged = Signal()
    loadingChanged = Signal()
    lockedChanged = Signal()
    applied = Signal(str)

    def __init__(self, call, parent=None):
        super().__init__(
            {"lighting": {}, "error": "", "loading": False, "locked": False}, parent
        )
        self._call = call
        self._queue = {}

    lighting = value("QVariant", "lighting", lightingChanged)
    error = value(str, "error", errorChanged)
    loading = value(bool, "loading", loadingChanged)
    locked = value(bool, "locked", lockedChanged)

    @Slot()
    def load(self):
        self._request("GetLighting", [])

    @Slot(int)
    def setBrightness(self, level):
        self._request("SetBrightness", [level])

    @Slot(int)
    def setProfile(self, profile):
        self._request("SetProfile", [profile])

    @Slot(bool)
    def setLogo(self, on):
        self._request("SetLogo", [on])

    @Slot(QUrl)
    def exportEffects(self, url):
        file = QSaveFile(url.toLocalFile())
        contents = json.dumps(self._get("lighting")["effects"], indent=2) + "\n"
        stored = (
            file.open(QSaveFile.OpenModeFlag.WriteOnly)
            and file.write(contents.encode()) >= 0
            and file.commit()
        )
        self._set(
            "error",
            "" if stored else self.tr("The file was not saved: %1").replace("%1", file.errorString()),
        )

    @Slot(int, str)
    def setEffects(self, profile, effects):
        self._request("SetEffects", [profile, effects])

    @Slot(int)
    def restoreProfile(self, profile):
        self._request("RestoreProfile", [profile])

    @Slot(int)
    def selectRgbPreset(self, preset):
        self._request("SelectRgbPreset", [preset])

    @Slot(int, str)
    def editRgbPreset(self, preset, contents):
        self._request("EditRgbPreset", [preset, contents])

    @Slot()
    def dismissError(self):
        self._set("error", "")

    def _request(self, method, arguments):
        if method in LOCKING_METHODS:
            self._set("locked", True)
        if self._get("loading"):
            self._queue[method] = arguments
            return
        self._set("loading", True)

        def finished():
            self._set("loading", False)
            self._set("locked", method not in LOCKING_METHODS and self._get("locked"))
            if self._queue:
                following = next(iter(self._queue))
                self._request(following, self._queue.pop(following))

        def succeeded(arguments):
            try:
                self._set("lighting", json.loads(arguments[0]))
                self._set("error", "")
            except (IndexError, TypeError, ValueError):
                self._set("error", messages.unreadable())
            if method != "GetLighting" and not self._get("error"):
                self.applied.emit(method)
            finished()

        def failed(name, message):
            self._set("error", messages.explain(name, message))
            finished()

        self._call(method, arguments, CHANGE_TIMEOUT_MS, succeeded, failed)
