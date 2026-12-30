import json
import os
import unittest

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from PySide6.QtCore import QEventLoop, QPointF, Qt, QTimer, QUrl
from PySide6.QtQml import QQmlComponent, QQmlEngine, QQmlExpression, qmlContext
from PySide6.QtQuick import QQuickWindow
from PySide6.QtTest import QTest
from PySide6.QtWidgets import QApplication

import main
from test_automation import FakeAutomation

HOSTILE = '<img src="http://127.0.0.1:9/x"> <b>Mouse</b> & Co'
PLAIN_TEXT = 0


def choice(value, label=None):
    return {"value": value, "label": label or value, "blocked": None}


def field(name, kind, label, **more):
    return {"id": name, "input": kind, "label": label, **more}


def entry(kind, label, fields=(), unavailable=None, unsupported=False):
    return {
        "type": kind,
        "label": label,
        "fields": list(fields),
        "unavailable": unavailable,
        "unsupported": unsupported,
    }


TEXT = field("text", "text", label="Text")
CHOICES = {
    "triggers": [
        entry("charger-connected", "When AC power adapter is connected"),
        entry("wifi-connected", "When Wi-Fi is connected", unavailable="Not running."),
        entry(
            "device-connected",
            "When device is connected",
            [field("devices", "devices", label="Devices", choices=[choice(f"1234:abcd {HOSTILE}", HOSTILE)])],
        ),
        entry("hdr-on", "When HDR is on", unavailable="No HDR.", unsupported=True),
    ],
    "steps": [
        entry("notification", "Show notification", [TEXT]),
        entry(
            "custom-preset",
            "Custom Mode preset",
            [field("preset", "choice", label="Preset", choices=[choice(f"{HOSTILE} {n}") for n in range(9)])],
        ),
        entry("turn-off-displays", "Turn off displays"),
    ],
}


def setUpModule():
    global application
    application = QApplication.instance() or QApplication([])


def wait(milliseconds=20):
    loop = QEventLoop()
    QTimer.singleShot(milliseconds, loop.quit)
    loop.exec()


def items_below(item):
    yield item
    for child in item.childItems():
        yield from items_below(child)


class AutomationPageTest(unittest.TestCase):
    def setUp(self):
        self.backend = main.Backend(bus=None)
        self.automation = FakeAutomation()
        self.backend._automation = self.automation
        self.engine = QQmlEngine()
        self.window = QQuickWindow()
        self.window.resize(900, 700)
        source = QUrl.fromLocalFile(str(main.FOLDER / "qml" / "AutomationPage.qml"))
        self.component = QQmlComponent(self.engine, source)
        self.page = self.component.createWithInitialProperties(
            {"backend": self.backend, "active": True}
        )
        self.assertIsNotNone(self.page, self.component.errorString())
        self.page.setParentItem(self.window.contentItem())
        self.page.setSize(self.window.size())
        self.window.show()
        self.window.requestActivate()
        self.automation.load()
        self.automation.answer("GetRules", {"version": 1, "enabled": True, "rules": []})
        self.automation.answer("GetCatalog", CHOICES)
        self.addCleanup(self.close)
        wait()

    def close(self):
        self.page.setParentItem(None)
        self.window.close()
        self.page.deleteLater()
        self.window.deleteLater()

    def items(self):
        return [item for item in items_below(self.window.contentItem()) if item.isVisible()]

    def buttons(self, text):
        return [
            item
            for item in self.items()
            if item.property("text") == text and item.metaObject().indexOfSignal("clicked()") >= 0
        ]

    def button(self, text):
        return self.buttons(text)[0]

    def key(self, key, text=""):
        for letter in text:
            QTest.keyClick(self.window, letter)
        QTest.keyClick(self.window, key)
        wait()

    def on_page(self, code):
        expression = QQmlExpression(qmlContext(self.page), self.page, code)
        result = expression.evaluate()
        self.assertFalse(expression.hasError(), expression.error().toString())
        return result[0] if isinstance(result, tuple) else result

    def draft(self):
        return json.loads(self.on_page("JSON.stringify(editor.draft)"))

    def focused(self):
        item = self.window.activeFocusItem()
        while item and not item.property("text"):
            item = item.parentItem()
        return item.property("text") if item else None

    def click(self, item):
        middle = item.mapToScene(QPointF(item.width() / 2, item.height() / 2)).toPoint()
        QTest.mouseClick(self.window, Qt.MouseButton.LeftButton, pos=middle)

    def edit(self, **values):
        draft = {"name": "x", "quick": False, "match": "all", "triggers": [], "steps": [], **values}
        self.on_page(f'open("", {json.dumps(draft)})')
        wait(50)

    def add(self, button, search):
        self.click(self.button(button))
        wait(50)
        self.key(Qt.Key.Key_Return, search)
        wait(500)

    def shown(self):
        return [item.property("text") for item in self.items() if isinstance(item.property("text"), str)]

    def test_enter_adds_what_was_searched_and_goes_to_its_field(self):
        self.edit()
        self.add("Add step", "notif")
        self.assertEqual(self.draft()["steps"], [{"type": "notification", "text": ""}])
        self.key(Qt.Key.Key_X)
        self.assertEqual(self.draft()["steps"][0]["text"], "x")
        self.add("Add step", "turn off")
        self.assertEqual(self.focused(), "Add step")

    def test_nothing_is_added_by_a_double_click_or_without_a_choice(self):
        self.edit()
        button = self.button("Add trigger")
        for _ in range(2):
            self.click(button)
            wait(30)
        self.key(Qt.Key.Key_Return)
        self.assertEqual(self.draft()["triggers"], [])
        self.key(Qt.Key.Key_Return, "wi-fi")
        self.assertEqual(self.draft()["triggers"], [])
        self.key(Qt.Key.Key_Escape)
        wait(500)
        self.assertEqual(self.focused(), "Add trigger")

    def test_the_list_works_with_the_arrow_keys(self):
        self.edit()
        self.click(self.button("Add trigger"))
        wait(50)
        self.assertNotIn("When HDR is on", self.shown())
        self.assertIn("Not running.", self.shown())
        self.key(Qt.Key.Key_Down)
        self.key(Qt.Key.Key_Return)
        wait(500)
        self.assertEqual(self.draft()["triggers"], [{"type": "charger-connected"}])

    def test_the_focus_stays_near_after_deleting_and_moving(self):
        self.edit(steps=[{"type": "notification", "text": text} for text in "abc"])
        down = self.buttons("Move down")
        self.assertEqual(len(down), 3)
        down[0].forceActiveFocus()
        self.key(Qt.Key.Key_Space)
        self.assertEqual([step["text"] for step in self.draft()["steps"]], ["b", "a", "c"])
        self.assertEqual(self.window.activeFocusItem(), down[1])
        delete = self.buttons("Delete")
        delete[0].forceActiveFocus()
        self.key(Qt.Key.Key_Space)
        self.assertEqual([step["text"] for step in self.draft()["steps"]], ["a", "c"])
        self.assertEqual(self.window.activeFocusItem(), self.buttons("Delete")[0])
        self.buttons("Delete")[1].forceActiveFocus()
        self.key(Qt.Key.Key_Space)
        self.assertEqual(self.focused(), "Add step")

    def test_any_is_one_click_away_when_triggers_exclude_each_other(self):
        self.edit(triggers=[{"type": "charger-connected"}] * 2)
        self.automation._check_soon.stop()
        self.automation._check()
        note = {"part": "match", "place": 0, "text": "Never together."}
        self.automation.answer("CheckRule", [{"rule": "x", "message": "x", "notes": [note]}])
        wait(50)
        self.click(self.button('Switch to "Any of them applies"'))
        self.assertEqual(self.draft()["match"], "any")

    def test_discarding_asks_first(self):
        self.edit()
        self.on_page("editor.change({ name: 'y' })")
        self.click(self.button("Discard"))
        wait(300)
        self.assertEqual(self.draft()["name"], "y")
        self.assertIn("Discard your changes?", self.shown())

    def assert_only_plain(self):
        shown = []
        for item in self.items():
            if "<b>" not in str(item.property("text") or ""):
                continue
            kind = item.metaObject().className()
            self.assertNotRegex(kind, "CheckBox|RadioButton|MenuItem|Button|Delegate")
            if item.metaObject().indexOfProperty("textFormat") >= 0:
                expression = QQmlExpression(self.engine.rootContext(), item, "Number(textFormat)")
                self.assertEqual(expression.evaluate()[0], PLAIN_TEXT, item.property("text"))
                shown.append(item.property("text"))
        return shown

    def test_names_from_outside_are_shown_literally(self):
        device = f"1234:abcd {HOSTILE}"
        preset = f"{HOSTILE} 1"
        self.edit(
            name=HOSTILE,
            triggers=[{"type": "device-connected", "devices": [device, f"dead:beef {HOSTILE}"]}],
            steps=[{"type": "custom-preset", "preset": preset}],
        )
        shown = self.assert_only_plain()
        self.assertIn(HOSTILE, shown)
        self.assertIn(f"{HOSTILE} (not connected)", shown)
        self.click(next(item for item in self.items() if item.property("displayText") == preset))
        wait(300)
        self.assertGreater(len(self.assert_only_plain()), len(shown))

    def test_app_names_are_shown_literally_in_the_picker(self):
        self.edit()
        self.on_page(f'pickDialog.ask("a", "b", [{{ name: {json.dumps(HOSTILE)}, value: 1 }}], () => {{}})')
        wait(300)
        self.assertEqual(self.assert_only_plain(), [HOSTILE])


if __name__ == "__main__":
    unittest.main()
