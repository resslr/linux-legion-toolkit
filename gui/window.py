import os

from PySide6.QtCore import QMetaObject, QObject, Qt, QTimer, Signal, Slot
from PySide6.QtGui import QGuiApplication, QWindow

RESIZE_PAUSE_MS = 300


class MainWindow(QObject):
    closed = Signal()

    def __init__(self, settings, load, parent=None):
        super().__init__(parent)
        self._settings = settings
        self._load = load
        self._engine = None
        self._window = None
        self._hiding = False
        self._resized = QTimer(self, interval=RESIZE_PAUSE_MS, singleShot=True)
        self._resized.timeout.connect(self._remember_size)

    def is_open(self):
        return (
            self._window is not None
            and self._window.isVisible()
            and not self._window.windowStates() & Qt.WindowState.WindowMinimized
        )

    @Slot()
    def show(self, token=""):
        if token:
            os.environ["XDG_ACTIVATION_TOKEN"] = token
        if self._window is None and not self._create():
            return False
        states = self._window.windowStates()
        self._window.setWindowStates(states & ~Qt.WindowState.WindowMinimized)
        self._window.setVisible(True)
        self._window.raise_()
        self._window.requestActivate()
        return True

    @Slot()
    def toggle(self):
        if self.is_open() and self._window.isActive():
            self._hiding = True
            self._window.setVisible(False)
            self._hiding = False
        else:
            self.show()

    def ask_to_quit(self):
        if self._window is None or not self._window.property("unsaved"):
            return False
        self.show()
        return QMetaObject.invokeMethod(self._window, "askToQuit")

    def unload(self):
        self._window = None
        self._engine = None

    def _create(self):
        self._engine = self._load(self._saved_size())
        if not self._engine.rootObjects():
            return False
        self._window = self._engine.rootObjects()[0]
        self._window.widthChanged.connect(self._resized.start)
        self._window.heightChanged.connect(self._resized.start)
        self._window.visibleChanged.connect(self._visible_changed)
        return True

    def _saved_size(self):
        width, height = self._settings.get("window-width"), self._settings.get("window-height")
        if width <= 0 or height <= 0:
            return {}
        screen = QGuiApplication.primaryScreen().availableSize()
        return {"width": min(width, screen.width()), "height": min(height, screen.height())}

    def _remember_size(self):
        if self._window.visibility() == QWindow.Visibility.Windowed:
            self._settings.set("window-width", self._window.width())
            self._settings.set("window-height", self._window.height())

    def _visible_changed(self, visible):
        if not visible and not self._hiding:
            self.closed.emit()
