import os
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest import mock

from PySide6.QtCore import QCoreApplication
from PySide6.QtGui import QIcon
from PySide6.QtWidgets import QApplication

import identity
from autostart import Autostart
from labels import Labels
from notifications import Notifier
from settings import Settings
from test_main import FakeBackend, status
from tray import Tray

REPOSITORY = Path(__file__).resolve().parent.parent
CUSTOM = '{"on": false, "blocked": null, "active": "A", "presets": [{"name": "A"}, {"name": "B & C"}]}'


def setUpModule():
    global application
    application = QCoreApplication.instance() or QApplication([])


def power_status(value, blocked=None):
    choices = [
        {"value": "quiet", "blocked": None},
        {"value": "extreme", "blocked": blocked},
        {"value": "godmode", "blocked": blocked},
    ]
    return {
        **status("off"),
        "features": [{"id": "power-mode", "value": value, "choices": choices, "requested": None}],
    }


class TemporaryConfig(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.config = Path(folder.name)
        changed = mock.patch.dict(os.environ, {"XDG_CONFIG_HOME": folder.name})
        changed.start()
        self.addCleanup(changed.stop)


class SettingsTest(TemporaryConfig):
    def test_settings_survive_a_restart(self):
        settings = Settings()
        self.assertFalse(settings.get("keep-in-tray"))
        settings.set("keep-in-tray", True)
        settings.set("window-width", 900)
        again = Settings()
        self.assertIs(again.get("keep-in-tray"), True)
        self.assertEqual(again.get("window-width"), 900)
        self.assertTrue((self.config / "linux-legion-toolkit" / "settings.ini").exists())

    def test_damaged_values_fall_back_to_the_defaults(self):
        path = self.config / "settings.ini"
        path.write_text("[General]\nwindow-width=wide\nnotify-power-mode=perhaps\n")
        settings = Settings(path)
        self.assertEqual(settings.get("window-width"), 0)
        self.assertIs(settings.get("notify-power-mode"), True)

    def test_says_when_a_change_cannot_be_saved(self):
        (self.config / "file").write_text("")
        settings = Settings(self.config / "file" / "settings.ini")
        settings.set("keep-in-tray", True)
        self.assertIs(settings.get("keep-in-tray"), True)
        self.assertIn("could not be written", settings.problem)


class AutostartTest(TemporaryConfig):
    def setUp(self):
        super().setUp()
        self.autostart = Autostart()
        self.entry = self.config / "autostart" / f"{identity.APP_ID}.desktop"

    def test_writes_and_removes_the_entry(self):
        self.assertFalse(self.autostart.enabled)
        self.autostart.set(True)
        self.assertIn("Exec=llt-gui --background\n", self.entry.read_text())
        self.assertTrue(Autostart().enabled)
        self.autostart.set(False)
        self.assertFalse(self.entry.exists())
        self.assertFalse(self.autostart.enabled)

    def test_respects_an_entry_switched_off_elsewhere(self):
        self.autostart.set(True)
        self.entry.write_text(self.entry.read_text() + "Hidden=true\n")
        self.autostart.refresh()
        self.assertFalse(self.autostart.enabled)

    def test_explains_a_failure(self):
        (self.config / "autostart").write_text("")
        self.autostart.set(True)
        self.assertFalse(self.autostart.enabled)
        self.assertIn("Autorun was not changed", self.autostart.problem)


class NotifierTest(TemporaryConfig):
    def setUp(self):
        super().setUp()
        self.backend = FakeBackend()
        self.window_open = True
        self.shown = []
        self.notifier = Notifier(
            self.backend, Labels(application), lambda: self.window_open, None
        )
        for popup in ("_power_mode", "_charger", "_problem"):
            fake = mock.Mock(show=lambda *texts: self.shown.append(texts))
            setattr(self.notifier, popup, fake)

    def test_announces_changes_from_elsewhere(self):
        self.notifier.power_mode_changed("quiet")
        self.assertEqual(self.shown, [("Power Mode: Quiet",)])
        self.backend.settings.set("notify-power-mode", False)
        self.notifier.power_mode_changed("balance")
        self.assertEqual(len(self.shown), 1)

    def test_stays_quiet_about_changes_made_in_the_window(self):
        self.backend.setFeature("power-mode", "quiet")
        self.notifier.power_mode_changed("quiet")
        self.assertEqual(self.shown, [])
        self.notifier.power_mode_changed("quiet")
        self.assertEqual(len(self.shown), 1)

    def test_a_failed_change_does_not_hide_a_later_one(self):
        self.backend.customMode.apply("Gaming")
        self.backend.fail("org.freedesktop.DBus.Error.Failed", "It did not work.")
        self.notifier.power_mode_changed("godmode")
        self.assertEqual(self.shown, [("Power Mode: Custom",)])

    def test_confirms_changes_made_without_the_window(self):
        self.window_open = False
        self.backend.customMode.apply("Gaming")
        self.notifier.power_mode_changed("godmode")
        self.assertEqual(self.shown, [("Power Mode: Custom",)])

    def test_reports_a_refused_change_without_the_window(self):
        self.window_open = False
        self.backend.setFeature("power-mode", "extreme")
        self.backend.fail("org.freedesktop.DBus.Error.Failed", "Power Mode was not changed.")
        self.assertEqual(self.shown, [(identity.APP_NAME, "Power Mode was not changed.")])

    def test_charger_notifications_are_optional(self):
        self.notifier.upower_changed("", {"OnBattery": True}, [])
        self.assertEqual(self.shown, [])
        self.backend.settings.set("notify-charger", True)
        self.notifier.upower_changed("", {"OnBattery": True}, [])
        self.notifier.upower_changed("", {"LidIsClosed": True}, [])
        self.notifier.upower_changed("", {"OnBattery": False}, [])
        self.assertEqual(self.shown, [("AC adapter connected",)])

    def test_a_low_wattage_charger_has_its_own_setting(self):
        self.assertFalse(self.backend.settings.get("notify-charger"))
        self.notifier.low_wattage_charger_connected()
        self.assertEqual([title for title, _ in self.shown], ["AC adapter connected (Low wattage)"])
        self.backend.settings.set("notify-charger", True)
        self.backend.settings.set("notify-weak-charger", False)
        self.notifier.low_wattage_charger_connected()
        self.assertEqual(len(self.shown), 1)


class TrayTest(TemporaryConfig):
    def setUp(self):
        super().setUp()
        self.backend = FakeBackend()
        self.tray = Tray(self.backend, Labels(application), QIcon())

    def show_status(self, *arguments):
        self.backend._show_status(power_status(*arguments))

    def entries(self, menu):
        return [
            (action.text(), action.isChecked(), action.isEnabled())
            for action in menu.actions()
            if not action.isSeparator()
        ]

    def test_says_when_the_service_is_missing(self):
        self.backend._set("state", "missing")
        self.assertTrue(self.tray._unavailable.isVisible())
        self.assertFalse(self.tray._modes.menuAction().isVisible())

    def test_blocked_modes_are_disabled_with_the_reason(self):
        self.show_status("quiet", "Needs the power adapter")
        self.assertEqual(
            self.entries(self.tray._modes),
            [
                ("Quiet", True, True),
                ("Extreme", False, False),
                ("Custom", False, False),
                ("Extreme, Custom: Needs the power adapter", False, False),
            ],
        )

    def test_a_refused_choice_leaves_the_real_mode_checked(self):
        self.show_status("quiet")
        self.tray._modes.actions()[1].trigger()
        self.assertEqual(self.backend.calls[-1][:2], ("SetFeature", ["power-mode", "extreme"]))
        self.backend.calls.pop()[3]("error", "refused")
        self.assertEqual(self.entries(self.tray._modes)[0], ("Quiet", True, True))
        self.assertEqual(self.entries(self.tray._modes)[1], ("Extreme", False, True))

    def test_a_preset_picked_during_a_request_is_applied_afterwards(self):
        self.show_status("quiet")
        self.backend.customMode.load()
        self.backend.answer(CUSTOM)
        self.assertEqual(
            self.entries(self.tray._presets), [("A", False, True), ("B && C", False, True)]
        )
        self.backend.customMode.load()
        self.tray._presets.actions()[1].trigger()
        self.backend.answer(CUSTOM)
        self.assertEqual(self.backend.calls[-1][:2], ("ApplyPreset", ["B & C"]))


class VersionTest(unittest.TestCase):
    def test_app_and_service_have_the_same_version(self):
        workspace = tomllib.loads((REPOSITORY / "Cargo.toml").read_text())
        self.assertEqual(workspace["workspace"]["package"]["version"], identity.VERSION)


if __name__ == "__main__":
    unittest.main()
