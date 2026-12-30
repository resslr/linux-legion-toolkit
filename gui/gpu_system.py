import os
import signal
from dataclasses import dataclass, field, replace
from pathlib import Path

NVIDIA = "0x10de"
DISPLAY_CLASS = "0x03"
CONTROL_NODES = ("nvidiactl", "nvidia-modeset", "nvidia-uvm-tools")
HELPER_ARGUMENTS = ("--type=", "-contentproc")
DESKTOP_PROGRAMS = {
    "Hyprland",
    "Xorg",
    "Xwayland",
    "ags",
    "awesome",
    "bspwm",
    "budgie-daemon",
    "budgie-desktop-view",
    "budgie-panel",
    "budgie-screensaver",
    "budgie-session-binary",
    "budgie-wm",
    "cinnamon",
    "cinnamon-screensaver",
    "cinnamon-session",
    "cinnamon-session-binary",
    "compiz",
    "cosmic-bg",
    "cosmic-comp",
    "cosmic-launcher",
    "cosmic-notifications",
    "cosmic-osd",
    "cosmic-panel",
    "cosmic-session",
    "cosmic-workspaces",
    "dunst",
    "enlightenment",
    "eww",
    "fluxbox",
    "gala",
    "gdm-wayland-session",
    "gdm-x-session",
    "gnome-flashback",
    "gnome-session",
    "gnome-session-binary",
    "gnome-session-service",
    "gnome-shell",
    "hyprlock",
    "hyprpaper",
    "i3",
    "i3bar",
    "icewm",
    "io.elementary.wingpanel",
    "kded6",
    "krunner",
    "kscreenlocker_greet",
    "ksmserver",
    "ksmserver-logout-greeter",
    "kwin_wayland",
    "kwin_wayland_wrapper",
    "kwin_x11",
    "labwc",
    "lxpanel",
    "lxqt-notificationd",
    "lxqt-panel",
    "lxqt-session",
    "lxsession",
    "magpie-wm",
    "mako",
    "marco",
    "mate-panel",
    "mate-screensaver",
    "mate-session",
    "metacity",
    "muffin",
    "mutter",
    "mutter-x11-frames",
    "nemo-desktop",
    "niri",
    "openbox",
    "picom",
    "plasma_session",
    "plasmashell",
    "polybar",
    "qs",
    "qtile",
    "quickshell",
    "river",
    "sddm-helper",
    "start-hyprland",
    "startplasma-wayland",
    "startplasma-x11",
    "sway",
    "swaybar",
    "swaybg",
    "swaylock",
    "swaync",
    "systemd",
    "tint2",
    "waybar",
    "wayfire",
    "weston",
    "xfce4-notifyd",
    "xfce4-panel",
    "xfce4-screensaver",
    "xfce4-session",
    "xfdesktop",
    "xfwm4",
    "xwayland-satellite",
}


@dataclass(frozen=True)
class Process:
    pid: int
    started: int
    parent: int
    uids: frozenset
    name: str
    path: str
    cgroup: str
    helper: bool
    nodes: frozenset = field(default=frozenset())

    @property
    def identity(self):
        return (self.pid, self.started)


def same_program(one, other):
    return (
        bool(one.path)
        and (one.path, one.uids, one.cgroup) == (other.path, other.uids, other.cgroup)
    )


class System:
    def __init__(self, root="/", uid=None, own_pid=None):
        self.root = Path(root)
        self.uid = os.getuid() if uid is None else uid
        self.own_pid = own_pid or os.getpid()
        self.device = self._find_device()
        self.nodes = self._device_nodes()

    def _read(self, path):
        try:
            return path.read_text(errors="replace").strip()
        except OSError:
            return ""

    def _find_device(self):
        try:
            devices = sorted((self.root / "sys/bus/pci/devices").iterdir())
        except OSError:
            return None
        for device in devices:
            is_nvidia = self._read(device / "vendor") == NVIDIA
            if is_nvidia and self._read(device / "class").startswith(DISPLAY_CLASS):
                return device
        return None

    def _device_nodes(self):
        if self.device is None:
            return frozenset()
        try:
            render = {f"/dev/dri/{node.name}" for node in (self.device / "drm").iterdir()}
        except OSError:
            render = set()
        return frozenset(render)

    def power(self):
        power = self.device / "power"
        try:
            slept = int(self._read(power / "runtime_suspended_time") or 0)
        except ValueError:
            slept = 0
        return {
            "status": self._read(power / "runtime_status"),
            "always_on": self._read(power / "control") == "on",
            "slept": slept,
            "screens": self._screens(),
            "sound": self._sound(),
        }

    def _screens(self):
        connectors = sorted((self.device / "drm").glob("card*/card*-*"))
        return [
            connector.name.split("-", 1)[1]
            for connector in connectors
            if self._read(connector / "enabled") == "enabled"
        ]

    def _sound(self):
        audio = self.device.with_name(self.device.name.rsplit(".", 1)[0] + ".1")
        return self._read(audio / "power/runtime_status") == "active"

    def process(self, pid):
        folder = self.root / "proc" / str(pid)
        try:
            name, fields = (folder / "stat").read_text(errors="replace").rsplit(")", 1)
            fields = fields.split()
            status = (folder / "status").read_text(errors="replace")
        except (OSError, ValueError):
            return None
        uids = next((line for line in status.splitlines() if line.startswith("Uid:")), "Uid: -1")
        try:
            path = os.readlink(folder / "exe").removesuffix(" (deleted)")
        except OSError:
            path = ""
        name = name.split("(", 1)[-1]
        program = os.path.basename(path)
        arguments = self._read(folder / "cmdline").split("\0")[1:]
        return Process(
            pid=pid,
            started=int(fields[19]),
            parent=int(fields[1]),
            uids=frozenset(int(uid) for uid in uids.split()[1:]),
            name=program if program.startswith(name) else name,
            path=path,
            cgroup=self._read(folder / "cgroup").rsplit("::", 1)[-1],
            helper=any(argument.startswith(HELPER_ARGUMENTS) for argument in arguments),
        )

    def scan(self):
        found = {}
        try:
            entries = [entry for entry in os.scandir(self.root / "proc") if entry.name.isdigit()]
        except OSError:
            return found
        for entry in entries:
            nodes = self._open_nodes(entry.path)
            process = self.process(int(entry.name)) if nodes else None
            if process:
                found[process.pid] = replace(process, nodes=nodes)
        return found

    def _open_nodes(self, folder):
        nodes = set()
        try:
            descriptors = list(os.scandir(f"{folder}/fd"))
        except OSError:
            return frozenset()
        for descriptor in descriptors:
            try:
                target = os.readlink(descriptor.path)
            except OSError:
                continue
            name = target.removeprefix("/dev/")
            if target.startswith("/dev/dri/card"):
                nodes.add("screen")
            is_nvidia = name != target and name.startswith("nvidia")
            if target in self.nodes or (is_nvidia and name not in CONTROL_NODES):
                nodes.add(name)
        return frozenset(nodes) if nodes - {"screen"} else frozenset()

    def application(self, process):
        while process.helper:
            parent = self.process(process.parent)
            if parent is None or not same_program(parent, process):
                break
            process = parent
        return process

    def why_kept(self, process):
        if process.uids != {self.uid}:
            return "system"
        if process.name in DESKTOP_PROGRAMS or os.path.basename(process.path) in DESKTOP_PROGRAMS:
            return "desktop"
        if "/session.slice/" in process.cgroup or process.cgroup.endswith("/init.scope"):
            return "desktop"
        if "screen" in process.nodes or process.name.startswith("xdg-desktop-por"):
            return "desktop"
        if process.pid == self.own_pid:
            return "self"
        if process.pid in self._own_family():
            return "outside"
        parent = self.process(process.parent)
        if parent is None or (parent.pid != 1 and self.uid not in parent.uids):
            return "desktop"
        return ""

    def _own_family(self):
        family = set()
        pid = self.own_pid
        while pid > 1 and pid not in family:
            family.add(pid)
            process = self.process(pid)
            pid = process.parent if process else 0
        return family

    def ask_to_close(self, pid, started):
        try:
            handle = os.pidfd_open(pid)
        except ProcessLookupError:
            return "gone"
        except OSError:
            return "failed"
        try:
            process = self.process(pid)
            if process is None or process.started != started:
                return "gone"
            nodes = self._open_nodes(self.root / "proc" / str(pid))
            if self.why_kept(replace(process, nodes=nodes)):
                return "kept"
            signal.pidfd_send_signal(handle, signal.SIGTERM)
            return "asked"
        except ProcessLookupError:
            return "gone"
        except OSError:
            return "failed"
        finally:
            os.close(handle)

    def running(self, pid, started):
        process = self.process(pid)
        return process is not None and process.started == started
