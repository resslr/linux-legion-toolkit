from pathlib import Path

from PySide6.QtCore import Property, QObject, QSettings, QStandardPaths, Signal, Slot

DEFAULTS = {
    "keep-in-tray": False,
    "notify-power-mode": True,
    "notify-charger": False,
    "notify-weak-charger": True,
    "driver-hint-hidden": "",
    "window-width": 0,
    "window-height": 0,
}


def config_folder():
    location = QStandardPaths.StandardLocation.GenericConfigLocation
    return Path(QStandardPaths.writableLocation(location))


def converted(value, default):
    if isinstance(default, bool):
        return {"true": True, "false": False}.get(str(value).lower(), default)
    try:
        return type(default)(value)
    except (TypeError, ValueError):
        return default


class Settings(QObject):
    changed = Signal()

    def __init__(self, path=None, parent=None):
        super().__init__(parent)
        path = path or config_folder() / "linux-legion-toolkit" / "settings.ini"
        self._store = QSettings(str(path), QSettings.Format.IniFormat)
        self._values = {
            name: converted(self._store.value(name, default), default)
            for name, default in DEFAULTS.items()
        }
        self._problem = ""

    values = Property("QVariantMap", lambda self: dict(self._values), notify=changed)
    problem = Property(str, lambda self: self._problem, notify=changed)

    def get(self, name):
        return self._values[name]

    @Slot(str, "QVariant")
    def set(self, name, value):
        value = converted(value, DEFAULTS[name])
        if value == self._values[name]:
            return
        self._values[name] = value
        self._store.setValue(name, value)
        self._store.sync()
        saved = self._store.status() == QSettings.Status.NoError
        self._problem = "" if saved else self.tr(
            "This change only lasts until you quit, because the settings file could not be "
            "written. Check that you may change your configuration folder."
        )
        self.changed.emit()
