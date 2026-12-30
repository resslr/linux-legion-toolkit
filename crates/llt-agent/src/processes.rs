use std::{collections::BTreeSet, fs, os::unix::fs::MetadataExt, path::Path};

use crate::{locks::is_locker, programs::UNIT_PREFIX};

const COMM_LENGTH: usize = 15;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Processes {
    pub running: BTreeSet<String>,
    pub started_by_rules: BTreeSet<String>,
    pub steam_game: bool,
    pub locker: bool,
}

pub struct Process {
    pub parent: i32,
    exe: String,
    pub comm: String,
    args: Vec<String>,
}

pub fn scan(proc: &Path, user: u32, names: &BTreeSet<String>) -> Processes {
    let mut seen = Processes::default();
    for (pid, process) in own(proc, user) {
        seen.steam_game |= process.is_steam_game();
        seen.locker |= is_locker(&process.exe);
        for name in names {
            if process.is(name) {
                seen.running.insert(name.clone());
                if is_started_by_rule(proc, pid) {
                    seen.started_by_rules.insert(name.clone());
                }
            }
        }
    }
    seen
}

fn is_started_by_rule(proc: &Path, pid: i32) -> bool {
    fs::read_to_string(proc.join(pid.to_string()).join("cgroup"))
        .is_ok_and(|cgroup| cgroup.contains(&format!("/{UNIT_PREFIX}")))
}

pub fn own(proc: &Path, user: u32) -> impl Iterator<Item = (i32, Process)> {
    fs::read_dir(proc)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(move |entry| {
            let pid = entry.file_name().to_str()?.parse().ok()?;
            Some((pid, find(proc, user, pid)?))
        })
}

pub fn find(proc: &Path, user: u32, pid: i32) -> Option<Process> {
    let dir = proc.join(pid.to_string());
    let owned = fs::metadata(&dir).is_ok_and(|m| m.uid() == user);
    owned.then(|| read(&dir)).flatten()
}

fn read(dir: &Path) -> Option<Process> {
    let args = fs::read(dir.join("cmdline")).ok()?;
    let exe = fs::read_link(dir.join("exe")).unwrap_or_default();
    let exe = exe.to_string_lossy();
    let stat = fs::read_to_string(dir.join("stat")).unwrap_or_default();
    Some(Process {
        parent: parent_in(&stat).unwrap_or_default(),
        exe: file_name(exe.strip_suffix(" (deleted)").unwrap_or(&exe)).to_owned(),
        comm: fs::read_to_string(dir.join("comm"))
            .unwrap_or_default()
            .trim_end()
            .to_owned(),
        args: args
            .split(|b| *b == 0)
            .take(2)
            .map(|arg| String::from_utf8_lossy(arg).into_owned())
            .collect(),
    })
}

pub fn parent(proc: &Path, pid: i32) -> Option<i32> {
    let stat = fs::read_to_string(proc.join(pid.to_string()).join("stat")).ok()?;
    parent_in(&stat).filter(|parent| *parent > 0)
}

fn parent_in(stat: &str) -> Option<i32> {
    let (_, rest) = stat.rsplit_once(')')?;
    rest.split_whitespace().nth(1)?.parse().ok()
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

impl Process {
    fn arg(&self, index: usize) -> &str {
        self.args.get(index).map_or("", |arg| file_name(arg))
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        [self.exe.as_str(), self.comm.as_str(), self.arg(0)].into_iter()
    }

    pub fn is(&self, name: &str) -> bool {
        let same = |other: &str| other.eq_ignore_ascii_case(name);
        if same(&self.exe) || same(self.arg(0)) {
            return true;
        }
        match name.as_bytes().get(..COMM_LENGTH) {
            Some(start) if name.len() > COMM_LENGTH => {
                self.comm.as_bytes() == start && same(self.arg(1))
            }
            _ => same(&self.comm),
        }
    }

    fn is_steam_game(&self) -> bool {
        self.arg(0) == "reaper" && self.args.get(1).is_some_and(|arg| arg == "SteamLaunch")
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use tempfile::TempDir;

    use super::*;

    fn scan_for(proc: &TempDir, names: &[&str]) -> Processes {
        let user = fs::metadata(proc.path()).unwrap().uid();
        let names = names.iter().map(|name| (*name).to_owned()).collect();
        scan(proc.path(), user, &names)
    }

    fn add(proc: &TempDir, pid: u32, exe: &str, comm: &str, args: &str) {
        let dir = proc.path().join(pid.to_string());
        fs::create_dir(&dir).unwrap();
        symlink(exe, dir.join("exe")).unwrap();
        fs::write(dir.join("comm"), format!("{comm}\n")).unwrap();
        fs::write(dir.join("cmdline"), args.replace('|', "\0")).unwrap();
    }

    #[test]
    fn programs_are_found_by_every_usual_name() {
        let proc = TempDir::new().unwrap();
        let python = "/usr/bin/python3.14";
        fs::create_dir(proc.path().join("self")).unwrap();
        fs::create_dir(proc.path().join("99")).unwrap();
        add(
            &proc,
            1,
            "/usr/bin/mpv (deleted)",
            "mpv/vo",
            "mpv|film.mkv|",
        );
        add(
            &proc,
            2,
            "/opt/wine64",
            "Game.exe",
            r"Z:\games\Long Game Title.exe|",
        );
        add(
            &proc,
            3,
            python,
            "lutris",
            "/usr/bin/python3|/usr/bin/lutris|",
        );
        add(
            &proc,
            4,
            python,
            "a-very-long-scr",
            "python3|/usr/bin/a-very-long-script|",
        );
        add(&proc, 5, "/usr/bin/vim", "vim", "vim|/home/me/kate|");
        let names = [
            "mpv",
            "long game title.exe",
            "game.exe",
            "lutris",
            "a-very-long-script",
            "a-very-long-scribe",
            "kate",
            "film.mkv",
        ];
        let seen = scan_for(&proc, &names);
        let expected = [
            "a-very-long-script",
            "game.exe",
            "long game title.exe",
            "lutris",
            "mpv",
        ];
        assert!(seen.running.iter().eq(expected));
        assert!(!seen.steam_game);
    }

    #[test]
    fn steam_games_are_recognised() {
        let proc = TempDir::new().unwrap();
        let command = "/steam/ubuntu12_32/reaper|SteamLaunch|AppId=620|--|game|";
        add(&proc, 1, "/steam/reaper", "reaper", command);
        assert!(scan_for(&proc, &[]).steam_game);
    }

    #[test]
    fn a_running_screen_locker_is_recognised() {
        let proc = TempDir::new().unwrap();
        add(&proc, 1, "/usr/bin/vim", "vim", "vim|swaylock|");
        assert!(!scan_for(&proc, &[]).locker);
        add(&proc, 2, "/usr/bin/swaylock", "swaylock", "swaylock|-f|");
        assert!(scan_for(&proc, &[]).locker);
    }

    #[test]
    fn programs_started_by_a_rule_are_known_by_their_unit() {
        let proc = TempDir::new().unwrap();
        let apps = "0::/user.slice/user@1000.service/app.slice";
        for (pid, name, unit) in [
            (1, "mpv", "llt-automation-9-0.service"),
            (2, "kate", "app-llt-automation.scope"),
        ] {
            add(&proc, pid, name, name, name);
            let file = proc.path().join(format!("{pid}/cgroup"));
            fs::write(file, format!("{apps}/{unit}")).unwrap();
        }
        let seen = scan_for(&proc, &["mpv", "kate"]);
        assert_eq!(seen.running.len(), 2);
        assert!(seen.started_by_rules.iter().eq(["mpv"]));
    }

    #[test]
    fn programs_of_other_users_do_not_count() {
        let proc = TempDir::new().unwrap();
        add(&proc, 1, "/usr/bin/mpv", "mpv", "mpv|");
        let user = fs::metadata(proc.path()).unwrap().uid() + 1;
        let seen = scan(proc.path(), user, &["mpv".to_owned()].into());
        assert!(seen.running.is_empty());
    }
}
