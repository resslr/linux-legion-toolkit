use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const START: &str = "#!/bin/sh\ncd \"$(dirname \"$0\")\"\n";

pub fn tool(folder: &Path, name: &str, script: &str) -> PathBuf {
    let tool = folder.join(name);
    let mut install = Command::new("install")
        .args(["-Dm755", "/dev/stdin"])
        .arg(&tool)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let text = format!("{START}{script}");
    let mut input = install.stdin.take().unwrap();
    input.write_all(text.as_bytes()).unwrap();
    drop(input);
    assert!(install.wait().unwrap().success());
    tool
}

pub fn calls(folder: &Path) -> Vec<String> {
    let file = folder.join("calls");
    let calls = fs::read_to_string(&file).unwrap_or_default();
    let _ = fs::remove_file(file);
    calls.lines().map(str::to_owned).collect()
}
