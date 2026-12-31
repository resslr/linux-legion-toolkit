import unittest

from test_main import FakeBackend


class KeyboardTest(unittest.TestCase):
    def setUp(self):
        self.backend = FakeBackend()
        self.keyboard = self.backend.keyboard

    def test_lighting_changes_are_confirmed_by_the_keyboard(self):
        applied = []
        self.keyboard.applied.connect(applied.append)
        self.keyboard.setBrightness(4)
        self.keyboard.setProfile(2)
        self.assertEqual(self.backend.waiting(), [("SetBrightness", [4])])
        self.backend.answer('{"brightness": 4}')
        self.assertEqual(self.keyboard.lighting, {"brightness": 4})
        self.assertEqual(applied, ["SetBrightness"])

    def test_requests_during_a_lighting_change_are_queued(self):
        self.keyboard.setBrightness(4)
        self.assertFalse(self.keyboard.locked)
        self.keyboard.setBrightness(5)
        self.keyboard.setBrightness(6)
        self.keyboard.setProfile(2)
        self.assertTrue(self.keyboard.locked)
        self.backend.answer('{"brightness": 4}')
        self.assertEqual(self.backend.waiting(), [("SetBrightness", [6])])
        self.backend.answer('{"brightness": 6}')
        self.assertTrue(self.keyboard.locked)
        self.assertEqual(self.backend.waiting(), [("SetProfile", [2])])
        self.backend.fail("org.freedesktop.DBus.Error.Failed", "no answer")
        self.assertEqual(self.backend.calls, [])
        self.assertFalse(self.keyboard.locked)
        self.assertFalse(self.keyboard.loading)

    def test_the_logo_is_switched_like_a_profile(self):
        self.keyboard.setLogo(True)
        self.assertTrue(self.keyboard.locked)
        self.assertEqual(self.backend.waiting(), [("SetLogo", [True])])
        self.backend.answer('{"logo": true}')
        self.assertFalse(self.keyboard.locked)
        self.assertEqual(self.keyboard.lighting, {"logo": True})

    def test_failed_lighting_change_keeps_the_known_state(self):
        self.keyboard.load()
        self.backend.answer('{"brightness": 9}')
        self.keyboard.setEffects(6, "[]")
        self.backend.fail("org.freedesktop.DBus.Error.Failed", "keyboard lighting: no answer")
        self.assertEqual(self.keyboard.lighting, {"brightness": 9})
        self.assertIn("no answer", self.keyboard.error)
        self.assertFalse(self.keyboard.loading)


if __name__ == "__main__":
    unittest.main()
