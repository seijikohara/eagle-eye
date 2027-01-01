//! Readings that accompany the chart of a resource.

use std::{fmt, time::SystemTime};

use eagle_eye_metrics::{
    CpuLoad, HostInfo, MemoryPressure, ProcessSample, Snapshot, ThermalPressure,
};

use crate::{format, process_list::Column, resource::Resource};

/// The number of network interfaces to list.
const INTERFACES: usize = 4;

/// One labeled reading.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fact {
    pub label: String,
    pub value: String,
    /// Further information in a smaller size.
    pub detail: Option<String>,
    /// The share of a capacity that is in use, between 0 and 1.
    pub level: Option<f32>,
    /// The load of each processor core, between 0 and 1.
    pub cores: Vec<f32>,
}

impl Fact {
    fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            ..Self::default()
        }
    }

    fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    fn level(mut self, level: f32) -> Self {
        self.level = Some(level.clamp(0.0, 1.0));
        self
    }

    fn cores(mut self, cores: &[CpuLoad]) -> Self {
        self.cores = cores.iter().map(|core| core.busy()).collect();
        self
    }
}

impl fmt::Display for Fact {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.label, self.value)?;
        match &self.detail {
            Some(detail) => write!(formatter, ", {detail}"),
            None => Ok(()),
        }
    }
}

/// One of the processes that use a resource most.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leader {
    pub name: String,
    /// The use of the resource with its unit.
    pub value: String,
}

impl fmt::Display for Leader {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.name, self.value)
    }
}

/// Returns the process with the highest use of `resource`, or `None` if no
/// process uses it.
pub fn leader(resource: Resource, snapshot: &Snapshot) -> Option<Leader> {
    leaders(resource, snapshot, 1).pop()
}

/// Returns up to `count` processes that use `resource`, highest use first. A
/// use that the app shows as zero does not count.
pub fn leaders(resource: Resource, snapshot: &Snapshot, count: usize) -> Vec<Leader> {
    let column = Column::for_resource(resource);
    let mut users: Vec<_> = snapshot
        .processes
        .iter()
        .filter_map(|process| Some((process, column.value(process)?)))
        .filter(|&(_, value)| value >= column.smallest_shown_value())
        .collect();
    // Without the process ID, processes with equal values could change their
    // places with each sample.
    let order = |&(a, a_value): &(&ProcessSample, f64), &(b, b_value): &(&ProcessSample, f64)| {
        let ids = a.identity.id.pid().cmp(&b.identity.id.pid());
        b_value.total_cmp(&a_value).then(ids)
    };
    // Most of the many processes do not appear, so only the first ones need an
    // order.
    if users.len() > count {
        users.select_nth_unstable_by(count, order);
        users.truncate(count);
    }
    users.sort_unstable_by(order);
    users
        .into_iter()
        .map(|(process, _)| Leader {
            name: process.identity.name.clone(),
            value: column.text_with_unit(process),
        })
        .collect()
}

/// Describes the hardware and the system in one line.
pub fn host_summary(host: &HostInfo) -> String {
    let cores = match host.gpu_cores {
        Some(gpu_cores) => format!("{} CPU and {gpu_cores} GPU cores", host.core_count()),
        None => format!("{} CPU cores", host.core_count()),
    };
    let memory = format::memory_component(host.memory);
    format!("{cores}, {memory} memory, macOS {}", host.os_version)
}

/// Returns the readings for `resource`, most important first.
pub fn facts(resource: Resource, snapshot: &Snapshot, host: &HostInfo) -> Vec<Fact> {
    match resource {
        Resource::Cpu => cpu(snapshot, host),
        Resource::Memory => memory(snapshot),
        Resource::Gpu => gpu(snapshot, host),
        Resource::Network => network(snapshot),
        Resource::Disk => disk(snapshot),
        Resource::Energy => energy(snapshot),
    }
}

fn cpu(snapshot: &Snapshot, host: &HostInfo) -> Vec<Fact> {
    let clusters = host.clusters.iter().map(|cluster| {
        let cores = snapshot
            .cpu
            .cores
            .get(cluster.cores.clone())
            .unwrap_or_default();
        Fact::new(
            format!(
                "{} {} cores",
                cluster.cores.len(),
                cluster.name.to_lowercase()
            ),
            format::percent(average_load(cores)),
        )
        .cores(cores)
    });
    let [one, five, fifteen] = snapshot.cpu.load_average;
    clusters
        .chain([Fact::new("Load average", format!("{one:.2}"))
            .detail(format!("{five:.2} over 5 min, {fifteen:.2} over 15 min"))])
        .chain(uptime(host, snapshot.taken_at).map(|uptime| Fact::new("Uptime", uptime)))
        .collect()
}

fn average_load(cores: &[CpuLoad]) -> f32 {
    cores.iter().map(|core| core.busy()).sum::<f32>() / cores.len().max(1) as f32
}

fn uptime(host: &HostInfo, now: SystemTime) -> Option<String> {
    let uptime = now.duration_since(host.started_at?).ok()?;
    Some(format::duration(uptime))
}

fn memory(snapshot: &Snapshot) -> Vec<Fact> {
    let memory = &snapshot.memory;
    let pressure = memory.pressure.map(|pressure| match pressure {
        MemoryPressure::Normal => "Normal",
        MemoryPressure::Warning => "High",
        MemoryPressure::Critical => "Critical",
    });
    let mut facts = vec![
        Fact::new(
            "In use",
            format!(
                "{} of {}",
                format::percent(memory.used_fraction()),
                format::memory_component(memory.total)
            ),
        )
        .level(memory.used_fraction()),
        Fact::new("Cached files", format::memory(memory.cached))
            .detail("macOS can free this memory"),
        Fact::new("Swap in use", format::memory(memory.swap_used)).detail(
            if memory.swap_total == 0 {
                "No swap files".to_owned()
            } else {
                format!("{} allocated", format::memory(memory.swap_total))
            },
        ),
    ];
    if let Some(pressure) = pressure {
        facts.insert(1, Fact::new("Pressure", pressure));
    }
    facts
}

fn gpu(snapshot: &Snapshot, host: &HostInfo) -> Vec<Fact> {
    let Some(gpu) = snapshot.gpu else {
        return vec![Fact::new("GPU", format::UNAVAILABLE).detail("macOS reports no GPU data")];
    };
    let mut facts = vec![
        Fact::new("Renderer", format::percent(gpu.renderer)).level(gpu.renderer),
        Fact::new("Tiler", format::percent(gpu.tiler)).level(gpu.tiler),
        Fact::new("Memory in use", format::memory(gpu.memory_used)).detail(format!(
            "{} allocated",
            format::memory(gpu.memory_allocated)
        )),
        Fact::new("Power", optional(snapshot.power.gpu, format::watts)),
    ];
    if let Some(cores) = host.gpu_cores {
        facts.push(Fact::new("Cores", cores.to_string()));
    }
    facts
}

fn network(snapshot: &Snapshot) -> Vec<Fact> {
    let network = &snapshot.network;
    let mut interfaces: Vec<_> = network
        .interfaces
        .iter()
        .filter(|interface| interface.received_total + interface.sent_total > 0)
        .collect();
    interfaces.sort_by_key(|interface| {
        std::cmp::Reverse(interface.received_total + interface.sent_total)
    });
    let interfaces = interfaces.into_iter().take(INTERFACES).map(|interface| {
        let fact = Fact::new(
            interface.display_name.as_deref().unwrap_or(&interface.name),
            format::rate(interface.receive_rate + interface.send_rate),
        );
        match interface.address {
            Some(address) => fact.detail(address.to_string()),
            None => fact.detail("No IPv4 address"),
        }
    });
    [
        Fact::new(
            "Received since startup",
            format::storage(network.received_total),
        ),
        Fact::new("Sent since startup", format::storage(network.sent_total)),
    ]
    .into_iter()
    .chain(interfaces)
    .collect()
}

fn disk(snapshot: &Snapshot) -> Vec<Fact> {
    let disk = &snapshot.disk;
    let volumes = disk.volumes.iter().map(|volume| {
        Fact::new(
            &*volume.name,
            format!("{} left", format::storage(volume.available)),
        )
        .level(volume.used_fraction())
    });
    volumes
        .chain([
            Fact::new(
                "Operations",
                format!(
                    "{}/s",
                    format::count(disk.read_operations + disk.write_operations)
                ),
            ),
            Fact::new("Read since startup", format::storage(disk.read_total)),
            Fact::new("Written since startup", format::storage(disk.written_total)),
        ])
        .collect()
}

fn energy(snapshot: &Snapshot) -> Vec<Fact> {
    let power = &snapshot.power;
    let thermal = power.thermal_pressure.map(|pressure| match pressure {
        ThermalPressure::Nominal => "No throttling",
        ThermalPressure::Moderate => "Slightly warm",
        ThermalPressure::Heavy => "Throttled by heat",
        ThermalPressure::Critical => "Strongly throttled by heat",
    });
    let mut facts = vec![
        Fact::new("Whole Mac", optional(power.system, format::watts)),
        Fact {
            detail: thermal.map(str::to_owned),
            ..Fact::new(
                "Chip temperature",
                optional(power.chip_celsius, format::celsius),
            )
        },
    ];
    if let Some(battery) = &power.battery {
        let remaining = battery.time_remaining.map(format::duration);
        let state = match (battery.is_charging, battery.is_plugged_in, remaining) {
            (true, _, Some(time)) => format!("Full in {time}"),
            (true, _, None) => "Charging".to_owned(),
            (false, true, _) => "Plugged in, not charging".to_owned(),
            (false, false, Some(time)) => format!("{time} left"),
            (false, false, None) => "On battery power".to_owned(),
        };
        facts.push(
            Fact::new("Battery", format::percent(battery.charge))
                .detail(state)
                .level(battery.charge),
        );
        if let Some(health) = battery.health {
            let fact = Fact::new("Battery health", format::percent(health));
            facts.push(match battery.cycle_count {
                Some(cycles) => fact.detail(format!("{cycles} charge cycles")),
                None => fact,
            });
        }
    }
    facts
}

fn optional(value: Option<f32>, format: fn(f32) -> String) -> String {
    value.map_or_else(|| format::UNAVAILABLE.to_owned(), format)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    fn find<'a>(facts: &'a [Fact], label: &str) -> &'a Fact {
        facts
            .iter()
            .find(|fact| fact.label == label)
            .unwrap_or_else(|| panic!("no fact with the label {label:?}"))
    }

    #[test]
    fn the_leader_has_the_highest_use() {
        let mut snapshot = fixtures::snapshot(0);
        let mut leader_of = |processes: &[(&str, Option<f32>)]| {
            snapshot.processes = processes
                .iter()
                .zip(1..)
                .map(|(&(name, cpu), pid)| fixtures::process(pid, 0, name, cpu))
                .collect();
            leader(Resource::Cpu, &snapshot)
        };
        let expected = Leader {
            name: "busy".to_owned(),
            value: "40.0%".to_owned(),
        };
        // macOS hides the use of some processes.
        let processes = [("quiet", Some(2.5)), ("hidden", None), ("busy", Some(40.0))];
        assert_eq!(leader_of(&processes), Some(expected));
        assert_eq!(leader_of(&[("idle", Some(0.0)), ("hidden", None)]), None);
        assert_eq!(leader_of(&[]), None);
    }

    #[test]
    fn the_leaders_are_in_a_stable_order() {
        let mut snapshot = fixtures::snapshot(0);
        let mut names = |processes: &[(i32, &str, f32)], count| {
            snapshot.processes = processes
                .iter()
                .map(|&(pid, name, cpu)| fixtures::process(pid, 0, name, Some(cpu)))
                .collect();
            let leaders = leaders(Resource::Cpu, &snapshot, count);
            assert_eq!(leader(Resource::Cpu, &snapshot), leaders.first().cloned());
            leaders
                .into_iter()
                .map(|leader| leader.name)
                .collect::<Vec<_>>()
        };
        let mut processes = [
            (4, "equal 4", 20.0),
            (1, "idle", 0.04),
            (3, "equal 3", 20.0),
            (2, "busy", 40.0),
            (5, "quiet", 2.5),
        ];
        assert_eq!(names(&processes, 2), ["busy", "equal 3"]);
        processes.reverse();
        assert_eq!(names(&processes, 2), ["busy", "equal 3"]);
        assert_eq!(
            names(&processes, 10),
            ["busy", "equal 3", "equal 4", "quiet"]
        );
    }

    #[test]
    fn the_summary_omits_an_unknown_number_of_gpu_cores() {
        let mut host = fixtures::host();
        assert_eq!(
            host_summary(&host),
            "10 CPU and 16 GPU cores, 32 GB memory, macOS 26.7"
        );
        host.gpu_cores = None;
        assert_eq!(
            host_summary(&host),
            "10 CPU cores, 32 GB memory, macOS 26.7"
        );
    }

    #[test]
    fn averages_each_core_cluster() {
        let mut snapshot = fixtures::snapshot(0);
        for (index, core) in snapshot.cpu.cores.iter_mut().enumerate() {
            core.user = if index < 6 { 0.5 } else { 0.25 };
            core.system = 0.0;
        }
        let facts = facts(Resource::Cpu, &snapshot, &fixtures::host());
        assert_eq!(find(&facts, "6 performance cores").value, "50%");
        assert_eq!(find(&facts, "4 efficiency cores").cores, [0.25; 4]);
        assert_eq!(find(&facts, "Uptime").value, "3 d 9 h");
    }

    #[test]
    fn describes_the_battery_state() {
        let mut snapshot = fixtures::snapshot(0);
        let host = fixtures::host();
        assert_eq!(
            find(&facts(Resource::Energy, &snapshot, &host), "Battery").detail,
            Some("4 h 12 min left".to_owned())
        );

        let battery = snapshot.power.battery.as_mut().unwrap();
        battery.is_plugged_in = true;
        assert_eq!(
            find(&facts(Resource::Energy, &snapshot, &host), "Battery").detail,
            Some("Plugged in, not charging".to_owned())
        );
    }

    #[test]
    fn omits_the_battery_on_a_desktop_mac() {
        let mut snapshot = fixtures::snapshot(0);
        snapshot.power.battery = None;
        let facts = facts(Resource::Energy, &snapshot, &fixtures::host());
        assert!(facts.iter().all(|fact| !fact.label.contains("Battery")));
    }

    #[test]
    fn omits_states_that_macos_does_not_report() {
        let mut snapshot = fixtures::snapshot(0);
        snapshot.memory.pressure = None;
        snapshot.power.thermal_pressure = None;
        let mut host = fixtures::host();
        host.started_at = None;
        let labels = |resource| {
            facts(resource, &snapshot, &host)
                .into_iter()
                .map(|fact| fact.label)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(Resource::Memory),
            ["In use", "Cached files", "Swap in use"]
        );
        assert!(!labels(Resource::Cpu).contains(&"Uptime".to_owned()));
        let energy = facts(Resource::Energy, &snapshot, &host);
        assert_eq!(find(&energy, "Chip temperature").detail, None);
    }

    #[test]
    fn explains_missing_gpu_data() {
        let mut snapshot = fixtures::snapshot(0);
        snapshot.gpu = None;
        let facts = facts(Resource::Gpu, &snapshot, &fixtures::host());
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].value, format::UNAVAILABLE);
    }
}
