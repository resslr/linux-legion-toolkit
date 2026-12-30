import configparser
from pathlib import Path

from PySide6.QtCore import SLOT, QObject, Qt, Slot
from PySide6.QtDBus import QDBus, QDBusConnection, QDBusMessage, QDBusVariant
from PySide6.QtGui import QColor, QPalette

from calls import unwrapped

FOLDER = Path(__file__).resolve().parent / "config"
SCHEME = "KDE_COLOR_SCHEME_PATH"
PORTAL = ("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop")
SETTINGS = "org.freedesktop.portal.Settings"
GROUP = "org.freedesktop.appearance"
KEY = "color-scheme"
CHOICES = {1: True, 2: False}
PORTAL_TIMEOUT_MS = 2000
ROLES = {
    QPalette.ColorRole.WindowText: ("Window", "ForegroundNormal"),
    QPalette.ColorRole.Base: ("View", "BackgroundNormal"),
    QPalette.ColorRole.AlternateBase: ("View", "BackgroundAlternate"),
    QPalette.ColorRole.Text: ("View", "ForegroundNormal"),
    QPalette.ColorRole.PlaceholderText: ("View", "ForegroundInactive"),
    QPalette.ColorRole.Link: ("View", "ForegroundLink"),
    QPalette.ColorRole.LinkVisited: ("View", "ForegroundVisited"),
    QPalette.ColorRole.ButtonText: ("Button", "ForegroundNormal"),
    QPalette.ColorRole.Highlight: ("Selection", "BackgroundNormal"),
    QPalette.ColorRole.Accent: ("Selection", "BackgroundNormal"),
    QPalette.ColorRole.HighlightedText: ("Selection", "ForegroundNormal"),
    QPalette.ColorRole.ToolTipBase: ("Tooltip", "BackgroundNormal"),
    QPalette.ColorRole.ToolTipText: ("Tooltip", "ForegroundNormal"),
}
DIMMED = (
    QPalette.ColorRole.WindowText,
    QPalette.ColorRole.Text,
    QPalette.ColorRole.ButtonText,
)


def palette(path):
    scheme = configparser.ConfigParser(delimiters="=", interpolation=None)
    scheme.read(path)

    def color(group, name):
        return QColor(*map(int, scheme[f"Colors:{group}"][name].split(",")))

    colors = QPalette(color("Button", "BackgroundNormal"), color("Window", "BackgroundNormal"))
    for role, source in ROLES.items():
        colors.setColor(role, color(*source))
    for role in DIMMED:
        colors.setColor(
            QPalette.ColorGroup.Disabled, role, color(ROLES[role][0], "ForegroundInactive")
        )
    return colors


class Appearance(QObject):
    def __init__(self, app, bus=None):
        super().__init__(app)
        self._app = app
        self._bus = bus or QDBusConnection.sessionBus()
        self._shown = None
        self._wanted = self._ask_portal()
        self._toolkit = (
            app.styleHints().colorScheme() == Qt.ColorScheme.Dark
            or app.palette().window().color().lightness() < 128
        )
        self._bus.connect(
            *PORTAL,
            SETTINGS,
            "SettingChanged",
            self,
            SLOT("setting_changed(QString,QString,QDBusVariant)"),
        )
        app.styleHints().colorSchemeChanged.connect(self._toolkit_changed)
        self._show()

    def _ask_portal(self):
        message = QDBusMessage.createMethodCall(*PORTAL, SETTINGS, "Read")
        message.setArguments([GROUP, KEY])
        reply = self._bus.call(message, QDBus.CallMode.Block, PORTAL_TIMEOUT_MS)
        if reply.type() != QDBusMessage.MessageType.ReplyMessage:
            return None
        return CHOICES.get(unwrapped(reply.arguments()[0]))

    @Slot(str, str, QDBusVariant)
    def setting_changed(self, group, key, value):
        if (group, key) == (GROUP, KEY):
            self._wanted = CHOICES.get(unwrapped(value))
            self._show()

    def _toolkit_changed(self, scheme):
        self._toolkit = scheme == Qt.ColorScheme.Dark
        self._show()

    def _show(self):
        dark = self._toolkit if self._wanted is None else self._wanted
        if dark == self._shown:
            return
        self._shown = dark
        path = FOLDER / ("dark.colors" if dark else "light.colors")
        self._app.setProperty(SCHEME, str(path))
        self._app.setPalette(palette(path))
