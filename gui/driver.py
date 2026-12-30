import os
from pathlib import Path

from PySide6.QtCore import Property, QObject, Signal, Slot

MODULE_FILES = ("legion-laptop.ko", "legion_laptop.ko")
SECURE_BOOT = "sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c"
SETTING = "driver-hint-hidden"


class Driver(QObject):
    changed = Signal()

    def __init__(self, settings, root="/", parent=None):
        super().__init__(parent)
        self._settings = settings
        self._root = Path(root)
        self._state = ""

    message = Property(str, lambda self: self._message(), notify=changed)
    command = Property(str, lambda self: self._command(), notify=changed)

    @Slot(str)
    def show(self, state):
        if state != self._state:
            self._state = state
            self.changed.emit()

    @Slot()
    def hide(self):
        self._settings.set(SETTING, self._hint())
        self.changed.emit()

    def _hint(self):
        return "stopped" if self._state == "missing" and self._is_installed() else self._state

    def _is_installed(self):
        modules = self._root / "lib/modules" / os.uname().release / "modules.dep"
        try:
            known = modules.read_text(errors="replace")
        except OSError:
            return False
        return any(name in known for name in MODULE_FILES)

    def _has_secure_boot(self):
        try:
            return (self._root / SECURE_BOOT).read_bytes()[-1:] == b"\x01"
        except OSError:
            return False

    def _command(self):
        return "sudo modprobe legion_laptop" if self._hint() == "stopped" else ""

    def _message(self):
        hint = self._hint()
        if hint in ("", "ready", self._settings.get(SETTING)):
            return ""
        if hint == "outdated":
            return self.tr(
                "The driver legion_laptop is too old for the fan curve in Custom Mode. "
                "Install its current version."
            )
        if hint == "unknown-laptop":
            return self.tr(
                "Some settings are missing here, because the driver legion_laptop does not know "
                "this laptop yet. You can report your model on its page."
            )
        if hint == "missing":
            return self.tr(
                "Some settings are missing here, because the driver legion_laptop is not "
                "installed: GPU Working Mode, Windows Key Lock, Touchpad Lock, temperatures and "
                "the fan curve. Everything else works without it."
            )
        if self._has_secure_boot():
            return self.tr(
                "The driver legion_laptop is installed but not running. Secure Boot is on and "
                "only accepts drivers that are signed. This command starts it or tells what is "
                "wrong: %1"
            ).replace("%1", self._command())
        return self.tr(
            "The driver legion_laptop is installed but not running. This command starts it or "
            "tells what is wrong: %1"
        ).replace("%1", self._command())
