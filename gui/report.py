import os
import platform
from pathlib import Path

from PySide6.QtCore import Property, QObject, Signal, Slot

from identity import VERSION

FORM = "https://github.com/resslr/linux-legion-toolkit/issues/new?template=laptop_report.yml"
LIGHTING_VENDOR = "048D"
UNKNOWN = "unknown"


def distribution():
    try:
        return platform.freedesktop_os_release().get("PRETTY_NAME") or UNKNOWN
    except OSError:
        return UNKNOWN


def desktop(environment=None):
    environment = os.environ if environment is None else environment
    name = environment.get("XDG_CURRENT_DESKTOP") or UNKNOWN
    session = environment.get("XDG_SESSION_TYPE")
    return f"{name} on {session}" if session else name


def lighting_controllers(root="/"):
    found = set()
    for file in Path(root).glob("sys/class/hidraw/*/device/uevent"):
        try:
            lines = file.read_text(errors="replace").splitlines()
        except OSError:
            continue
        for line in lines:
            parts = line.removeprefix("HID_ID=").split(":")
            if line.startswith("HID_ID=") and len(parts) == 3:
                vendor, product = (part[-4:].upper() for part in parts[1:])
                if vendor == LIGHTING_VENDOR:
                    found.add(f"{vendor}:{product}")
    return sorted(found)


def feature_line(feature):
    choices = ", ".join(
        f"{choice['value']} (blocked)" if choice.get("blocked") else choice["value"]
        for choice in feature["choices"]
    )
    return f"{feature['id']}: {feature['value']} [{choices}]"


def limit_line(limit):
    bounds = limit.get("range")
    allowed = f"{bounds['min']}..{bounds['max']}" if bounds else "fixed"
    return f"{limit['id']}: {limit['value']} [{allowed}]"


def fan_line(fan):
    highest = f" of {fan['max_rpm']}" if fan.get("max_rpm") else ""
    return f"{fan['name']}: {fan['rpm']}{highest} RPM"


def temperature_line(sensor):
    celsius = sensor["celsius"]
    return f"{sensor['name']}: " + ("inactive" if celsius is None else f"{celsius:.0f} °C")


def section(title, lines):
    return ["", title, *(f"  {line}" for line in lines or ["none"])]


def compose(status, service_version="", root="/"):
    machine = status["machine"]
    return "\n".join(
        [
            f"{machine['model']} ({machine['machine_type']}), BIOS {machine['bios']}",
            f"{machine['series']}, generation {machine['generation']}",
            f"Toolkit {VERSION}, service {service_version or UNKNOWN}",
            f"Driver legion_laptop: {status.get('driver') or UNKNOWN}",
            f"Kernel {platform.release()}",
            f"{distribution()}, {desktop()}",
            f"Lighting controller: {', '.join(lighting_controllers(root)) or 'none'}",
            *section("Settings", [feature_line(feature) for feature in status["features"]]),
            *section("Custom Mode limits", [limit_line(limit) for limit in status["limits"]]),
            *section(
                "Sensors",
                [fan_line(fan) for fan in status["fans"]]
                + [temperature_line(sensor) for sensor in status["temperatures"]],
            ),
            *section("Problems", status["problems"]),
        ]
    )


class Report(QObject):
    changed = Signal()

    def __init__(self, about, parent=None):
        super().__init__(parent)
        self._about = about
        self._status = None
        self._text = ""

    text = Property(str, lambda self: self._text, notify=changed)
    form = Property(str, lambda self: FORM, constant=True)

    def follow(self, status):
        self._status = status

    @Slot(result=bool)
    def create(self):
        if self._status is None:
            return False
        self._text = compose(self._status, self._about.serviceVersion)
        self.changed.emit()
        return True
