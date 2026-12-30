from pathlib import Path

from PySide6.QtCore import QObject
from PySide6.QtQml import QJSEngine

SOURCE = Path(__file__).resolve().parent / "qml" / "Labels.js"


class Labels(QObject):
    def __init__(self, parent=None):
        super().__init__(parent)
        self._engine = QJSEngine(self)
        self._engine.installExtensions(QJSEngine.Extension.TranslationExtension)
        script = SOURCE.read_text().replace(".pragma library", "", 1)
        result = self._engine.evaluate(script, SOURCE.name)
        if result.isError():
            raise RuntimeError(result.toString())

    def _call(self, function, *arguments):
        call = self._engine.globalObject().property(function)
        return call.call([self._engine.toScriptValue(value) for value in arguments])

    def value(self, feature, name):
        return self._call("value", feature, name).toString()

    def feature(self, feature):
        return self._call("featureName", feature).toString()

    def sorted(self, feature, choices):
        return self._call("sorted", feature, choices).toVariant()

    def blocked_reasons(self, feature, choices):
        return self._call("blockedReasons", feature, choices).toString().splitlines()
