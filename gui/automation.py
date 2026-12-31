import json
from datetime import datetime

from PySide6.QtCore import SLOT, Property, QLocale, QObject, QProcess, QTime, QTimer, Signal, Slot
from PySide6.QtDBus import QDBusServiceWatcher

import messages
import programs
from automation_text import describe, fields_of, list_items, list_text, lower_start
from calls import call
from identity import APP_ID, INTERFACE as TOOLKIT_INTERFACE, OBJECT_PATH

SERVICE = "io.github.LinuxLegionToolkit.Agent"
PATH = "/io/github/LinuxLegionToolkit/Agent"
INTERFACE = "io.github.LinuxLegionToolkit.Agent1"
PROGRAM = "llt-agent"
AGENT = (SERVICE, PATH, INTERFACE)
READ_TIMEOUT_MS = 20_000
CHANGE_TIMEOUT_MS = 30_000
SHOWN_RUNS = 10
CHECK_AFTER_MS = 50
CHOSEN_FROM_A_LIST = ("days", "devices")


class Automation(QObject):
    changed = Signal()
    catalogChanged = Signal()
    runsChanged = Signal()
    notesChanged = Signal()
    devicesChanged = Signal()
    settled = Signal()
    specialKeyPressed = Signal(str)
    saved = Signal(str)
    failed = Signal(str, bool)

    def __init__(self, bus, parent=None):
        super().__init__(parent)
        self._bus = bus
        self._listening = None
        self._state = "loading"
        self._problem = ""
        self._error = ""
        self._busy = False
        self._document = {"version": 1, "enabled": True, "rules": []}
        self._warnings = []
        self._removed = None
        self._catalog = {"triggers": [], "steps": []}
        self._runs = {}
        self._mine = {}
        self._looking = False
        self._notes = []
        self._draft = None
        self._started = False
        self._check_soon = QTimer(self, singleShot=True, interval=CHECK_AFTER_MS)
        self._check_soon.timeout.connect(self._check)

    state = Property(str, lambda self: self._state, notify=changed)
    problem = Property(str, lambda self: self._problem, notify=changed)
    error = Property(str, lambda self: self._error, notify=changed)
    busy = Property(bool, lambda self: self._busy, notify=changed)
    enabled = Property(bool, lambda self: self._document["enabled"], notify=changed)
    removed = Property(
        str, lambda self: self._removed[1]["name"] if self._removed else "", notify=changed
    )
    actions = Property("QVariant", lambda self: self._describe(False), notify=changed)
    quickActions = Property("QVariant", lambda self: self._describe(True), notify=changed)
    catalog = Property("QVariant", lambda self: self._catalog, notify=catalogChanged)
    looking = Property(bool, lambda self: self._looking, notify=changed)
    notes = Property("QVariant", lambda self: self._notes, notify=notesChanged)
    runs = Property("QVariant", lambda self: self._describe_runs(), notify=runsChanged)

    def _call(self, method, arguments, timeout, on_success, on_error):
        call(self, self._bus, AGENT, method, arguments, timeout, on_success, on_error)

    def _listen(self):
        if self._listening is not None or self._bus is None:
            return
        for name, slot in (
            ("RunChanged", "run_changed(QString)"),
            ("RulesChanged", "rules_changed()"),
            ("DevicesChanged", "devices_changed()"),
        ):
            self._bus.connect(*AGENT, name, self, SLOT(slot))
        self._listening = QDBusServiceWatcher(
            SERVICE, self._bus, QDBusServiceWatcher.WatchModeFlag.WatchForRegistration, self
        )
        self._listening.serviceRegistered.connect(self._restarted)

    def listen_to_keys(self, toolkit_bus):
        toolkit_bus.connect(
            APP_ID,
            OBJECT_PATH,
            TOOLKIT_INTERFACE,
            "SpecialKeyPressed",
            self,
            SLOT("special_key_pressed(QString)"),
        )

    @Slot(str)
    def special_key_pressed(self, key):
        self.specialKeyPressed.emit(key)

    def _explain(self, name, message):
        if name in messages.MISSING_SERVICE_ERRORS:
            return self.tr(
                "The automation service isn't running, so no actions run. "
                "Open the Automation page to see how to start it."
            )
        return messages.explain(name, message)

    @Slot()
    def _restarted(self):
        self._runs = {}
        self._mine = {}
        self.runsChanged.emit()
        self.settled.emit()
        self.load()

    @Slot()
    def load(self):
        self.load_rules()
        self.loadCatalog()
        self._call("GetRuns", [], READ_TIMEOUT_MS, self._show_runs, lambda *_: None)

    @Slot()
    def loadCatalog(self):
        def finished(show):
            self._looking = False
            show()
            self.changed.emit()

        self._looking = True
        self.changed.emit()
        self._call(
            "GetCatalog",
            [],
            READ_TIMEOUT_MS,
            lambda arguments: finished(lambda: self._show_catalog(arguments)),
            lambda *_: finished(lambda: None),
        )

    def _start_service(self):
        QProcess.startDetached(PROGRAM, ["--start"])

    def _load_warnings(self):
        def succeeded(arguments):
            try:
                self._warnings = json.loads(arguments[0])
            except (IndexError, TypeError, ValueError):
                return
            self.changed.emit()

        self._call("GetWarnings", [], READ_TIMEOUT_MS, succeeded, lambda *_: None)

    def load_rules(self):
        self._listen()
        self._load_rules()

    def _load_rules(self):
        def succeeded(arguments):
            if self._busy:
                return
            try:
                document = json.loads(arguments[0])
                self._document = {"enabled": True, **document, "rules": document["rules"]}
                self._state, self._problem = "ready", ""
            except (IndexError, KeyError, TypeError, ValueError):
                self._state, self._problem = "failed", messages.unreadable()
            self.changed.emit()
            if self._catalog["steps"]:
                self._load_warnings()

        def failed(name, message):
            missing = name in messages.MISSING_SERVICE_ERRORS
            if missing and not self._started:
                self._started = True
                self._start_service()
            invalid = name == "org.freedesktop.DBus.Error.Failed"
            self._state = "missing" if missing else "invalid" if invalid else "failed"
            self._problem = self._explain(name, message)
            self.changed.emit()

        self._call("GetRules", [], READ_TIMEOUT_MS, succeeded, failed)

    def _show_catalog(self, arguments):
        try:
            catalog = json.loads(arguments[0])
            self._catalog = {"triggers": catalog["triggers"], "steps": catalog["steps"]}
        except (IndexError, KeyError, TypeError, ValueError):
            return
        self.catalogChanged.emit()
        self._load_warnings()

    def _show_runs(self, arguments):
        try:
            self._runs = {run["id"]: run for run in json.loads(arguments[0])}
        except (IndexError, KeyError, TypeError, ValueError):
            return
        self.runsChanged.emit()
        self.changed.emit()

    @Slot(str)
    def run_changed(self, text):
        try:
            run = json.loads(text)
            self._runs[run["id"]] = run
        except (KeyError, TypeError, ValueError):
            return
        while len(self._runs) > 100:
            del self._runs[min(self._runs)]
        if run["state"] != "running" and run["id"] in self._mine:
            from_tray = self._mine.pop(run["id"])
            if run["state"] == "failed":
                self.failed.emit(f"{run['rule']}: {self._outcome(run)}", from_tray)
        self.runsChanged.emit()
        self.changed.emit()
        if run["state"] != "running":
            self.settled.emit()

    @Slot()
    def rules_changed(self):
        if not self._busy:
            self._load_rules()

    @Slot()
    def devices_changed(self):
        self.devicesChanged.emit()

    def _entries(self, group):
        return {entry["type"]: entry for entry in self._catalog[group]}

    def _describe(self, quick):
        triggers, steps = self._entries("triggers"), self._entries("steps")
        running = {run["rule"] for run in self._runs.values() if run["state"] == "running"}
        shown = []
        for rule in self._document["rules"]:
            if quick != (not rule.get("triggers")):
                continue
            joint = self.tr(", or ") if rule.get("match") == "any" else self.tr(", and ")
            causes = [describe(triggers, item) for item in rule.get("triggers", [])]
            shown.append(
                {
                    "name": rule["name"],
                    "enabled": rule.get("enabled", True),
                    "when": joint.join(causes[:1] + [lower_start(cause) for cause in causes[1:]]),
                    "does": " → ".join(describe(steps, item) for item in rule["steps"]),
                    "running": rule["name"] in running,
                    "warnings": [
                        warning["message"]
                        for warning in self._warnings
                        if warning["rule"] == rule["name"]
                    ],
                }
            )
        return shown

    def _outcome(self, run):
        errors = [step["error"] for step in run["steps"] if step["error"]]
        if errors:
            return " ".join(dict.fromkeys(errors))
        results = [step["result"] for step in run["steps"] if step.get("result")]
        return run["message"] or " ".join(dict.fromkeys(results))

    def _describe_runs(self):
        triggers = self._entries("triggers")
        states = {
            "running": self.tr("Running"),
            "done": self.tr("Done"),
            "failed": self.tr("Failed"),
            "stopped": self.tr("Stopped"),
            "skipped": self.tr("Skipped"),
        }
        shown = []
        for run in sorted(self._runs.values(), key=lambda run: run["id"], reverse=True):
            cause = triggers.get(run["cause"], {}).get("label", "")
            if run["cause"] == "manual":
                cause = self.tr("Started by hand")
            started = datetime.fromtimestamp(run["started"])
            time = QLocale().toString(
                QTime(started.hour, started.minute), QLocale.FormatType.ShortFormat
            )
            shown.append(
                {
                    "id": run["id"],
                    "rule": run["rule"],
                    "state": run["state"],
                    "status": states.get(run["state"], run["state"]),
                    "about": " · ".join(part for part in (time, cause) if part),
                    "outcome": self._outcome(run),
                }
            )
        return shown[:SHOWN_RUNS]

    def _save(self, change, saved=None, removed=None):
        if self._busy:
            return
        before = self._document
        document = {**before, "rules": [dict(rule) for rule in before["rules"]]}
        change(document)
        self._document = document
        self._busy = True
        self._error = ""

        def succeeded(arguments):
            self._busy = False
            self._removed = removed
            try:
                self._warnings = json.loads(arguments[0])
            except (IndexError, TypeError, ValueError):
                self._warnings = []
            self._state, self._problem = "ready", ""
            self.changed.emit()
            self._load_rules()
            if saved is not None:
                self.saved.emit(saved)

        def failed(name, message):
            self._busy = False
            self._document = before
            self._error = self._explain(name, message)
            self.changed.emit()
            self._load_rules()

        self.changed.emit()
        self._call("SaveRules", [json.dumps(document)], CHANGE_TIMEOUT_MS, succeeded, failed)

    def _position(self, name):
        names = [rule["name"] for rule in self._document["rules"]]
        return names.index(name) if name in names else -1

    @Slot(bool)
    def setEnabled(self, enabled):
        self._save(lambda document: document.update(enabled=enabled))

    @Slot(str, bool)
    def setRuleEnabled(self, name, enabled):
        index = self._position(name)
        if index >= 0:
            self._save(lambda document: document["rules"][index].update(enabled=enabled))

    @Slot(str, int)
    def move(self, name, direction):
        rules = self._document["rules"]
        start = self._position(name)
        if start < 0:
            return
        quick = not rules[start].get("triggers")
        peers = [i for i, rule in enumerate(rules) if quick == (not rule.get("triggers"))]
        place = peers.index(start) + direction
        if not 0 <= place < len(peers):
            return
        target = peers[place]

        def swap(document):
            changed = document["rules"]
            changed[start], changed[target] = changed[target], changed[start]

        self._save(swap)

    @Slot(str)
    def remove(self, name):
        index = self._position(name)
        if index >= 0:
            rule = self._document["rules"][index]
            self._save(lambda document: document["rules"].pop(index), removed=(index, rule))

    @Slot()
    def undoRemove(self):
        if self._removed:
            index, rule = self._removed
            self._save(lambda document: document["rules"].insert(index, rule))

    @Slot()
    def startOver(self):
        self._save(lambda document: document.update(enabled=True, rules=[]))

    @Slot(str, result=str)
    def draft(self, name):
        index = self._position(name)
        if index < 0:
            return ""
        rule = self._document["rules"][index]

        def as_text(item):
            return {
                field: list_text(field, value)
                if isinstance(value, list) and field not in CHOSEN_FROM_A_LIST
                else value
                for field, value in item.items()
            }

        return json.dumps(
            {
                "name": rule["name"],
                "enabled": rule.get("enabled", True),
                "match": rule.get("match", "all"),
                "triggers": [as_text(item) for item in rule.get("triggers", [])],
                "steps": [as_text(item) for item in rule["steps"]],
                "exclusive": rule.get("exclusive", True),
                "run_on_startup": rule.get("run_on_startup", False),
            }
        )

    def _from_draft(self, group, items):
        entries = self._entries(group)
        result = []
        for number, item in enumerate(items, 1):
            entry = entries.get(item["type"], {})
            known = fields_of(entry)
            changed = dict(item)
            for field, value in item.items():
                if known.get(field, {}).get("input") == "list" and isinstance(value, str):
                    try:
                        changed[field] = list_items(field, value)
                    except ValueError as error:
                        raise ValueError(
                            self.tr(
                                "The action was not saved. A quotation mark is not closed in "
                                "number {0}, {1}."
                            ).format(number, entry["label"])
                        ) from error
            result.append(changed)
        return result

    def _rule_of(self, draft):
        return {
            **draft,
            "name": draft["name"].strip(),
            "triggers": self._from_draft("triggers", draft["triggers"]),
            "steps": self._from_draft("steps", draft["steps"]),
        }

    def _show_notes(self, notes):
        if notes != self._notes:
            self._notes = notes
            self.notesChanged.emit()

    @Slot()
    def forgetNotes(self):
        self._show_notes([])

    @Slot(str)
    def checkRule(self, text):
        self._draft = text
        self._check_soon.start()

    def _check(self):
        checked = self._draft

        def succeeded(arguments):
            if checked != self._draft:
                return
            try:
                warnings = json.loads(arguments[0])
                self._show_notes([note for warning in warnings for note in warning["notes"]])
            except (IndexError, KeyError, TypeError, ValueError):
                self._show_notes([])

        try:
            rule = self._rule_of(json.loads(checked))
        except ValueError:
            return
        self._call(
            "CheckRule",
            [json.dumps(rule)],
            READ_TIMEOUT_MS,
            succeeded,
            lambda *_: self._show_notes([]),
        )

    @Slot(str, str)
    def saveRule(self, original, text):
        try:
            rule = self._rule_of(json.loads(text))
        except ValueError as error:
            self._error = str(error)
            self.changed.emit()
            return
        index = self._position(original) if original else -1

        def place(document):
            rules = document["rules"]
            if index < 0:
                rules.append(rule)
                return
            rules[index] = rule
            if original != rule["name"]:
                for other in rules:
                    other["steps"] = [
                        {**step, "name": rule["name"]}
                        if step["type"] == "quick-action" and step["name"] == original
                        else step
                        for step in other["steps"]
                    ]

        self._save(place, saved=rule["name"])

    @Slot(str)
    def run(self, name):
        self.start(name, False)

    def start(self, name, from_tray):
        def succeeded(arguments):
            if arguments:
                self._mine[arguments[0]] = from_tray
                early = self._runs.get(arguments[0])
                if early:
                    self.run_changed(json.dumps(early))

        def failed(error, message):
            self._error = self._explain(error, message)
            self.changed.emit()
            self.failed.emit(self._error, from_tray)

        self._error = ""
        self.changed.emit()
        self._call("RunRule", [name], CHANGE_TIMEOUT_MS, succeeded, failed)

    @Slot(str)
    def stop(self, name):
        self._call("StopRule", [name], CHANGE_TIMEOUT_MS, lambda _: None, lambda *_: None)

    @Slot()
    def dismissError(self):
        self._error = ""
        self.changed.emit()

    @Slot(result="QVariant")
    def installedApps(self):
        return programs.installed()

    @Slot(result="QStringList")
    def runningApps(self):
        return programs.running()
