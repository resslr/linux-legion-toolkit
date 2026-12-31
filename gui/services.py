import io
import os
import shlex
import shutil
import tarfile
from pathlib import Path

from PySide6.QtCore import Property, QObject, QProcess, Signal, Slot

from identity import VERSION

BUNDLE = Path(__file__).resolve().parent.parent
PARTS = ("data", "target")
LAUNCHER = "AppRun"
DISMISSED = 126
UNAVAILABLE = 127
UNPACK = """set -eu
umask 022
folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT
tar -xf - -C "$folder" --no-same-owner
sh "$folder/data/install.sh" "$1"
"""


def appimage(environment=None, bundle=BUNDLE):
    path = (os.environ if environment is None else environment).get("APPIMAGE", "")
    return path if os.path.isabs(path) and (bundle / LAUNCHER).is_file() else ""


def packed(bundle=BUNDLE):
    def as_root(entry):
        entry.uid = entry.gid = 0
        entry.uname = entry.gname = "root"
        return entry

    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w") as archive:
        for part in PARTS:
            archive.add(bundle / part, part, filter=as_root)
    return buffer.getvalue()


class Services(QObject):
    changed = Signal()
    finished = Signal()

    def __init__(self, file=None, bundle=BUNDLE, parent=None):
        super().__init__(parent)
        self._file = appimage(bundle=bundle) if file is None else file
        self._bundle = bundle
        self._process = None
        self._removing = False
        self._problem = ""

    bundled = Property(bool, lambda self: bool(self._file), constant=True)
    busy = Property(bool, lambda self: self._process is not None, notify=changed)
    problem = Property(str, lambda self: self._problem, notify=changed)

    def _command(self, option):
        return f"sudo {shlex.quote(self._file)} {option}"

    @Slot(str, result=bool)
    def isOutdated(self, version):
        return bool(self._file) and bool(version) and version != VERSION

    @Slot()
    def install(self):
        self._start("services")

    @Slot()
    def remove(self):
        self._start("uninstall")

    @Slot()
    def dismiss(self):
        self._show("")

    def _show(self, problem):
        self._problem = problem
        self.changed.emit()

    def _start(self, action):
        if not self._file or self._process is not None:
            return
        self._removing = action == "uninstall"
        program = shutil.which("pkexec")
        if program is None:
            self._show(self._by_hand())
            return
        try:
            content = packed(self._bundle)
        except OSError as error:
            self._show(self._failure(str(error)))
            return
        self._process = QProcess(self)
        self._process.finished.connect(self._ended)
        self._process.errorOccurred.connect(self._broken)
        self._process.start(program, ["/bin/sh", "-c", UNPACK, "sh", action])
        self._process.write(content)
        self._process.closeWriteChannel()
        self._show("")

    def _broken(self, error):
        if error == QProcess.ProcessError.FailedToStart:
            self._release()
            self._show(self._by_hand())

    def _release(self):
        process, self._process = self._process, None
        process.deleteLater()

    def _ended(self, code, status):
        output = bytes(self._process.readAllStandardError()).decode(errors="replace").strip()
        self._release()
        if status != QProcess.ExitStatus.NormalExit:
            self._show(self._failure(output))
        elif code == UNAVAILABLE:
            self._show(self._by_hand())
        elif code not in (0, DISMISSED):
            self._show(self._failure(output))
        else:
            self._show("")
        self.finished.emit()

    def _by_hand(self):
        option = "--remove-services" if self._removing else "--install-services"
        return self.tr(
            "The password dialog of your desktop could not be opened. "
            "Run this in a terminal instead: %1"
        ).replace("%1", self._command(option))

    def _failure(self, output):
        reason = output.splitlines()[-1] if output else self.tr("No reason was given.")
        text = (
            self.tr("The services were not removed completely: %1")
            if self._removing
            else self.tr("The services were not installed completely: %1")
        )
        return text.replace("%1", reason)
