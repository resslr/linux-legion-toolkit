import os
import re
import shlex
import shutil
from pathlib import Path

from PySide6.QtCore import QLocale, QStandardPaths

SECTION = "[Desktop Entry]"
OF_AN_APP = re.compile(r"/app\.slice/|/session-[^/]+\.scope")


def folders():
    location = QStandardPaths.StandardLocation.ApplicationsLocation
    return [Path(folder) for folder in QStandardPaths.standardLocations(location)]


def read_entry(path):
    entry = {}
    inside = False
    for line in path.read_text(errors="replace").splitlines():
        line = line.strip()
        if line.startswith("["):
            inside = line == SECTION
        elif inside and "=" in line and not line.startswith("#"):
            key, value = line.split("=", 1)
            entry.setdefault(key.strip(), value.strip())
    return entry


def command(text):
    parts = shlex.split(text.replace("\\\\", "\\"))
    kept = [part for part in parts if part[:2] != "@@" and not (len(part) == 2 and part[0] == "%")]
    return [part.replace("%%", "%") for part in kept]


def is_offered(entry, desktops):
    if entry.get("Type") != "Application" or not entry.get("Name") or not entry.get("Exec"):
        return False
    if "true" in (entry.get("NoDisplay"), entry.get("Hidden"), entry.get("Terminal")):
        return False
    only = [name for name in entry.get("OnlyShowIn", "").split(";") if name]
    never = entry.get("NotShowIn", "").split(";")
    if only and not desktops.intersection(only) or desktops.intersection(never):
        return False
    needed = entry.get("TryExec")
    return not needed or shutil.which(needed) is not None


def installed(places=None, language=None):
    language = language or QLocale().name()
    desktops = set(os.environ.get("XDG_CURRENT_DESKTOP", "").split(":")) - {""}
    seen = set()
    found = {}
    for folder in folders() if places is None else places:
        for path in sorted(folder.rglob("*.desktop")):
            name = str(path.relative_to(folder)).replace("/", "-")
            if name in seen:
                continue
            seen.add(name)
            try:
                entry = read_entry(path)
                parts = command(entry.get("Exec", ""))
            except (OSError, ValueError):
                continue
            if not parts or not is_offered(entry, desktops):
                continue
            title = (
                entry.get(f"Name[{language}]")
                or entry.get(f"Name[{language.split('_')[0]}]")
                or entry["Name"]
            )
            found[shlex.join(parts)] = title
    shown = [{"name": title, "command": line} for line, title in found.items()]
    return sorted(shown, key=lambda program: program["name"].lower())


def running(proc="/proc"):
    user = os.getuid()
    names = set()
    try:
        folders = [entry for entry in os.scandir(proc) if entry.name.isdigit()]
    except OSError:
        return []
    for folder in folders:
        try:
            if folder.stat().st_uid != user:
                continue
            if not OF_AN_APP.search(Path(folder.path, "cgroup").read_text(errors="replace")):
                continue
            path = os.readlink(f"{folder.path}/exe").removesuffix(" (deleted)")
        except OSError:
            continue
        names.add(os.path.basename(path))
    return sorted(names, key=str.lower)
