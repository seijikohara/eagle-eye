//! Facts about the Mac that do not change while it runs.

use std::time::SystemTime;

use crate::{
    cpu::CoreCluster,
    gpu,
    sys::{
        registry::{self, Entry},
        sysctl,
    },
};

/// The I/O Registry class of the Neural Engine driver.
const NEURAL_ENGINE_CLASS: &std::ffi::CStr = c"H11ANEIn";

/// Facts about the Mac that do not change while it runs.
///
/// A text that macOS does not provide is [`HostInfo::UNKNOWN`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostInfo {
    /// The processor name, such as "Apple M2 Pro".
    pub chip: String,
    /// The model identifier, such as `Mac14,9`.
    pub model: String,
    /// The macOS version, such as `26.7`.
    pub os_version: String,
    /// Installed physical memory, in bytes. 0 if macOS does not provide it.
    pub memory: u64,
    /// Processor core groups, fastest first.
    pub clusters: Vec<CoreCluster>,
    /// Number of GPU cores.
    pub gpu_cores: Option<u32>,
    /// When the Mac started.
    pub started_at: Option<SystemTime>,
}

impl HostInfo {
    /// Stands for a text that macOS does not provide.
    pub const UNKNOWN: &str = "Unknown";

    pub(crate) fn read(clusters: Vec<CoreCluster>) -> Self {
        let text = |name| sysctl::read_string(name).unwrap_or_else(|| Self::UNKNOWN.to_owned());
        Self {
            chip: text(c"machdep.cpu.brand_string"),
            model: text(c"hw.model"),
            os_version: text(c"kern.osproductversion"),
            memory: sysctl::read(c"hw.memsize").unwrap_or(0),
            clusters,
            gpu_cores: gpu::core_count(),
            started_at: sysctl::read(c"kern.boottime").map(sysctl::system_time),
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

/// Returns the name of the model, such as "MacBook Pro (14-inch, 2023)".
///
/// The entry also holds serial numbers. Never read all of its properties.
pub(crate) fn model_name() -> Option<String> {
    Entry::at_path(c"IODeviceTree:/product")?.device_tree_text("product-name")
}

/// Returns the version of the kernel, such as `25.6.0`.
pub(crate) fn kernel_version() -> Option<String> {
    sysctl::read_string(c"kern.osrelease")
}

/// Returns the number of Neural Engine cores.
///
/// A chip that consists of two dies can have two drivers. It is not documented
/// whether each of them counts all cores, so the number is then unknown.
pub(crate) fn neural_engine_cores() -> Option<u32> {
    let mut drivers = Entry::matching(NEURAL_ENGINE_CLASS)?;
    let driver = drivers.next()?;
    if drivers.next().is_some() {
        return None;
    }
    let properties = driver.dictionary("DeviceProperties")?;
    registry::integer(&properties, "ANEDevicePropertyNumANECores")
}
