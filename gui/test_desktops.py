import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from PySide6.QtCore import QCoreApplication, QObject, Qt, Signal
from PySide6.QtDBus import QDBusConnection, QDBusVariant
from PySide6.QtGui import QIcon, QPalette
from PySide6.QtWidgets import QApplication

import appearance
import driver
import notifications
import requirements
import session
from identity import APP_ID
from settings import Settings

NOWHERE = QDBusConnection("not connected")
DARK = "#202326"
ACCENT = "#e32026"
LIGHT = "#eff0f1"


def setUpModule():
    global application
    application = QCoreApplication.instance() or QApplication([])


class Hints(QObject):
    colorSchemeChanged = Signal(Qt.ColorScheme)

    def __init__(self, scheme):
        super().__init__()
        self.scheme = scheme

    def colorScheme(self):
        return self.scheme


class App(QObject):
    def __init__(self, scheme=Qt.ColorScheme.Unknown):
        super().__init__()
        self.hints = Hints(scheme)
        self.colors = QPalette(Qt.GlobalColor.white)

    def styleHints(self):
        return self.hints

    def palette(self):
        return self.colors

    def setPalette(self, colors):
        self.colors = colors

    def shown(self):
        return self.colors.window().color().name()


class AppearanceTest(unittest.TestCase):
    def test_follows_the_toolkit_without_a_portal(self):
        app = App(Qt.ColorScheme.Dark)
        appearance.Appearance(app, NOWHERE)
        self.assertEqual(app.shown(), DARK)
        app.hints.colorSchemeChanged.emit(Qt.ColorScheme.Light)
        self.assertEqual(app.shown(), LIGHT)
        self.assertTrue(app.property(appearance.SCHEME).endswith("light.colors"))

    def test_the_choice_of_the_desktop_comes_first(self):
        app = App()
        shown = appearance.Appearance(app, NOWHERE)
        self.assertEqual(app.shown(), LIGHT)
        shown.setting_changed(appearance.GROUP, appearance.KEY, QDBusVariant(1))
        self.assertEqual(app.shown(), DARK)
        app.hints.colorSchemeChanged.emit(Qt.ColorScheme.Light)
        shown.setting_changed("org.example", appearance.KEY, QDBusVariant(2))
        self.assertEqual(app.shown(), DARK)
        shown.setting_changed(appearance.GROUP, appearance.KEY, QDBusVariant(0))
        self.assertEqual(app.shown(), LIGHT)

    def test_marks_with_the_red_of_the_logo(self):
        logo = appearance.FOLDER.parent.parent / "data" / "io.github.LinuxLegionToolkit.svg"
        self.assertIn(ACCENT, logo.read_text())
        for name in ("dark.colors", "light.colors"):
            path = appearance.FOLDER / name
            colors = appearance.palette(path)
            self.assertEqual(colors.accent().color().name(), ACCENT)
            self.assertEqual(colors.highlight().color().name(), ACCENT)
            self.assertNotIn("61,174,233", path.read_text())


class SessionTest(unittest.TestCase):
    def setUp(self):
        self.calls = []

        def call(_parent, _bus, target, method, arguments, _timeout, succeeded, failed):
            self.calls.append((target[0], method, arguments, succeeded, failed))

        changed = mock.patch.object(session, "call", call)
        changed.start()
        self.addCleanup(changed.stop)
        self.running = set()
        self.session = session.Session(NOWHERE, NOWHERE)
        self.session._is_running = self.running.__contains__
        self.questions = []
        self.session.restartQuestion.connect(lambda: self.questions.append(1))

    def test_uses_the_restart_dialog_of_the_desktop(self):
        for owner, service in (
            ("org.gnome.SessionManager", "org.gnome.SessionManager"),
            ("org.kde.ksmserver", "org.kde.LogoutPrompt"),
        ):
            self.running.clear()
            self.running.add(owner)
            self.session.askToRestart()
            self.assertEqual(self.calls[-1][0], service)
        self.calls[-1][4]("org.gnome.Example.Cancelled", "")
        self.assertEqual(self.questions, [])
        self.calls[-1][4]("org.freedesktop.DBus.Error.UnknownMethod", "")
        self.assertEqual(self.questions, [1])

    def test_asks_itself_on_other_desktops(self):
        self.session.askToRestart()
        self.assertEqual((self.questions, self.calls), ([1], []))
        problems = []
        self.session.failed.connect(problems.append)
        self.session.restart()
        self.assertEqual(self.calls[0][:3], ("org.freedesktop.login1", "Reboot", [True]))
        self.calls[0][4]("org.freedesktop.DBus.Error.AccessDenied", "")
        self.assertIn("system menu", problems[0])

    def test_finds_out_whether_apps_are_started(self):
        self.assertFalse(self.session.startsApps)
        self.session.refresh()
        self.calls[0][3](["inactive"])
        self.assertFalse(self.session.startsApps)
        self.calls[0][3]([QDBusVariant("active")])
        self.assertTrue(self.session.startsApps)


class NotificationIconTest(unittest.TestCase):
    def test_uses_the_app_icon_when_the_desktop_does_not_know_a_name(self):
        QIcon.setThemeName("breeze")
        for known, icon in ((True, "speedometer"), (False, APP_ID)):
            with mock.patch.object(QIcon, "hasThemeIcon", return_value=known):
                self.assertEqual(notifications.desktop_icon("speedometer"), icon)
        self.assertEqual(QIcon.themeName(), "breeze")

    def test_gnome_only_keeps_notifications_without_a_desktop_entry(self):
        bus = mock.Mock()
        for gnome, count in ((True, 0), (False, 1)):
            bus.interface().isServiceRegistered().value.return_value = gnome
            self.assertEqual(len(notifications.sender_hints(bus)), count)


class DriverTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.settings = Settings(self.root / "settings.ini")
        self.driver = driver.Driver(self.settings, self.root)

    def write(self, path, content):
        path = self.root / path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)

    def test_says_what_is_wrong_with_the_driver(self):
        for state, expected in (
            ("", ""),
            ("ready", ""),
            ("missing", "not installed"),
            ("outdated", "too old"),
            ("unknown-laptop", "does not know"),
        ):
            self.driver.show(state)
            self.assertIn(expected, self.driver.message)
            self.assertEqual(bool(self.driver.message), bool(expected))
            self.assertEqual(self.driver.command, "")

    def test_an_installed_driver_only_has_to_start(self):
        modules = f"lib/modules/{os.uname().release}/modules.dep"
        self.write(modules, b"extra/legion-laptop.ko.xz: kernel/wmi.ko.xz\n")
        self.driver.show("missing")
        self.assertIn("modprobe legion_laptop", self.driver.message)
        self.assertNotIn("Secure Boot", self.driver.message)
        self.write(driver.SECURE_BOOT, b"\x06\x00\x00\x00\x01")
        self.assertIn("Secure Boot", self.driver.message)

    def test_a_hidden_hint_returns_when_the_state_changes(self):
        self.driver.show("missing")
        self.driver.hide()
        self.assertEqual(self.driver.message, "")
        again = driver.Driver(Settings(self.root / "settings.ini"), self.root)
        again.show("missing")
        self.assertEqual(again.message, "")
        again.show("outdated")
        self.assertIn("too old", again.message)


class RequirementsTest(unittest.TestCase):
    def advice(self, release, too_old=False):
        with (
            mock.patch.object(requirements, "distribution", lambda: release),
            mock.patch.object(requirements, "is_too_old", lambda _kind: too_old),
            mock.patch.object(requirements, "IMAGE_BASED", Path("/nonexistent")),
            mock.patch.object(requirements.shutil, "which", lambda _name: None),
        ):
            return requirements.advice(["Kirigami 6"])

    def test_names_the_packages_of_the_distribution(self):
        for release, expected in (
            ({"ID": "fedora"}, "sudo dnf install python3-pyside6 kf6-kirigami"),
            ({"ID": "nobara", "ID_LIKE": "rhel centos fedora"}, "sudo dnf install"),
            ({"ID": "linuxmint", "ID_LIKE": "ubuntu debian"}, "sudo apt install python3-pyside6.qt"),
            ({"ID": "cachyos", "ID_LIKE": "arch"}, "sudo pacman -S --needed pyside6 kirigami"),
            ({"ID": "opensuse-tumbleweed", "ID_LIKE": "opensuse suse"}, "sudo zypper install"),
            ({}, "package manager of your distribution"),
        ):
            text = self.advice(release)
            self.assertIn("Kirigami 6", text)
            self.assertIn(expected, text)

    def test_says_when_a_release_is_too_old(self):
        text = self.advice({"ID": "ubuntu", "PRETTY_NAME": "Ubuntu 24.04 LTS"}, too_old=True)
        self.assertIn("Ubuntu 24.04 LTS does not offer them", text)
        self.assertNotIn("apt install", text)

    def test_notices_missing_icons(self):
        with mock.patch.object(requirements, "data_folders", lambda: [Path("/nonexistent")]):
            self.assertIn("Breeze icons", requirements.missing_parts())


if __name__ == "__main__":
    unittest.main()
