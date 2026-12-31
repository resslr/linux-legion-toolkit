import json
import re
import unittest

from PySide6.QtCore import QCoreApplication, QUrl
from PySide6.QtGui import QIcon
from PySide6.QtWidgets import QApplication

from automation import Automation
from automation_text import describe, list_items, list_text
from labels import Labels
from test_labels import REPOSITORY, labels, llt_names
from test_main import FakeBackend
from tray import Tray

TRIGGERS_ONLY_HERE = {
    "Before sleep",
    "When special key is pressed",
    "When battery percentage goes above",
    "When battery percentage goes below",
}
TRIGGERS = REPOSITORY / "crates" / "llt-agent" / "src" / "trigger.rs"
STEPS = REPOSITORY / "crates" / "llt-agent" / "src" / "step.rs"
CORE_NAMES = REPOSITORY / "crates" / "llt-core" / "src" / "names.rs"
DESKTOP_STEPS = REPOSITORY / "crates" / "llt-agent" / "src" / "desktop_step.rs"
CATALOG = {
    "triggers": [
        {"type": "charger-connected", "label": "When AC power adapter is connected", "fields": []},
        {
            "type": "periodic",
            "label": "Periodic action",
            "fields": [{"id": "period", "label": "Period", "input": "duration"}],
        },
        {
            "type": "device-connected",
            "label": "When device is connected",
            "fields": [{"id": "devices", "label": "Devices", "input": "devices"}],
        },
        {
            "type": "wifi-connected",
            "label": "When Wi-Fi is connected",
            "fields": [
                {"id": "networks", "label": "Wi-Fi networks", "input": "list", "optional": True}
            ],
        },
        {
            "type": "battery-below",
            "label": "When battery percentage goes below",
            "fields": [{"id": "percent", "label": "Percentage", "input": "number", "unit": "%"}],
        },
        {
            "type": "app-running",
            "label": "When app starts",
            "fields": [{"id": "apps", "label": "Apps", "input": "list"}],
        },
        {
            "type": "time-range",
            "label": "Within time range",
            "fields": [
                {"id": "from", "label": "From", "input": "time"},
                {"id": "to", "label": "To", "input": "time"},
                {
                    "id": "days",
                    "label": "Days",
                    "input": "days",
                    "choices": [
                        {"value": "mon", "label": "Monday"},
                        {"value": "tue", "label": "Tuesday"},
                    ],
                },
            ],
        },
    ],
    "steps": [
        {
            "type": "power-mode",
            "label": "Power Mode",
            "fields": [
                {
                    "id": "value",
                    "label": "Value",
                    "input": "choice",
                    "choices": [{"value": "quiet", "label": "Quiet"}],
                }
            ],
        },
        {
            "type": "delay",
            "label": "Delay",
            "fields": [{"id": "seconds", "label": "Seconds", "input": "number", "unit": "s"}],
        },
        {
            "type": "program",
            "label": "Run",
            "fields": [{"id": "command", "label": "Program and arguments", "input": "list"}],
        },
        {
            "type": "quick-action",
            "label": "Quick Action",
            "fields": [{"id": "name", "label": "Quick Action", "input": "quick-action"}],
        },
    ],
}
RULES = {
    "version": 1,
    "enabled": True,
    "rules": [
        {
            "name": "Night",
            "enabled": True,
            "match": "any",
            "triggers": [
                {"type": "battery-below", "percent": 20},
                {"type": "time-range", "from": "22:00", "to": "06:00", "days": ["tue"]},
                {"type": "app-running", "apps": ["mpv", "a b"]},
            ],
            "steps": [
                {"type": "power-mode", "value": "quiet"},
                {"type": "quick-action", "name": "Dim"},
            ],
            "exclusive": True,
            "run_on_startup": False,
        },
        {"name": "Dim", "steps": [{"type": "delay", "seconds": 5}]},
        {
            "name": "Plug",
            "triggers": [{"type": "charger-connected"}],
            "steps": [{"type": "program", "command": ["notify-send", "Hello there"]}],
        },
    ],
}


def setUpModule():
    global application
    application = QCoreApplication.instance() or QApplication([])


class FakeAutomation(Automation):
    def __init__(self, parent=None):
        super().__init__(None, parent)
        self.calls = []
        self.starts = 0

    def _start_service(self):
        self.starts += 1

    def _call(self, method, arguments, timeout, on_success, on_error):
        self.calls.append((method, arguments, on_success, on_error))

    def take(self, method):
        index = next(i for i, call in enumerate(self.calls) if call[0] == method)
        return self.calls.pop(index)

    def answer(self, method, value):
        self.take(method)[2]([value if isinstance(value, int) else json.dumps(value)])

    def fail(self, method, name, message):
        self.take(method)[3](name, message)

    def sent(self):
        return json.loads(self.take_arguments("SaveRules"))

    def take_arguments(self, method):
        return next(call for call in self.calls if call[0] == method)[1][0]


class AutomationTest(unittest.TestCase):
    def setUp(self):
        self.automation = FakeAutomation()
        self.automation.load()
        self.automation.answer("GetRules", RULES)
        self.automation.answer("GetCatalog", CATALOG)
        self.automation.answer("GetRuns", [])
        self.automation.answer("GetWarnings", [])

    def names(self):
        return [rule["name"] for rule in self.automation.sent()["rules"]]

    def test_rules_are_described_in_words(self):
        night, plug = self.automation.actions
        self.assertEqual(
            night["when"],
            "When battery percentage goes below: 20%, or within time range: 22:00–06:00 (Tue), "
            "or when app starts: mpv, a b",
        )
        self.assertEqual(night["does"], "Power Mode: Quiet → Quick Action: Dim")
        self.assertEqual(plug["does"], "Run: notify-send 'Hello there'")
        self.assertEqual([rule["name"] for rule in self.automation.quickActions], ["Dim"])
        self.assertEqual(self.automation.quickActions[0]["does"], "Delay: 5 s")

    def test_an_unchanged_draft_saves_the_same_rule(self):
        for rule in RULES["rules"]:
            draft = self.automation.draft(rule["name"])
            self.automation.saveRule(rule["name"], draft)
            sent = next(r for r in self.automation.sent()["rules"] if r["name"] == rule["name"])
            self.assertEqual({**sent, **rule}, sent)
            self.automation.answer("SaveRules", [])
            self.automation.answer("GetRules", RULES)
            self.automation.answer("GetWarnings", [])

    def test_surroundings_are_described_and_kept(self):
        triggers = [
            {"type": "periodic", "period": 90},
            {"type": "periodic", "period": 7200},
            {"type": "device-connected", "devices": ["046d:c52b Receiver, small", "1234:abcd"]},
            {"type": "wifi-connected", "networks": []},
            {"type": "wifi-connected", "networks": ["Cafe, upstairs"]},
        ]
        rule = {**RULES["rules"][0], "triggers": triggers}
        self.automation.load_rules()
        self.automation.answer("GetRules", {**RULES, "rules": [rule]})
        self.assertEqual(
            [describe(self.automation._entries("triggers"), item) for item in triggers],
            [
                "Periodic action: 90 s",
                "Periodic action: 120 min",
                "When device is connected: Receiver, small, Unnamed device (1234:abcd)",
                "When Wi-Fi is connected",
                'When Wi-Fi is connected: "Cafe, upstairs"',
            ],
        )
        self.automation.saveRule("Night", self.automation.draft("Night"))
        self.assertEqual(self.automation.sent()["rules"], [rule])

    def test_renaming_a_quick_action_keeps_its_users(self):
        draft = {**json.loads(self.automation.draft("Dim")), "name": " Darker "}
        self.automation.saveRule("Dim", json.dumps(draft))
        rules = self.automation.sent()["rules"]
        self.assertEqual([rule["name"] for rule in rules], ["Night", "Darker", "Plug"])
        self.assertEqual(rules[0]["steps"][1], {"type": "quick-action", "name": "Darker"})

    def test_a_new_rule_goes_to_the_end(self):
        draft = {**json.loads(self.automation.draft("Dim")), "name": "New"}
        self.automation.saveRule("", json.dumps(draft))
        self.assertEqual(self.names(), ["Night", "Dim", "Plug", "New"])

    def test_an_open_quotation_mark_is_explained_and_not_sent(self):
        draft = json.loads(self.automation.draft("Plug"))
        draft["steps"][0]["command"] = 'notify-send "Hello'
        self.automation.saveRule("Plug", json.dumps(draft))
        self.assertIn("quotation mark", self.automation.error)
        self.assertEqual(self.automation.calls, [])

    def test_moving_skips_the_other_kind(self):
        self.automation.move("Plug", -1)
        self.assertEqual(self.names(), ["Plug", "Dim", "Night"])
        self.automation.answer("SaveRules", [])
        self.automation.answer("GetRules", RULES)
        self.automation.answer("GetWarnings", [])
        self.automation.move("Dim", 1)
        self.assertEqual(self.automation.calls, [])

    def test_a_deleted_rule_can_be_put_back(self):
        self.automation.remove("Dim")
        self.assertEqual(self.names(), ["Night", "Plug"])
        self.automation.answer("SaveRules", [])
        self.assertEqual(self.automation.removed, "Dim")
        self.automation.undoRemove()
        self.assertEqual(self.names(), ["Night", "Dim", "Plug"])
        self.automation.answer("SaveRules", [])
        self.assertEqual(self.automation.removed, "")

    def test_a_refused_change_is_taken_back(self):
        self.automation.setRuleEnabled("Night", False)
        self.assertFalse(self.automation.actions[0]["enabled"])
        self.automation.fail("SaveRules", "x.InvalidArgs", "The actions were not saved. No.")
        self.assertTrue(self.automation.actions[0]["enabled"])
        self.assertEqual(self.automation.error, "The actions were not saved. No.")

    def test_changes_wait_for_each_other(self):
        self.automation.setEnabled(False)
        self.automation.remove("Dim")
        self.assertEqual([call[0] for call in self.automation.calls], ["SaveRules"])

    def test_warnings_are_shown_with_their_rule(self):
        self.automation.setEnabled(True)
        self.automation.answer("SaveRules", [{"rule": "Plug", "message": "Not here."}])
        self.assertEqual(self.automation.actions[1]["warnings"], ["Not here."])
        self.assertEqual(self.automation.actions[0]["warnings"], [])

    def test_a_deleted_macro_is_named_like_in_the_editor(self):
        choices = [{"value": "play-1", "label": "Macro 1"}]
        action = {"id": "action", "label": "Action", "input": "choice", "choices": choices}
        entries = {"macro": {"label": "Macro", "fields": [action]}}
        for value, shown in (("play-1", "Macro 1"), ("play-9", "Macro 9 (deleted)"), ("on", "on")):
            sentence = describe(entries, {"type": "macro", "action": value})
            self.assertEqual(sentence, f"Macro: {shown}")

    def test_warnings_come_with_loaded_rules(self):
        self.automation.load_rules()
        self.automation.answer("GetRules", RULES)
        self.automation.answer("GetWarnings", [{"rule": "Night", "message": "Too late."}])
        self.assertEqual(self.automation.actions[0]["warnings"], ["Too late."])
        self.automation.setEnabled(False)
        self.automation.answer("SaveRules", [{"rule": "Night", "message": "Still."}])
        self.automation.answer("GetRules", RULES)
        self.automation.fail("GetWarnings", "org.freedesktop.DBus.Error.UnknownMethod", "x")
        self.assertEqual(self.automation.actions[0]["warnings"], ["Still."])

    def test_the_tray_icon_needs_no_warnings(self):
        tray = FakeAutomation()
        tray.load_rules()
        tray.answer("GetRules", RULES)
        self.assertEqual(tray.calls, [])

    def check(self, **values):
        draft = {**json.loads(self.automation.draft("Plug")), **values}
        self.automation.checkRule(json.dumps(draft))
        self.automation._check_soon.stop()
        self.automation._check()

    def test_only_the_newest_draft_is_judged(self):
        note = {"part": "steps", "place": 0, "text": "Skipped."}
        self.check(name="")
        self.check(run_on_startup=True)
        rule = json.loads(self.automation.calls[-1][1][0])
        self.assertEqual(rule["steps"][0]["command"], ["notify-send", "Hello there"])
        self.automation.answer("CheckRule", [{"rule": "", "message": "x", "notes": []}])
        self.assertEqual(self.automation.notes, [])
        self.automation.answer("CheckRule", [{"rule": "Plug", "message": "x", "notes": [note]}])
        self.assertEqual(self.automation.notes, [note])
        self.automation.forgetNotes()
        self.assertEqual(self.automation.notes, [])

    def test_a_draft_with_an_open_quotation_mark_is_not_checked(self):
        self.check(steps=[{"type": "program", "command": '"Hello'}])
        self.assertEqual(self.automation.calls, [])
        self.assertEqual(self.automation.error, "")

    def test_looking_for_devices_ends_with_any_answer(self):
        self.automation.loadCatalog()
        self.assertTrue(self.automation.looking)
        self.automation.fail("GetCatalog", "x", "No.")
        self.assertFalse(self.automation.looking)
        self.automation.loadCatalog()
        self.automation.answer("GetCatalog", CATALOG)
        self.assertFalse(self.automation.looking)

    def test_a_broken_file_offers_a_fresh_start(self):
        self.automation.load()
        self.automation.fail("GetRules", "org.freedesktop.DBus.Error.Failed", "It is damaged.")
        self.assertEqual(self.automation.state, "invalid")
        self.assertEqual(self.automation.problem, "It is damaged.")
        self.automation.startOver()
        self.assertEqual(self.automation.sent()["rules"], [])

    def test_a_missing_service_is_explained(self):
        self.automation.load()
        self.automation.fail("GetRules", "org.freedesktop.DBus.Error.ServiceUnknown", "x")
        self.assertEqual(self.automation.state, "missing")
        self.assertIn("isn't running", self.automation.problem)
        self.automation.load_rules()
        self.automation.fail("GetRules", "org.freedesktop.DBus.Error.ServiceUnknown", "x")
        self.assertEqual(self.automation.starts, 1)

    def run_of(self, state, error=None, identity=3, cause="manual"):
        return {
            "id": identity,
            "rule": "Dim",
            "cause": cause,
            "state": state,
            "message": None,
            "started": 1798561385,
            "finished": None,
            "steps": [{"step": "delay 5", "error": error}],
            "total_steps": 1,
        }

    def test_only_failures_of_own_runs_are_announced(self):
        told = []
        self.automation.failed.connect(lambda text, from_tray: told.append((text, from_tray)))
        self.automation.run("Dim")
        self.automation.answer("RunRule", 3)
        self.automation.run_changed(json.dumps(self.run_of("running")))
        self.assertTrue(self.automation.quickActions[0]["running"])
        self.automation.run_changed(json.dumps(self.run_of("failed", "It broke.")))
        self.automation.run_changed(json.dumps(self.run_of("failed", "Other.", 4, "startup")))
        self.assertEqual(told, [("Dim: It broke.", False)])
        self.assertFalse(self.automation.quickActions[0]["running"])
        self.assertEqual([run["id"] for run in self.automation.runs], [4, 3])
        self.assertEqual(self.automation.runs[1]["outcome"], "It broke.")

    def test_a_finished_run_tells_what_was_read_back(self):
        run = self.run_of("done")
        run["steps"] = [
            {"step": "wifi off", "result": "Wi-Fi is off.", "error": None},
            {"step": "delay 5", "result": None, "error": None},
        ]
        self.automation.run_changed(json.dumps(run))
        self.assertEqual(self.automation.runs[0]["outcome"], "Wi-Fi is off.")

    def test_a_run_that_fails_before_its_number_arrives_is_announced(self):
        told = []
        self.automation.failed.connect(lambda text, from_tray: told.append((text, from_tray)))
        self.automation.start("Dim", True)
        self.automation.run_changed(json.dumps(self.run_of("failed", "It broke.")))
        self.automation.answer("RunRule", 3)
        self.assertEqual(told, [("Dim: It broke.", True)])


class TextTest(unittest.TestCase):
    def test_lists_survive_being_edited_as_text(self):
        for field, items in (
            ("apps", ["mpv", "a b", "c,d", 'e"f']),
            ("command", ["/opt/x y", "--name=a b", "", "it's", "$HOME"]),
        ):
            self.assertEqual(list_items(field, list_text(field, items)), items)
        self.assertEqual(list_items("apps", " mpv,, steam ,"), ["mpv", "steam"])


class NamesTest(unittest.TestCase):
    def test_names_are_those_of_llt(self):
        names = labels("Object.values(names)", "AutomationLabels.js")
        self.assertEqual(set(names) - llt_names(), set())

    def test_triggers_are_those_of_llt(self):
        source = TRIGGERS.read_text()
        kind = r'(?:plain|apps|devices|Kind::new)\(\s*"[a-z-]+",\s*"([^"]+)"'
        names = set(re.findall(kind, source))
        self.assertGreater(len(names), 35)
        self.assertEqual(names - llt_names(), TRIGGERS_ONLY_HERE)

    def test_steps_of_the_desktop_are_those_of_llt(self):
        source = DESKTOP_STEPS.read_text()
        names = re.findall(r'make\(\s*"[a-z-]+",\s*"([^"]+)"', source)
        self.assertGreater(len(names), 10)
        self.assertEqual(set(names) - llt_names(), set())


KIND = r'(?:plain|apps|devices|make|Kind::new)\(\s*"([a-z-]+)",\s*"([^"]+)"'


def catalog_js(expression):
    return labels(expression, "AutomationCatalog.js")


class CatalogTest(unittest.TestCase):
    def ids(self, *sources):
        return {kind for source in sources for kind, _ in re.findall(KIND, source.read_text())}

    def features(self):
        text = (CORE_NAMES.parent / "features.rs").read_text()
        body = text[text.index("fn name("):]
        found = set(re.findall(r'=> "([a-z-]+)"', body[: body.index("\n    }\n")]))
        return found

    def test_every_trigger_and_step_has_a_group_an_icon_and_an_explanation(self):
        self.assertGreater(len(self.features()), 5)
        for groups, known in (
            ("triggers", self.ids(TRIGGERS)),
            ("steps", self.ids(STEPS, DESKTOP_STEPS) | self.features()),
        ):
            described = catalog_js(f"Object.assign({{}}, ...{groups}.map(group => group.kinds))")
            self.assertEqual(set(described), known)
            for kind, details in described.items():
                self.assertRegex(details["about"], r"^[A-Z].*\.$", kind)
                self.assertTrue(details["icon"], kind)

    def offered(self, entries, quick=()):
        call = f"choices(steps, {json.dumps(entries)}, {json.dumps(list(quick))})"
        return catalog_js(call)

    def test_what_a_laptop_can_never_have_is_hidden_and_the_rest_says_why(self):
        entries = [
            {"type": "hdr", "label": "HDR", "unavailable": "No HDR.", "unsupported": True},
            {"type": "wifi", "label": "Wi-Fi", "unavailable": "Not running.", "unsupported": False},
            {"type": "new-step", "label": "New step", "unavailable": None, "unsupported": False},
            {"type": "quick-action", "label": "Quick Action", "unavailable": None},
            {"type": "power-mode", "label": "Power Mode", "unavailable": None},
        ]
        shown = [(entry["name"], entry["group"], entry["blocked"]) for entry in self.offered(entries)]
        self.assertEqual(
            shown,
            [
                ("Power Mode", "Power", ""),
                ("Wi-Fi", "Network", "Not running."),
                ("Quick Action", "Other", "There is no other Quick Action yet."),
                ("New step", "Other", ""),
            ],
        )
        self.assertEqual(self.offered(entries, ["Dim"])[2]["blocked"], "")


class SearchTest(unittest.TestCase):
    ENTRIES = [
        {"name": "Power Mode", "about": "Changes the performance mode.", "group": "Power"},
        {"name": "Wi-Fi", "about": "Turns Wi-Fi on or off.", "group": "Network", "blocked": "No."},
        {"name": "Airplane mode", "about": "Turns off Wi-Fi.", "group": "Network"},
        {"name": "Custom Mode preset", "about": "Uses your limits."},
    ]

    def found(self, text):
        call = f"matching({json.dumps(self.ENTRIES)}, {json.dumps(text)})"
        return [entry["name"] for entry in labels(call, "Search.js")]

    def test_everything_is_shown_without_a_search(self):
        self.assertEqual(self.found("  "), [entry["name"] for entry in self.ENTRIES])

    def test_names_come_before_explanations_and_possible_before_blocked(self):
        self.assertEqual(self.found("mode"), ["Power Mode", "Airplane mode", "Custom Mode preset"])
        self.assertEqual(self.found("WIFI"), ["Airplane mode", "Wi-Fi"])
        self.assertEqual(self.found("off turns"), ["Airplane mode", "Wi-Fi"])
        self.assertEqual(self.found("network"), ["Airplane mode", "Wi-Fi"])
        self.assertEqual(self.found("limits mode"), ["Custom Mode preset"])
        self.assertEqual(self.found("nothing"), [])


class LabelsTest(unittest.TestCase):
    def test_chosen_devices_stay_when_they_are_unplugged(self):
        connected = json.dumps([{"value": "046d:c52b Mouse", "label": "Mouse"}])
        chosen = json.dumps(["046d:c52b Old name", "1234:abcd Stick"])
        shown = labels(f"devices({connected}, {chosen})", "AutomationLabels.js")
        self.assertEqual([device["chosen"] for device in shown], [True, True])
        self.assertEqual([device["absent"] for device in shown], [False, True])
        self.assertEqual(shown[1]["value"], "1234:abcd Stick")
        left = labels(f'chooseDevice({chosen}, "046d:c52b Mouse", false)', "AutomationLabels.js")
        self.assertEqual(left, ["1234:abcd Stick"])

    def test_network_names_become_a_list_again(self):
        names = ["Cafe, upstairs", 'The "Net"', "Home"]
        text = labels(f'listText({json.dumps(names)})', "AutomationLabels.js")
        self.assertEqual(list_items("networks", text), names)

    def test_a_network_is_added_once_and_keeps_what_was_typed(self):
        def added(text, *names):
            call = f"addToList({json.dumps(text)}, {json.dumps(names)})"
            return labels(call, "AutomationLabels.js")

        self.assertEqual(added("Office", "Home"), "Office, Home")
        self.assertEqual(added("Office, ", "Home"), "Office, Home")
        self.assertEqual(added("", "Home"), "Home")
        self.assertEqual(added("Office,Home", "Home"), "Office,Home")
        self.assertEqual(added('"Cafe, upstairs"', "Cafe, upstairs"), '"Cafe, upstairs"')

    def test_the_app_reads_lists_like_the_page(self):
        for text in ("", " mpv,, steam ,", '"c,d", "e""f", a b', 'a, "b c"'):
            shown = labels(f"listItems({json.dumps(text)})", "AutomationLabels.js")
            self.assertEqual(shown, list_items("apps", text), text)

    def test_changing_the_unit_keeps_the_duration(self):
        def converted(seconds, unit, before=None, limits=(10, 7200)):
            values = ", ".join(json.dumps(value) for value in (seconds, unit, before, *limits))
            return labels(f"duration({values})", "AutomationLabels.js")

        self.assertEqual(converted(300, 1), 300)
        self.assertEqual(converted(300, 60), 300)
        self.assertEqual(converted(90, 60), 120)
        self.assertEqual(converted(120, 1, {"shown": 120, "exact": 90}), 90)
        self.assertEqual(converted(180, 1, {"shown": 120, "exact": 90}), 180)
        self.assertEqual(converted(5, 60), 60)
        self.assertEqual(converted(3590, 60, None, (1, 3599)), 3540)

    def test_times_are_checked_while_they_are_typed(self):
        for text, time in (("08:30", "08:30"), (" 8:30", "08:30"), ("8:5", ""), ("25:99", "")):
            shown = labels(f"timeOf({json.dumps(text)})", "AutomationLabels.js")
            self.assertEqual(shown, time)
        catalog = json.dumps(CATALOG)
        rule = {"name": "x", "quick": False, "steps": [{"type": "delay", "seconds": 1}]}
        for start, end, gap in (
            ("8:00", "9:00", ""),
            ("8:", "9:00", "Enter a time such as 08:30"),
            ("8:00", "08:00", "Choose two different times"),
        ):
            trigger = {"type": "time-range", "from": start, "to": end, "days": []}
            draft = json.dumps({**rule, "triggers": [trigger]})
            shown = labels(f"missing({draft}, {catalog})", "AutomationLabels.js")
            self.assertEqual(shown, gap)
        draft = json.dumps({**rule, "triggers": [{**trigger, "from": "7:00"}]})
        saved = labels(f"finished({draft}, {catalog})", "AutomationLabels.js")
        self.assertEqual(saved["triggers"][0]["from"], "07:00")
        self.assertNotIn("quick", saved)

    def test_a_choice_the_laptop_lacks_is_noticed(self):
        entry = json.dumps(CATALOG["steps"][0])
        for value, gone in (("quiet", False), ("extreme", True)):
            item = json.dumps({"type": "power-mode", "value": value})
            shown = labels(f"choiceIsGone({entry}, {item})", "AutomationLabels.js")
            self.assertEqual(shown, gone)

    def test_only_devices_and_needed_texts_may_not_be_empty(self):
        for field, value, empty in (
            ({"input": "devices"}, [], True),
            ({"input": "days"}, [], False),
            ({"input": "list", "optional": True}, "", False),
            ({"input": "list"}, " ", True),
        ):
            call = f"isEmpty({json.dumps(field)}, {json.dumps(value)})"
            self.assertEqual(labels(call, "AutomationLabels.js"), empty)

    def test_a_chosen_file_becomes_its_path(self):
        for path in ("/home/a b/100%.wav", "/tmp/ä#1?.ogg"):
            url = json.dumps(QUrl.fromLocalFile(path).toString())
            shown = labels(f"localPath({url})", "AutomationLabels.js")
            self.assertEqual(shown, path)


class TrayTest(unittest.TestCase):
    def test_quick_actions_are_in_the_menu(self):
        backend = FakeBackend()
        backend._automation = FakeAutomation(parent=backend)
        tray = Tray(backend, Labels(application), QIcon())
        self.assertFalse(tray._quick_actions.menuAction().isVisible())
        tray.refresh()
        backend.automation.answer("GetRules", RULES)
        self.assertTrue(tray._quick_actions.menuAction().isVisible())
        (action,) = tray._quick_actions.actions()
        action.trigger()
        self.assertEqual(backend.automation.calls[-1][:2], ("RunRule", ["Dim"]))


if __name__ == "__main__":
    unittest.main()
