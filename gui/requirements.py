import os
import platform
import shutil
import subprocess
import sys
from importlib.util import find_spec
from pathlib import Path

MODULES = ("QtDBus", "QtQml", "QtQuickControls2", "QtWidgets")
QML_MODULES = {
    "org/kde/kirigami": "Kirigami 6",
    "org/kde/desktop": "qqc2-desktop-style 6",
    "QtQuick/Dialogs": "Qt Quick Dialogs",
}
PACKAGES = {
    "fedora": "python3-pyside6 kf6-kirigami kf6-qqc2-desktop-style breeze-icon-theme "
    "qt6-qtsvg libnotify",
    "debian": "python3-pyside6.qtdbus python3-pyside6.qtqml python3-pyside6.qtquickcontrols2 "
    "python3-pyside6.qtwidgets qml6-module-org-kde-kirigami qml6-module-org-kde-desktop "
    "qml6-module-qtquick-dialogs qt6-svg-plugins qt6-wayland breeze-icon-theme libnotify-bin",
    "arch": "pyside6 kirigami qqc2-desktop-style breeze-icons qt6-svg libnotify",
    "suse": f"python3{sys.version_info.minor}-pyside6 kf6-kirigami-imports "
    "kf6-qqc2-desktop-style kf6-breeze-icons libQt6Svg6 libnotify-tools",
}
FAMILIES = {
    "fedora": "fedora",
    "rhel": "fedora",
    "debian": "debian",
    "ubuntu": "debian",
    "arch": "arch",
    "suse": "suse",
    "opensuse": "suse",
    "opensuse-tumbleweed": "suse",
}
IMAGE_BASED = Path("/run/ostree-booted")
APP_NAME = "Linux Legion Toolkit"


def has_module(name):
    try:
        return find_spec(f"PySide6.{name}") is not None
    except ModuleNotFoundError:
        return False


def data_folders():
    home = os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share")
    shared = os.environ.get("XDG_DATA_DIRS") or "/usr/local/share:/usr/share"
    return [Path(folder) for folder in (home, *shared.split(":")) if folder]


def missing_parts():
    found = [f"PySide6 {name}" for name in MODULES if not has_module(name)]
    if len(found) == len(MODULES):
        return ["PySide6"]
    from PySide6.QtCore import QLibraryInfo

    extra = ":".join(os.environ.get(name, "") for name in ("QML_IMPORT_PATH", "QML2_IMPORT_PATH"))
    imports = [QLibraryInfo.path(QLibraryInfo.LibraryPath.QmlImportsPath), *extra.split(":")]
    for module, name in QML_MODULES.items():
        if not any(folder and Path(folder, module, "qmldir").exists() for folder in imports):
            found.append(name)
    plugins = Path(QLibraryInfo.path(QLibraryInfo.LibraryPath.PluginsPath))
    if not (plugins / "imageformats" / "libqsvg.so").exists():
        found.append("Qt SVG")
    if not any((folder / "icons/breeze/index.theme").exists() for folder in data_folders()):
        found.append("Breeze icons")
    return found


def distribution():
    try:
        return platform.freedesktop_os_release()
    except OSError:
        return {}


def family(release):
    names = [release.get("ID", ""), *release.get("ID_LIKE", "").split()]
    return next((FAMILIES[name] for name in names if name in FAMILIES), None)


def install_command(kind):
    if kind == "fedora":
        return "rpm-ostree install" if IMAGE_BASED.exists() else "sudo dnf install"
    if kind == "suse":
        if shutil.which("transactional-update"):
            return "sudo transactional-update pkg install"
        return "sudo zypper install"
    return {"debian": "sudo apt install", "arch": "sudo pacman -S --needed"}[kind]


def is_too_old(kind):
    if kind != "debian" or not shutil.which("apt-cache"):
        return False
    question = ["apt-cache", "show", PACKAGES[kind].split()[0]]
    return subprocess.run(question, capture_output=True, check=False).returncode != 0


def advice(parts):
    release = distribution()
    kind = family(release)
    problem = f"The app of {APP_NAME} needs parts that are not installed: {', '.join(parts)}."
    if kind is None:
        return f"{problem}\nInstall them with the package manager of your distribution."
    if is_too_old(kind):
        name = release.get("PRETTY_NAME", "this distribution")
        return (
            f"{problem}\n{name} does not offer them. Debian 13, Ubuntu 26.04 and newer versions do. "
            "If yours is new enough, first run: sudo apt update\n"
            "The service and the llt command also work without the app."
        )
    return f"{problem}\nInstall them with this command:\n{install_command(kind)} {PACKAGES[kind]}"


def show(text):
    print(text, file=sys.stderr)
    if not (os.environ.get("WAYLAND_DISPLAY") or os.environ.get("DISPLAY")):
        return
    if has_module("QtWidgets"):
        from PySide6.QtCore import Qt
        from PySide6.QtWidgets import QApplication, QMessageBox

        app = QApplication(sys.argv[:1])
        box = QMessageBox(QMessageBox.Icon.Warning, APP_NAME, text)
        box.setTextInteractionFlags(Qt.TextInteractionFlag.TextSelectableByMouse)
        box.exec()
        app.quit()
        return
    for command in (
        ["zenity", "--error", "--no-markup", f"--title={APP_NAME}", f"--text={text}"],
        ["kdialog", "--title", APP_NAME, "--error", text],
        ["notify-send", f"--app-name={APP_NAME}", APP_NAME, text],
    ):
        if shutil.which(command[0]):
            subprocess.run(command, capture_output=True, check=False)
            return


def require():
    parts = missing_parts()
    if parts:
        show(advice(parts))
        sys.exit(1)


if __name__ == "__main__":
    lacking = missing_parts()
    if lacking:
        print(advice(lacking), file=sys.stderr)
        sys.exit(1)
