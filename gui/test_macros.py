import json
import unittest

from PySide6.QtCore import QCoreApplication, QEvent, QPointF, Qt
from PySide6.QtGui import QKeyEvent, QMouseEvent, QWindow
from PySide6.QtWidgets import QApplication

from macro_recorder import MAX_EVENTS, Recorder, Recording
from macros import UNKNOWN_STATUS, Macros
from test_labels import labels, llt_names

A, CTRL, ESCAPE, NUMPAD_1 = 30, 29, 1, 79
MACRO = {
    "repeat": 1,
    "ignore_delays": False,
    "events": [
        {"type": "key", "code": A, "pressed": True, "delay": 0},
        {"type": "key", "code": A, "pressed": False, "delay": 20},
    ],
}


def setUpModule():
    global application
    application = QCoreApplication.instance() or QApplication([])


class FakeMacros(Macros):
    def __init__(self):
        super().__init__(bus=None)
        self.calls = []

    def _call(self, method, arguments, timeout, on_success, on_error):
        self.calls.append((method, arguments, on_success, on_error))

    def answer(self, *arguments):
        self.calls.pop(0)[2](list(arguments))

    def fail(self, name, message):
        self.calls.pop(0)[3](name, message)


class FakeWindow(QWindow):
    active = True

    def isActive(self):
        return self.active


def document(macros, enabled=True):
    return json.dumps({"version": 1, "enabled": enabled, "macros": macros})


class MacrosTest(unittest.TestCase):
    def setUp(self):
        self.macros = FakeMacros()
        self.macros.load()
        self.macros.answer(document({"1": MACRO}))
        self.macros.answer(
            json.dumps({**UNKNOWN_STATUS, "state": "ready", "keyboards": 1, "playing": 1})
        )

    def test_shows_macros_and_their_state(self):
        self.assertEqual(self.macros.property("state"), "ready")
        self.assertEqual(list(self.macros.property("recorded")), ["1"])
        self.assertEqual(self.macros.property("status")["keyboards"], 1)
        self.macros.status_changed("nonsense")
        self.assertEqual(self.macros.property("status")["playing"], 1)

    def test_a_saved_macro_joins_the_others(self):
        saved = []
        self.macros.saved.connect(lambda: saved.append(True))
        self.macros.saveMacro("2", json.dumps(MACRO))
        method, (text,), *_ = self.macros.calls[0]
        self.assertEqual((method, set(json.loads(text)["macros"])), ("SaveMacros", {"1", "2"}))
        self.macros.answer()
        self.assertEqual(saved, [True])

    def test_a_refused_macro_is_not_shown_as_saved(self):
        self.macros.saveMacro("2", json.dumps(MACRO))
        self.macros.fail("org.freedesktop.DBus.Error.InvalidArgs", "No.")
        self.assertEqual(self.macros.property("error"), "No.")
        self.assertEqual(list(self.macros.property("recorded")), ["1"])

    def test_a_deleted_macro_can_be_put_back(self):
        self.macros.remove("1")
        self.macros.answer()
        self.assertEqual(self.macros.property("removed"), "1")
        self.macros.answer(document({}))
        self.macros.undoRemove()
        self.assertEqual(json.loads(self.macros.calls[0][1][0])["macros"], {"1": MACRO})
        self.macros.answer()
        self.assertEqual(self.macros.property("removed"), "")

    def test_a_missing_service_and_a_broken_file_are_told_apart(self):
        self.macros.load()
        self.macros.fail("org.freedesktop.DBus.Error.ServiceUnknown", "x")
        self.assertEqual(self.macros.property("state"), "missing")
        self.macros.calls.clear()
        self.macros.load()
        self.macros.fail("org.freedesktop.DBus.Error.Failed", "Broken.")
        self.assertEqual(
            (self.macros.property("state"), self.macros.property("problem")),
            ("invalid", "Broken."),
        )

    def test_the_agent_knows_when_something_is_recorded(self):
        window = FakeWindow()
        self.macros.recorder.start(window, "keyboard")
        self.macros.recorder.stop()
        self.assertEqual(
            [call[:2] for call in self.macros.calls],
            [("SetRecording", [True]), ("SetRecording", [False])],
        )


class RecorderTest(unittest.TestCase):
    def setUp(self):
        self.now = 0.0
        self.recorder = Recorder(clock=lambda: self.now)
        self.window = FakeWindow()
        self.results = []
        self.recorder.finished.connect(
            lambda text, reason: self.results.append((json.loads(text), reason))
        )

    def key(self, code, pressed, after=0.01, repeat=False):
        self.now += after
        kind = QEvent.Type.KeyPress if pressed else QEvent.Type.KeyRelease
        event = QKeyEvent(kind, 0, Qt.KeyboardModifier.NoModifier, code + 8, 0, 0, "", repeat)
        return QCoreApplication.sendEvent(self.window, event)

    def mouse(self, kind, x, y, button=Qt.MouseButton.NoButton, after=0.05):
        self.now += after
        place = QPointF(x, y)
        event = QMouseEvent(
            kind, place, place, place, button, button, Qt.KeyboardModifier.NoModifier
        )
        QCoreApplication.sendEvent(self.window, event)

    def state(self):
        return self.recorder.property("state")

    def test_keys_are_recorded_until_escape(self):
        self.recorder.start(self.window, "keyboard")
        self.key(28, False)
        self.key(A, True, after=2)
        self.key(A, True, repeat=True)
        self.key(NUMPAD_1, True)
        self.assertIn("Number pad", self.recorder.property("hint"))
        self.key(A, False)
        self.key(ESCAPE, True)
        ((events, reason),) = self.results
        self.assertEqual(
            [(e["code"], e["pressed"], e["delay"]) for e in events], [(A, True, 0), (A, False, 30)]
        )
        self.assertEqual((reason, self.state()), ("", "idle"))
        self.key(A, True)
        self.assertEqual(self.recorder.property("count"), 0)

    def test_everything_that_is_down_comes_up(self):
        self.recorder.start(self.window, "keyboard")
        for code, pressed in ((CTRL, True), (A, True), (A, False), (56, True), (ESCAPE, True)):
            self.key(code, pressed)
        events = self.results[0][0]
        self.assertEqual(
            [(e["code"], e["pressed"]) for e in events],
            [(CTRL, True), (A, True), (A, False), (CTRL, False)],
        )

    def test_another_window_ends_the_recording(self):
        self.recorder.start(self.window, "keyboard")
        self.key(A, True)
        self.key(A, False)
        self.window.active = False
        self.window.activeChanged.emit()
        ((events, reason),) = self.results
        self.assertEqual((len(events), self.state()), (2, "idle"))
        self.assertIn("another window", reason)
        self.recorder.start(self.window, "keyboard")
        self.assertEqual(self.state(), "idle")

    def test_the_mouse_is_only_recorded_when_wanted(self):
        press = QEvent.Type.MouseButtonPress, QEvent.Type.MouseButtonRelease
        for inputs, expected in (
            ("keyboard", []),
            ("mouse", ["button", "button"]),
        ):
            self.results.clear()
            self.recorder.start(self.window, inputs)
            self.mouse(QEvent.Type.MouseMove, 1, 1)
            self.mouse(QEvent.Type.MouseMove, 9, 9)
            for kind in press:
                self.mouse(kind, 9, 9, Qt.MouseButton.RightButton)
            self.recorder.stop()
            self.assertEqual([event["type"] for event in self.results[0][0]], expected)

    def test_all_inputs_start_after_a_pause(self):
        self.recorder.start(self.window, "everything")
        self.key(A, True)
        self.assertEqual((self.state(), self.recorder.property("count")), ("preparing", 0))
        self.assertEqual(self.recorder.property("remaining"), 3)
        shown = []
        self.recorder.changed.connect(lambda: shown.append(self.recorder.property("remaining")))
        for _ in range(3):
            self.assertEqual(self.state(), "preparing")
            self.recorder._count_down()
        self.assertEqual((shown, self.state()), ([2, 1, 0], "recording"))
        self.mouse(QEvent.Type.MouseMove, 10, 10)
        self.mouse(QEvent.Type.MouseMove, 15, 8)
        self.recorder.stop()
        self.assertEqual(self.results[0][0], [{"type": "move", "x": 5, "y": -2, "delay": 0}])

    def test_escape_ends_the_countdown(self):
        self.recorder.start(self.window, "everything")
        self.key(ESCAPE, True)
        self.assertEqual((self.results, self.state()), ([([], "")], "idle"))
        self.assertFalse(self.recorder._preparing.isActive())

    def test_a_full_macro_ends_the_recording(self):
        self.recorder.start(self.window, "keyboard")
        for _ in range(MAX_EVENTS):
            self.key(A, True)
            self.key(A, False)
        ((events, reason),) = self.results
        self.assertLessEqual(len(events), MAX_EVENTS)
        self.assertIn(str(MAX_EVENTS), reason)


class RecordingTest(unittest.TestCase):
    def test_small_movements_are_joined_without_losing_any(self):
        recording = Recording(0)
        for step in range(101):
            recording.move(step / 1000, QPointF(step * 0.4, 0))
        events = recording.finish()
        self.assertLess(len(events), 8)
        self.assertEqual(sum(event["x"] for event in events), 40)

    def test_the_wheel_counts_whole_steps(self):
        recording = Recording(0)
        for _ in range(3):
            recording.turn(1, "vertical", 60)
        recording.turn(1, "horizontal", -240)
        self.assertEqual(
            [(event["axis"], event["steps"]) for event in recording.finish()],
            [("vertical", -1), ("horizontal", 2)],
        )


class MacroLabelsTest(unittest.TestCase):
    def test_names_match_llt(self):
        names = labels("Object.values(names)", "MacroLabels.js")
        self.assertEqual(set(names) - llt_names(), set())

    def test_keys_have_the_names_printed_on_them(self):
        shown = labels("[2, 13, 16, 30, 41, 43, 53, 68, 88, 200].map(keyName)", "MacroLabels.js")
        self.assertEqual(shown, ["1", "=", "Q", "A", "`", "\\", "/", "F10", "F12", "Key 200"])

    def test_a_macro_is_summed_up(self):
        macro = json.dumps({**MACRO, "repeat": 3})
        self.assertEqual(
            labels(f"summary({macro})", "MacroLabels.js"), "A\n20 ms · repeated 3 times"
        )

    def said(self, function, *arguments, **status):
        status = {**UNKNOWN_STATUS, "state": "ready", "listening": True, **status}
        values = ", ".join(json.dumps(value) for value in (status, *arguments))
        return labels(f"{function}({values})", "MacroLabels.js")

    def test_what_keeps_macro_keys_from_working_is_said(self):
        self.assertEqual(self.said("trouble", keyboards=1, occupied=1), "")
        self.assertEqual(self.said("trouble", listening=False), "")
        self.assertIn("No keyboard with a number pad", self.said("trouble"))
        self.assertIn("Another program", self.said("trouble", occupied=1, unusable=1))
        self.assertIn("its driver", self.said("trouble", unusable=1))
        self.assertEqual(self.said("trouble", message="Why.", keyboards=1), "Why.")

    def test_it_says_how_to_try_a_macro(self):
        ready = self.said("ready", "7", keyboards=1)
        self.assertIn("press 7 on the number pad.", ready)
        self.assertNotIn("left out", ready)
        self.assertIn("left out", self.said("ready", "7", keyboards=1, occupied=1))
        self.assertEqual(self.said("ready", "7", listening=False), "Macros are paused.")

    def test_a_deleted_macro_is_named(self):
        self.assertEqual(
            labels("['play-9', 'dance'].map(choiceName)", "MacroLabels.js"),
            ["Macro 9 (deleted)", "dance (missing)"],
        )


if __name__ == "__main__":
    unittest.main()
