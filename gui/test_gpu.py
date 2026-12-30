import json
import os
import subprocess
import sys
import tempfile
import unittest
from dataclasses import replace
from pathlib import Path

import gpu
import gpu_system

APPS = "/user.slice/user-1000.slice/user@1000.service/app.slice"
SESSION = "/user.slice/user-1000.slice/user@1000.service/session.slice"
UID = 1000
LIMITS = {
    "core": {"min": -500, "max": 500, "step": 1},
    "memory": {"min": -2000, "max": 3000, "step": 1},
}


class FakeRoot:
    def __init__(self, folder):
        self.root = Path(folder)
        self.device = self.root / "sys/bus/pci/devices/0000:02:00.0"
        self.write(self.device / "vendor", "0x10de")
        self.write(self.device / "class", "0x030000")
        self.write(self.device / "drm/renderD129/dev", "226:129")
        self.write(self.device / "drm/card0/card0-HDMI-A-1/enabled", "disabled")
        self.power("suspended", 100)
        self.process(1, "systemd", parent=0, uid=0, cgroup="/init.scope")
        self.process(900, "systemd", parent=1, cgroup=f"{APPS}/../init.scope")

    def write(self, path, text):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def power(self, status, slept, control="auto"):
        self.write(self.device / "power/runtime_status", status)
        self.write(self.device / "power/runtime_suspended_time", str(slept))
        self.write(self.device / "power/control", control)

    def process(
        self, pid, name, nodes=(), parent=900, uid=UID, cgroup=f"{APPS}/a.scope", arguments=()
    ):
        folder = self.root / "proc" / str(pid)
        fields = ["S", str(parent), *["0"] * 17, str(pid * 10)]
        self.write(folder / "stat", f"{pid} ({name[:15]}) {' '.join(fields)}")
        self.write(folder / "status", f"Name:\t{name}\nUid:\t{uid}\t{uid}\t{uid}\t{uid}\n")
        self.write(folder / "cgroup", f"0::{cgroup}\n")
        self.write(folder / "cmdline", "\0".join([name, *arguments]) + "\0")
        (folder / "fd").mkdir(exist_ok=True)
        (folder / "exe").unlink(missing_ok=True)
        (folder / "exe").symlink_to(f"/usr/bin/{name}")
        for old in (folder / "fd").iterdir():
            old.unlink()
        for number, node in enumerate(nodes):
            (folder / "fd" / str(number)).symlink_to(f"/dev/{node}")


class RecordingSystem(gpu_system.System):
    def __init__(self, root):
        super().__init__(root, uid=UID, own_pid=999_999)
        self.asked = []
        self.result = "asked"

    def ask_to_close(self, pid, started):
        self.asked.append((pid, started))
        return self.result


class GpuTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.fake = FakeRoot(folder.name)
        self.system = RecordingSystem(folder.name)
        self.now = 1000.0
        self.reads = []
        self.calls = []
        self.gpu = gpu.Gpu(
            lambda *call: self.calls.append(call), system=self.system, clock=lambda: self.now
        )
        self.gpu.read = lambda wake=False: self.reads.append(self.now)

    def tick(self, seconds=2):
        self.now += seconds
        self.gpu.refresh()

    def programs(self):
        return {program["name"]: program for program in self.gpu.programs}

    def details(self, busy_percent=0, programs=()):
        return json.dumps(
            {
                "state": "awake",
                "busy_percent": busy_percent,
                "programs": list(programs),
                "clocks": {"offsets": {"core": 0, "memory": 0}, "limits": LIMITS},
            }
        )

    def test_a_sleeping_gpu_is_never_read(self):
        for _ in range(100):
            self.tick()
        self.assertTrue(self.gpu.asleep)
        self.assertEqual((self.reads, self.gpu.reasons), ([], []))

    def test_an_idle_gpu_is_read_rarely_enough_to_fall_asleep(self):
        self.fake.power("active", 100)
        self.gpu.read = lambda wake=False: (
            self.reads.append(self.now),
            self.gpu.show(self.details()),
        )
        for _ in range(30):
            self.tick()
        self.assertEqual(len(self.reads), 2)
        self.assertGreaterEqual(self.reads[1] - self.reads[0], gpu.QUIET_READ_S)

    def test_a_busy_gpu_is_read_often(self):
        self.fake.power("active", 100)
        self.gpu.read = lambda wake=False: (
            self.reads.append(self.now),
            self.gpu.show(self.details(busy_percent=80)),
        )
        for _ in range(10):
            self.tick()
        self.assertEqual(len(self.reads), 5)

    def test_programs_open_during_sleep_do_not_keep_it_awake(self):
        self.fake.process(50, "steam", ["nvidia0"])
        self.tick()
        self.assertEqual(self.programs()["steam"]["use"], "idle")
        self.fake.power("active", 100)
        self.fake.process(60, "game", ["nvidia0"])
        self.tick()
        self.assertEqual(self.programs()["steam"]["use"], "idle")
        self.assertEqual(self.programs()["game"]["use"], "unknown")
        self.assertEqual(self.gpu.reasons, [{"kind": "maybe", "names": ["game"]}])

    def test_a_short_sleep_between_looks_counts(self):
        self.fake.power("active", 100)
        self.fake.process(50, "steam", ["nvidia0"])
        self.tick()
        self.assertEqual(self.programs()["steam"]["use"], "unknown")
        self.fake.power("active", 900)
        self.fake.process(60, "game", ["nvidia0"])
        self.tick()
        self.assertEqual(self.programs()["steam"]["use"], "idle")
        self.assertEqual(self.programs()["game"]["use"], "unknown")

    def test_activity_and_computation_outweigh_earlier_sleep(self):
        self.fake.process(50, "game", ["nvidia0"])
        self.fake.process(60, "trainer", ["nvidia0", "nvidia-uvm"])
        self.tick()
        self.fake.power("active", 200)
        self.tick()
        self.gpu.show(self.details(programs=[{"pid": 50, "memory": 5, "busy": True}]))
        self.assertEqual(self.programs()["game"]["use"], "busy")
        self.assertEqual(self.programs()["trainer"]["use"], "compute")
        self.assertEqual(self.gpu.reasons, [{"kind": "used", "names": ["game", "trainer"]}])

    def test_other_reasons_to_stay_awake_are_named(self):
        self.fake.power("active", 100, control="on")
        self.fake.write(self.fake.device / "drm/card0/card0-HDMI-A-1/enabled", "enabled")
        self.tick()
        self.assertEqual([r["kind"] for r in self.gpu.reasons], ["always-on", "screen"])
        self.assertEqual(self.gpu.reasons[1]["names"], ["HDMI-A-1"])

    def test_an_unexplained_awake_gpu_is_admitted(self):
        self.fake.power("active", 100)
        self.tick()
        self.assertEqual(self.gpu.reasons[0]["kind"], "settling")
        self.tick(gpu.WAKE_NOTICE_S + 1)
        self.assertEqual(self.gpu.reasons[0]["kind"], "hidden")

    def test_only_unexplained_time_awake_counts(self):
        self.fake.power("active", 100)
        self.fake.process(50, "game", ["nvidia0"])
        self.tick()
        self.tick(gpu.WAKE_NOTICE_S + 1)
        self.assertEqual(self.gpu.reasons[0]["kind"], "maybe")
        self.fake.process(50, "game")
        self.tick()
        self.assertEqual(self.gpu.reasons[0]["kind"], "settling")
        self.tick(gpu.WAKE_NOTICE_S + 1)
        self.assertEqual(self.gpu.reasons[0]["kind"], "hidden")
        self.fake.power("active", 900)
        self.tick()
        self.assertEqual(self.gpu.reasons[0]["kind"], "settling")

    def test_control_nodes_and_the_other_gpu_do_not_count(self):
        self.fake.process(50, "monitor", ["nvidiactl", "dri/renderD128"])
        self.fake.process(60, "viewer", ["dri/renderD129"])
        self.tick()
        self.assertEqual(list(self.programs()), ["viewer"])

    def test_helper_processes_are_shown_as_their_application(self):
        unit = f"{APPS}/b.scope"
        self.fake.process(50, "browser", cgroup=unit)
        self.fake.process(51, "browser", (), 50, cgroup=unit, arguments=["--type=zygote"])
        self.fake.process(
            52, "browser", ["nvidia0"], 51, cgroup=unit, arguments=["--type=gpu-process"]
        )
        self.fake.process(60, "shell")
        self.fake.process(61, "game", ["nvidia0"], 60, arguments=["--type=large"])
        self.tick()
        found = {name: program["pid"] for name, program in self.programs().items()}
        self.assertEqual(found, {"browser": 50, "game": 61})

    def test_the_desktop_the_system_and_this_app_are_kept(self):
        self.system.own_pid = 81
        self.fake.process(50, "kwin_wayland", ["nvidia0"])
        self.fake.process(51, "renamed", ["nvidia0"], cgroup=f"{SESSION}/plasma.service")
        self.fake.process(52, "compositor", ["nvidia0", "dri/card0"])
        self.fake.process(53, "powerd", ["nvidia0"], uid=0)
        self.fake.process(54, "session", ["nvidia0"], parent=70)
        self.fake.process(70, "greeter", uid=0)
        self.fake.process(80, "terminal", ["nvidia0"])
        self.fake.process(81, "python3", ["nvidia0"], parent=80)
        self.fake.process(90, "game", ["nvidia0"])
        self.tick()
        kept = {name: program["kept"] for name, program in self.programs().items()}
        self.assertEqual(
            kept,
            {
                "kwin_wayland": "desktop",
                "renamed": "desktop",
                "compositor": "desktop",
                "powerd": "system",
                "session": "desktop",
                "terminal": "outside",
                "python3": "self",
                "game": "",
            },
        )
        for program in self.gpu.programs:
            self.gpu.close(program["pid"], program["started"])
        self.assertEqual(self.system.asked, [(90, 900)])

    def test_only_listed_programs_can_be_closed(self):
        self.fake.process(50, "game", ["nvidia0"])
        self.fake.process(51, "editor")
        self.tick()
        self.gpu.close(51, "510")
        self.gpu.close(50, "499")
        self.assertEqual(self.system.asked, [])

    def test_a_program_that_stays_is_reported(self):
        self.fake.process(50, "game", ["nvidia0"])
        self.tick()
        self.gpu.close(50, "500")
        self.gpu.close(50, "500")
        self.assertEqual(self.system.asked, [(50, 500)])
        self.assertTrue(self.programs()["game"]["closing"])
        self.tick(gpu.CLOSE_WAIT_S + 1)
        self.assertEqual(self.gpu.notice, {"kind": "still-running", "name": "game"})
        self.assertFalse(self.programs()["game"]["closing"])

    def test_broken_answers_do_not_crash(self):
        self.fake.power("active", 100)
        for answer in (b"", b"nonsense", b"[]", b"null", b'{"state":"failed","problem":"no"}'):
            self.gpu.show(answer)
            self.assertTrue(self.gpu.problem)
        self.gpu.show(self.details())
        self.assertEqual(self.gpu.problem, "")
        self.assertEqual(self.gpu.limits, LIMITS)

    def test_clock_changes_show_what_the_service_reports(self):
        applied = []
        self.gpu.clocksApplied.connect(lambda: applied.append(True))
        self.gpu.applyClocks(100, 200)
        self.gpu.applyClocks(300, 400)
        self.assertEqual([call[:2] for call in self.calls], [("SetGpuClocks", [100, 200])])
        state = {"offsets": {"core": 100, "memory": 200}, "in_use": True, "limits": LIMITS}
        self.calls.pop()[3]([json.dumps(state)])
        self.assertEqual((self.gpu.clocks, applied), (state, [True]))
        self.gpu.applyClocks(300, 400)
        self.calls.pop()[4]("org.freedesktop.DBus.Error.Failed", "No.")
        self.assertEqual(self.gpu.clocksError, "No.")
        self.assertEqual(self.calls.pop()[0], "GetGpuClocks")

    def test_only_errors_of_reading_disappear_with_the_next_answer(self):
        failed = "org.freedesktop.DBus.Error.Failed"
        self.gpu.loadClocks()
        self.calls.pop()[4](failed, "Not read.")
        self.assertEqual(self.gpu.clocksError, "Not read.")
        self.gpu.loadClocks()
        self.calls.pop()[3](["null"])
        self.assertEqual(self.gpu.clocksError, "")
        self.gpu.applyClocks(1, 1)
        self.calls.pop()[4](failed, "Not changed.")
        self.calls.pop()[3](["null"])
        self.assertEqual(self.gpu.clocksError, "Not changed.")

    def test_an_older_service_only_hides_overclocking(self):
        self.gpu.loadClocks()
        self.calls.pop()[4]("org.freedesktop.DBus.Error.UnknownMethod", "unknown")
        self.assertEqual((self.gpu.clocks, self.gpu.clocksError), ({}, ""))
        self.gpu.loadClocks()
        self.calls.pop()[3](["null"])
        self.assertEqual((self.gpu.clocks, self.gpu.clocksError), ({}, ""))

    def test_a_laptop_without_nvidia_has_no_page(self):
        with tempfile.TemporaryDirectory() as folder:
            absent = gpu.Gpu(None, system=gpu_system.System(folder))
            self.assertFalse(absent.present)
            absent.active = True
            absent.refresh()
            self.assertFalse(absent.active)


class ClosingTest(unittest.TestCase):
    def setUp(self):
        self.system = gpu_system.System()
        self.system.why_kept = lambda process: self.kept
        self.kept = ""
        command = [sys.executable, "-c", "import sys; sys.stdin.read()"]
        self.child = subprocess.Popen(command, stdin=subprocess.PIPE)
        self.addCleanup(self.stop)
        self.started = self.system.process(self.child.pid).started

    def stop(self):
        self.child.stdin.close()
        self.child.wait(10)

    def test_the_right_process_is_asked_to_quit(self):
        self.assertEqual(self.system.ask_to_close(self.child.pid, self.started), "asked")
        self.assertEqual(self.child.wait(10), -15)
        self.assertEqual(self.system.ask_to_close(self.child.pid, self.started), "gone")

    def test_a_reused_process_number_is_left_alone(self):
        self.assertEqual(self.system.ask_to_close(self.child.pid, self.started - 1), "gone")
        self.assertIsNone(self.child.poll())

    def test_a_process_that_became_protected_is_left_alone(self):
        self.kept = "desktop"
        self.assertEqual(self.system.ask_to_close(self.child.pid, self.started), "kept")
        self.assertIsNone(self.child.poll())


class OwnershipTest(unittest.TestCase):
    def test_real_processes_are_judged_by_all_their_user_ids(self):
        system = gpu_system.System()
        own = system.process(os.getpid())
        self.assertEqual(own.uids, {os.getuid()})
        elevated = replace(own, uids=frozenset({os.getuid(), os.getuid() + 1}))
        self.assertEqual(system.why_kept(elevated), "system")


if __name__ == "__main__":
    unittest.main()
