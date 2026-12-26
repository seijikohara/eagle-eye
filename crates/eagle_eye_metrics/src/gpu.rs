//! GPU load for the whole system and per process.

use std::{collections::HashMap, time::Duration};

use crate::{
    process::ProcessSample,
    sys::registry::{self, Entry, KnownEntries},
};

/// The I/O Registry class that every GPU driver inherits from.
const ACCELERATOR_CLASS: &std::ffi::CStr = c"IOAccelerator";
const SERVICE_PLANE: &std::ffi::CStr = c"IOService";

/// Returns the number of GPU cores.
pub(crate) fn core_count() -> Option<u32> {
    Entry::matching(ACCELERATOR_CLASS)
        .next()?
        .integer("gpu-core-count")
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

    /// Returns the increase of the GPU time since the last reading.
    fn read(&mut self, entry: &Entry) -> u64 {
        let time: u64 = entry
            .dictionaries("AppUsage")
            .iter()
            .filter_map(|usage| registry::integer::<u64>(usage, "accumulatedGPUTime"))
            .sum();
        // A new connection starts at zero.
        let increase = time.saturating_sub(self.time.unwrap_or(0));
        self.time = Some(time);
        self.was_active = increase > 0;
        increase
    }
}

impl GpuCollector {
    pub(crate) fn new() -> Self {
        Self {
            accelerator: Entry::matching(ACCELERATOR_CLASS).next(),
            connections: KnownEntries::new(),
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
    /// The first call sets the baseline, so its loads are not meaningful.
    pub(crate) fn measure_processes(&mut self, elapsed: Duration, processes: &mut [ProcessSample]) {
        let Some(accelerator) = &self.accelerator else {
            return;
        };
        self.connections
            .update(accelerator.children(SERVICE_PLANE), Connection::open);
        let mut positions: HashMap<i32, usize> = HashMap::with_capacity(processes.len());
        positions.extend(
            processes
                .iter()
                .enumerate()
                .map(|(position, process)| (process.identity.id.pid(), position)),
        );
        let elapsed_nanoseconds = elapsed.as_nanos().max(1) as f32;
        for (entry, connection) in self.connections.iter_mut() {
            let Some(&position) = connection.owner.and_then(|pid| positions.get(&pid)) else {
                continue;
            };
            let process = &mut processes[position];
            // Only the processor can give work to the GPU. The result of work
            // that takes longer than one sample wakes the process, so a later
            // reading contains it.
            let is_idle = process.usage.is_some_and(|usage| usage.cpu_percent <= 0.0);
            if is_idle && connection.time.is_some() && !connection.was_active {
                continue;
            }
            let share = connection.read(entry) as f32 / elapsed_nanoseconds;
            process.gpu = (process.gpu + share).min(1.0);
        }
    }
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
