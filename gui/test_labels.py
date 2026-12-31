import json
import re
import unittest
from pathlib import Path

from PySide6.QtCore import QCoreApplication
from PySide6.QtQml import QJSEngine
from PySide6.QtWidgets import QApplication

REPOSITORY = Path(__file__).resolve().parent.parent
LLT_NAMES = REPOSITORY / "gui" / "test_llt_names.txt"
CORE_NAMES = REPOSITORY / "crates" / "llt-core" / "src" / "names.rs"
ONLY_HERE = {"Camera", "Unknown effect"}


def setUpModule():
    global application
    application = QCoreApplication.instance() or QApplication([])


def labels(expression, file="Labels.js"):
    source = (REPOSITORY / "gui" / "qml" / file).read_text().removeprefix(".pragma library")
    engine = QJSEngine()
    engine.installExtensions(QJSEngine.Extension.TranslationExtension)
    result = engine.evaluate(
        f"(() => {{ const qsTr = text => text; {source}; return JSON.stringify({expression}) }})()"
    )
    if result.isError():
        raise ValueError(result.toString())
    return json.loads(result.toString())


def llt_names():
    return set(LLT_NAMES.read_text().splitlines())


def core_names():
    return set(re.findall(r'(?:=>|",) "([A-Za-z][^"]*)"', CORE_NAMES.read_text()))


class NamesMatchLltTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.llt = llt_names()

    def test_app(self):
        names = labels(
            "[].concat(...Object.values(values).map(Object.values)).concat(["
            "...Object.values(features), ...Object.values(displayFeatures),"
            " ...Object.values(effects), ...Object.values(sensors), ...speeds, ...directions,"
            " ...rotations, ...Object.values(limits).map(limit => limit[0]),"
            " ...Object.values(rgbPresets), ...Object.values(rgbEffects),"
            " ...Object.values(rgbSpeeds), ...Object.values(rgbBrightness)])"
        )
        self.assertGreater(len(names), 50)
        self.assertEqual(set(names) - self.llt - ONLY_HERE, set())

    def test_discrete_gpu(self):
        names = labels("Object.values(names)", "GpuLabels.js")
        self.assertEqual(set(names) - self.llt - ONLY_HERE, set())

    def test_service_and_command_line(self):
        self.assertGreater(len(core_names()), 40)
        self.assertEqual(core_names() - self.llt - ONLY_HERE, set())


class KeyboardLayoutsTest(unittest.TestCase):
    def layout(self, name, arrangement):
        return labels(f"layoutOf({json.dumps(name)}, {json.dumps(arrangement)})", "KeyboardLayouts.js")

    def test_every_arrangement_fits_and_shows_each_zone_once(self):
        for name in ("ANSI", "ISO", "JIS", "24-zone"):
            for arrangement in ("full", "full-alternative", "keyboard-and-front", "keyboard-only"):
                shown = self.layout(name, arrangement)
                keys = [zone[0] for zone in shown["zones"]]
                self.assertEqual(len(keys), len(set(keys)), (name, arrangement))
                for key, x, y, width, height in shown["zones"]:
                    self.assertTrue(0 <= x and x + width <= shown["width"], (arrangement, key))
                    self.assertTrue(0 <= y and y + height <= shown["height"], (arrangement, key))

    def test_case_lights_match_llt(self):
        lights = lambda arrangement: sorted(
            zone[0] for zone in self.layout("ANSI", arrangement)["zones"] if zone[0] > 255
        )
        full = [*range(501, 511), *range(1001, 1009), 1501]
        self.assertEqual(lights("full"), full)
        self.assertEqual(lights("full-alternative"), full)
        self.assertEqual(lights("keyboard-and-front"), [*range(501, 507)])
        self.assertEqual(lights("keyboard-only"), [])
        self.assertEqual(
            [zone[0] for zone in self.layout("24-zone", "keyboard-only")["zones"]], [*range(1, 25)]
        )


class LabelsTest(unittest.TestCase):
    def test_service_knows_every_name_of_the_app(self):
        names = labels(
            "[].concat(...Object.values(values).map(Object.values)).concat(["
            "...Object.values(features),"
            " ...Object.values(effects), ...Object.values(sensors),"
            " ...Object.values(limits).map(limit => limit[0])])"
        )
        self.assertEqual(set(names) - core_names(), set())

    def test_limits_are_grouped_with_the_right_units(self):
        ids = ["gpu_temp", "ppt_pl1_tau", "gpu_nv_ctgp", "ppt_pl1_spl", "ppt_pl4_ipl", "gpu_mode"]
        shown = labels(
            f"sortedLimits({json.dumps([{'id': name, 'description': ''} for name in ids])})"
            ".map(limit => [limit.id, limitGroup(limit.id), limitUnit(limit.id)])"
        )
        self.assertEqual(
            shown,
            [
                ["ppt_pl1_spl", "CPU", "W"],
                ["ppt_pl1_tau", "CPU", "s"],
                ["ppt_pl4_ipl", "CPU", "W"],
                ["gpu_nv_ctgp", "GPU", "W"],
                ["gpu_temp", "GPU", "°C"],
                ["gpu_mode", "GPU", ""],
            ],
        )

    def test_unknown_names_are_not_shown_as_identifiers(self):
        self.assertEqual(
            labels(
                "[effectName('new'), batteryState('new'), limitName({id: 'x_y', description: ''})]"
            ),
            ["Unknown effect", "Unknown state", "Unnamed limit"],
        )


if __name__ == "__main__":
    unittest.main()
