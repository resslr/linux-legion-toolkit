import io
import os
import tarfile
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from PySide6.QtCore import QCoreApplication
from PySide6.QtWidgets import QApplication

import identity
import services
from autostart import Autostart, entry
from services import Services, appimage, packed

FILE = "/home/me/My Apps/toolkit.AppImage"
PKEXEC = """#!/bin/sh
echo "$@" > {folder}/arguments
cat > {folder}/received
echo "first line" >&2
echo "the reason" >&2
exit {code}
"""


def setUpModule():
    global application
    application = QCoreApplication.instance() or QApplication([])


class ServicesTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.bundle = self.folder / "bundle"
        for name in ("AppRun", "data/install.sh", "target/release/lltd", "gui/main.py"):
            file = self.bundle / name
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(name)
        self.services = Services(FILE, self.bundle)

    def run_with(self, code, action="install"):
        program = self.folder / "pkexec"
        program.write_text(PKEXEC.format(folder=self.folder, code=code))
        program.chmod(0o755)
        ended = []
        self.services.finished.connect(lambda: ended.append(True))
        with mock.patch.object(services.shutil, "which", return_value=str(program)):
            getattr(self.services, action)()
        self.assertTrue(self.services.busy)
        deadline = time.monotonic() + 10
        while not ended and time.monotonic() < deadline:
            application.processEvents()
            time.sleep(0.005)
        self.assertTrue(ended)
        self.assertFalse(self.services.busy)

    def test_only_an_appimage_offers_the_services(self):
        self.assertEqual(appimage({"APPIMAGE": FILE}, self.bundle), FILE)
        self.assertEqual(appimage({}, self.bundle), "")
        self.assertEqual(appimage({"APPIMAGE": FILE}, self.folder), "")
        self.assertFalse(Services("", self.bundle).bundled)

    def test_packs_the_installer_and_the_programs_for_root(self):
        with tarfile.open(fileobj=io.BytesIO(packed(self.bundle))) as archive:
            names = archive.getnames()
            self.assertIn("data/install.sh", names)
            self.assertIn("target/release/lltd", names)
            self.assertNotIn("gui/main.py", names)
            self.assertEqual({entry.uid for entry in archive}, {0})

    def test_installs_what_was_packed(self):
        self.run_with(0)
        self.assertEqual((self.folder / "received").read_bytes(), packed(self.bundle))
        self.assertTrue((self.folder / "arguments").read_text().endswith("sh services\n"))
        self.assertEqual(self.services.problem, "")

    def test_a_closed_password_dialog_is_no_problem(self):
        self.run_with(services.DISMISSED)
        self.assertEqual(self.services.problem, "")

    def test_a_failure_shows_the_last_line(self):
        self.run_with(1)
        self.assertIn("not installed completely: the reason", self.services.problem)
        self.run_with(1, "remove")
        self.assertIn("not removed completely: the reason", self.services.problem)

    def test_without_a_password_dialog_it_names_the_command(self):
        self.run_with(services.UNAVAILABLE)
        self.assertIn(f"sudo '{FILE}' --install-services", self.services.problem)
        with mock.patch.object(services.shutil, "which", return_value=None):
            self.services.remove()
        self.assertIn(f"sudo '{FILE}' --remove-services", self.services.problem)

    def test_compares_versions_only_in_an_appimage(self):
        self.assertTrue(self.services.isOutdated("0.0.1"))
        self.assertFalse(self.services.isOutdated(identity.VERSION))
        self.assertFalse(self.services.isOutdated(""))
        self.assertFalse(Services("", self.bundle).isOutdated("0.0.1"))


class AutostartFileTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.path = self.folder / f"{identity.APP_ID}.desktop"

    def test_starts_the_file(self):
        Autostart(self.folder, FILE).set(True)
        text = self.path.read_text()
        self.assertIn(f'Exec="{FILE}" --background\n', text)
        self.assertIn(f"TryExec={FILE}\n", text)

    def test_escapes_special_characters(self):
        self.assertIn('Exec="/a\\\\$b%%c" --background\n', entry("/a$b%c"))

    def test_follows_a_moved_file(self):
        Autostart(self.folder, "/old/toolkit.AppImage").set(True)
        Autostart(self.folder, FILE)
        self.assertEqual(self.path.read_text(), entry(FILE))

    def test_leaves_the_installed_app_alone(self):
        Autostart(self.folder, "").set(True)
        with mock.patch("autostart.shutil.which", return_value="/usr/local/bin/llt-gui"):
            Autostart(self.folder, FILE)
        self.assertEqual(self.path.read_text(), entry(""))

    def test_does_not_switch_it_on(self):
        Autostart(self.folder, FILE)
        self.assertFalse(self.path.exists())


if __name__ == "__main__":
    unittest.main()
