//! Collection of all metrics into one snapshot.

use std::{
    fmt, mem,
    time::{Instant, SystemTime},
};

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
#[derive(Clone, Debug, PartialEq)]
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
    /// The time of the last process list. It is older than `sampled_at` if the
    /// kernel did not return the latest list.
    processes_listed_at: Instant,
}

impl Sampler {
    /// Opens the metric sources and records the baseline for rates.
    pub fn new() -> Self {
        let (cpu, clusters) = CpuCollector::new();
        let mut sampler = Self {
            host: HostInfo::read(clusters),
            cpu,
            memory: MemoryCollector::new(),
            gpu: GpuCollector::new(),
            network: NetworkCollector::new(),
            disk: DiskCollector::new(),
            power: PowerCollector::new(),
            processes: ProcessCollector::new(),
            sampled_at: Instant::now(),
            processes_listed_at: Instant::now(),
        };
        // Opening the sources takes about 200 ms, so the baseline comes last.
        // Otherwise, the first rates would divide by more time than they cover.
        sampler.sample();
        sampler
    }

    /// Returns facts about the Mac that do not change while it runs.
    pub fn host(&self) -> &HostInfo {
        &self.host
    }

    /// Reads every metric. Rates cover the time since the previous call.
    pub fn sample(&mut self) -> Snapshot {
        let now = Instant::now();
        let elapsed = now.duration_since(mem::replace(&mut self.sampled_at, now));
        let processes = self.sample_processes(now);
        Snapshot {
            taken_at: SystemTime::now(),
            cpu: self.cpu.sample(),
            memory: self.memory.sample(),
            gpu: self.gpu.sample(),
            network: self.network.sample(elapsed),
            disk: self.disk.sample(elapsed),
            power: self.power.sample(),
            processes,
        }
    }

    /// Returns no processes if the kernel does not list them.
    fn sample_processes(&mut self, now: Instant) -> Vec<ProcessSample> {
        let elapsed = now.duration_since(self.processes_listed_at);
        let Some(mut processes) = self.processes.sample(elapsed) else {
            // The collectors keep their old counters, so the next rates also
            // cover the time until now.
            return Vec::new();
        };
        self.processes_listed_at = now;
        self.gpu.measure_processes(elapsed, &mut processes);
        processes
    }
}

impl fmt::Debug for Sampler {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The collectors hold only handles of the system and old counters.
        formatter
            .debug_struct("Sampler")
            .field("host", &self.host)
            .finish_non_exhaustive()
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
    use crate::sys::process_info::{Timebase, read_usage};

    fn assert_send<T: Send>() {}

    #[test]
    fn moves_between_threads() {
        assert_send::<Sampler>();
        assert_send::<Snapshot>();
    }

    /// The processor work of this process, including the threads of the
    /// system frameworks.
    fn own_work() -> (Duration, u64) {
        let usage = read_usage(std::process::id() as i32).unwrap();
        let time =
            Timebase::read().to_nanoseconds(usage.base.ri_user_time + usage.base.ri_system_time);
        (Duration::from_nanos(time), usage.base.ri_instructions)
    }

    #[test]
    #[ignore = "prints the cost of each collector"]
    fn collector_costs() {
        const SAMPLES: u32 = 20;
        const INTERVAL: Duration = Duration::from_millis(500);
        let mut sampler = Sampler::new();
        let mut costs: Vec<(&str, [f64; 3])> = Vec::new();
        for _ in 0..SAMPLES {
            thread::sleep(INTERVAL);
            let mut position = 0;
            macro_rules! measure {
                ($name:literal, $work:expr) => {{
                    let (start, (time, instructions)) = (Instant::now(), own_work());
                    let result = $work;
                    let (later_time, later_instructions) = own_work();
                    if costs.len() == position {
                        costs.push(($name, [0.0; 3]));
                    }
                    let cost = &mut costs[position].1;
                    cost[0] += start.elapsed().as_secs_f64() * 1e6;
                    cost[1] += (later_time - time).as_secs_f64() * 1e6;
                    cost[2] += (later_instructions - instructions) as f64 / 1e3;
                    position += 1;
                    result
                }};
            }
            measure!("nothing", ());
            measure!("cpu", sampler.cpu.sample());
            measure!("memory", sampler.memory.sample());
            measure!("gpu", sampler.gpu.sample());
            measure!("network", sampler.network.sample(INTERVAL));
            measure!("disk", sampler.disk.sample(INTERVAL));
            measure!("power", sampler.power.sample());
            let mut processes = measure!("processes", sampler.processes.sample(INTERVAL)).unwrap();
            measure!(
                "gpu loads",
                sampler.gpu.measure_processes(INTERVAL, &mut processes)
            );
            let _ = position;
        }
        println!(
            "{:>12} {:>10} {:>10} {:>14}",
            "", "Time", "CPU time", "Instructions"
        );
        for (name, cost) in costs {
            let [time, cpu, instructions] = cost.map(|total| total / f64::from(SAMPLES));
            println!("{name:>12} {time:>7.0} µs {cpu:>7.0} µs {instructions:>13.0}k");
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
