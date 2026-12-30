from PySide6.QtDBus import QDBusMessage, QDBusPendingCallWatcher, QDBusVariant

READ_TIMEOUT_MS = 10_000
CHANGE_TIMEOUT_MS = 120_000


def unwrapped(value):
    while isinstance(value, QDBusVariant):
        value = value.variant()
    return value


def call(parent, bus, target, method, arguments, timeout, on_success, on_error):
    message = QDBusMessage.createMethodCall(*target, method)
    message.setArguments(arguments)
    watcher = QDBusPendingCallWatcher(bus.asyncCall(message, timeout), parent)

    def finished():
        reply = watcher.reply()
        watcher.deleteLater()
        if reply.type() == QDBusMessage.MessageType.ReplyMessage:
            on_success(reply.arguments())
        else:
            on_error(reply.errorName(), reply.errorMessage())

    watcher.finished.connect(finished)
