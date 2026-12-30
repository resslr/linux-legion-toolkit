import os
import tempfile
import unittest
from pathlib import Path

import programs


class ProgramsTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.mine = Path(folder.name) / "mine"
        self.shared = Path(folder.name) / "shared"

    def write(self, folder, name, **values):
        path = folder / name
        path.parent.mkdir(parents=True, exist_ok=True)
        entry = {"Type": "Application", "Name": "App", "Exec": "app", **values}
        lines = [f"{key.replace('_LANG', '[de]')}={value}" for key, value in entry.items()]
        text = "\n".join(["[Desktop Entry]", *lines, "[Desktop Action new]", "Exec=other"])
        path.write_text(text)

    def installed(self):
        found = programs.installed([self.mine, self.shared], "de_DE")
        return [(program["name"], program["command"]) for program in found]

    def test_commands_lose_their_placeholders(self):
        for text, expected in (
            ("steam %U", ["steam"]),
            ("/usr/bin/flatpak run --file-forwarding org.x @@u %U @@", None),
            ('"/opt/my app/run" --title "50%% off"', ["/opt/my app/run", "--title", "50% off"]),
        ):
            expected = expected or ["/usr/bin/flatpak", "run", "--file-forwarding", "org.x"]
            self.assertEqual(programs.command(text), expected)

    def test_only_startable_apps_are_offered(self):
        self.write(self.shared, "steam.desktop", Name="Steam", Name_LANG="Dampf", Exec="steam %U")
        self.write(self.shared, "kde/mpv.desktop", Name="mpv", Exec="mpv -- %f")
        self.write(self.shared, "hidden.desktop", NoDisplay="true")
        self.write(self.shared, "top.desktop", Terminal="true")
        self.write(self.shared, "gone.desktop", TryExec="/does/not/exist")
        self.write(self.shared, "other.desktop", OnlyShowIn="Unknown;")
        self.write(self.shared, "broken.desktop", Exec='"open')
        self.write(self.shared, "removed.desktop", Name="Removed")
        self.write(self.mine, "removed.desktop", Hidden="true")
        self.assertEqual(self.installed(), [("Dampf", "steam"), ("mpv", "mpv --")])

    def test_running_apps_are_those_of_the_user(self):
        with tempfile.TemporaryDirectory() as folder:
            for pid, group, program in (
                ("10", "/user.slice/app.slice/a.scope", "/usr/bin/mpv"),
                ("11", "/user.slice/app.slice/a.scope", "/usr/bin/mpv"),
                ("12", "/user.slice/session.slice/b.scope", "/usr/bin/kwin"),
                ("13", "/user.slice/user-1000.slice/session-2.scope", "/usr/bin/foot"),
            ):
                process = Path(folder, pid)
                process.mkdir()
                (process / "cgroup").write_text(f"0::{group}\n")
                os.symlink(program, process / "exe")
            self.assertEqual(programs.running(folder), ["foot", "mpv"])


if __name__ == "__main__":
    unittest.main()
