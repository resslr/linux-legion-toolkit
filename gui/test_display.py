import json
import unittest

from display import Display
from test_labels import labels
from test_pages import PageTest, setUpModule

FAILED = "org.freedesktop.DBus.Error.Failed"


def shown(rate="240", problem=None):
    choices = [{"value": hertz, "label": f"{hertz} Hz", "blocked": None} for hertz in ("60", "240")]
    features = [{"id": "refresh-rate", "value": rate, "choices": choices}] if rate else []
    return json.dumps({"features": features, "turns_off": True, "problem": problem})


class FakeDisplay(Display):
    def __init__(self):
        super().__init__(bus=None)
        self.calls = []
        self.told = []
        self.refused.connect(self.told.append)

    def _call(self, method, arguments, timeout, on_success, on_error):
        self.calls.append((method, arguments, on_success, on_error))

    def answer(self, *arguments):
        self.calls.pop(0)[2](list(arguments))

    def fail(self, name, message=""):
        self.calls.pop(0)[3](name, message)

    def methods(self):
        return [call[0] for call in self.calls]

    def rate(self):
        return self._get("features")["refresh-rate"]["value"]


class DisplayTest(unittest.TestCase):
    def setUp(self):
        self.display = FakeDisplay()
        self.display.load()
        self.display.answer(shown())

    def test_a_change_is_read_back_before_the_next_one(self):
        self.display.setFeature("refresh-rate", "60")
        self.display.turnOff()
        self.assertEqual(self.display.calls[0][:2], ("SetDisplay", ["refresh-rate", "60"]))
        self.assertEqual(self.display.methods(), ["SetDisplay"])
        self.display.answer()
        self.assertEqual(self.display._get("pending"), {"refresh-rate": "60"})
        self.display.answer(shown("60"))
        self.assertEqual(self.display._get("pending"), {})
        self.assertEqual(self.display.rate(), "60")

    def test_an_answer_from_before_a_change_is_not_shown(self):
        self.display.load()
        self.display.setFeature("refresh-rate", "60")
        self.display.load()
        self.display.answer(shown("240"))
        self.assertEqual(self.display._get("pending"), {"refresh-rate": "60"})
        self.display.answer()
        self.assertEqual(self.display.methods(), ["GetDisplay"])
        self.display.answer(shown("60"))
        self.assertEqual(self.display.rate(), "60")

    def test_a_late_old_answer_is_asked_for_again(self):
        self.display.load()
        self.display.setFeature("refresh-rate", "60")
        old, change = self.display.calls
        self.display.calls.clear()
        change[2]([])
        old[2]([shown("240")])
        self.assertEqual(self.display.methods(), ["GetDisplay"])
        self.display.answer(shown("60"))
        self.assertEqual(self.display.rate(), "60")

    def test_a_refused_change_is_explained_and_undone(self):
        self.display.setFeature("refresh-rate", "60")
        self.display.fail(FAILED, "It cannot run at 60 Hz.")
        self.display.answer(shown())
        self.assertEqual(self.display.told, ["It cannot run at 60 Hz."])
        self.assertEqual((self.display.rate(), self.display._get("pending")), ("240", {}))
        self.display.turnOff()
        self.display.fail("org.freedesktop.DBus.Error.ServiceUnknown")
        self.assertIn("automation service", self.display.told[1])

    def test_without_the_service_nothing_is_offered(self):
        for answer in ("nonsense", "{}", "[]"):
            self.display.load()
            self.display.answer(answer)
            self.assertEqual(self.display._get("features"), {})
            self.assertFalse(self.display._get("turnsOff"))
        self.display.load()
        self.display.answer(shown())
        self.display.load()
        self.display.fail("org.freedesktop.DBus.Error.UnknownMethod")
        self.assertEqual(self.display._get("features"), {})


class DashboardTest(PageTest):
    def setUp(self):
        super().setUp()
        self.open("DashboardPage")

    def test_the_display_is_shown_as_soon_as_it_is_known(self):
        self.assertFalse(self.on_page("displayGroup.visible"))
        self.backend.display._loading = False
        self.on_page("lookAtDisplay()")
        self.assertEqual(self.backend.waiting(), [("GetDisplay", [])])
        self.backend.answer(shown())
        self.assertTrue(self.on_page("displayHas('refresh-rate')"))
        self.assertFalse(self.on_page("displayHas('hdr')"))
        self.assertTrue(self.on_page("turnOff.visible || display.turnsOff"))

    def test_it_is_read_again_after_an_action_ran_but_not_on_other_pages(self):
        self.backend.display._loading = False
        self.backend.automation.settled.emit()
        self.assertEqual(self.backend.waiting(), [("GetDisplay", [])])
        self.backend.answer(shown())
        self.page.setProperty("active", False)
        self.backend.automation.settled.emit()
        self.assertEqual(self.backend.waiting(), [])

    def test_a_refused_change_is_told_like_every_other(self):
        self.backend.display._loading = False
        self.backend.display.setFeature("hdr", "on")
        self.backend.fail(FAILED, "HDR did not turn on.")
        self.assertEqual(self.backend._get("notice"), "HDR did not turn on.")


class PressedKeyTest(unittest.TestCase):
    CATALOG = {
        "triggers": [
            {"type": "special-key", "fields": [{"id": "key", "choices": [{"value": "star"}, {"value": "menu"}]}]}
        ]
    }

    def pressed(self, key, *triggers):
        call = f"withPressedKey({json.dumps(triggers)}, {json.dumps(key)}, {json.dumps(self.CATALOG)})"
        return labels(call, "AutomationLabels.js")

    def test_a_pressed_key_is_chosen_where_one_is_wanted(self):
        star, menu = ({"type": "special-key", "key": key} for key in ("star", "menu"))
        lid = {"type": "lid-opened"}
        self.assertEqual(self.pressed("menu", star, lid), [menu, lid])
        self.assertEqual(self.pressed("menu", star, star), [star, menu])
        for key, triggers in (("star", [star]), ("other", [star]), ("menu", [lid])):
            self.assertIsNone(self.pressed(key, *triggers))


if __name__ == "__main__":
    unittest.main()
