//! The hardware and the system software of the Mac.

use crate::{
    cpu::CpuCollector,
    host::{self, HostInfo},
    memory,
};

/// The hardware and the system software of the Mac at one moment.
///
/// The configuration contains no serial numbers, network addresses, or account
/// names.
#[derive(Clone, Debug, PartialEq)]
pub struct SystemConfiguration {
    /// Facts that do not change while the Mac runs.
    pub host: HostInfo,
    /// The name of the model, such as "MacBook Pro (14-inch, 2023)".
    pub model_name: Option<String>,
    /// The type of the RAM, such as "LPDDR5".
    pub memory_type: Option<String>,
    /// Number of Neural Engine cores.
    pub neural_engine_cores: Option<u32>,
    /// The version of the kernel, such as `25.6.0`.
    pub kernel_version: Option<String>,
    /// Size of a memory page, in bytes.
    pub page_size: Option<u64>,
}

impl SystemConfiguration {
    /// Reads the configuration.
    pub fn read() -> Self {
        let (_, clusters) = CpuCollector::new();
        Self {
            host: HostInfo::read(clusters),
            model_name: host::model_name(),
            memory_type: memory::memory_type(),
            neural_engine_cores: host::neural_engine_cores(),
            kernel_version: host::kernel_version(),
            page_size: memory::page_size(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The messages contain no values, because they describe a real Mac.
    #[test]
    fn readings_are_plausible_on_this_mac() {
        let configuration = SystemConfiguration::read();
        assert!(configuration.host.memory > 0);
        assert!(configuration.host.core_count() > 0);
        assert!(
            configuration
                .kernel_version
                .is_some_and(|version| version.starts_with(|first: char| first.is_ascii_digit()))
        );
        assert!(configuration.page_size.is_some_and(u64::is_power_of_two));
        // A virtual machine does not provide these facts.
        assert!(configuration.model_name.is_none_or(|name| !name.is_empty()));
        assert!(
            configuration
                .memory_type
                .is_none_or(|kind| !kind.is_empty())
        );
        assert!(
            configuration
                .neural_engine_cores
                .is_none_or(|cores| cores > 0)
        );
    }
}
