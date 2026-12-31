from pathlib import Path

from PySide6.QtCore import Property, QObject, Signal, Slot

from calls import READ_TIMEOUT_MS, call
from identity import APP_ID, INTERFACE, OBJECT_PATH, VERSION

LOGO = Path(__file__).resolve().parent.parent / "data" / f"{APP_ID}.svg"
PROPERTIES = (APP_ID, OBJECT_PATH, "org.freedesktop.DBus.Properties")


class About(QObject):
    changed = Signal()

    def __init__(self, bus, parent=None):
        super().__init__(parent)
        self._bus = bus
        self._service_version = ""

    version = Property(str, lambda self: VERSION, constant=True)
    logo = Property(str, lambda self: LOGO.as_uri() if LOGO.is_file() else APP_ID, constant=True)
    serviceVersion = Property(str, lambda self: self._service_version, notify=changed)

    @Slot()
    def refresh(self):
        if self._bus is None:
            return
        arguments = [INTERFACE, "Version"]
        call(
            self,
            self._bus,
            PROPERTIES,
            "Get",
            arguments,
            READ_TIMEOUT_MS,
            self._received,
            self._failed,
        )

    def _received(self, arguments):
        value = arguments[0] if arguments else ""
        self._show(str(value.variant() if hasattr(value, "variant") else value))

    def _failed(self, _name, _message):
        self._show("")

    def _show(self, version):
        self._service_version = version
        self.changed.emit()
