//! Synthetic snapshots for tests and screenshots.
//!
//! The data is deterministic and contains no information about a real Mac.

use std::{
    f32::consts::TAU,
    net::Ipv4Addr,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use eagle_eye_metrics::{
    Battery, CoreCluster, CoreGroup, CpuLoad, CpuSample, DiskSample, Drive, GpuSample, HostInfo,
    Interface, InterfaceInfo, InterfaceKind, MemoryPressure, MemorySample, NetworkSample,
    PowerSample, ProcessId, ProcessIdentity, ProcessSample, ProcessState, ProcessTraffic,
    ProcessUsage, Snapshot, SystemConfiguration, ThermalPressure, Volume,
};

use crate::information::{Display, Graphics, Locale, Readings, Software};

const GIB: u64 = 1 << 30;
const MIB: u64 = 1 << 20;
const KIB: u64 = 1 << 10;
const PERFORMANCE_CORES: usize = 6;
const EFFICIENCY_CORES: usize = 4;

/// An arbitrary fixed start time: 2026-01-01 00:00:00 UTC.
const START: Duration = Duration::from_secs(1_767_225_600);

/// Name, process ID, parent, CPU %, memory in MiB, GPU share, and watts.
type ProcessTemplate = (&'static str, i32, i32, f32, u64, f32, f32);

const PROCESSES: &[ProcessTemplate] = &[
    ("Safari", 501, 1, 6.2, 612, 0.02, 0.21),
    ("Safari Web Content", 502, 501, 31.8, 1_480, 0.06, 1.12),
    ("Safari Web Content", 503, 501, 4.1, 734, 0.0, 0.14),
    ("Safari Graphics", 504, 501, 8.9, 318, 0.09, 0.30),
    ("swift-build", 620, 1, 22.4, 3_912, 0.01, 0.83),
    ("clang", 641, 620, 97.6, 284, 0.0, 3.41),
    ("clang", 642, 620, 94.2, 301, 0.0, 3.28),
    ("clang", 643, 620, 61.0, 176, 0.0, 2.05),
    ("Photos", 710, 1, 44.7, 5_324, 0.22, 1.74),
    ("Mail", 801, 1, 0.8, 402, 0.0, 0.02),
    ("Music", 812, 1, 2.6, 288, 0.0, 0.07),
    ("Notes", 823, 1, 0.2, 164, 0.0, 0.01),
    ("Finder", 402, 1, 0.6, 210, 0.0, 0.02),
    ("Dock", 403, 1, 0.3, 96, 0.0, 0.01),
    ("Terminal", 830, 1, 1.4, 142, 0.0, 0.05),
    ("zsh", 831, 830, 0.0, 6, 0.0, 0.0),
    ("cargo", 840, 831, 3.2, 88, 0.0, 0.11),
    ("rustc", 841, 840, 88.1, 902, 0.0, 3.02),
    ("rustc", 842, 840, 71.5, 640, 0.0, 2.44),
    ("Maps", 851, 1, 1.1, 520, 0.0, 0.03),
    ("photoanalysisd", 852, 1, 12.3, 690, 0.01, 0.22),
    ("mds_stores", 310, 1, 7.7, 238, 0.0, 0.13),
    ("Calendar", 861, 1, 0.1, 118, 0.0, 0.0),
    ("Preview", 872, 1, 0.0, 204, 0.0, 0.0),
    ("Slack", 880, 1, 3.9, 486, 0.0, 0.12),
    ("Slack Helper", 881, 880, 5.5, 712, 0.01, 0.16),
    ("Slack Helper", 882, 880, 0.9, 190, 0.0, 0.03),
    ("node", 890, 831, 15.6, 422, 0.0, 0.51),
    ("postgres", 895, 1, 2.2, 160, 0.0, 0.06),
    ("iconservicesagent", 420, 1, 0.0, 44, 0.0, 0.0),
    ("sharingd", 421, 1, 0.1, 38, 0.0, 0.0),
    ("cfprefsd", 422, 1, 0.0, 12, 0.0, 0.0),
    ("Spotlight", 423, 1, 0.4, 132, 0.0, 0.01),
    ("Control Center", 424, 1, 0.7, 104, 0.0, 0.02),
    ("NotificationCenter", 425, 1, 0.0, 84, 0.0, 0.0),
    ("AirPlayUIAgent", 426, 1, 0.0, 28, 0.0, 0.0),
];

/// The process that uses the Neural Engine, and its memory there in MiB.
const NEURAL_ENGINE_USER: (&str, u64) = ("photoanalysisd", 148);

/// System processes, whose resource use macOS hides from other users.
const SYSTEM_PROCESSES: &[(&str, i32, f32)] = &[
    ("launchd", 1, 0.0),
    ("WindowServer", 388, 0.11),
    ("logd", 98, 0.0),
    ("fseventsd", 101, 0.0),
    ("opendirectoryd", 112, 0.0),
    ("powerd", 115, 0.0),
    ("mDNSResponder", 290, 0.0),
    ("coreaudiod", 301, 0.0),
    ("trustd", 305, 0.0),
    ("airportd", 330, 0.0),
];

/// Background services of macOS. A real Mac runs hundreds of processes, and most
/// of them do nothing.
const SERVICES: &[&str] = &[
    "accountsd",
    "bluetoothuserd",
    "callservicesd",
    "cloudd",
    "contactsd",
    "distnoted",
    "fileproviderd",
    "imagent",
    "lsd",
    "mediaanalysisd",
    "nsurlsessiond",
    "pboard",
    "rapportd",
    "secd",
    "suggestd",
    "usernoted",
];
/// The process ID of the first background service.
const FIRST_SERVICE: i32 = 2_000;

/// Process ID and the shares of the received and the sent data.
const TRAFFIC_SHARES: &[(i32, f64, f64)] = &[
    (502, 0.61, 0.08),
    (710, 0.19, 0.57),
    (890, 0.08, 0.21),
    (881, 0.05, 0.07),
    (801, 0.03, 0.02),
];

/// Returns facts about an imaginary Mac.
pub fn host() -> HostInfo {
    HostInfo {
        chip: "Apple M2 Pro".to_owned(),
        model: "Mac14,9".to_owned(),
        os_version: "26.7".to_owned(),
        memory: 32 * GIB,
        clusters: vec![
            CoreCluster {
                name: "Performance".to_owned(),
                cores: 0..PERFORMANCE_CORES,
            },
            CoreCluster {
                name: "Efficiency".to_owned(),
                cores: PERFORMANCE_CORES..PERFORMANCE_CORES + EFFICIENCY_CORES,
            },
        ],
        gpu_cores: Some(16),
        started_at: Some(UNIX_EPOCH + START - Duration::from_secs(293_000)),
    }
}

/// Returns the facts about the imaginary Mac for the System Information window.
pub fn readings() -> Readings {
    Readings {
        taken_at: UNIX_EPOCH + START,
        configuration: SystemConfiguration {
            host: host(),
            model_name: Some("MacBook Pro (14-inch, 2023)".to_owned()),
            memory_type: Some("LPDDR5".to_owned()),
            core_groups: vec![
                CoreGroup {
                    name: "Performance".to_owned(),
                    cores: PERFORMANCE_CORES,
                    l1_instruction_cache: Some(192 * KIB),
                    l1_data_cache: Some(128 * KIB),
                    l2_cache: Some(16 * MIB),
                    l2_cache_count: Some(2),
                },
                CoreGroup {
                    name: "Efficiency".to_owned(),
                    cores: EFFICIENCY_CORES,
                    l1_instruction_cache: Some(128 * KIB),
                    l1_data_cache: Some(64 * KIB),
                    l2_cache: Some(4 * MIB),
                    l2_cache_count: Some(1),
                },
            ],
            neural_engine_cores: Some(16),
            drives: vec![
                drive("APPLE SSD AP0512Z", "Apple Fabric", true, Some(500)),
                drive("Card Reader", "Secure Digital", true, None),
                drive("Portable SSD", "USB", false, Some(2_000)),
            ],
            volumes: volumes(),
            interfaces: vec![
                interface_info("en1", "Thunderbolt 1", InterfaceKind::Ethernet, false),
                interface_info("en2", "Thunderbolt 2", InterfaceKind::Ethernet, false),
                interface_info("en3", "Thunderbolt 3", InterfaceKind::Ethernet, false),
                interface_info("en0", "Wi-Fi", InterfaceKind::WiFi, true),
                interface_info("en7", "USB Ethernet", InterfaceKind::Ethernet, true),
                interface_info(
                    "bridge0",
                    "Thunderbolt Bridge",
                    InterfaceKind::Bridge,
                    false,
                ),
            ],
            battery: Some(battery()),
            kernel_version: Some("25.6.0".to_owned()),
            page_size: Some(16 * KIB),
        },
        displays: vec![
            Display {
                name: "Built-in Retina Display".to_owned(),
                is_built_in: true,
                resolution: Some((1_512, 982)),
                refresh_rate: Some(120.0),
                native_resolution: Some((3_024, 1_964)),
                diagonal: Some(14.1),
            },
            Display {
                name: "Studio Display".to_owned(),
                is_built_in: false,
                resolution: Some((2_560, 1_440)),
                refresh_rate: Some(60.0),
                native_resolution: Some((5_120, 2_880)),
                diagonal: Some(27.0),
            },
        ],
        graphics: Graphics {
            metal_version: Some(4),
            family: Some(8),
        },
        software: Software {
            version: "Version 26.7 (Build 25G77)".to_owned(),
            is_low_power_mode_on: false,
            has_rosetta: true,
        },
        locale: Locale {
            language: Some("English (United States)".to_owned()),
            region: Some("United States".to_owned()),
            time_zone: Some("America/Los_Angeles".to_owned()),
        },
    }
}

/// Returns the sample that the imaginary Mac takes `seconds` after the start.
pub fn snapshot(seconds: u64) -> Snapshot {
    let time = seconds as f32;
    let user = 0.10 + 0.34 * activity(time, 71.0) + 0.05 * noise(seconds, 1);
    let system = 0.04 + 0.09 * activity(time, 53.0) + 0.02 * noise(seconds, 2);
    let gpu = 0.05 + 0.42 * activity(time, 97.0) + 0.04 * noise(seconds, 3);
    let receive = 9.0e6 * f64::from(activity(time, 37.0)) + 4.0e4 * f64::from(noise(seconds, 4));
    let send = 2.4e6 * f64::from(activity(time, 59.0)) + 2.0e4 * f64::from(noise(seconds, 5));
    let read = 1.1e8 * f64::from(activity(time, 47.0)) + 9.0e5 * f64::from(noise(seconds, 6));
    let write = 6.5e7 * f64::from(activity(time, 83.0)) + 7.0e5 * f64::from(noise(seconds, 7));
    let load = user + system;

    Snapshot {
        taken_at: UNIX_EPOCH + START + Duration::from_secs(seconds),
        cpu: CpuSample {
            total: CpuLoad { user, system },
            cores: (0..PERFORMANCE_CORES + EFFICIENCY_CORES)
                .map(|core| core_load(core, load, time, seconds))
                .collect(),
            load_average: [4.21, 3.87, 3.12],
        },
        memory: MemorySample {
            total: 32 * GIB,
            app: 12 * GIB + (2.2 * activity(time, 210.0) * GIB as f32) as u64,
            wired: 3 * GIB + 410 * MIB,
            compressed: 2 * GIB + (0.8 * activity(time, 160.0) * GIB as f32) as u64,
            cached: 7 * GIB + 200 * MIB,
            swap_used: 740 * MIB,
            swap_total: 2 * GIB,
            pressure: Some(MemoryPressure::Normal),
        },
        gpu: Some(GpuSample {
            device: gpu,
            renderer: gpu * 0.94,
            tiler: gpu * 0.52,
            memory_used: GIB + 310 * MIB,
            memory_allocated: 3 * GIB,
        }),
        network: NetworkSample {
            receive_rate: receive,
            send_rate: send,
            received_total: 39 * GIB,
            sent_total: 12 * GIB,
            interfaces: vec![
                interface("en0", Some("Wi-Fi"), 38, receive * 0.96, send * 0.97),
                interface("en7", Some("USB Ethernet"), 1, receive * 0.04, send * 0.03),
                interface("utun4", None, 0, receive * 0.02, send * 0.01),
            ],
        },
        disk: DiskSample {
            read_rate: read,
            write_rate: write,
            read_total: 5_127 * GIB,
            written_total: 1_736 * GIB,
            read_operations: read / 17_000.0,
            write_operations: write / 9_000.0,
            volumes: volumes(),
        },
        power: PowerSample {
            cpu: Some(1.2 + 24.0 * load),
            gpu: Some(0.3 + 11.0 * gpu),
            neural_engine: Some(1.8 * activity(time, 131.0)),
            memory: Some(0.8 + 2.0 * load),
            system: Some(9.5 + 27.0 * load + 11.0 * gpu),
            chip_celsius: Some(46.0 + 30.0 * load),
            thermal_pressure: Some(ThermalPressure::Nominal),
            battery: Some(battery()),
        },
        processes: processes(load, gpu, receive, send, seconds),
    }
}

/// Returns the sample of [`snapshot`] with `count` more background services.
pub fn busy_snapshot(seconds: u64, count: usize) -> Snapshot {
    let mut snapshot = snapshot(seconds);
    let services = (FIRST_SERVICE..).zip(SERVICES.iter().cycle()).take(count);
    snapshot.processes.extend(services.map(|(pid, name)| {
        let is_active = noise(seconds / 5, pid as u64) > 0.9;
        let mut service = process(pid, 1, name, Some(if is_active { 0.1 } else { 0.0 }));
        let identity = Arc::make_mut(&mut service.identity);
        identity.path = Some(format!("/usr/libexec/{name}"));
        identity.user = "alex".into();
        if let Some(usage) = &mut service.usage {
            usage.memory = (4 + pid as u64 * 7 % 60) * MIB;
        }
        service
    }));
    snapshot
}

/// Returns a process with a fixed start time. `cpu_percent` is `None` for a
/// process whose use macOS hides.
pub fn process(pid: i32, parent_pid: i32, name: &str, cpu_percent: Option<f32>) -> ProcessSample {
    let started_at = started_at();
    ProcessSample {
        identity: Arc::new(ProcessIdentity {
            id: ProcessId::new(pid, started_at),
            name: name.to_owned(),
            path: Some(format!("/Applications/{name}.app/Contents/MacOS/{name}")),
            user: if cpu_percent.is_some() {
                "user"
            } else {
                "root (user 0)"
            }
            .into(),
        }),
        parent_pid,
        state: ProcessState::Active,
        gpu: 0.0,
        network: cpu_percent.map(|_| ProcessTraffic::default()),
        usage: cpu_percent.map(|cpu_percent| ProcessUsage {
            cpu_percent,
            ..ProcessUsage::default()
        }),
    }
}

fn started_at() -> SystemTime {
    UNIX_EPOCH + START - Duration::from_secs(5_400)
}

fn processes(load: f32, gpu: f32, receive: f64, send: f64, seconds: u64) -> Vec<ProcessSample> {
    let started_at = started_at();
    let traffic = |pid: i32| {
        let shares = TRAFFIC_SHARES.iter().find(|shares| shares.0 == pid);
        let (_, receive_share, send_share) = shares.copied().unwrap_or_default();
        Some(ProcessTraffic {
            receive_rate: receive * receive_share,
            send_rate: send * send_share,
        })
    };
    let own = PROCESSES.iter().enumerate().map(
        |(index, &(name, pid, parent_pid, cpu, memory, gpu_share, watts))| {
            let variation = (0.55 + load) * (0.85 + 0.3 * noise(seconds, 20 + index as u64));
            ProcessSample {
                identity: Arc::new(ProcessIdentity {
                    id: ProcessId::new(pid, started_at),
                    name: name.to_owned(),
                    path: Some(executable_path(name)),
                    user: "alex".into(),
                }),
                parent_pid,
                state: ProcessState::Active,
                gpu: gpu_share * (0.6 + gpu),
                network: traffic(pid),
                usage: Some(ProcessUsage {
                    cpu_percent: cpu * variation,
                    memory: memory * MIB,
                    neural_engine_memory: if name == NEURAL_ENGINE_USER.0 {
                        NEURAL_ENGINE_USER.1 * MIB
                    } else {
                        0
                    },
                    disk_read_rate: f64::from(cpu * variation) * 21_000.0,
                    disk_write_rate: f64::from(cpu * variation) * 34_000.0,
                    watts: watts * variation,
                }),
            }
        },
    );
    let system = SYSTEM_PROCESSES
        .iter()
        .map(|&(name, pid, gpu_share)| ProcessSample {
            identity: Arc::new(ProcessIdentity {
                id: ProcessId::new(pid, started_at),
                name: name.to_owned(),
                path: Some(format!("/usr/libexec/{name}")),
                user: "root".into(),
            }),
            parent_pid: i32::from(pid != 1),
            state: ProcessState::Active,
            gpu: gpu_share * (0.6 + gpu),
            network: None,
            usage: None,
        });
    own.chain(system).collect()
}

/// Returns the path that macOS uses for the executable. The process table then
/// shows the icons of the apps that exist on this Mac.
fn executable_path(name: &str) -> String {
    let app = match name {
        "Safari" => "/System/Cryptexes/App/System/Applications/Safari.app",
        "Slack" | "Slack Helper" => "/Applications/Slack.app",
        "Terminal" => "/System/Applications/Utilities/Terminal.app",
        "Control Center" => "/System/Library/CoreServices/ControlCenter.app",
        "AirPlayUIAgent" | "Dock" | "Finder" | "NotificationCenter" | "Spotlight" => {
            return format!("/System/Library/CoreServices/{name}.app/Contents/MacOS/{name}");
        }
        "Safari Graphics" | "Safari Web Content" => {
            return format!("/System/Library/Frameworks/WebKit.framework/{name}");
        }
        _ if name.starts_with(char::is_uppercase) => {
            return format!("/System/Applications/{name}.app/Contents/MacOS/{name}");
        }
        _ => return format!("/usr/bin/{name}"),
    };
    format!("{app}/Contents/MacOS/{name}")
}

fn core_load(core: usize, load: f32, time: f32, seconds: u64) -> CpuLoad {
    let is_efficiency = core >= PERFORMANCE_CORES;
    let base = if is_efficiency {
        load * 1.35
    } else {
        load * 1.7 * activity(time + 17.0 * core as f32, 61.0 + core as f32)
    };
    let busy = (base + 0.18 * noise(seconds, 40 + core as u64)).clamp(0.0, 1.0);
    CpuLoad {
        user: busy * 0.7,
        system: busy * 0.3,
    }
}

fn interface(
    name: &str,
    display_name: Option<&str>,
    received_gib: u64,
    receive_rate: f64,
    send_rate: f64,
) -> Interface {
    Interface {
        name: name.into(),
        display_name: display_name.map(Into::into),
        address: Some(Ipv4Addr::new(192, 0, 2, 10 + name.len() as u8)),
        receive_rate,
        send_rate,
        received_total: received_gib * GIB + 200 * MIB,
        sent_total: received_gib * GIB / 3 + 90 * MIB,
    }
}

fn interface_info(
    name: &str,
    display_name: &str,
    kind: InterfaceKind,
    is_active: bool,
) -> InterfaceInfo {
    InterfaceInfo {
        name: name.into(),
        display_name: display_name.into(),
        kind,
        is_active: Some(is_active),
    }
}

fn battery() -> Battery {
    Battery {
        charge: 0.77,
        is_charging: false,
        is_plugged_in: false,
        time_remaining: Some(Duration::from_secs(4 * 3_600 + 12 * 60)),
        health: Some(0.91),
        full_capacity_mah: Some(5_528),
        design_capacity_mah: Some(6_075),
        cycle_count: Some(128),
        adapter_watts: None,
    }
}

fn drive(name: &str, connection: &str, is_internal: bool, capacity_gb: Option<u64>) -> Drive {
    Drive {
        name: Some(name.to_owned()),
        medium: Some("Solid State".to_owned()),
        connection: Some(connection.to_owned()),
        is_internal: Some(is_internal),
        is_removable: Some(false),
        capacity: capacity_gb.map(|capacity| capacity * 1_000_000_000),
    }
}

fn volumes() -> Vec<Volume> {
    vec![
        volume("Macintosh HD", "/", 494, 186),
        volume("Archive", "/Volumes/Archive", 2_000, 742),
    ]
}

fn volume(name: &str, mount_point: &str, total_gb: u64, available_gb: u64) -> Volume {
    Volume {
        name: name.into(),
        mount_point: mount_point.into(),
        file_system: "APFS".into(),
        total: total_gb * 1_000_000_000,
        available: available_gb * 1_000_000_000,
        is_read_only: false,
    }
}

/// Returns a smooth load curve between 0 and 1 with occasional peaks.
fn activity(time: f32, period: f32) -> f32 {
    let wave = 0.5 + 0.5 * (time * TAU / period).sin();
    let slow = 0.5 + 0.5 * (time * TAU / (period * 3.7) + 1.0).sin();
    (wave * wave * 0.55 + slow * 0.45).clamp(0.0, 1.0)
}

/// Returns repeatable noise between 0 and 1.
fn noise(seconds: u64, channel: u64) -> f32 {
    // SplitMix64.
    let mut value = seconds
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .wrapping_add(channel.wrapping_mul(0xbf58_476d_1ce4_e5b9));
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (value >> 48) as f32 / 65_535.0
}
