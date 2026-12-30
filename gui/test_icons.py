import re
import unicodedata
import unittest
from pathlib import Path

GUI = Path(__file__).resolve().parent
BREEZE = Path("/usr/share/icons/breeze")
OWN = {"io.github.LinuxLegionToolkit"}
ICON = re.compile(r'(?:\bicon(?:\.name)?: |[iI]con: |fromTheme\(|Popup\()([^\n]*)')
NAME = re.compile(r'"([a-z]+(?:-[a-z0-9]+)+)"')


def sources():
    files = [*GUI.glob("qml/*"), *GUI.glob("*.py")]
    return {file.name: file.read_text() for file in files if not file.name.startswith("test_")}


class Icons(unittest.TestCase):
    @unittest.skipUnless(BREEZE.is_dir(), "Breeze is not installed")
    def test_every_icon_exists(self):
        known = {file.stem for file in BREEZE.rglob("*.svg")}
        used = {
            name
            for text in sources().values()
            for line in ICON.findall(text)
            for name in NAME.findall(line)
        }
        self.assertGreater(len(used), 25)
        self.assertEqual(used - known - OWN, set())

    def test_no_emojis(self):
        for name, text in sources().items():
            symbols = {c for c in text if unicodedata.category(c) in ("So", "Cs") and c != "\u00b0"}
            self.assertEqual(symbols, set(), name)


if __name__ == "__main__":
    unittest.main()
