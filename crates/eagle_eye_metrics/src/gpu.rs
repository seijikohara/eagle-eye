//! GPU load for the whole system and per process.

use std::collections::HashMap;

use crate::sys::registry::{self, Entry};

/// The I/O Registry class that every GPU driver inherits from.
const ACCELERATOR_CLASS: &std::ffi::CStr = c"IOAccelerator";
const SERVICE_PLANE: &std::ffi::CStr = c"IOService";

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

/// Cumulative GPU time per process, in nanoseconds.
pub(crate) type GpuTimes = HashMap<i32, u64>;

pub(crate) struct GpuCollector {
    accelerator: Option<Entry>,
    /// The owner of each driver connection. A connection never changes owner,
    /// so one lookup per connection is enough.
    owners: HashMap<u64, Owner>,
    generation: u64,
}

struct Owner {
    pid: Option<i32>,
    generation: u64,
}

impl GpuCollector {
    pub(crate) fn new() -> Self {
        Self {
            accelerator: Entry::matching(ACCELERATOR_CLASS).next(),
            owners: HashMap::new(),
            generation: 0,
        }
    }

    pub(crate) fn sample(&self) -> Option<GpuSample> {
        let statistics = self
            .accelerator
            .as_ref()?
            .dictionary("PerformanceStatistics")?;
        let fraction = |key| {
            registry::integer(&statistics, key)
                .map(|percent| (percent as f32 / 100.0).clamp(0.0, 1.0))
        };
        let bytes = |key| {
            registry::integer(&statistics, key)
                .and_then(|bytes| u64::try_from(bytes).ok())
                .unwrap_or(0)
        };
        Some(GpuSample {
            device: fraction("Device Utilization %")?,
            renderer: fraction("Renderer Utilization %").unwrap_or(0.0),
            tiler: fraction("Tiler Utilization %").unwrap_or(0.0),
            memory_used: bytes("In use system memory"),
            memory_allocated: bytes("Alloc system memory"),
        })
    }

    /// Adds up the GPU time of every driver connection by process.
    pub(crate) fn process_times(&mut self) -> GpuTimes {
        let mut times = GpuTimes::new();
        let Some(accelerator) = &self.accelerator else {
            return times;
        };
        self.generation += 1;
        for connection in accelerator.children(SERVICE_PLANE) {
            let Some(id) = connection.id() else { continue };
            let owner = self.owners.entry(id).or_insert_with(|| Owner {
                pid: connection
                    .string("IOUserClientCreator")
                    .and_then(|creator| parse_creator(&creator)),
                generation: 0,
            });
            owner.generation = self.generation;
            let Some(pid) = owner.pid else { continue };

            let time: u64 = connection
                .dictionaries("AppUsage")
                .iter()
                .filter_map(|usage| registry::integer(usage, "accumulatedGPUTime"))
                .filter_map(|time| u64::try_from(time).ok())
                .sum();
            if time > 0 {
                *times.entry(pid).or_default() += time;
            }
        }
        let generation = self.generation;
        self.owners
            .retain(|_, owner| owner.generation == generation);
        times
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

    #[test]
    fn parses_the_connection_owner() {
        assert_eq!(parse_creator("pid 626, WindowServer"), Some(626));
        assert_eq!(parse_creator("pid 7, name, with comma"), Some(7));
        assert_eq!(parse_creator("WindowServer"), None);
    }

    #[test]
    fn gpu_time_never_decreases() {
        let mut collector = GpuCollector::new();
        let first = collector.process_times();
        let second = collector.process_times();
        for (pid, time) in &first {
            if let Some(later) = second.get(pid) {
                assert!(later >= time, "GPU time of process {pid} decreased");
            }
        }
    }
}
