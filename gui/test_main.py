import unittest

import main


def status(value):
    return {
        "machine": {"model": "Legion"},
        "features": [{"id": "fn-lock", "value": value, "choices": []}],
        "limits": [],
        "fans": [],
        "temperatures": [],
        "battery": None,
        "problems": [],
    }


class FakeBackend(main.Backend):
    def __init__(self):
        super().__init__(bus=None)
        self.calls = []

    def _call(self, method, arguments, timeout, on_success, on_error):
        self.calls.append((method, arguments, on_success, on_error))

    def answer(self, *arguments):
        self.calls.pop(0)[2](list(arguments))

    def fail(self, name, message):
        self.calls.pop(0)[3](name, message)

    def waiting(self):
        return [call[:2] for call in self.calls]

    def fn_lock(self):
        return self._get("features")["fn-lock"]["value"]


class BackendTest(unittest.TestCase):
    def setUp(self):
        self.backend = FakeBackend()
        self.backend.refresh()
        self.backend.answer(main.json.dumps(status("off")))

    def test_shows_status(self):
        self.assertEqual(self.backend._get("state"), "ready")
        self.assertEqual(self.backend.fn_lock(), "off")

    def test_outdated_status_does_not_undo_a_change(self):
        self.backend.refresh()
        self.backend.setFeature("fn-lock", "on")
        stale, change = self.backend.calls
        self.backend.calls.clear()
        change[2]([])
        stale[2]([main.json.dumps(status("off"))])
        self.assertEqual(self.backend.fn_lock(), "on")
        self.assertEqual([call[0] for call in self.backend.calls], ["GetStatus"])

    def test_refused_change_is_explained(self):
        self.backend.setFeature("fn-lock", "on")
        self.assertEqual(self.backend._get("pending"), {"fn-lock": "on"})
        self.backend.fail("org.freedesktop.DBus.Error.AccessDenied", "not authorized")
        self.assertEqual(self.backend._get("pending"), {})
        self.assertEqual(self.backend._get("notice"), "not authorized")
        self.assertEqual(self.backend.fn_lock(), "off")

    def test_connection_problems_are_explained(self):
        for name, expected in [
            ("ServiceUnknown", "sudo systemctl start lltd"),
            ("NoReply", "Check here"),
            ("UnknownMethod", "Install the current version"),
            ("Failed", "without a reason"),
        ]:
            self.backend.setFeature("fn-lock", "on")
            self.backend.fail(f"org.freedesktop.DBus.Error.{name}", "")
            self.assertIn(expected, self.backend._get("notice"))
            self.backend.calls.clear()
            self.backend._refreshing = False

    def test_gpu_mode_keeps_its_value_until_the_restart(self):
        gpu = {"id": "hybrid-mode", "value": "on", "choices": [], "requested": None}
        self.backend._set("features", {"hybrid-mode": gpu})
        self.backend.setFeature("hybrid-mode", "off")
        self.backend.answer()
        shown = self.backend._get("features")["hybrid-mode"]
        self.assertEqual((shown["value"], shown["requested"]), ("on", "off"))

    def test_repeated_clicks_send_one_change(self):
        self.backend.setFeature("fn-lock", "on")
        self.backend.setFeature("fn-lock", "off")
        self.assertEqual(len(self.backend.calls), 1)

    def test_custom_mode_is_read_again_when_the_power_mode_changes(self):
        def show(mode):
            shown = status("off")
            shown["features"].append({"id": "power-mode", "value": mode, "choices": []})
            self.backend.refresh()
            self.backend.answer(main.json.dumps(shown))
            return [call[0] for call in self.backend.calls]

        self.assertEqual(show("godmode"), [])
        self.backend.customMode.load()
        self.backend.answer('{"on": true}')
        self.assertEqual(show("godmode"), [])
        self.assertEqual(show("quiet"), ["GetCustomMode"])

    def test_broken_answers_do_not_crash(self):
        for answer in ("nonsense", "{}", "[]", "null"):
            self.backend.refresh()
            self.backend.answer(answer)
            self.assertEqual(self.backend._get("state"), "failed")

    def test_missing_service_is_recognized(self):
        self.backend.refresh()
        self.backend.fail("org.freedesktop.DBus.Error.ServiceUnknown", "")
        self.assertEqual(self.backend._get("state"), "missing")


if __name__ == "__main__":
    unittest.main()
