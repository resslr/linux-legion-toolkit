import unittest
from pathlib import Path
from unittest import mock

from PySide6.QtCore import QCoreApplication, QObject, Qt, Signal
from PySide6.QtDBus import QDBusConnection, QDBusVariant
from PySide6.QtGui import QIcon, QPalette
from PySide6.QtWidgets import QApplication

import appearance
import notifications
import requirements
import session
from identity import APP_ID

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
        self.session = session.Session(NOWHERE)
        self.session._is_running = self.running.__contains__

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
