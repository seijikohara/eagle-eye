//! The hardware and the system software of the Mac.

use crate::{
    cpu::{self, CoreGroup, CpuCollector},
    disk::{self, Drive, Volume},
    host::{self, HostInfo},
    memory,
    network::{self, InterfaceInfo},
    power::{self, Battery},
};

/// The hardware and the system software of the Mac at one moment.
///
/// The configuration contains no serial numbers, network addresses, or account
/// names. The user can choose the names of volumes and of some network
/// interfaces, so these names can contain any text.
#[derive(Clone, Debug, PartialEq)]
pub struct SystemConfiguration {
    /// Facts that do not change while the Mac runs.
    pub host: HostInfo,
    /// The name of the model, such as "MacBook Pro (14-inch, 2023)".
    pub model_name: Option<String>,
    /// The type of the RAM, such as "LPDDR5".
    pub memory_type: Option<String>,
    /// The types of processor cores, fastest first.
    pub core_groups: Vec<CoreGroup>,
    /// Number of Neural Engine cores.
    pub neural_engine_cores: Option<u32>,
    /// Physical drives. The list contains no disk images.
    pub drives: Vec<Drive>,
    /// Volumes that Finder shows.
    pub volumes: Vec<Volume>,
    /// Network interfaces that System Settings shows.
    pub interfaces: Vec<InterfaceInfo>,
    /// The internal battery, if the Mac has one.
    pub battery: Option<Battery>,
    /// The version of the kernel, such as `25.6.0`.
    pub kernel_version: Option<String>,
    /// Size of a memory page, in bytes.
    pub page_size: Option<u64>,
}

impl SystemConfiguration {
    /// Reads the configuration.
    ///
    /// The call takes a few milliseconds, and the first call takes longer. Call
    /// it on a background thread if the current thread draws a user interface.
    pub fn read() -> Self {
        let (_, clusters) = CpuCollector::new();
        Self {
            host: HostInfo::read(clusters),
            model_name: host::model_name(),
            memory_type: memory::memory_type(),
            core_groups: cpu::core_groups(),
            neural_engine_cores: host::neural_engine_cores(),
            drives: disk::drives(),
            volumes: disk::volumes(),
            interfaces: network::interfaces(),
            battery: power::battery(),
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
        let sizes = 4_096..=1 << 30;
        for group in &configuration.core_groups {
            assert!(!group.name.is_empty());
            assert!((1..=configuration.host.core_count()).contains(&group.cores));
            assert!(
                [
                    group.l1_instruction_cache,
                    group.l1_data_cache,
                    group.l2_cache
                ]
                .iter()
                .flatten()
                .all(|size| sizes.contains(size))
            );
            assert!(
                group
                    .l2_cache_count
                    .is_none_or(|count| (1..=group.cores).contains(&count))
            );
        }
        assert!(
            configuration
                .volumes
                .iter()
                .any(|volume| &*volume.mount_point == "/")
        );
        assert!(configuration.drives.iter().all(|drive| {
            drive.capacity.is_none_or(|capacity| capacity > 0)
                && drive.name.as_ref().is_none_or(|name| !name.is_empty())
        }));
        assert!(
            configuration
                .interfaces
                .iter()
                .all(|interface| !interface.display_name.is_empty())
        );
        assert!(configuration.battery.is_none_or(|battery| {
            [battery.full_capacity_mah, battery.design_capacity_mah]
                .iter()
                .flatten()
                .all(|capacity| (500..50_000).contains(capacity))
        }));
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
