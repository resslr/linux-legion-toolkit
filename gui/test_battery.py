import json
import os
import unittest
from pathlib import Path

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from PySide6.QtCore import QUrl
from PySide6.QtQml import QQmlComponent, QQmlEngine
from PySide6.QtWidgets import QApplication

QML = Path(__file__).resolve().parent / "qml"


class BatteryTextTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QApplication.instance() or QApplication([])
        cls.engine = QQmlEngine()

    def text(self, call):
        source = f'import QtQml\nimport "Battery.js" as Battery\nQtObject {{ property string result: JSON.stringify({call}) }}'
        component = QQmlComponent(self.engine)
        component.setData(source.encode(), QUrl.fromLocalFile(str(QML / "Test.qml")))
        created = component.create()
        self.assertIsNotNone(created, component.errorString())
        result = created.property("result")
        self.assertTrue(result, call)
        return json.loads(result)

    def test_power_has_a_sign(self):
        self.assertTrue(self.text("Battery.power(45.04)").startswith("+45"))
        self.assertTrue(self.text("Battery.power(-12.3)").startswith("−12"))
        self.assertEqual(self.text("Battery.power(0)"), "0 W")
        self.assertEqual(self.text("Battery.power(null)"), "–")

    def test_time_on_battery_is_only_exact_when_known(self):
        call = "Battery.onBattery({{ since: 1000, unplugged_then: {} }}, 8980000)"
        self.assertTrue(self.text(call.format("true")).startswith("2 h 13 min, since "))
        self.assertEqual(self.text(call.format("false")), "At least 2 h 13 min")
        self.assertEqual(self.text("Battery.onBattery(null, 0)"), "Not on battery")

    def test_estimates_are_rounded(self):
        self.assertEqual(self.text("Battery.estimate(null)"), "–")
        self.assertEqual(self.text("Battery.estimate(1415)"), "24 min")
        self.assertEqual(self.text("Battery.estimate(9260)"), "2 h 35 min")

    def test_unreported_details_are_hidden(self):
        labels = self.text('Battery.details({ volts: 17.8, celsius: null, made: "2025-03-07" }).map(d => d.label)')
        self.assertEqual(labels, ["Voltage", "Made on"])


if __name__ == "__main__":
    unittest.main()
