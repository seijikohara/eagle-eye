//! GPU load for the whole system and per process.

use std::{collections::HashMap, ffi::CStr, time::Duration};

use crate::{
    process::ProcessSample,
    rate::{Interval, per_second},
    sys::registry::{self, Entry, KnownEntries, SERVICE_PLANE},
};

/// The I/O Registry class that every GPU driver inherits from.
const ACCELERATOR_CLASS: &CStr = c"IOAccelerator";

/// Returns the number of GPU cores.
pub(crate) fn core_count() -> Option<u32> {
    accelerator()?.integer("gpu-core-count")
}

fn accelerator() -> Option<Entry> {
    Entry::matching(ACCELERATOR_CLASS)?.next()
}

/// GPU load at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuSample {
    /// Share of time that the GPU was active, from 0 to 1.
    pub device: f32,
    /// Share of time that the fragment and compute stage was active.
    pub renderer: f32,
    /// Share of time that the vertex stage was active.
    pub tiler: f32,
    /// System memory that the GPU uses, in bytes.
    pub memory_used: u64,
    /// System memory that the driver has allocated, in bytes.
    pub memory_allocated: u64,
}

pub(crate) struct GpuCollector {
    accelerator: Option<Entry>,
    connections: KnownEntries<Connection>,
    /// The time between two readings of the connections.
    interval: Interval,
}

/// A connection between a process and the driver.
struct Connection {
    /// The process that opened the connection.
    owner: Option<i32>,
    /// The GPU time in nanoseconds. `None` before the first reading.
    time: Option<u64>,
    /// Whether the GPU worked for the connection before the last reading.
    was_active: bool,
}

impl Connection {
    fn open(entry: &Entry) -> Self {
        Self {
            owner: entry
                .string("IOUserClientCreator")
                .and_then(|creator| parse_creator(&creator)),
            time: None,
            was_active: false,
        }
    }

    /// Stores the total GPU time and returns its increase since the last
    /// reading. `times` contains one time for each use of the GPU.
    fn update(&mut self, times: impl Iterator<Item = u64>) -> u64 {
        // A new connection starts at zero.
        let previous = self.time.unwrap_or(0);
        // The driver can fail to report the uses. The connection then keeps its
        // time, because the next increase would otherwise start at zero.
        let time = times.reduce(|sum, time| sum + time).unwrap_or(previous);
        let increase = time.saturating_sub(previous);
        self.time = Some(time);
        self.was_active = increase > 0;
        increase
    }
}

impl GpuCollector {
    pub(crate) fn new() -> Self {
        Self {
            accelerator: accelerator(),
            connections: KnownEntries::new(),
            interval: Interval::default(),
        }
    }

    pub(crate) fn sample(&self) -> Option<GpuSample> {
        let statistics = self
            .accelerator
            .as_ref()?
            .dictionary("PerformanceStatistics")?;
        let fraction = |key| {
            registry::integer::<i64>(&statistics, key)
                .map(|percent| (percent as f32 / 100.0).clamp(0.0, 1.0))
        };
        let bytes = |key| registry::integer(&statistics, key).unwrap_or(0);
        Some(GpuSample {
            device: fraction("Device Utilization %")?,
            renderer: fraction("Renderer Utilization %").unwrap_or(0.0),
            tiler: fraction("Tiler Utilization %").unwrap_or(0.0),
            memory_used: bytes("In use system memory"),
            memory_allocated: bytes("Alloc system memory"),
        })
    }

    /// Sets the GPU load of each process.
    ///
    /// The first call sets the baseline, so its loads are zero. They are also
    /// zero if the kernel does not list the connections.
    pub(crate) fn measure_processes(&mut self, elapsed: Duration, processes: &mut [ProcessSample]) {
        let Some(accelerator) = &self.accelerator else {
            return;
        };
        let connections = &mut self.connections;
        self.interval.measure(elapsed, |elapsed| {
            connections.update(accelerator.children(SERVICE_PLANE)?, Connection::open);
            add_loads(connections, elapsed, processes);
            Some(())
        });
    }
}

/// Adds the GPU load of each connection to its process.
fn add_loads(
    connections: &mut KnownEntries<Connection>,
    elapsed: Duration,
    processes: &mut [ProcessSample],
) {
    let mut positions: HashMap<i32, usize> = HashMap::with_capacity(processes.len());
    positions.extend(
        processes
            .iter()
            .enumerate()
            .map(|(position, process)| (process.identity.id.pid(), position)),
    );
    for (entry, connection) in connections.iter_mut() {
        let Some(&position) = connection.owner.and_then(|pid| positions.get(&pid)) else {
            continue;
        };
        let process = &mut processes[position];
        // Only the processor can give work to the GPU. The result of work that
        // takes longer than one sample wakes the process, so a later reading
        // contains it.
        let is_idle = process.usage.is_some_and(|usage| usage.cpu_percent <= 0.0);
        if is_idle && connection.time.is_some() && !connection.was_active {
            continue;
        }
        let uses = entry.dictionaries("AppUsage");
        let times = uses
            .iter()
            .filter_map(|usage| registry::integer(usage, "accumulatedGPUTime"));
        process.gpu = (process.gpu + share(connection.update(times), elapsed)).min(1.0);
    }
}

/// Returns the share of the time `elapsed` that the GPU worked.
fn share(gpu_nanoseconds: u64, elapsed: Duration) -> f32 {
    (per_second(gpu_nanoseconds, 0, elapsed) / 1e9) as f32
}

/// Extracts the process ID from text such as `pid 626, WindowServer`.
fn parse_creator(creator: &str) -> Option<i32> {
    creator
        .strip_prefix("pid ")?
        .split(',')
        .next()?
        .trim()
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::ProcessCollector;

    #[test]
    fn parses_the_connection_owner() {
        assert_eq!(parse_creator("pid 626, WindowServer"), Some(626));
        assert_eq!(parse_creator("pid 7, name, with comma"), Some(7));
        assert_eq!(parse_creator("WindowServer"), None);
    }

    #[test]
    fn measures_the_increase_of_the_gpu_time() {
        let mut connection = Connection {
            owner: None,
            time: None,
            was_active: false,
        };
        let mut increase = |times: &[u64]| {
            let increase = connection.update(times.iter().copied());
            (increase, connection.was_active)
        };
        assert_eq!(increase(&[300, 200]), (500, true));
        assert_eq!(increase(&[300, 200]), (0, false));
        assert_eq!(increase(&[400, 250]), (150, true));
        // A missing list does not reset the time.
        assert_eq!(increase(&[]), (0, false));
        assert_eq!(increase(&[400, 300]), (50, true));
    }

    #[test]
    fn converts_the_gpu_time_into_a_share() {
        assert_eq!(share(500_000_000, Duration::from_secs(2)), 0.25);
        assert_eq!(share(500_000_000, Duration::ZERO), 0.0);
    }

    #[test]
    fn processes_without_a_connection_have_no_gpu_load() {
        let mut processes = ProcessCollector::new()
            .sample(Duration::from_secs(1))
            .unwrap();
        let mut collector = GpuCollector::new();
        collector.measure_processes(Duration::from_secs(1), &mut processes);
        // The process with the ID 1 starts all other processes and draws nothing.
        let launchd = processes
            .iter()
            .find(|process| process.identity.id.pid() == 1)
            .unwrap();
        assert_eq!(launchd.gpu, 0.0);
        assert!(
            processes
                .iter()
                .all(|process| (0.0..=1.0).contains(&process.gpu))
        );
    }
}
