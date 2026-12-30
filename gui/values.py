from PySide6.QtCore import Property, QObject


def value(kind, name, notify):
    return Property(kind, lambda self: self._get(name), notify=notify)


class Values(QObject):
    def __init__(self, values, parent=None):
        super().__init__(parent)
        self._values = values

    def _get(self, name):
        return self._values[name]

    def _set(self, name, new):
        if self._values[name] != new:
            self._values[name] = new
            getattr(self, f"{name}Changed").emit()
