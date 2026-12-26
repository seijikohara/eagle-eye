//! Processor load per core and per core cluster.

use std::{ffi::CString, ops::Range, ptr};

use mach2::{
    kern_return::KERN_SUCCESS, mach_host::host_processor_info, traps::mach_task_self,
    vm::mach_vm_deallocate,
};

use crate::sys::{self, registry::Entry, sysctl};

/// `PROCESSOR_CPU_LOAD_INFO` from `mach/processor_info.h`.
const PROCESSOR_CPU_LOAD_INFO: i32 = 2;

/// Share of time that a core or a group of cores spent working, from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CpuLoad {
    /// Time in user code, including low-priority work.
    pub user: f32,
    /// Time in the kernel.
    pub system: f32,
}

impl CpuLoad {
    /// Returns the total share of busy time, from 0 to 1.
    pub fn busy(self) -> f32 {
        self.user + self.system
    }

    /// Returns the total share of busy time as a percentage.
    pub fn busy_percent(self) -> f32 {
        self.busy() * 100.0
    }
}

/// A group of identical cores, such as the performance cores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreCluster {
    /// The name that macOS gives to the core type, such as "Performance".
    pub name: String,
    /// The positions of the cluster's cores in [`CpuSample::cores`].
    pub cores: Range<usize>,
}

/// A type of processor core, and the caches that its cores use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreGroup {
    /// The name that macOS gives to the core type, such as "Performance".
    pub name: String,
    /// Number of logical cores.
    pub cores: usize,
    /// Size of the instruction cache of each core, in bytes.
    pub l1_instruction_cache: Option<u64>,
    /// Size of the data cache of each core, in bytes.
    pub l1_data_cache: Option<u64>,
    /// Size of each L2 cache, in bytes. Several cores share one L2 cache.
    pub l2_cache: Option<u64>,
    /// Number of L2 caches.
    pub l2_cache_count: Option<usize>,
}

/// Processor load since the previous sample.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CpuSample {
    /// The average across all cores.
    pub total: CpuLoad,
    /// The load of each core, grouped by cluster. The fastest cluster is first.
    pub cores: Vec<CpuLoad>,
    /// The average number of runnable threads over 1, 5, and 15 minutes.
    pub load_average: [f64; 3],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Ticks {
    user: u32,
    system: u32,
    idle: u32,
    nice: u32,
}

impl Ticks {
    /// Returns the load between two readings. The kernel counters wrap around.
    fn load_since(self, previous: Self) -> (CpuLoad, u64) {
        let user = u64::from(self.user.wrapping_sub(previous.user))
            + u64::from(self.nice.wrapping_sub(previous.nice));
        let system = u64::from(self.system.wrapping_sub(previous.system));
        let idle = u64::from(self.idle.wrapping_sub(previous.idle));
        let total = user + system + idle;
        if total == 0 {
            return (CpuLoad::default(), 0);
        }
        let load = CpuLoad {
            user: user as f32 / total as f32,
            system: system as f32 / total as f32,
        };
        (load, total)
    }
}

pub(crate) struct CpuCollector {
    /// Maps each display position to a kernel processor number.
    order: Vec<usize>,
    previous: Vec<Ticks>,
}

impl CpuCollector {
    pub(crate) fn new() -> (Self, Vec<CoreCluster>) {
        let previous = read_ticks();
        let (order, clusters) = arrange_cores(previous.len(), &core_types(), &core_groups());
        (Self { order, previous }, clusters)
    }

    pub(crate) fn sample(&mut self) -> CpuSample {
        self.measure(read_ticks())
    }

    /// Returns the load since the previous reading. `current` is empty if the
    /// kernel did not answer.
    fn measure(&mut self, current: Vec<Ticks>) -> CpuSample {
        if current.len() != self.previous.len() {
            // The kernel did not answer now, or it did not answer at the start.
            // In the first case, the previous reading stays so that the next
            // sample covers the gap.
            if !current.is_empty() {
                self.previous = current;
            }
            return CpuSample {
                cores: vec![CpuLoad::default(); self.order.len()],
                load_average: load_average(),
                ..CpuSample::default()
            };
        }

        let mut busy = CpuLoad::default();
        let mut elapsed_ticks = 0;
        let loads: Vec<_> = current
            .iter()
            .zip(&self.previous)
            .map(|(current, previous)| {
                let (load, ticks) = current.load_since(*previous);
                busy.user += load.user * ticks as f32;
                busy.system += load.system * ticks as f32;
                elapsed_ticks += ticks;
                load
            })
            .collect();
        self.previous = current;

        let total = if elapsed_ticks == 0 {
            CpuLoad::default()
        } else {
            CpuLoad {
                user: busy.user / elapsed_ticks as f32,
                system: busy.system / elapsed_ticks as f32,
            }
        };
        CpuSample {
            total,
            cores: self.order.iter().map(|&index| loads[index]).collect(),
            load_average: load_average(),
        }
    }
}

fn read_ticks() -> Vec<Ticks> {
    let mut processor_count = 0;
    let mut info = ptr::null_mut();
    let mut info_count = 0;
    let status = sys::with_host_port(|host| {
        // SAFETY: The port is valid, and every output pointer is writable.
        unsafe {
            host_processor_info(
                host,
                PROCESSOR_CPU_LOAD_INFO,
                &raw mut processor_count,
                &raw mut info,
                &raw mut info_count,
            )
        }
    });
    if status != KERN_SUCCESS || info.is_null() {
        log::warn!("Cannot read the processor load: Mach error {status}");
        return Vec::new();
    }

    // SAFETY: The kernel returned `info_count` initialized integers.
    let values = unsafe { std::slice::from_raw_parts(info.cast::<u32>(), info_count as usize) };
    let (cores, _) = values.as_chunks::<{ libc::CPU_STATE_MAX as usize }>();
    let ticks = cores
        .iter()
        .map(|core| Ticks {
            user: core[libc::CPU_STATE_USER as usize],
            system: core[libc::CPU_STATE_SYSTEM as usize],
            idle: core[libc::CPU_STATE_IDLE as usize],
            nice: core[libc::CPU_STATE_NICE as usize],
        })
        .collect();

    // SAFETY: The kernel allocated this buffer for the caller, and `values` is
    // no longer in use.
    unsafe {
        mach_vm_deallocate(
            mach_task_self(),
            info as u64,
            u64::from(info_count) * size_of::<u32>() as u64,
        );
    }
    ticks
}

fn load_average() -> [f64; 3] {
    let mut averages = [0.0; 3];
    // SAFETY: `averages` has room for three values.
    unsafe { libc::getloadavg(averages.as_mut_ptr(), 3) };
    averages
}

/// Returns the core types of this Mac, fastest first.
pub(crate) fn core_groups() -> Vec<CoreGroup> {
    let count = sysctl::read::<i32>(c"hw.nperflevels").unwrap_or(0);
    (0..count).filter_map(read_core_group).collect()
}

/// Reads a core type. macOS calls it a performance level.
fn read_core_group(level: i32) -> Option<CoreGroup> {
    let cores = level_value(level, "logicalcpu")?;
    Some(CoreGroup {
        name: sysctl::read_string(&level_key(level, "name")?)?,
        cores,
        l1_instruction_cache: level_value(level, "l1icachesize"),
        l1_data_cache: level_value(level, "l1dcachesize"),
        l2_cache: level_value(level, "l2cachesize"),
        l2_cache_count: level_value(level, "cpusperl2")
            .and_then(|sharing| cache_count(cores, sharing)),
    })
}

fn level_key(level: i32, name: &str) -> Option<CString> {
    CString::new(format!("hw.perflevel{level}.{name}")).ok()
}

fn level_value<T: TryFrom<i32>>(level: i32, name: &str) -> Option<T> {
    T::try_from(sysctl::read(&level_key(level, name)?)?).ok()
}

/// Returns the number of caches if at most `sharing` cores share one cache.
fn cache_count(cores: usize, sharing: usize) -> Option<usize> {
    (sharing > 0).then(|| cores.div_ceil(sharing))
}

/// Returns the type letter of each logical processor, such as `b'P'`.
fn core_types() -> Vec<Option<u8>> {
    let processors = Entry::at_path(c"IODeviceTree:/cpus")
        .and_then(|processors| processors.children(c"IODeviceTree"));
    let mut types = Vec::new();
    for processor in processors.into_iter().flatten() {
        let Some(index) = processor.integer::<usize>("logical-cpu-id") else {
            continue;
        };
        if types.len() <= index {
            types.resize(index + 1, None);
        }
        types[index] = processor
            .data("cluster-type")
            .and_then(|kind| kind.first().copied());
    }
    types
}

/// Returns the letter that the device tree uses for the cores of `group`.
///
/// The letter `P` always means the fastest cores. macOS calls them "Performance"
/// up to the M4 generation. Since the M5 generation, it calls them "Super", and
/// "Performance" is the name of the cores with the letter `M`.
fn type_letter(group: &CoreGroup, groups: &[CoreGroup]) -> Option<u8> {
    match group.name.as_str() {
        "Super" => Some(b'P'),
        "Performance" if groups.iter().any(|group| group.name == "Super") => Some(b'M'),
        "Performance" => Some(b'P'),
        "Efficiency" => Some(b'E'),
        _ => None,
    }
}

/// Groups cores by type.
///
/// The kernel numbers cores in hardware order, which differs between chips. The
/// device tree contains the type of each core. If it does not match the
/// performance levels, all cores form one group.
fn arrange_cores(
    core_count: usize,
    core_types: &[Option<u8>],
    groups: &[CoreGroup],
) -> (Vec<usize>, Vec<CoreCluster>) {
    let mut order = Vec::with_capacity(core_count);
    let mut clusters = Vec::with_capacity(groups.len());
    for group in groups {
        let Some(letter) = type_letter(group, groups) else {
            break;
        };
        let start = order.len();
        order.extend((0..core_count).filter(|&index| core_types.get(index) == Some(&Some(letter))));
        if order.len() - start != group.cores {
            break;
        }
        clusters.push(CoreCluster {
            name: group.name.clone(),
            cores: start..order.len(),
        });
    }

    if clusters.is_empty() || clusters.len() != groups.len() || order.len() != core_count {
        return (
            (0..core_count).collect(),
            vec![CoreCluster {
                name: "All".to_owned(),
                cores: 0..core_count,
            }],
        );
    }
    (order, clusters)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(name: &str, cores: usize) -> CoreGroup {
        CoreGroup {
            name: name.to_owned(),
            cores,
            l1_instruction_cache: None,
            l1_data_cache: None,
            l2_cache: None,
            l2_cache_count: None,
        }
    }

    #[test]
    fn splits_ticks_into_user_and_system_shares() {
        let previous = Ticks {
            user: 100,
            system: 50,
            idle: 1_000,
            nice: 0,
        };
        let current = Ticks {
            user: 120,
            system: 60,
            idle: 1_060,
            nice: 10,
        };
        let (load, ticks) = current.load_since(previous);
        assert_eq!(ticks, 100);
        assert_eq!(
            load,
            CpuLoad {
                user: 0.3,
                system: 0.1
            }
        );
        assert!((load.busy_percent() - 40.0).abs() < 0.001);
    }

    #[test]
    fn survives_tick_counter_wraparound() {
        let previous = Ticks {
            user: u32::MAX - 9,
            ..Ticks::default()
        };
        let current = Ticks {
            user: 40,
            idle: 50,
            ..Ticks::default()
        };
        let (load, _) = current.load_since(previous);
        assert_eq!(load.user, 0.5);
    }

    #[test]
    fn lists_the_fastest_cluster_first() {
        let types = [Some(b'E'), Some(b'E'), Some(b'P'), Some(b'P'), Some(b'P')];
        let groups = [group("Performance", 3), group("Efficiency", 2)];
        let (order, clusters) = arrange_cores(5, &types, &groups);
        assert_eq!(order, [2, 3, 4, 0, 1]);
        assert_eq!(clusters[0].cores, 0..3);
        assert_eq!(clusters[1].cores, 3..5);
    }

    #[test]
    fn separates_the_core_types_of_the_m5_generation() {
        let arrange = |letters: &[u8], groups: &[CoreGroup]| {
            let types: Vec<_> = letters.iter().copied().map(Some).collect();
            arrange_cores(types.len(), &types, groups)
        };
        let cluster = |name: &str, cores| CoreCluster {
            name: name.to_owned(),
            cores,
        };

        let (order, clusters) = arrange(b"EEEPP", &[group("Super", 2), group("Efficiency", 3)]);
        assert_eq!(order, [3, 4, 0, 1, 2]);
        assert_eq!(
            clusters,
            [cluster("Super", 0..2), cluster("Efficiency", 2..5)]
        );

        let (order, clusters) = arrange(b"MMMPP", &[group("Super", 2), group("Performance", 3)]);
        assert_eq!(order, [3, 4, 0, 1, 2]);
        assert_eq!(
            clusters,
            [cluster("Super", 0..2), cluster("Performance", 2..5)]
        );
    }

    #[test]
    fn uses_one_cluster_when_core_types_are_unknown() {
        for (types, groups) in [(&[][..], &[][..]), (&[None; 4], &[group("Other", 4)])] {
            let (order, clusters) = arrange_cores(4, types, groups);
            assert_eq!(order, [0, 1, 2, 3]);
            assert_eq!(clusters.len(), 1);
            assert_eq!(clusters[0].cores, 0..4);
        }
    }

    #[test]
    fn uses_one_cluster_when_counts_disagree() {
        let types = [Some(b'E'), Some(b'P')];
        let groups = [group("Performance", 2), group("Efficiency", 1)];
        assert_eq!(arrange_cores(2, &types, &groups).1.len(), 1);
    }

    #[test]
    fn counts_the_caches_that_cores_share() {
        assert_eq!(cache_count(6, 3), Some(2));
        assert_eq!(cache_count(4, 4), Some(1));
        // One cache of a chip with disabled cores serves fewer cores.
        assert_eq!(cache_count(7, 4), Some(2));
        assert_eq!(cache_count(4, 0), None);
    }

    fn ticks(user: u32, idle: u32) -> Ticks {
        Ticks {
            user,
            idle,
            ..Ticks::default()
        }
    }

    fn busy_shares(sample: &CpuSample) -> Vec<f32> {
        sample.cores.iter().map(|core| core.busy()).collect()
    }

    #[test]
    fn a_sample_has_the_cores_in_display_order() {
        let mut collector = CpuCollector {
            order: vec![2, 0, 1],
            previous: vec![Ticks::default(); 3],
        };
        let sample = collector.measure(vec![ticks(0, 100), ticks(25, 75), ticks(50, 50)]);
        assert_eq!(busy_shares(&sample), [0.5, 0.0, 0.25]);
        assert_eq!(sample.total.busy(), 0.25);
    }

    #[test]
    fn the_next_sample_covers_a_missing_reading() {
        let mut collector = CpuCollector {
            order: vec![0],
            previous: vec![ticks(1_000, 1_000)],
        };
        assert_eq!(busy_shares(&collector.measure(Vec::new())), [0.0]);
        let sample = collector.measure(vec![ticks(1_020, 1_180)]);
        assert_eq!(busy_shares(&sample), [0.1]);
    }

    #[test]
    fn reads_every_core_on_this_mac() {
        let (mut collector, clusters) = CpuCollector::new();
        let sample = collector.sample();
        let expected = sysctl::read::<i32>(c"hw.logicalcpu").unwrap() as usize;
        assert_eq!(sample.cores.len(), expected);
        assert_eq!(clusters.last().unwrap().cores.end, expected);
        assert!((0.0..=1.0001).contains(&sample.total.busy()));
    }

    #[test]
    fn recovers_from_a_missing_first_reading() {
        let (mut collector, _) = CpuCollector::new();
        let cores = collector.previous.len();
        collector.previous.clear();
        assert_eq!(collector.sample().cores.len(), cores);
        assert_eq!(collector.previous.len(), cores);
    }
}
