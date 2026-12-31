//! The recorded history as comma-separated values.

use std::{
    borrow::Cow,
    sync::Arc,
    time::{Duration, SystemTime},
};

use eagle_eye_metrics::{
    Battery, GpuSample, Interface, MemoryPressure, PowerSample, ProcessId, ProcessSample,
    ProcessTraffic, ProcessUsage, Snapshot, ThermalPressure,
};
use jiff::{Timestamp, tz::TimeZone};

/// The time of a sample in the format of ISO 8601, with the offset from UTC.
const TIME_FORMAT: &str = "%Y-%m-%dT%H:%M:%S%.3f%:z";

/// The time in a file name. A colon has a special meaning in the Finder.
const FILE_TIME_FORMAT: &str = "%Y-%m-%d %H%M";

/// What an exported file describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    /// The whole Mac.
    System,
    Process(ProcessId),
}

impl Subject {
    /// Returns the name that the save dialog suggests. The name contains the
    /// time of the newest sample.
    pub fn file_name(self, snapshots: &[Arc<Snapshot>], time_zone: &TimeZone) -> String {
        let mut parts = vec!["Eagle Eye".to_owned()];
        if let Self::Process(id) = self {
            let process = snapshots.iter().rev().find_map(|sample| find(id, sample));
            let name = process.map_or("process", |process| &process.identity.name);
            parts.push(name.replace(['/', ':'], "-"));
            parts.push(id.pid().to_string());
        }
        let newest = snapshots.last();
        parts.extend(newest.and_then(|sample| local(sample.taken_at, FILE_TIME_FORMAT, time_zone)));
        format!("{}.csv", parts.join(" "))
    }

    /// Returns a table with one line for each sample, oldest first. A missing
    /// reading is an empty field.
    pub fn csv(self, snapshots: &[Arc<Snapshot>], time_zone: &TimeZone) -> String {
        let columns = match self {
            Self::System => system_columns(snapshots),
            Self::Process(id) => process_columns(id),
        };
        let mut csv = String::from("time");
        for column in &columns {
            csv.push(',');
            csv.push_str(&escape(&column.name));
        }
        csv.push('\n');
        for sample in snapshots {
            csv.push_str(&local(sample.taken_at, TIME_FORMAT, time_zone).unwrap_or_default());
            for column in &columns {
                csv.push(',');
                csv.push_str(&(column.read)(sample).unwrap_or_default());
            }
            csv.push('\n');
        }
        csv
    }
}

/// Returns the text of a field, or `None` if the sample lacks the reading. The
/// text never needs quotes.
type Read = Box<dyn Fn(&Snapshot) -> Option<String>>;

/// A column of the table.
struct Column {
    /// The name with the unit.
    name: String,
    read: Read,
}

impl Column {
    fn new(name: impl Into<String>, read: impl Fn(&Snapshot) -> Option<String> + 'static) -> Self {
        Self {
            name: name.into(),
            read: Box::new(read),
        }
    }
}

/// Returns the columns for the values of the panels.
fn system_columns(snapshots: &[Arc<Snapshot>]) -> Vec<Column> {
    let mut columns = cpu_columns(snapshots);
    columns.extend(gpu_columns());
    columns.extend(memory_columns());
    columns.extend(network_columns(snapshots));
    columns.extend(disk_columns(snapshots));
    columns.extend(energy_columns());
    columns
}

fn cpu_columns(snapshots: &[Arc<Snapshot>]) -> Vec<Column> {
    let cores = snapshots.iter().map(|sample| sample.cpu.cores.len()).max();
    let cores = (0..cores.unwrap_or(0)).map(|core| {
        Column::new(format!("cpu_core_{}_percent", core + 1), move |sample| {
            Some(percent(sample.cpu.cores.get(core)?.busy()))
        })
    });
    let load_averages = [1, 5, 15].into_iter().enumerate().map(|(index, minutes)| {
        Column::new(format!("load_average_{minutes}_min"), move |sample| {
            Some(format!("{:.2}", sample.cpu.load_average[index]))
        })
    });
    [
        Column::new("cpu_percent", |sample| {
            Some(percent(sample.cpu.total.busy()))
        }),
        Column::new("cpu_user_percent", |sample| {
            Some(percent(sample.cpu.total.user))
        }),
        Column::new("cpu_system_percent", |sample| {
            Some(percent(sample.cpu.total.system))
        }),
    ]
    .into_iter()
    .chain(cores)
    .chain(load_averages)
    .collect()
}

fn gpu_columns() -> impl IntoIterator<Item = Column> {
    let gpu =
        |name, read: fn(GpuSample) -> String| Column::new(name, move |sample| sample.gpu.map(read));
    [
        gpu("gpu_percent", |gpu| percent(gpu.device)),
        gpu("gpu_renderer_percent", |gpu| percent(gpu.renderer)),
        gpu("gpu_tiler_percent", |gpu| percent(gpu.tiler)),
        gpu("gpu_memory_used_bytes", |gpu| gpu.memory_used.to_string()),
        gpu("gpu_memory_allocated_bytes", |gpu| {
            gpu.memory_allocated.to_string()
        }),
    ]
}

fn memory_columns() -> impl IntoIterator<Item = Column> {
    let bytes = |name, read: fn(&Snapshot) -> u64| {
        Column::new(name, move |sample| Some(read(sample).to_string()))
    };
    [
        Column::new("memory_used_percent", |sample| {
            Some(percent(sample.memory.used_fraction()))
        }),
        bytes("memory_used_bytes", |sample| sample.memory.used()),
        bytes("memory_total_bytes", |sample| sample.memory.total),
        bytes("memory_app_bytes", |sample| sample.memory.app),
        bytes("memory_wired_bytes", |sample| sample.memory.wired),
        bytes("memory_compressed_bytes", |sample| sample.memory.compressed),
        bytes("memory_cached_bytes", |sample| sample.memory.cached),
        bytes("swap_used_bytes", |sample| sample.memory.swap_used),
        bytes("swap_allocated_bytes", |sample| sample.memory.swap_total),
        Column::new("memory_pressure", |sample| {
            let pressure = match sample.memory.pressure? {
                MemoryPressure::Normal => "normal",
                MemoryPressure::Warning => "high",
                MemoryPressure::Critical => "critical",
            };
            Some(pressure.to_owned())
        }),
    ]
}

fn network_columns(snapshots: &[Arc<Snapshot>]) -> Vec<Column> {
    let interfaces = distinct(snapshots, |sample| {
        sample
            .network
            .interfaces
            .iter()
            .map(|interface| &interface.name)
    });
    let interfaces = interfaces.into_iter().flat_map(|name| {
        [
            (
                "receive",
                (|interface| interface.receive_rate) as fn(&Interface) -> f64,
            ),
            ("send", |interface| interface.send_rate),
        ]
        .map(|(direction, read)| {
            let label = format!("interface_{name}_{direction}_bytes_per_second");
            let name = name.clone();
            Column::new(label, move |sample| {
                let mut interfaces = sample.network.interfaces.iter();
                let interface = interfaces.find(|interface| interface.name == name)?;
                Some(whole(read(interface)))
            })
        })
    });
    [
        Column::new("network_receive_bytes_per_second", |sample| {
            Some(whole(sample.network.receive_rate))
        }),
        Column::new("network_send_bytes_per_second", |sample| {
            Some(whole(sample.network.send_rate))
        }),
        Column::new("network_received_since_startup_bytes", |sample| {
            Some(sample.network.received_total.to_string())
        }),
        Column::new("network_sent_since_startup_bytes", |sample| {
            Some(sample.network.sent_total.to_string())
        }),
    ]
    .into_iter()
    .chain(interfaces)
    .collect()
}

fn disk_columns(snapshots: &[Arc<Snapshot>]) -> Vec<Column> {
    // Two volumes can have the same name, but not the same mount point.
    let volumes = distinct(snapshots, |sample| {
        sample.disk.volumes.iter().map(|volume| &volume.mount_point)
    });
    let volumes = volumes.into_iter().map(|mount_point| {
        Column::new(
            format!("volume_{mount_point}_available_bytes"),
            move |sample| {
                let mut volumes = sample.disk.volumes.iter();
                let volume = volumes.find(|volume| volume.mount_point == mount_point)?;
                Some(volume.available.to_string())
            },
        )
    });
    [
        Column::new("disk_read_bytes_per_second", |sample| {
            Some(whole(sample.disk.read_rate))
        }),
        Column::new("disk_write_bytes_per_second", |sample| {
            Some(whole(sample.disk.write_rate))
        }),
        Column::new("disk_operations_per_second", |sample| {
            Some(whole(
                sample.disk.read_operations + sample.disk.write_operations,
            ))
        }),
        Column::new("disk_read_since_startup_bytes", |sample| {
            Some(sample.disk.read_total.to_string())
        }),
        Column::new("disk_written_since_startup_bytes", |sample| {
            Some(sample.disk.written_total.to_string())
        }),
    ]
    .into_iter()
    .chain(volumes)
    .collect()
}

fn energy_columns() -> impl IntoIterator<Item = Column> {
    let power = |name, read: fn(&PowerSample) -> Option<f32>| {
        Column::new(name, move |sample| read(&sample.power).map(watts))
    };
    let battery = |name, read: fn(Battery) -> Option<String>| {
        Column::new(name, move |sample| sample.power.battery.and_then(read))
    };
    [
        power("power_chip_watts", PowerSample::chip),
        power("power_cpu_watts", |power| power.cpu),
        power("power_gpu_watts", |power| power.gpu),
        power("power_neural_engine_watts", |power| power.neural_engine),
        power("power_whole_mac_watts", |power| power.system),
        Column::new("chip_temperature_celsius", |sample| {
            Some(format!("{:.2}", sample.power.chip_celsius?))
        }),
        Column::new("thermal_pressure", |sample| {
            let pressure = match sample.power.thermal_pressure? {
                ThermalPressure::Nominal => "nominal",
                ThermalPressure::Moderate => "moderate",
                ThermalPressure::Heavy => "heavy",
                ThermalPressure::Critical => "critical",
            };
            Some(pressure.to_owned())
        }),
        battery("battery_charge_percent", |battery| {
            Some(percent(battery.charge))
        }),
        battery("battery_is_charging", |battery| {
            Some(battery.is_charging.to_string())
        }),
        battery("battery_is_plugged_in", |battery| {
            Some(battery.is_plugged_in.to_string())
        }),
        battery("battery_time_remaining_seconds", |battery| {
            battery
                .time_remaining
                .as_ref()
                .map(Duration::as_secs)
                .map(|time| time.to_string())
        }),
        battery("battery_health_percent", |battery| {
            battery.health.map(percent)
        }),
        battery("battery_charge_cycles", |battery| {
            battery.cycle_count.map(|cycles| cycles.to_string())
        }),
    ]
}

fn process_columns(id: ProcessId) -> Vec<Column> {
    let usage = |name, read: fn(ProcessUsage) -> String| {
        Column::new(name, move |sample| find(id, sample)?.usage.map(read))
    };
    let network = |name, read: fn(ProcessTraffic) -> f64| {
        Column::new(name, move |sample| {
            find(id, sample)?.network.map(read).map(whole)
        })
    };
    vec![
        usage("cpu_percent_of_one_core", |usage| {
            format!("{:.2}", usage.cpu_percent)
        }),
        usage("memory_bytes", |usage| usage.memory.to_string()),
        usage("neural_engine_memory_bytes", |usage| {
            usage.neural_engine_memory.to_string()
        }),
        Column::new("gpu_percent", move |sample| {
            Some(percent(find(id, sample)?.gpu))
        }),
        network("network_receive_bytes_per_second", |traffic| {
            traffic.receive_rate
        }),
        network("network_send_bytes_per_second", |traffic| traffic.send_rate),
        usage("disk_read_bytes_per_second", |usage| {
            whole(usage.disk_read_rate)
        }),
        usage("disk_write_bytes_per_second", |usage| {
            whole(usage.disk_write_rate)
        }),
        usage("power_watts", |usage| watts(usage.watts)),
    ]
}

fn find(id: ProcessId, sample: &Snapshot) -> Option<&ProcessSample> {
    let mut processes = sample.processes.iter();
    processes.find(|process| process.identity.id == id)
}

/// Returns each name of the samples once. The samples can have different names,
/// because a volume or an interface can appear and disappear.
fn distinct<'a, Names: Iterator<Item = &'a Arc<str>>>(
    snapshots: &'a [Arc<Snapshot>],
    names: impl Fn(&'a Snapshot) -> Names,
) -> Vec<Arc<str>> {
    let mut found = Vec::new();
    for name in snapshots.iter().flat_map(|sample| names(sample)) {
        if !found.contains(name) {
            found.push(name.clone());
        }
    }
    found
}

/// Encloses a text with a special character in quotes.
fn escape(text: &str) -> Cow<'_, str> {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\"")).into()
    } else {
        text.into()
    }
}

/// Converts a share between 0 and 1.
fn percent(share: f32) -> String {
    format!("{:.2}", share * 100.0)
}

fn watts(watts: f32) -> String {
    format!("{watts:.3}")
}

fn whole(value: f64) -> String {
    format!("{value:.0}")
}

fn local(time: SystemTime, format: &str, time_zone: &TimeZone) -> Option<String> {
    let timestamp = Timestamp::try_from(time).ok()?;
    let time = timestamp.to_zoned_datetime(time_zone.clone());
    Some(time.strftime(format).to_string())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use jiff::tz;

    use super::*;
    use crate::fixtures;

    fn recording(snapshots: impl IntoIterator<Item = Snapshot>) -> Vec<Arc<Snapshot>> {
        snapshots.into_iter().map(Arc::new).collect()
    }

    /// Splits a table without quotes into its header and its lines.
    fn parse(csv: &str) -> (Vec<&str>, Vec<Vec<&str>>) {
        let mut lines = csv.lines().map(|line| line.split(',').collect::<Vec<_>>());
        (lines.next().unwrap_or_default(), lines.collect())
    }

    /// Returns the values of one column, oldest first.
    fn column<'a>(csv: &'a str, name: &str) -> Vec<&'a str> {
        let (header, lines) = parse(csv);
        let index = header.iter().position(|&column| column == name);
        let index = index.unwrap_or_else(|| panic!("no column with the name {name:?}"));
        lines.iter().map(|line| line[index]).collect()
    }

    fn id_of(pid: i32) -> ProcessId {
        let processes = fixtures::snapshot(0).processes;
        let mut ids = processes.iter().map(|process| process.identity.id);
        ids.find(|id| id.pid() == pid).unwrap()
    }

    #[test]
    fn each_sample_has_one_line_with_the_same_columns() {
        let csv = Subject::System.csv(
            &recording((0..3).map(fixtures::snapshot)),
            &TimeZone::fixed(tz::offset(9)),
        );
        let (header, lines) = parse(&csv);
        assert_eq!(lines.len(), 3);
        assert!(lines.iter().all(|line| line.len() == header.len()));
        assert_eq!(header.iter().collect::<HashSet<_>>().len(), header.len());
        assert_eq!(
            column(&csv, "time"),
            [
                "2026-01-01T09:00:00.000+09:00",
                "2026-01-01T09:00:01.000+09:00",
                "2026-01-01T09:00:02.000+09:00",
            ]
        );
        assert!(csv.ends_with('\n'));
    }

    #[test]
    fn the_values_have_the_unit_of_their_column() {
        let mut snapshot = fixtures::snapshot(0);
        snapshot.cpu.total.user = 0.336;
        snapshot.cpu.total.system = 0.1;
        snapshot.cpu.cores[1].user = 0.5;
        snapshot.cpu.cores[1].system = 0.25;
        snapshot.memory.wired = 3 << 30;
        snapshot.network.receive_rate = 1_234.6;
        snapshot.disk.volumes[0].available = 7_000;
        snapshot.power.cpu = Some(6.4);
        snapshot.power.chip_celsius = Some(51.25);
        snapshot.power.battery.as_mut().unwrap().charge = 0.82;
        let csv = Subject::System.csv(&recording([snapshot]), &TimeZone::UTC);
        for (name, value) in [
            ("cpu_percent", "43.60"),
            ("cpu_user_percent", "33.60"),
            ("cpu_core_2_percent", "75.00"),
            ("memory_wired_bytes", "3221225472"),
            ("memory_pressure", "normal"),
            ("network_receive_bytes_per_second", "1235"),
            ("volume_/_available_bytes", "7000"),
            ("power_cpu_watts", "6.400"),
            ("chip_temperature_celsius", "51.25"),
            ("thermal_pressure", "nominal"),
            ("battery_charge_percent", "82.00"),
        ] {
            assert_eq!(column(&csv, name), [value], "{name}");
        }
    }

    #[test]
    fn a_missing_reading_is_empty() {
        let mut without_readings = fixtures::snapshot(1);
        without_readings.gpu = None;
        without_readings.power = Default::default();
        without_readings.memory.pressure = None;
        without_readings.disk.volumes.clear();
        without_readings.network.interfaces.clear();
        without_readings.cpu.cores.clear();
        // The columns must exist although only the second sample has a reading.
        let csv = Subject::System.csv(
            &recording([without_readings, fixtures::snapshot(2)]),
            &TimeZone::UTC,
        );
        for name in [
            "gpu_percent",
            "memory_pressure",
            "power_cpu_watts",
            "power_chip_watts",
            "chip_temperature_celsius",
            "battery_charge_percent",
            "volume_/_available_bytes",
            "interface_en0_receive_bytes_per_second",
            "cpu_core_10_percent",
        ] {
            let values = column(&csv, name);
            assert_eq!(values[0], "", "{name}");
            assert_ne!(values[1], "", "{name}");
        }
    }

    #[test]
    fn a_process_has_a_line_for_each_sample() {
        let mut without_process = fixtures::snapshot(1);
        without_process
            .processes
            .retain(|process| process.identity.id.pid() != 641);
        let snapshots = recording([fixtures::snapshot(0), without_process]);
        let csv = Subject::Process(id_of(641)).csv(&snapshots, &TimeZone::UTC);
        let (header, lines) = parse(&csv);
        assert_eq!(
            header,
            [
                "time",
                "cpu_percent_of_one_core",
                "memory_bytes",
                "neural_engine_memory_bytes",
                "gpu_percent",
                "network_receive_bytes_per_second",
                "network_send_bytes_per_second",
                "disk_read_bytes_per_second",
                "disk_write_bytes_per_second",
                "power_watts",
            ]
        );
        assert_eq!(column(&csv, "memory_bytes"), ["297795584", ""]);
        assert_eq!(lines[1][0], "2026-01-01T00:00:01.000+00:00");
        assert!(lines[1][1..].iter().all(|value| value.is_empty()));
    }

    #[test]
    fn a_hidden_reading_of_a_process_is_empty() {
        // The window server belongs to another user.
        let csv =
            Subject::Process(id_of(388)).csv(&recording([fixtures::snapshot(0)]), &TimeZone::UTC);
        assert_eq!(column(&csv, "cpu_percent_of_one_core"), [""]);
        assert_eq!(column(&csv, "network_send_bytes_per_second"), [""]);
        assert_ne!(column(&csv, "gpu_percent"), [""]);
    }

    #[test]
    fn a_name_cannot_break_a_line() {
        let mut snapshot = fixtures::snapshot(0);
        snapshot.disk.volumes[1].mount_point = "/Volumes/A, \"B\"".into();
        let csv = Subject::System.csv(&recording([snapshot]), &TimeZone::UTC);
        assert!(csv.contains(",\"volume_/Volumes/A, \"\"B\"\"_available_bytes\","));
        assert_eq!(csv.lines().count(), 2);
    }

    #[test]
    fn a_line_break_in_a_name_is_in_quotes() {
        for line_break in ["\n", "\r"] {
            let mut snapshot = fixtures::snapshot(0);
            snapshot.disk.volumes[1].mount_point = format!("/Volumes/A{line_break}B").into();
            let csv = Subject::System.csv(&recording([snapshot]), &TimeZone::UTC);
            let name = format!(",\"volume_/Volumes/A{line_break}B_available_bytes\",");
            assert!(csv.contains(&name), "{line_break:?}");
        }
    }

    #[test]
    fn the_file_name_describes_the_content() {
        let mut snapshot = fixtures::snapshot(0);
        snapshot.processes = vec![fixtures::process(7, 1, "a:b", None)];
        let id = snapshot.processes[0].identity.id;
        let snapshots = recording([snapshot, fixtures::snapshot(60)]);
        let name = |subject: Subject| subject.file_name(&snapshots, &TimeZone::UTC);
        assert_eq!(name(Subject::System), "Eagle Eye 2026-01-01 0001.csv");
        assert_eq!(
            name(Subject::Process(id)),
            "Eagle Eye a-b 7 2026-01-01 0001.csv"
        );
        // An ended process can be older than the history.
        assert_eq!(
            Subject::Process(id).file_name(&snapshots[1..], &TimeZone::UTC),
            "Eagle Eye process 7 2026-01-01 0001.csv"
        );
    }
}
