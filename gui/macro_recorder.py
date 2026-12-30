import json
from time import monotonic

from PySide6.QtCore import Property, QEvent, QObject, QPointF, Qt, QTimer, Signal, Slot

MAX_EVENTS = 2000
MAX_DELAY_MS = 60_000
MAX_LENGTH_MS = 300_000
PREPARING_SECONDS = 3
MOVE_EVERY_MS = 20
MAX_MOVE = 20_000
MAX_WHEEL_STEPS = 100
WHEEL_STEP = 120
ESCAPE = 1
KEYS = range(1, 249)
NUMBER_PAD = {71, 72, 73, 75, 76, 77, 79, 80, 81, 82}
XKB_OFFSET = 8
FIRST_BUTTON = 0x110
BUTTONS = [
    Qt.MouseButton.LeftButton,
    Qt.MouseButton.RightButton,
    Qt.MouseButton.MiddleButton,
    Qt.MouseButton.BackButton,
    Qt.MouseButton.ForwardButton,
    Qt.MouseButton.ExtraButton3,
    Qt.MouseButton.ExtraButton4,
    Qt.MouseButton.ExtraButton5,
]
KEY_EVENTS = {QEvent.Type.KeyPress, QEvent.Type.KeyRelease, QEvent.Type.ShortcutOverride}
MOUSE_EVENTS = {
    QEvent.Type.MouseButtonPress,
    QEvent.Type.MouseButtonRelease,
    QEvent.Type.MouseButtonDblClick,
    QEvent.Type.MouseMove,
    QEvent.Type.Wheel,
}


class Recording:
    def __init__(self, started):
        self.events = []
        self._last = started
        self._held = []
        self._pointer = None
        self._wheel = {"vertical": 0, "horizontal": 0}

    @property
    def is_full(self):
        return len(self.events) + len(self._held) + 2 > MAX_EVENTS

    def _add(self, now, **event):
        delay = round((now - self._last) * 1000) if self.events else 0
        self.events.append({**event, "delay": max(0, min(delay, MAX_DELAY_MS))})
        self._last = now

    def press(self, now, kind, code, pressed):
        if pressed == ((kind, code) in self._held):
            return
        if pressed:
            self._held.append((kind, code))
        else:
            self._held.remove((kind, code))
        self._add(now, type=kind, code=code, pressed=pressed)

    def move(self, now, position):
        if self._pointer is None:
            self._pointer = position
            return
        way = position - self._pointer
        x, y = (max(-MAX_MOVE, min(round(part), MAX_MOVE)) for part in (way.x(), way.y()))
        if not x and not y:
            return
        self._pointer = self._pointer + QPointF(x, y)
        last = self.events[-1] if self.events else {}
        if last.get("type") == "move" and (now - self._last) * 1000 < MOVE_EVERY_MS:
            last["x"] += x
            last["y"] += y
        else:
            self._add(now, type="move", x=x, y=y)

    def turn(self, now, axis, angle):
        self._wheel[axis] -= angle
        steps = int(self._wheel[axis] / WHEEL_STEP)
        if steps:
            self._wheel[axis] -= steps * WHEEL_STEP
            steps = max(-MAX_WHEEL_STEPS, min(steps, MAX_WHEEL_STEPS))
            self._add(now, type="wheel", axis=axis, steps=steps)

    def finish(self):
        def is_open(event):
            return event.get("pressed") and (event["type"], event["code"]) in self._held

        while self.events and is_open(self.events[-1]):
            event = self.events.pop()
            self._held.remove((event["type"], event["code"]))
        for kind, code in reversed(self._held):
            self.events.append({"type": kind, "code": code, "pressed": False, "delay": 0})
        self._held = []
        return self.events


class Recorder(QObject):
    changed = Signal()
    recordingChanged = Signal(bool)
    finished = Signal(str, str)

    def __init__(self, clock=monotonic, parent=None):
        super().__init__(parent)
        self._clock = clock
        self._state = "idle"
        self._inputs = "keyboard"
        self._hint = ""
        self._window = None
        self._recording = None
        self._remaining = 0
        self._preparing = QTimer(self, interval=1000)
        self._preparing.timeout.connect(self._count_down)
        self._longest = QTimer(self, interval=MAX_LENGTH_MS, singleShot=True)
        self._longest.timeout.connect(lambda: self._finish(self._too_long()))

    state = Property(str, lambda self: self._state, notify=changed)
    inputs = Property(str, lambda self: self._inputs, notify=changed)
    remaining = Property(int, lambda self: self._remaining, notify=changed)
    hint = Property(str, lambda self: self._hint, notify=changed)
    count = Property(
        int, lambda self: len(self._recording.events) if self._recording else 0, notify=changed
    )

    def _too_long(self):
        return self.tr("Recording stopped, because a macro can last 5 minutes at most.")

    @Slot(QObject, str)
    def start(self, window, inputs):
        if self._state != "idle" or not window.isActive():
            return
        self._window = window
        self._inputs = inputs
        self._hint = ""
        window.installEventFilter(self)
        window.activeChanged.connect(self._check_focus)
        self.recordingChanged.emit(True)
        if inputs == "everything":
            self._state = "preparing"
            self._remaining = PREPARING_SECONDS
            self._preparing.start()
            self.changed.emit()
        else:
            self._begin()

    def _count_down(self):
        self._remaining -= 1
        if self._remaining > 0:
            self.changed.emit()
        else:
            self._preparing.stop()
            self._begin()

    def _begin(self):
        self._recording = Recording(self._clock())
        self._state = "recording"
        self._longest.start()
        self.changed.emit()

    @Slot()
    def stop(self):
        self._finish("")

    def _finish(self, reason):
        if self._state == "idle":
            return
        self._preparing.stop()
        self._longest.stop()
        self._window.removeEventFilter(self)
        self._window.activeChanged.disconnect(self._check_focus)
        events = self._recording.finish() if self._recording else []
        self._window = self._recording = None
        self._state = "idle"
        self.recordingChanged.emit(False)
        self.changed.emit()
        self.finished.emit(json.dumps(events), reason)

    @Slot()
    def _check_focus(self):
        if self._window and not self._window.isActive():
            self._finish(self.tr("Recording stopped, because another window was used."))

    def eventFilter(self, _, event):
        kind = event.type()
        if self._state == "idle":
            return False
        if kind in KEY_EVENTS:
            event.accept()
            if kind != QEvent.Type.ShortcutOverride and not event.isAutoRepeat():
                self._key(event.nativeScanCode() - XKB_OFFSET, kind == QEvent.Type.KeyPress)
            return True
        if kind in MOUSE_EVENTS and self._inputs != "keyboard":
            event.accept()
            if self._recording:
                self._mouse(kind, event)
            return True
        return False

    def _key(self, code, pressed):
        if code == ESCAPE:
            if pressed:
                self.stop()
            return
        if not self._recording:
            return
        if code in NUMBER_PAD:
            self._show_hint(self.tr("Number pad digits start macros, so they are not recorded."))
        elif code not in KEYS:
            self._show_hint(self.tr("This key can't be recorded."))
        else:
            self._recording.press(self._clock(), "key", code, pressed)
            self._recorded()

    def _mouse(self, kind, event):
        now = self._clock()
        if kind == QEvent.Type.MouseMove:
            if self._inputs != "everything":
                return
            self._recording.move(now, event.globalPosition())
        elif kind == QEvent.Type.Wheel:
            self._recording.turn(now, "vertical", event.angleDelta().y())
            self._recording.turn(now, "horizontal", event.angleDelta().x())
        elif kind != QEvent.Type.MouseButtonDblClick and event.button() in BUTTONS:
            code = FIRST_BUTTON + BUTTONS.index(event.button())
            self._recording.press(now, "button", code, kind == QEvent.Type.MouseButtonPress)
        self._recorded()

    def _show_hint(self, text):
        self._hint = text
        self.changed.emit()

    def _recorded(self):
        if self._recording.is_full:
            self._finish(
                self.tr("Recording stopped, because a macro can have {0} events at most.").format(
                    MAX_EVENTS
                )
            )
        else:
            self.changed.emit()
