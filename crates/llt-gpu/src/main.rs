mod nvml;

use std::{
    io::{self, Read, Write},
    process::ExitCode,
};

use llt_core::{
    Sysfs,
    gpu::{self, Gpu},
    gpu_clocks::{self, Offsets, Problem, Reply},
};
use serde::Serialize;

const MAX_REQUEST: u64 = 256;

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Status {
    Absent,
    Asleep,
    Awake(Box<nvml::Details>),
    Failed { problem: String },
}

fn status(sys: &Sysfs, wake: bool) -> Status {
    let Some(gpu) = gpu::find(sys) else {
        return Status::Absent;
    };
    if !wake && !gpu.awake(sys) {
        return Status::Asleep;
    }
    let details = nvml::load().and_then(|nvml| {
        let device = nvml
            .device_by_pci_bus_id(gpu.address.as_str())
            .map_err(nvml::explain)?;
        Ok(nvml::details(device))
    });
    match details {
        Ok(details) => Status::Awake(Box::new(details)),
        Err(problem) => Status::Failed {
            problem: llt_core::Error::from(problem).to_string(),
        },
    }
}

fn answer(request: &str, gpu: Option<Gpu>) -> Reply {
    let offsets: Offsets = match serde_json::from_str(request) {
        Ok(offsets) => offsets,
        Err(e) => return Reply::Refused(Problem::Driver(format!("unreadable request: {e}"))),
    };
    let Some(gpu) = gpu else {
        return Reply::Refused(Problem::Explained("This laptop has no NVIDIA GPU.".into()));
    };
    let nvml = match nvml::load() {
        Ok(nvml) => nvml,
        Err(problem) => return Reply::Refused(problem),
    };
    match nvml.device_by_pci_bus_id(gpu.address.as_str()) {
        Ok(device) => gpu_clocks::set(&mut nvml::Card(device), offsets),
        Err(e) => Reply::Refused(nvml::explain(e)),
    }
}

fn serve(sys: &Sysfs) -> io::Result<()> {
    let mut request = String::new();
    io::stdin()
        .lock()
        .take(MAX_REQUEST)
        .read_to_string(&mut request)?;
    print(&answer(&request, gpu::find(sys)))
}

fn print(value: &impl Serialize) -> io::Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, value)?;
    writeln!(out)
}

fn main() -> ExitCode {
    let sys = Sysfs::default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["status"] => print(&status(&sys, false)),
        ["status", "--wake"] => print(&status(&sys, true)),
        ["serve"] => serve(&sys),
        _ => {
            eprintln!("usage: llt-gpu status [--wake] | serve");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_requests_are_refused_before_the_driver_is_loaded() {
        for request in [
            "",
            "{",
            "[]",
            r#"{"core":1}"#,
            r#"{"core":1.5,"memory":0}"#,
            r#"{"core":99999999999,"memory":0}"#,
            r#"{"core":0,"memory":0,"path":"/etc"}"#,
        ] {
            let Reply::Refused(Problem::Driver(problem)) = answer(request, None) else {
                panic!("{request} was accepted");
            };
            assert!(problem.starts_with("unreadable request"));
        }
    }

    #[test]
    fn a_laptop_without_nvidia_never_loads_the_driver() {
        assert!(matches!(
            status(&Sysfs::new("/nonexistent"), true),
            Status::Absent
        ));
        assert!(matches!(
            answer(r#"{"core":0,"memory":0}"#, None),
            Reply::Refused(_)
        ));
    }
}
