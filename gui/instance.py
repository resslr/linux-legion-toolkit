from PySide6.QtCore import ClassInfo, QObject, Signal, Slot
from PySide6.QtDBus import QDBusConnection, QDBusMessage

from identity import APP_ID, OBJECT_PATH

INTERFACE = f"{APP_ID}.App"
CALL_TIMEOUT_MS = 5000


@ClassInfo({"D-Bus Interface": INTERFACE})
class Instance(QObject):
    activated = Signal(str)

    def __init__(self, name=INTERFACE, bus=None, parent=None):
        super().__init__(parent)
        self._name = name
        self._bus = bus or QDBusConnection.sessionBus()

    def claim(self):
        if not self._bus.isConnected():
            return True
        self._bus.registerObject(
            OBJECT_PATH, self, QDBusConnection.RegisterOption.ExportAllSlots
        )
        return self._bus.registerService(self._name)

    def activate_running(self, token):
        message = QDBusMessage.createMethodCall(self._name, OBJECT_PATH, INTERFACE, "Activate")
        message.setArguments([token])
        reply = self._bus.call(message, timeout=CALL_TIMEOUT_MS)
        return reply.type() == QDBusMessage.MessageType.ReplyMessage

    @Slot(str)
    def Activate(self, token):
        self.activated.emit(token)
