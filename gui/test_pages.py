import json
import os
import unittest

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from PySide6.QtCore import QCoreApplication, QObject, QUrl
from PySide6.QtQml import QQmlComponent, QQmlEngine, QQmlExpression, qmlContext
from PySide6.QtWidgets import QApplication

import main
from macros import UNKNOWN_STATUS
from test_main import FakeBackend

EFFECT = {"kind": "always", "keys": [1], "colors": ["#ffffff"], "color_mode": "custom"}

ENTER = """
(() => {
    function numberBox(item) {
        for (let i = 0; i < item.children.length; ++i) {
            const child = item.children[i]
            const found = child.up ? child : numberBox(child)
            if (found)
                return found
        }
    }

    const box = numberBox(root)
    box.value = WATTS
    box.valueModified()
    return box.value
})()
"""


def setUpModule():
    global application
    application = QCoreApplication.instance() or QApplication([])


def lighting(*effects):
    return json.dumps({"profile": 1, "keys": [1, 2], "rules": [], "effects": effects})


def custom_mode(watts):
    limit = {"id": "ppt_pl1_spl", "value": 70, "range": {"min": 50, "max": 110, "step": 5}}
    preset = {"name": "Default", "limits": {"ppt_pl1_spl": watts}, "fan_curve": None}
    return json.dumps({"on": False, "active": "Default", "limits": [limit], "presets": [preset]})


def clocks(core):
    return json.dumps({"offsets": {"core": core, "memory": 0}, "in_use": True, "limits": None})


class PageTest(unittest.TestCase):
    def setUp(self):
        self.backend = FakeBackend()
        self.engine = QQmlEngine()

    def open(self, name):
        source = QUrl.fromLocalFile(str(main.FOLDER / "qml" / f"{name}.qml"))
        self.component = QQmlComponent(self.engine, source)
        properties = {"backend": self.backend, "active": True}
        self.page = self.component.createWithInitialProperties(properties)
        self.assertIsNotNone(self.page, self.component.errorString())
        self.backend.calls.clear()

    def on_page(self, code):
        expression = QQmlExpression(qmlContext(self.page), self.page, code)
        result = expression.evaluate()
        self.assertFalse(expression.hasError(), expression.error().toString())
        return result[0] if isinstance(result, tuple) else result


class KeyboardPageTest(PageTest):
    def setUp(self):
        super().setUp()
        self.open("KeyboardPage")
        self.backend.keyboard.load()
        self.backend.answer(lighting(EFFECT))

    def deleted(self):
        return self.on_page("notices[1].visible")

    def test_a_deleted_effect_can_be_put_back_until_the_profile_is_restored(self):
        self.on_page("removeEffect(0)")
        self.backend.answer(lighting())
        self.assertTrue(self.deleted())
        self.backend.keyboard.restoreProfile(1)
        self.backend.answer(lighting(EFFECT))
        self.assertFalse(self.deleted())

    def test_a_refused_deletion_is_not_shown_as_done(self):
        self.on_page("removeEffect(0)")
        self.backend.fail("org.freedesktop.DBus.Error.Failed", "No.")
        self.backend.keyboard.dismissError()
        self.assertFalse(self.deleted())

    def test_discarding_an_edited_effect_asks_first(self):
        self.on_page("openEditor(0)")
        self.on_page("editor.kind = 'smooth'")
        self.on_page("leave()")
        self.assertTrue(self.page.property("editorOpen"))
        self.on_page("discardDialog.confirmed()")
        self.assertFalse(self.page.property("editorOpen"))

    def test_an_effect_being_applied_cannot_be_discarded(self):
        self.on_page("openEditor(-1)")
        self.on_page("saveEffect(null)")
        self.on_page("leave()")
        self.assertTrue(self.page.property("editorOpen"))


class OtherKeyboardsTest(PageTest):
    def setUp(self):
        super().setUp()
        self.open("KeyboardPage")
        self.backend.keyboard.load()

    def rgb(self, selected, sent=True):
        zones = ["#ff0000", "#00ff00", "#0000ff", "#ffffff"]
        preset = {"effect": "static", "speed": "slow", "brightness": "low", "zones": zones}
        return json.dumps(
            {"kind": "rgb", "selected": selected, "sent": sent, "presets": [preset] * 4}
        )

    def spectrum(self, kinds, **more):
        rules = [
            {"kind": "always", "whole_keyboard": False, "all_lights": False, "max_colors": 1},
            {"kind": "audio-bounce", "whole_keyboard": False, "all_lights": True, "max_colors": 0},
        ]
        effects = [{**EFFECT, "kind": kind, "keys": keys} for kind, keys in kinds]
        known = {"kind": "spectrum", "profile": 1, "keys": [1, 2], "rules": rules}
        return json.dumps({**known, "effects": effects, **more})

    def sent_kinds(self):
        ((method, arguments),) = self.backend.waiting()
        self.assertEqual(method, "SetEffects")
        return [effect["kind"] for effect in json.loads(arguments[1])]

    def test_an_edited_preset_is_kept_until_it_was_sent(self):
        self.backend.answer(self.rgb(2))
        self.assertFalse(self.on_page("presets.edited"))
        self.on_page("presets.setZone(1, '#123456')")
        self.assertTrue(self.on_page("presets.edited"))
        self.assertEqual(self.page.property("unsaved"), "a keyboard preset")
        self.on_page("savePreset()")
        ((method, arguments),) = self.backend.waiting()
        self.assertEqual((method, arguments[0]), ("EditRgbPreset", 2))
        contents = json.loads(arguments[1])
        self.assertEqual(set(contents), {"effect", "speed", "brightness", "zones"})
        self.assertEqual(contents["zones"][:2], ["#ff0000", "#123456"])
        self.backend.fail("org.freedesktop.DBus.Error.Failed", "No.")
        self.assertTrue(self.on_page("presets.edited"))
        self.on_page("savePreset()")
        self.backend.answer(self.rgb(2))
        self.assertFalse(self.on_page("presets.edited"))

    def test_off_has_nothing_to_edit(self):
        self.backend.answer(self.rgb(0))
        self.assertTrue(self.on_page("hasPresets && presets.preset === null"))
        self.assertFalse(self.page.property("hasZones"))

    def test_discarding_an_edited_preset_asks_first(self):
        self.backend.answer(self.rgb(2))
        self.on_page("presets.change('speed', 'fast')")
        self.on_page("leave()")
        self.assertTrue(self.on_page("presets.edited && discardDialog.action.length > 0"))
        self.on_page("discardDialog.confirmed()")
        self.assertFalse(self.on_page("presets.edited"))

    def test_an_audio_effect_replaces_the_others_and_is_replaced_by_them(self):
        self.backend.answer(self.spectrum([("always", [1]), ("always", [2])]))
        self.on_page("openEditor(-1)")
        self.on_page("editor.kind = 'audio-bounce'")
        self.assertFalse(self.on_page("editor.needsKeys"))
        self.on_page("saveEffect(editor.effect)")
        self.assertEqual(self.sent_kinds(), ["audio-bounce"])
        self.backend.answer(self.spectrum([("audio-bounce", [])]))
        self.on_page("openEditor(-1)")
        self.page.setProperty("selection", [1])
        self.assertEqual(self.on_page("displaced.length"), 1)
        self.on_page("saveEffect(editor.effect)")
        self.assertEqual(self.sent_kinds(), ["always"])

    def test_one_zone_needs_no_selection_and_takes_one_effect(self):
        self.backend.answer(self.spectrum([], layout="1-zone", keys=[1]))
        self.assertTrue(self.on_page("addButton.visible"))
        self.on_page("openEditor(-1)")
        self.assertFalse(self.on_page("editor.needsKeys"))
        self.on_page("closeEditor()")
        self.backend.keyboard.load()
        self.backend.answer(self.spectrum([("always", [1])], layout="1-zone", keys=[1]))
        self.assertFalse(self.on_page("addButton.visible"))

    def test_without_a_color_keyboard_nothing_is_asked(self):
        self.backend.answer(self.rgb(0))
        self.backend._set("lightingSupported", False)
        self.page.setProperty("active", False)
        self.page.setProperty("active", True)
        self.assertEqual(self.backend.waiting(), [])


class MacroPageTest(PageTest):
    A, B = ({"type": "key", "code": code, "pressed": True, "delay": 0} for code in (30, 48))

    def setUp(self):
        super().setUp()
        self.calls = []
        self.macros = self.backend.macros
        self.macros._call = lambda *call: self.calls.append(call)
        self.open("MacroPage")

    def show(self, macros, enabled=True, state="off", **status):
        self.macros._document = {"version": 1, "enabled": enabled, "macros": macros}
        self.macros._state = "ready"
        self.macros.changed.emit()
        self.macros.status_changed(
            json.dumps({**UNKNOWN_STATUS, "state": state, **status})
        )

    def record(self, *events, reason=""):
        self.macros.recorder.finished.emit(json.dumps(events), reason)

    def recorded(self):
        return json.loads(self.on_page("JSON.stringify(editor.draft.events)"))

    def notice(self, index):
        return self.on_page(f"notices[{index}].message")

    def test_macros_that_are_off_say_so_and_can_be_turned_on(self):
        self.show({}, enabled=False)
        self.assertEqual(self.notice(2), "")
        self.show({"7": {"events": [self.A]}}, enabled=False)
        self.assertIn("7 still types a 7", self.notice(2))
        self.assertIn("your password", self.notice(2))
        self.assertEqual(self.calls, [])
        self.on_page("notices[2].actions[0].trigger()")
        self.assertEqual(self.calls[0][:2], ("SetEnabled", [True]))
        self.assertEqual(self.notice(2), "")

    def test_no_recording_is_lost_without_an_undo(self):
        self.show({"7": {"events": [self.A]}})
        self.on_page("edit('7')")
        self.record(self.B, reason="Stopped.")
        self.assertEqual(self.recorded(), [self.B])
        self.assertIn("Stopped. The new recording replaced", self.notice(7))
        self.on_page("notices[7].actions[0].trigger()")
        self.assertEqual(self.recorded(), [self.A])
        self.assertFalse(self.page.property("edited"))
        self.record(self.A, self.B)
        for expected in ([self.A], [self.B]):
            self.on_page("editor.goTo(editor.place - 1)")
            self.assertEqual(self.recorded(), expected)
        for expected in ([self.A], [self.A, self.B]):
            self.on_page("notices[7].actions[1].trigger()")
            self.assertEqual(self.recorded(), expected)
        self.record()
        self.assertEqual(self.recorded(), [self.A, self.B])
        self.on_page("editor.goTo(1)")
        shown = self.recorded()
        self.on_page("editor.remember([], 'Cleared.')")
        self.on_page("editor.goTo(editor.place - 1)")
        self.assertEqual(self.recorded(), shown)
        self.assertEqual(self.on_page("editor.history.length"), 4)

    def test_discard_asks_like_escape(self):
        self.show({})
        self.on_page("edit('7')")
        self.record(self.A)
        self.on_page("leave()")
        self.assertTrue(self.page.property("editing"))
        self.on_page("discardDialog.confirmed()")
        self.assertFalse(self.page.property("editing"))

    def test_the_question_is_explained_before_a_new_recording_is_saved(self):
        self.show({"7": {"events": [self.A]}}, enabled=False)
        self.on_page("edit('7')")
        self.record(self.B)
        asks = "footer.children[1].message"
        self.assertEqual(self.on_page(asks), "")
        self.show({"7": {"events": [self.A]}})
        self.assertIn("asked for your password", self.on_page(asks))
        self.on_page("editor.goTo(0)")
        self.on_page("editor.edit({ repeat: 3 })")
        self.assertTrue(self.page.property("edited"))
        self.assertEqual(self.on_page(asks), "")

    def test_a_refusal_and_a_failure_can_be_tried_again(self):
        for state in ("failed", "not-allowed", "interrupted"):
            self.calls.clear()
            self.show({"7": {"events": [self.A]}}, state=state, message="No.")
            self.assertEqual(self.notice(4), "No.")
            self.on_page("notices[4].actions[0].trigger()")
            self.assertEqual(self.calls[0][0], "Allow")

    def test_a_missing_number_pad_is_only_said_while_macros_are_ready(self):
        macros = {"7": {"events": [self.A]}}
        self.show(macros, state="ready", listening=True)
        self.assertIn("No keyboard with a number pad", self.notice(5))
        self.show(macros, state="ready", listening=True, keyboards=1)
        self.assertEqual(self.notice(5), "")
        self.show(macros, state="starting")
        self.assertEqual(self.notice(5), "")

    def test_a_key_stays_lit_long_enough_to_be_seen(self):
        macros = {"7": {"events": [self.A]}}
        ready = {"state": "ready", "listening": True, "keyboards": 1}
        lit = "[0, 1].map(place => pad.keyAt(place).lit).join()"
        self.show(macros, **ready)
        self.assertEqual(self.on_page(lit), "false,false")
        self.show(macros, **ready, playing=7)
        self.show(macros, **ready)
        self.assertEqual(self.on_page(lit), "true,false")

    def test_the_example_is_the_macro_edited_last(self):
        self.show({number: {"events": [self.A]} for number in "79"}, state="ready")
        self.assertEqual(self.page.property("example"), "7")
        self.on_page("edit('9')")
        self.on_page("close()")
        self.assertEqual(self.page.property("example"), "9")


class CustomPageTest(PageTest):
    def setUp(self):
        super().setUp()
        self.open("CustomPage")
        self.show(70)

    def show(self, watts):
        self.backend.customMode.load()
        self.backend.answer(custom_mode(watts))

    def limit(self):
        return self.on_page("limits.ppt_pl1_spl")

    def test_a_preset_changed_elsewhere_is_shown_and_not_an_edit(self):
        self.show(65)
        self.assertEqual((self.limit(), self.page.property("edited")), (65, False))

    def test_own_edits_outlive_a_change_from_elsewhere(self):
        self.on_page("setLimit('ppt_pl1_spl', 90)")
        self.show(65)
        self.assertEqual((self.limit(), self.page.property("edited")), (90, True))

    def enter(self, watts):
        return self.on_page(ENTER.replace("WATTS", str(watts)))

    def test_the_number_box_returns_to_a_possible_value(self):
        self.assertEqual((self.enter(72), self.limit()), (70, 70))
        self.assertEqual((self.enter(78), self.limit()), (80, 80))


class GpuPageTest(PageTest):
    def setUp(self):
        super().setUp()
        self.open("GpuPage")
        self.show(50)

    def show(self, core):
        self.backend.calls.clear()
        self.backend.gpu.loadClocks()
        self.backend.answer(clocks(core))

    def test_offsets_changed_elsewhere_are_shown_and_not_an_edit(self):
        self.show(0)
        self.assertEqual((self.page.property("core"), self.page.property("edited")), (0, False))

    def test_own_edits_outlive_a_change_from_elsewhere(self):
        self.page.setProperty("core", 80)
        self.show(0)
        self.assertEqual((self.page.property("core"), self.page.property("edited")), (80, True))


class BatteryPageTest(PageTest):
    def test_time_only_passes_while_the_window_is_open(self):
        self.open("BatteryPage")
        timers = self.page.findChildren(QObject)
        (clock,) = (timer for timer in timers if timer.property("interval") == 30_000)
        self.assertFalse(clock.property("running"))
        self.backend.polling = True
        self.assertTrue(clock.property("running"))
        self.backend.polling = False
        self.assertFalse(clock.property("running"))


if __name__ == "__main__":
    unittest.main()
