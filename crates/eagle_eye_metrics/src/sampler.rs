//! Collection of all metrics into one snapshot.

use std::time::{Instant, SystemTime};

use crate::{
    cpu::{CpuCollector, CpuSample},
    disk::{DiskCollector, DiskSample},
    gpu::{GpuCollector, GpuSample},
    host::HostInfo,
    memory::{MemoryCollector, MemorySample},
    network::{NetworkCollector, NetworkSample},
    power::{PowerCollector, PowerSample},
    process::{ProcessCollector, ProcessSample},
};

/// The state of the Mac at one moment.
#[derive(Clone, Debug)]
pub struct Snapshot {
    /// When the sample was taken.
    pub taken_at: SystemTime,
    /// Processor load.
    pub cpu: CpuSample,
    /// Memory use.
    pub memory: MemorySample,
    /// GPU load. `None` if the driver does not report statistics.
    pub gpu: Option<GpuSample>,
    /// Network activity.
    pub network: NetworkSample,
    /// Storage activity and capacity.
    pub disk: DiskSample,
    /// Power draw, battery state, and heat.
    pub power: PowerSample,
    /// Every running process, in no particular order.
    pub processes: Vec<ProcessSample>,
}

/// Reads metrics and converts kernel counters into rates.
///
/// Sampling takes a few milliseconds. Call [`Sampler::sample`] on a background
/// thread if the current thread draws a user interface.
pub struct Sampler {
    host: HostInfo,
    cpu: CpuCollector,
    memory: MemoryCollector,
    gpu: GpuCollector,
    network: NetworkCollector,
    disk: DiskCollector,
    power: PowerCollector,
    processes: ProcessCollector,
    sampled_at: Instant,
}

impl Sampler {
    /// Opens the metric sources and records the baseline for rates.
    pub fn new() -> Self {
        let (cpu, clusters) = CpuCollector::new();
        let mut gpu = GpuCollector::new();
        let mut processes = ProcessCollector::new();
        let sampled_at = Instant::now();
        processes.sample(sampled_at.elapsed(), &gpu.process_times());
        Self {
            host: HostInfo::read(clusters),
            cpu,
            memory: MemoryCollector::new(),
            gpu,
            network: NetworkCollector::new(),
            disk: DiskCollector::new(),
            power: PowerCollector::new(),
            processes,
            sampled_at,
        }
    }

    /// Returns facts about the Mac that do not change while it runs.
    pub fn host(&self) -> &HostInfo {
        &self.host
    }

    /// Reads every metric. Rates cover the time since the previous call.
    pub fn sample(&mut self) -> Snapshot {
        let now = Instant::now();
        let elapsed = now.duration_since(self.sampled_at);
        self.sampled_at = now;
        Snapshot {
            taken_at: SystemTime::now(),
            cpu: self.cpu.sample(),
            memory: self.memory.sample(),
            gpu: self.gpu.sample(),
            network: self.network.sample(elapsed),
            disk: self.disk.sample(elapsed),
            power: self.power.sample(),
            processes: self.processes.sample(elapsed, &self.gpu.process_times()),
        }
    }
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::{thread, time::Duration};

    use super::*;

    fn assert_send<T: Send>() {}

    #[test]
    fn moves_between_threads() {
        assert_send::<Sampler>();
        assert_send::<Snapshot>();
    }

    #[test]
    #[ignore = "prints the cost of each collector"]
    fn collector_costs() {
        let mut sampler = Sampler::new();
        for _ in 0..3 {
            thread::sleep(Duration::from_millis(500));
            let elapsed = Duration::from_millis(500);
            macro_rules! time {
                ($name:literal, $work:expr) => {{
                    let start = Instant::now();
                    let result = $work;
                    println!("{:>12}: {:>8.2?}", $name, start.elapsed());
                    result
                }};
            }
            time!("cpu", sampler.cpu.sample());
            time!("memory", sampler.memory.sample());
            time!("gpu", sampler.gpu.sample());
            time!("network", sampler.network.sample(elapsed));
            time!("disk", sampler.disk.sample(elapsed));
            time!("power", sampler.power.sample());
            let times = time!("gpu times", sampler.gpu.process_times());
            time!("processes", sampler.processes.sample(elapsed, &times));
            println!();
        }
    }

    #[test]
    fn samples_this_mac() {
        let mut sampler = Sampler::new();
        thread::sleep(Duration::from_millis(100));
        let snapshot = sampler.sample();
        assert_eq!(snapshot.cpu.cores.len(), sampler.host().core_count());
        assert!(!snapshot.processes.is_empty());
        assert_eq!(snapshot.memory.total, sampler.host().memory);
    }
}
