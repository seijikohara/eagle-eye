//! Facts about the Mac that do not change while it runs.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::{
    cpu::CoreCluster,
    sys::{registry::Entry, sysctl},
};

/// Facts about the Mac that do not change while it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostInfo {
    /// The processor name, such as "Apple M2 Pro".
    pub chip: String,
    /// The model identifier, such as `Mac14,9`.
    pub model: String,
    /// The macOS version, such as `26.7`.
    pub os_version: String,
    /// Installed physical memory, in bytes.
    pub memory: u64,
    /// Processor core groups, fastest first.
    pub clusters: Vec<CoreCluster>,
    /// Number of GPU cores.
    pub gpu_cores: Option<u32>,
    /// When the Mac started.
    pub started_at: SystemTime,
}

impl HostInfo {
    pub(crate) fn read(clusters: Vec<CoreCluster>) -> Self {
        let text = |name| sysctl::read_string(name).unwrap_or_else(|| "Unknown".to_owned());
        Self {
            chip: text(c"machdep.cpu.brand_string"),
            model: text(c"hw.model"),
            os_version: text(c"kern.osproductversion"),
            memory: sysctl::read(c"hw.memsize").unwrap_or(0),
            clusters,
            gpu_cores: Entry::matching(c"IOAccelerator")
                .next()
                .and_then(|accelerator| accelerator.integer("gpu-core-count"))
                .and_then(|cores| u32::try_from(cores).ok()),
            started_at: sysctl::read(c"kern.boottime").map_or(UNIX_EPOCH, system_time),
        }
    }

    /// Returns the number of logical processor cores.
    pub fn core_count(&self) -> usize {
        self.clusters
            .iter()
            .map(|cluster| cluster.cores.len())
            .sum()
    }
}

pub(crate) fn system_time(time: libc::timeval) -> SystemTime {
    let seconds = u64::try_from(time.tv_sec).unwrap_or(0);
    let microseconds = u64::try_from(time.tv_usec).unwrap_or(0);
    UNIX_EPOCH + Duration::from_secs(seconds) + Duration::from_micros(microseconds)
}
