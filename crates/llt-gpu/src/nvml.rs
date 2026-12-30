use std::{
    collections::BTreeMap,
    time::{Duration, SystemTime},
};

use llt_core::gpu_clocks::{self, Answer, Clocks, Domain, Driver, Problem, Reading};
use nvml_wrapper::{
    Device, Nvml,
    enum_wrappers::device::{Clock, PerformanceState, TemperatureSensor},
    enums::device::UsedGpuMemory,
    error::NvmlError,
};
use serde::Serialize;

const LIBRARY: &str = "libnvidia-ml.so.1";
const RECENT: Duration = Duration::from_secs(10);

#[derive(Debug, Default, Serialize)]
pub struct Details {
    pub name: Option<String>,
    pub celsius: Option<u32>,
    pub core_mhz: Option<u32>,
    pub memory_mhz: Option<u32>,
    pub watts: Option<f64>,
    pub memory_used: Option<u64>,
    pub memory_total: Option<u64>,
    pub busy_percent: Option<u32>,
    pub programs: Vec<Program>,
    pub clocks: Option<Clocks>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct Program {
    pub pid: u32,
    pub memory: Option<u64>,
    pub busy: bool,
}

pub fn load() -> Answer<Nvml> {
    Nvml::builder()
        .lib_path(LIBRARY.as_ref())
        .init()
        .map_err(explain)
}

pub fn details(device: Device<'_>) -> Details {
    let memory = device.memory_info().ok();
    Details {
        name: device.name().ok(),
        celsius: device.temperature(TemperatureSensor::Gpu).ok(),
        core_mhz: device.clock_info(Clock::Graphics).ok(),
        memory_mhz: device.clock_info(Clock::Memory).ok(),
        watts: device
            .power_usage()
            .ok()
            .map(|milliwatts| f64::from(milliwatts) / 1000.0),
        memory_used: memory.as_ref().map(|m| m.used),
        memory_total: memory.as_ref().map(|m| m.total),
        busy_percent: device.utilization_rates().ok().map(|u| u.gpu),
        programs: programs(&device),
        clocks: gpu_clocks::read(&Card(device)).ok(),
    }
}

fn programs(device: &Device<'_>) -> Vec<Program> {
    let mut found = BTreeMap::new();
    let running = [
        device.running_graphics_processes(),
        device.running_compute_processes(),
    ];
    for process in running.into_iter().flatten().flatten() {
        let program = entry(&mut found, process.pid);
        if let UsedGpuMemory::Used(bytes) = process.used_gpu_memory {
            program.memory = Some(program.memory.unwrap_or(0).max(bytes));
        }
    }
    let since = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .saturating_sub(RECENT);
    let since = u64::try_from(since.as_micros()).unwrap_or(0);
    for sample in device.process_utilization_stats(since).unwrap_or_default() {
        if sample.sm_util + sample.mem_util + sample.enc_util + sample.dec_util > 0 {
            entry(&mut found, sample.pid).busy = true;
        }
    }
    found.into_values().collect()
}

fn entry(found: &mut BTreeMap<u32, Program>, pid: u32) -> &mut Program {
    found.entry(pid).or_insert_with(|| Program {
        pid,
        ..Program::default()
    })
}

pub struct Card<'nvml>(pub Device<'nvml>);

impl Driver for Card<'_> {
    fn read(&self, domain: Domain) -> Answer<Reading> {
        let offset = self
            .0
            .clock_offset(clock(domain), PerformanceState::Zero)
            .map_err(explain)?;
        Ok(Reading {
            offset: offset.clock_offset_mhz,
            min: offset.min_clock_offset_mhz,
            max: offset.max_clock_offset_mhz,
        })
    }

    fn write(&mut self, domain: Domain, offset: i32) -> Answer<()> {
        self.0
            .set_clock_offset(clock(domain), PerformanceState::Zero, offset)
            .map_err(explain)
    }
}

fn clock(domain: Domain) -> Clock {
    match domain {
        Domain::Core => Clock::Graphics,
        Domain::Memory => Clock::Memory,
    }
}

pub fn explain(e: NvmlError) -> Problem {
    Problem::Driver(e.to_string())
}
