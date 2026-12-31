import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import report
from test_pages import PageTest, setUpModule

FULL = {
    "machine": {
        "vendor": "LENOVO",
        "machine_type": "83KY",
        "model": "Legion 7 16IAX10",
        "bios": "RXCN79WW",
        "series": "Legion 7",
        "generation": 10,
    },
    "features": [
        {
            "id": "hybrid-mode",
            "value": "on",
            "choices": [
                {"value": "on", "blocked": None},
                {"value": "onauto", "blocked": "Can freeze Linux"},
            ],
        }
    ],
    "limits": [
        {"id": "ppt_pl1_spl", "value": 70, "range": {"min": 50, "max": 110, "step": 1}},
        {"id": "ppt_pl1_tau", "value": 56, "range": None},
    ],
    "fans": [
        {"name": "Fan 1", "rpm": 2300, "max_rpm": 5700},
        {"name": "Fan 2", "rpm": 0, "max_rpm": None},
    ],
    "temperatures": [{"name": "CPU", "celsius": 57.4}, {"name": "GPU", "celsius": None}],
    "battery": {"cycles": 200, "packs": [{"manufacturer": "COSMX"}]},
    "problems": ["battery: unexpected value"],
    "driver": "ready",
}


class ReportTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)

    def add_device(self, name, identity):
        device = self.root / "sys/class/hidraw" / name / "device"
        device.mkdir(parents=True)
        (device / "uevent").write_text(f"DRIVER=hid\nHID_ID={identity}\nHID_UNIQ=SERIAL\n")

    def test_has_what_is_needed_to_support_a_laptop(self):
        self.add_device("hidraw0", "0003:0000048D:0000C197")
        self.add_device("hidraw1", "0003:0000048D:0000C197")
        self.add_device("hidraw2", "0003:0000046D:0000C52B")
        lines = report.compose(FULL, "0.1.0", self.root).splitlines()
        for line in (
            "Legion 7 16IAX10 (83KY), BIOS RXCN79WW",
            "Driver legion_laptop: ready",
            "Lighting controller: 048D:C197",
            "  hybrid-mode: on [on, onauto (blocked)]",
            "  ppt_pl1_spl: 70 [50..110]",
            "  ppt_pl1_tau: 56 [fixed]",
            "  Fan 1: 2300 of 5700 RPM",
            "  Fan 2: 0 RPM",
            "  CPU: 57 °C",
            "  GPU: inactive",
            "  battery: unexpected value",
        ):
            self.assertIn(line, lines)

    def test_leaves_out_what_is_private(self):
        self.add_device("hidraw0", "0003:0000048D:0000C197")
        private = {"USER": "somebody", "HOME": "/home/somebody", "HOSTNAME": "my-laptop"}
        with mock.patch.dict(os.environ, private):
            text = report.compose(FULL, "", self.root)
        for word in ("somebody", "my-laptop", "SERIAL", "COSMX", "cycles"):
            self.assertNotIn(word, text)

    def test_empty_parts_are_named(self):
        bare = {**FULL, "features": [], "limits": [], "fans": [], "temperatures": []}
        text = report.compose({**bare, "problems": [], "driver": None}, "", self.root)
        self.assertEqual(text.count("  none"), 4)
        self.assertIn("Driver legion_laptop: unknown", text)
        self.assertIn("Lighting controller: none", text)

    def test_desktop(self):
        self.assertEqual(report.desktop({}), "unknown")
        known = {"XDG_CURRENT_DESKTOP": "KDE", "XDG_SESSION_TYPE": "wayland"}
        self.assertEqual(report.desktop(known), "KDE on wayland")

    def test_form_exists(self):
        name = report.FORM.partition("template=")[2]
        forms = Path(__file__).resolve().parent.parent / ".github" / "ISSUE_TEMPLATE"
        self.assertTrue((forms / name).is_file())


class ReportDialogTest(PageTest):
    def test_needs_the_service_and_then_shows_the_text(self):
        self.open("SettingsPage")
        self.assertFalse(self.backend.report.create())
        self.backend._show_status(FULL)
        self.assertTrue(self.backend.report.create())
        self.assertIn("83KY", self.backend.report.text)


if __name__ == "__main__":
    unittest.main()
