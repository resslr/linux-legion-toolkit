import unittest

from test_main import FakeBackend


class CustomModeTest(unittest.TestCase):
    def setUp(self):
        self.backend = FakeBackend()
        self.custom = self.backend.customMode

    def test_presets_are_saved_and_failures_keep_the_known_state(self):
        saved = []
        self.custom.saved.connect(saved.append)
        self.custom.save("", '{"name": "Gaming"}', True)
        self.assertEqual(self.backend.calls[0][:2], ("SavePreset", ["", '{"name": "Gaming"}', True]))
        self.custom.apply("Other")
        self.assertEqual(len(self.backend.calls), 1)
        self.backend.answer('{"active": "Gaming"}')
        self.assertEqual(saved, ["Gaming"])
        self.assertEqual(self.backend.calls.pop()[0], "GetStatus")
        self.custom.apply("Other")
        self.backend.fail("org.freedesktop.DBus.Error.Failed", "went back to balance mode")
        self.assertEqual(self.custom.state, {"active": "Gaming"})
        self.backend.calls = [call for call in self.backend.calls if call[0] == "GetCustomMode"]
        self.backend.answer('{"active": "Gaming", "on": false}')
        self.assertEqual(self.custom.state["on"], False)
        self.assertIn("went back", self.custom.error)
        self.assertFalse(self.custom.busy)


if __name__ == "__main__":
    unittest.main()
