import json
import shutil
import time
from dataclasses import replace
from pathlib import Path

from PySide6.QtCore import Property, QObject, QProcess, QTimer, Signal, Slot

import messages
from calls import CHANGE_TIMEOUT_MS, READ_TIMEOUT_MS
from gpu_system import System

TICK_MS = 2000
BUSY_READ_S = 4
QUIET_READ_S = 30
WAKE_NOTICE_S = 60
CLOSE_WAIT_S = 10
HELPER_TIMEOUT_MS = 15_000
COMPUTE_NODE = "nvidia-uvm"


def find_helper():
    installed = shutil.which("llt-gpu")
    if installed:
        return installed
    project = Path(__file__).resolve().parent.parent
    for build in ("release", "debug"):
        candidate = project / "target" / build / "llt-gpu"
        if candidate.is_file():
            return str(candidate)
    return ""


class Gpu(QObject):
    changed = Signal()
    clocksChanged = Signal()
    clocksApplied = Signal()
    activeChanged = Signal()

    def __init__(self, call, system=None, clock=time.monotonic, parent=None):
        super().__init__(parent)
        self._call = call
        self._system = system or System()
        self._clock = clock
        self._helper = find_helper()
        self._reader = None
        self._power = {"status": "", "slept": 0}
        self._details = {}
        self._programs = []
        self._shares = {}
        self._harmless = set()
        self._seen = set()
        self._closing = {}
        self._unexplained_since = None
        self._next_read = 0
        self._problem = ""
        self._notice = {}
        self._clocks = None
        self._limits = None
        self._clocks_error = ""
        self._clocks_unread = False
        self._clocks_busy = False
        self._timer = QTimer(self, interval=TICK_MS)
        self._timer.timeout.connect(self.refresh)

    present = Property(bool, lambda self: self._system.device is not None, constant=True)
    asleep = Property(bool, lambda self: self._power["status"] == "suspended", notify=changed)
    details = Property("QVariant", lambda self: self._details, notify=changed)
    programs = Property("QVariant", lambda self: self._programs, notify=changed)
    reasons = Property("QVariant", lambda self: self._reasons(), notify=changed)
    problem = Property(str, lambda self: self._problem, notify=changed)
    notice = Property("QVariant", lambda self: self._notice, notify=changed)
    clocks = Property("QVariant", lambda self: self._clocks or {}, notify=clocksChanged)
    limits = Property("QVariant", lambda self: self._limits or {}, notify=clocksChanged)
    clocksError = Property(str, lambda self: self._clocks_error, notify=clocksChanged)
    clocksBusy = Property(bool, lambda self: self._clocks_busy, notify=clocksChanged)
    reading = Property(bool, lambda self: self._reader is not None, notify=changed)

    def _is_active(self):
        return self._timer.isActive()

    def _set_active(self, active):
        if active == self._timer.isActive() or not self.present:
            return
        if active:
            self._timer.start()
            self.refresh()
            self.loadClocks()
        else:
            self._timer.stop()
            self._seen = set()
        self.activeChanged.emit()

    active = Property(bool, _is_active, _set_active, notify=activeChanged)

    @Slot()
    def refresh(self):
        if not self.present:
            return
        now = self._clock()
        slept_before = self._power["slept"]
        self._power = self._system.power()
        slept = self._power["slept"] > slept_before
        awake = self._power["status"] == "active"
        processes = self._users()
        open_now = {process.identity for process in processes.values()}
        if self._power["status"] == "suspended":
            self._harmless |= open_now
        elif slept:
            self._harmless |= open_now & self._seen
        self._harmless &= open_now
        self._seen = open_now
        if not awake:
            self._details = {}
            self._shares = {key: {**share, "busy": False} for key, share in self._shares.items()}
            self._next_read = 0
        if slept:
            self._unexplained_since = None
        self._show_programs(processes, now)
        if awake and now >= self._next_read:
            self.read()
        self.changed.emit()

    def _users(self):
        processes = self._system.scan()
        for identity in list(self._shares):
            pid, started = identity
            process = processes.get(pid) or self._system.process(pid)
            if process and process.started == started:
                processes[pid] = process
            else:
                del self._shares[identity]
        return processes

    def _show_programs(self, processes, now):
        self._programs = self._describe(processes)
        self._check_closing(now)
        if self._power["status"] != "active" or self._visible_reasons():
            self._unexplained_since = None
        elif self._unexplained_since is None:
            self._unexplained_since = now

    def _describe(self, processes):
        applications = {}
        for process in processes.values():
            leader = self._system.application(process)
            entry = applications.setdefault(
                leader.identity, {"leader": leader, "members": [], "nodes": frozenset()}
            )
            entry["members"].append(process)
            entry["nodes"] |= process.nodes
        return sorted(
            (self._program(entry) for entry in applications.values()),
            key=lambda program: (program["use"] == "idle", program["name"].lower(), program["pid"]),
        )

    def _program(self, entry):
        leader = replace(entry["leader"], nodes=entry["nodes"])
        members = entry["members"]
        used = [self._shares[m.identity] for m in members if m.identity in self._shares]
        if any(share["busy"] for share in used):
            use = "busy"
        elif COMPUTE_NODE in entry["nodes"]:
            use = "compute"
        elif all(member.identity in self._harmless for member in members):
            use = "idle"
        else:
            use = "unknown"
        return {
            "pid": leader.pid,
            "started": str(leader.started),
            "name": leader.name,
            "use": use,
            "memory": sum(share["memory"] or 0 for share in used),
            "kept": self._system.why_kept(leader),
            "closing": leader.identity in self._closing,
        }

    def _reasons(self):
        if self._power["status"] != "active":
            return []
        reasons = self._visible_reasons()
        if not reasons:
            since = self._unexplained_since
            hidden = since is not None and self._clock() - since > WAKE_NOTICE_S
            reasons.append({"kind": "hidden" if hidden else "settling", "names": []})
        return reasons

    def _visible_reasons(self):
        reasons = []
        if self._power["always_on"]:
            reasons.append({"kind": "always-on", "names": []})
        if self._power["screens"]:
            reasons.append({"kind": "screen", "names": self._power["screens"]})
        for kind, uses in (("used", ("busy", "compute")), ("maybe", ("unknown",))):
            names = [p["name"] for p in self._programs if p["use"] in uses]
            if names and (kind == "used" or not reasons):
                reasons.append({"kind": kind, "names": list(dict.fromkeys(names))})
        if self._power["sound"] and not reasons:
            reasons.append({"kind": "sound", "names": []})
        return reasons

    def _check_closing(self, now):
        for identity, (name, deadline) in list(self._closing.items()):
            if not self._system.running(*identity):
                del self._closing[identity]
            elif now >= deadline:
                del self._closing[identity]
                self._notice = {"kind": "still-running", "name": name}
        for program in self._programs:
            program["closing"] = (program["pid"], int(program["started"])) in self._closing

    @Slot(int, str)
    def close(self, pid, started):
        program = next(
            (p for p in self._programs if p["pid"] == pid and p["started"] == started), None
        )
        if program is None or program["kept"] or program["closing"]:
            return
        self._notice = {}
        result = self._system.ask_to_close(pid, int(started))
        if result == "asked":
            deadline = self._clock() + CLOSE_WAIT_S
            self._closing[(pid, int(started))] = (program["name"], deadline)
        elif result != "gone":
            self._notice = {"kind": result, "name": program["name"]}
        self.refresh()

    @Slot()
    def dismissNotice(self):
        self._notice = {}
        self.changed.emit()

    @Slot()
    def wakeAndRead(self):
        self.read(wake=True)
        self.changed.emit()

    def read(self, wake=False):
        if self._reader is not None:
            return
        self._next_read = self._clock() + QUIET_READ_S
        if not self._helper:
            self._problem = "llt-gpu"
            return
        self._start_helper(["status", "--wake"] if wake else ["status"])

    def _start_helper(self, arguments):
        process = QProcess(self)
        self._reader = process
        timeout = QTimer(process, singleShot=True, interval=HELPER_TIMEOUT_MS)
        timeout.timeout.connect(process.kill)

        def finished(*_):
            if self._reader is process:
                self._reader = None
                self.show(bytes(process.readAllStandardOutput().data()))
                process.deleteLater()

        process.finished.connect(finished)
        process.errorOccurred.connect(finished)
        process.start(self._helper, arguments)
        timeout.start()

    def show(self, answer):
        try:
            details = json.loads(answer)
            state = details["state"]
        except (KeyError, TypeError, ValueError):
            details, state = {}, "failed"
        if state == "awake":
            self._problem = ""
            self._details = details
            self._shares = self._identify(details["programs"])
            busy = details["busy_percent"] or any(p["busy"] for p in details["programs"])
            self._next_read = self._clock() + (BUSY_READ_S if busy else QUIET_READ_S)
            if details["clocks"]:
                self._limits = details["clocks"]["limits"]
                self.clocksChanged.emit()
        else:
            self._details = {}
            if state == "failed":
                self._problem = details.get("problem") or "llt-gpu"
        self._show_programs(self._users(), self._clock())
        self.changed.emit()

    def _identify(self, shares):
        found = {}
        for share in shares:
            process = self._system.process(share["pid"])
            if process:
                found[process.identity] = share
        return found

    @Slot()
    def loadClocks(self):
        self._request_clocks("GetGpuClocks", [])

    @Slot(int, int)
    def applyClocks(self, core, memory):
        self._request_clocks("SetGpuClocks", [core, memory])

    @Slot(bool)
    def keepClocks(self, keep):
        self._request_clocks("KeepGpuClocks", [keep])

    def _request_clocks(self, method, arguments):
        if self._clocks_busy:
            return
        self._clocks_busy = True
        self.clocksChanged.emit()
        changes = method != "GetGpuClocks"

        def succeeded(answer):
            self._clocks_busy = False
            outdated_error = changes or self._clocks_unread
            self._clocks_unread = False
            try:
                self._clocks = json.loads(answer[0])
                if self._clocks and self._clocks["limits"]:
                    self._limits = self._limits or self._clocks["limits"]
                if outdated_error:
                    self._clocks_error = ""
            except (IndexError, KeyError, TypeError, ValueError):
                self._clocks_error = messages.unreadable()
                self._clocks_unread = not changes
            self.clocksChanged.emit()
            if method == "SetGpuClocks" and not self._clocks_error:
                self._next_read = 0
                self.clocksApplied.emit()

        def failed(name, message):
            self._clocks_busy = False
            if changes or name not in messages.OUTDATED_SERVICE_ERRORS:
                self._clocks_error = messages.explain(name, message)
                self._clocks_unread = not changes
            self.clocksChanged.emit()
            if changes:
                self.loadClocks()

        timeout = CHANGE_TIMEOUT_MS if changes else READ_TIMEOUT_MS
        self._call(method, arguments, timeout, succeeded, failed)
