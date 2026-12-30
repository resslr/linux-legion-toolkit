import shutil

from PySide6.QtCore import Property, QObject, QSaveFile, Signal, Slot

from identity import APP_ID, APP_NAME
from settings import config_folder

COMMAND = "llt-gui"
ENTRY = f"""[Desktop Entry]
Type=Application
Name={APP_NAME}
Exec={COMMAND} --background
TryExec={COMMAND}
Icon={APP_ID}
"""
SWITCHED_OFF = {("Hidden", "true"), ("X-GNOME-Autostart-enabled", "false")}


class Autostart(QObject):
    changed = Signal()

    def __init__(self, folder=None, parent=None):
        super().__init__(parent)
        self._path = (folder or config_folder() / "autostart") / f"{APP_ID}.desktop"
        self._problem = ""
        self._enabled = self._read()

    enabled = Property(bool, lambda self: self._enabled, notify=changed)
    available = Property(
        bool, lambda self: self._enabled or shutil.which(COMMAND) is not None, notify=changed
    )
    problem = Property(str, lambda self: self._problem, notify=changed)

    def _read(self):
        try:
            lines = self._path.read_text(errors="replace").splitlines()
        except OSError:
            return False
        entries = {tuple(part.strip() for part in line.split("=", 1)) for line in lines}
        return not entries & SWITCHED_OFF

    @Slot()
    def refresh(self):
        self._problem = ""
        self._enabled = self._read()
        self.changed.emit()

    @Slot(bool)
    def set(self, enabled):
        self.refresh()
        try:
            if enabled:
                self._write()
            else:
                self._path.unlink(missing_ok=True)
        except OSError:
            self._problem = self.tr(
                "Autorun was not changed, because its file could not be written. "
                "Check that you may change the autostart folder in your configuration folder."
            )
        self._enabled = self._read()
        self.changed.emit()

    def _write(self):
        self._path.parent.mkdir(parents=True, exist_ok=True)
        file = QSaveFile(str(self._path))
        if not file.open(QSaveFile.OpenModeFlag.WriteOnly):
            raise OSError(file.errorString())
        file.write(ENTRY.encode())
        if not file.commit():
            raise OSError(file.errorString())
