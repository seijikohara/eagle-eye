//! The facts about the Mac that the System Information window shows.
//!
//! The facts contain no serial numbers, network addresses, or account names,
//! so the user can add them to a problem report. The user can choose the names
//! of volumes and of some devices, so these names can contain any text.

mod displays;
mod graphics;
mod locale;
mod software;

use std::{collections::HashMap, fmt, time::SystemTime};

use eagle_eye_metrics::{
    Battery, CoreGroup, Drive, HostInfo, InterfaceInfo, InterfaceKind, SystemConfiguration, Volume,
};
use gpui_kit::{App, AppContext as _, Task};

pub use self::{displays::Display, graphics::Graphics, locale::Locale, software::Software};
use crate::format;

/// Eagle Eye runs only on this architecture.
const ARCHITECTURE: &str = "arm64";

/// The names of macOS by major version. No public API provides them.
const SYSTEM_NAMES: [(&str, &str); 5] = [
    ("13", "Ventura"),
    ("14", "Sonoma"),
    ("15", "Sequoia"),
    ("26", "Tahoe"),
    ("27", "Golden Gate"),
];

/// Everything that the window reads from macOS.
#[derive(Clone, Debug)]
pub struct Readings {
    pub taken_at: SystemTime,
    pub configuration: SystemConfiguration,
    pub displays: Vec<Display>,
    pub graphics: Graphics,
    pub software: Software,
    pub locale: Locale,
}

/// Reads the facts from macOS. Only the displays need the main thread.
pub fn read(cx: &App) -> Task<Readings> {
    let displays = displays::read();
    cx.background_spawn(async move {
        Readings {
            taken_at: SystemTime::now(),
            configuration: SystemConfiguration::read(),
            displays,
            graphics: graphics::read(),
            software: software::read(),
            locale: locale::read(),
        }
    })
}

/// The content of the window. Its text form is the text for the clipboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Information {
    /// The name of the model.
    pub title: String,
    /// The most important facts in one line.
    pub summary: String,
    /// The hardware on the left side, and the system on the right side.
    pub columns: [Vec<Section>; 2],
}

/// Facts about one topic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub title: &'static str,
    pub groups: Vec<Group>,
}

/// Facts about one device, or about the topic of the section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub name: Option<String>,
    pub facts: Vec<Fact>,
}

/// One labeled fact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    pub label: String,
    pub value: String,
    /// Further information in a smaller size.
    pub detail: Option<String>,
}

impl Information {
    pub fn new(readings: &Readings) -> Self {
        let configuration = &readings.configuration;
        let host = &configuration.host;
        let columns = [
            vec![
                Section::new("Mac", mac(configuration)),
                Section::new(
                    "Processor",
                    configuration.core_groups.iter().map(core_group),
                ),
                Section::new("Graphics", graphics(host, readings.graphics)),
                Section {
                    title: "Displays",
                    groups: readings.displays.iter().map(display).collect(),
                },
            ],
            vec![
                Section::new("macOS", system(readings)),
                Section {
                    title: "Storage",
                    groups: vec![
                        Group {
                            name: Some("Drives".to_owned()),
                            facts: configuration.drives.iter().filter_map(drive).collect(),
                        },
                        Group {
                            name: Some("Volumes".to_owned()),
                            facts: configuration.volumes.iter().map(volume).collect(),
                        },
                    ],
                },
                Section::new("Battery", configuration.battery.iter().flat_map(battery)),
                Section::new("Network", network(&configuration.interfaces)),
            ],
        ];
        Self {
            title: configuration
                .model_name
                .clone()
                .or_else(|| known(&host.model))
                .unwrap_or_else(|| "Mac".to_owned()),
            summary: join([
                known(&host.chip),
                memory(host).map(|memory| format!("{memory} memory")),
                known(&host.os_version)
                    .map(|version| format!("macOS {}", with_system_name(&version, &version))),
            ])
            .unwrap_or_default(),
            columns: columns.map(|mut sections| {
                for section in &mut sections {
                    section.groups.retain(|group| !group.facts.is_empty());
                }
                sections.retain(|section| !section.groups.is_empty());
                sections
            }),
        }
    }
}

impl fmt::Display for Information {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(formatter, "{}\n{}", self.title, self.summary)?;
        for section in self.columns.iter().flatten() {
            writeln!(formatter, "\n{}", section.title)?;
            for group in &section.groups {
                // The indentation shows where the group ends.
                let indentation = match &group.name {
                    Some(name) => {
                        writeln!(formatter, "{name}:")?;
                        "  "
                    }
                    None => "",
                };
                for fact in &group.facts {
                    writeln!(formatter, "{indentation}{fact}")?;
                }
            }
        }
        Ok(())
    }
}

impl Section {
    fn new(title: &'static str, facts: impl IntoIterator<Item = Fact>) -> Self {
        Self {
            title,
            groups: vec![Group {
                name: None,
                facts: facts.into_iter().collect(),
            }],
        }
    }
}

impl Fact {
    fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            detail: None,
        }
    }

    /// Adds the parts that exist.
    fn detail(mut self, parts: impl IntoIterator<Item = Option<String>>) -> Self {
        self.detail = join(parts);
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

/// Combines the parts that exist, or returns `None` if no part exists.
fn join(parts: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// Returns a text about the host if macOS provides it.
fn known(text: &str) -> Option<String> {
    (text != HostInfo::UNKNOWN).then(|| text.to_owned())
}

fn memory(host: &HostInfo) -> Option<String> {
    (host.memory > 0).then(|| format::memory_component(host.memory))
}

fn mac(configuration: &SystemConfiguration) -> impl Iterator<Item = Fact> {
    let host = &configuration.host;
    let memory = memory(host).map(|memory| match &configuration.memory_type {
        Some(kind) => format!("{memory} {kind}"),
        None => memory,
    });
    let neural_engine = configuration
        .neural_engine_cores
        .map(|cores| format!("{cores} cores"));
    [
        ("Model identifier", known(&host.model)),
        ("Chip", known(&host.chip)),
        ("Memory", memory),
        ("Neural Engine", neural_engine),
    ]
    .into_iter()
    .filter_map(|(label, value)| Some(Fact::new(label, value?)))
}

fn core_group(group: &CoreGroup) -> Fact {
    let size = format::memory_component;
    // The size of one cache misleads if the number of caches is unknown.
    let second_level = match (group.l2_cache, group.l2_cache_count) {
        (Some(cache), Some(1)) => Some(format!("{} L2 cache", size(cache))),
        (Some(cache), Some(count)) => Some(format!("{count} × {} L2 cache", size(cache))),
        _ => None,
    };
    // Each core has a cache for instructions and another one for data.
    let first_level = match (group.l1_instruction_cache, group.l1_data_cache) {
        (Some(instructions), Some(data)) => Some(format!(
            "{} + {} L1 cache per core",
            size(instructions),
            size(data)
        )),
        _ => None,
    };
    let cores = format!("{} cores", group.cores);
    let value = match second_level {
        Some(cache) => format!("{cores}, {cache}"),
        None => cores,
    };
    Fact::new(&group.name, value).detail([first_level])
}

fn graphics(host: &HostInfo, graphics: Graphics) -> impl Iterator<Item = Fact> {
    [
        host.gpu_cores
            .map(|cores| Fact::new("GPU", format!("{cores} cores"))),
        graphics
            .metal_version
            .map(|version| Fact::new("Metal", format!("Version {version}"))),
        graphics
            .family
            .map(|family| Fact::new("GPU family", format!("Apple {family}"))),
    ]
    .into_iter()
    .flatten()
}

fn display(display: &Display) -> Group {
    let dimensions = |(width, height)| format!("{width} × {height}");
    let size = match (display.diagonal, display.is_built_in) {
        (Some(inches), is_built_in) => {
            let place = if is_built_in { "built-in" } else { "external" };
            Fact::new("Size", format!("{inches:.1} inches")).detail([Some(place.to_owned())])
        }
        (None, true) => Fact::new("Type", "Built-in"),
        (None, false) => Fact::new("Type", "External"),
    };
    // This resolution is in points. System Settings also calls it "Looks like".
    let resolution = display.resolution.map(|resolution| {
        let resolution = dimensions(resolution);
        match display.refresh_rate {
            Some(rate) => format!("{resolution} at {}", format::hertz(rate)),
            None => resolution,
        }
    });
    Group {
        name: Some(display.name.clone()),
        facts: [
            resolution.map(|resolution| Fact::new("Looks like", resolution)),
            display.native_resolution.map(|native| {
                Fact::new(
                    "Native resolution",
                    format!("{} pixels", dimensions(native)),
                )
            }),
            Some(size),
        ]
        .into_iter()
        .flatten()
        .collect(),
    }
}

fn system(readings: &Readings) -> Vec<Fact> {
    let (configuration, software) = (&readings.configuration, &readings.software);
    let host = &configuration.host;
    // The label already says "Version". Another language can use another text.
    let version = software
        .version
        .strip_prefix("Version ")
        .unwrap_or(&software.version);
    let started = host.started_at;
    let uptime = started.and_then(|started| readings.taken_at.duration_since(started).ok());
    let state = |state, yes: &str, no: &str| if state { yes } else { no }.to_owned();
    let optional = |label, value: Option<String>| value.map(|value| Fact::new(label, value));
    [
        Some(Fact::new(
            "Version",
            with_system_name(&host.os_version, version),
        )),
        optional(
            "Kernel",
            configuration
                .kernel_version
                .as_ref()
                .map(|version| format!("Darwin {version}")),
        ),
        Some(Fact::new("Architecture", ARCHITECTURE)),
        optional(
            "Page size",
            configuration.page_size.map(format::memory_component),
        ),
        optional("Started", started.map(format::full_date_time)),
        optional("Uptime", uptime.map(format::duration)),
        Some(Fact::new(
            "Rosetta",
            state(software.has_rosetta, "Installed", "Not installed"),
        )),
        Some(Fact::new(
            "Low power mode",
            state(software.is_low_power_mode_on, "On", "Off"),
        )),
        optional("Language", readings.locale.language.clone()),
        optional("Region", readings.locale.region.clone()),
        optional("Time zone", readings.locale.time_zone.clone()),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Puts the name of macOS before `text`. The major version in `version`
/// determines the name.
fn with_system_name(version: &str, text: &str) -> String {
    let major = version.split('.').next();
    match SYSTEM_NAMES
        .iter()
        .find(|(number, _)| Some(*number) == major)
    {
        Some((_, name)) => format!("{name} {text}"),
        None => text.to_owned(),
    }
}

/// Returns `None` for a drive without a medium, such as an empty card reader.
fn drive(drive: &Drive) -> Option<Fact> {
    let place = match drive.is_internal {
        Some(true) => Some("internal"),
        Some(false) => Some("external"),
        None => None,
    };
    let medium = drive.medium.as_deref().map(|medium| match medium {
        "Solid State" => "solid state",
        "Rotational" => "rotational",
        other => other,
    });
    let removable = (drive.is_removable == Some(true)).then_some("removable");
    let name = drive.name.as_deref().unwrap_or("Drive");
    Some(Fact::new(name, format::storage(drive.capacity?)).detail([
        medium.map(str::to_owned),
        drive.connection.clone(),
        place.map(str::to_owned),
        removable.map(str::to_owned),
    ]))
}

fn volume(volume: &Volume) -> Fact {
    let space = format!(
        "{} left of {}",
        format::storage(volume.available),
        format::storage(volume.total)
    );
    let read_only = volume.is_read_only.then(|| "read-only".to_owned());
    Fact::new(&*volume.name, space).detail([Some(volume.file_system.to_string()), read_only])
}

fn battery(battery: &Battery) -> impl Iterator<Item = Fact> + use<> {
    let capacity = |capacity: u32| format!("{} mAh", format::count(capacity.into()));
    let design = battery
        .design_capacity_mah
        .map(|design| format!("designed for {}", capacity(design)));
    [
        battery
            .full_capacity_mah
            .map(|full| Fact::new("Full capacity", capacity(full)).detail([design])),
        battery
            .health
            .map(|health| Fact::new("Health", format::percent(health))),
        battery
            .cycle_count
            .map(|cycles| Fact::new("Cycles", format::count(cycles.into()))),
    ]
    .into_iter()
    .flatten()
}

/// Describes the interfaces of the Mac, the active ones first.
///
/// A Mac can have many Ethernet adapters without a cable, so they share one
/// row. An inactive bridge or modem is missing, because macOS creates some of
/// them on every Mac.
fn network(interfaces: &[InterfaceInfo]) -> Vec<Fact> {
    let mut interfaces: Vec<_> = interfaces
        .iter()
        .filter(|interface| {
            let is_adapter = matches!(
                interface.kind,
                InterfaceKind::WiFi | InterfaceKind::Ethernet
            );
            is_adapter || interface.is_active != Some(false)
        })
        .collect();
    // With the length, "en10" follows "en9".
    interfaces.sort_by_key(|interface| {
        let name = &interface.name;
        (interface.is_active != Some(true), name.len(), name)
    });
    let mut same_names = HashMap::<&str, usize>::new();
    for interface in &interfaces {
        *same_names.entry(&interface.display_name).or_default() += 1;
    }
    let label = |display_name: &str, names: &[&str]| {
        if same_names[display_name] > 1 {
            format!("{display_name} ({})", names.join(", "))
        } else {
            display_name.to_owned()
        }
    };

    let mut facts = Vec::new();
    let mut inactive_ethernet: Vec<(&str, Vec<&str>)> = Vec::new();
    for interface in interfaces {
        let (display_name, name) = (&*interface.display_name, &*interface.name);
        if interface.kind != InterfaceKind::Ethernet || interface.is_active != Some(false) {
            facts.push(interface_state(label(display_name, &[name]), interface));
        } else if let Some((_, names)) = inactive_ethernet
            .iter_mut()
            .find(|(other, _)| *other == display_name)
        {
            names.push(name);
        } else {
            inactive_ethernet.push((display_name, vec![name]));
        }
    }
    let inactive_ethernet = inactive_ethernet
        .iter()
        .map(|(display_name, names)| Some(label(display_name, names)));
    facts.extend(join(inactive_ethernet).map(|names| Fact::new("Inactive Ethernet", names)));
    facts
}

fn interface_state(label: String, interface: &InterfaceInfo) -> Fact {
    let state = match interface.is_active {
        Some(true) => "Connected",
        Some(false) => "Not connected",
        None => "Unknown state",
    };
    let kind = match interface.kind {
        InterfaceKind::WiFi => Some("Wi-Fi"),
        InterfaceKind::Ethernet => Some("Ethernet"),
        InterfaceKind::Bridge => Some("Bridge"),
        InterfaceKind::Other => None,
    };
    // The name "Wi-Fi" already tells the kind.
    let kind = kind.filter(|kind| *kind != &*interface.display_name);
    Fact::new(label, state).detail([kind.map(str::to_owned)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    /// Returns the lines of a section in the text for the clipboard.
    fn section(title: &str, readings: &Readings) -> Vec<String> {
        let text = Information::new(readings).to_string();
        text.split("\n\n")
            // The first part is the title of the window.
            .skip(1)
            .map(|section| section.lines().map(str::to_owned))
            .find_map(|mut lines| (lines.next()? == title).then(|| lines.collect()))
            .unwrap_or_default()
    }

    #[test]
    fn the_text_contains_every_fact() {
        let readings = fixtures::readings();
        let started = format::full_date_time(readings.configuration.host.started_at.unwrap());
        let expected = format!(
            "\
MacBook Pro (14-inch, 2023)
Apple M2 Pro, 32 GB memory, macOS Tahoe 26.7

Mac
Model identifier: Mac14,9
Chip: Apple M2 Pro
Memory: 32 GB LPDDR5
Neural Engine: 16 cores

Processor
Performance: 6 cores, 2 × 16 MB L2 cache, 192 KB + 128 KB L1 cache per core
Efficiency: 4 cores, 4 MB L2 cache, 128 KB + 64 KB L1 cache per core

Graphics
GPU: 16 cores
Metal: Version 4
GPU family: Apple 8

Displays
Built-in Retina Display:
  Looks like: 1512 × 982 at 120 Hz
  Native resolution: 3024 × 1964 pixels
  Size: 14.1 inches, built-in
Studio Display:
  Looks like: 2560 × 1440 at 60 Hz
  Native resolution: 5120 × 2880 pixels
  Size: 27.0 inches, external

macOS
Version: Tahoe 26.7 (Build 25G77)
Kernel: Darwin 25.6.0
Architecture: arm64
Page size: 16 KB
Started: {started}
Uptime: 3 d 9 h
Rosetta: Installed
Low power mode: Off
Language: English (United States)
Region: United States
Time zone: America/Los_Angeles

Storage
Drives:
  APPLE SSD AP0512Z: 500 GB, solid state, Apple Fabric, internal
  Portable SSD: 2.00 TB, solid state, USB, external
Volumes:
  Macintosh HD: 186 GB left of 494 GB, APFS
  Archive: 742 GB left of 2.00 TB, APFS

Battery
Full capacity: 5,528 mAh, designed for 6,075 mAh
Health: 91%
Cycles: 128

Network
Wi-Fi: Connected
USB Ethernet: Connected, Ethernet
Inactive Ethernet: Thunderbolt 1, Thunderbolt 2, Thunderbolt 3
"
        );
        assert_eq!(Information::new(&readings).to_string(), expected);
    }

    #[test]
    fn a_missing_reading_has_no_row() {
        let mut readings = fixtures::readings();
        readings.graphics = Graphics::default();
        readings.locale = Locale::default();
        readings.displays.truncate(1);
        readings.displays[0].native_resolution = None;
        readings.displays[0].refresh_rate = None;
        readings.displays[0].diagonal = None;
        let configuration = &mut readings.configuration;
        configuration.model_name = None;
        configuration.memory_type = None;
        configuration.neural_engine_cores = None;
        configuration.kernel_version = None;
        configuration.page_size = None;
        configuration.battery = None;
        // A drive without a medium has no row.
        configuration
            .drives
            .retain(|drive| drive.capacity.is_none());
        configuration.host.gpu_cores = None;
        configuration.host.started_at = None;
        configuration.core_groups[0].l1_data_cache = None;
        configuration.core_groups[0].l2_cache_count = None;

        let information = Information::new(&readings);
        assert_eq!(information.title, "Mac14,9");
        let titles = information.columns.map(|sections| {
            let titles = sections.iter().map(|section| section.title);
            titles.collect::<Vec<_>>()
        });
        assert_eq!(titles[0], ["Mac", "Processor", "Displays"]);
        assert_eq!(titles[1], ["macOS", "Storage", "Network"]);
        assert_eq!(section("Mac", &readings)[2..], ["Memory: 32 GB"]);
        assert_eq!(section("Processor", &readings)[0], "Performance: 6 cores");
        assert_eq!(
            section("Displays", &readings)[1..],
            ["  Looks like: 1512 × 982", "  Type: Built-in"]
        );
        assert_eq!(section("Storage", &readings)[0], "Volumes:");
        assert_eq!(section("macOS", &readings).len(), 4);
    }

    #[test]
    fn an_unknown_fact_about_the_host_has_no_row() {
        let mut readings = fixtures::readings();
        readings.configuration.model_name = None;
        let host = &mut readings.configuration.host;
        HostInfo::UNKNOWN.clone_into(&mut host.model);
        host.memory = 0;
        let information = Information::new(&readings);
        assert_eq!(information.title, "Mac");
        assert_eq!(information.summary, "Apple M2 Pro, macOS Tahoe 26.7");
        assert_eq!(
            section("Mac", &readings),
            ["Chip: Apple M2 Pro", "Neural Engine: 16 cores"]
        );

        let host = &mut readings.configuration.host;
        HostInfo::UNKNOWN.clone_into(&mut host.chip);
        HostInfo::UNKNOWN.clone_into(&mut host.os_version);
        host.memory = 32 << 30;
        assert_eq!(Information::new(&readings).summary, "32 GB memory");
        assert_eq!(
            section("Mac", &readings),
            ["Memory: 32 GB LPDDR5", "Neural Engine: 16 cores"]
        );
        assert_eq!(
            section("macOS", &readings)[0],
            "Version: 26.7 (Build 25G77)"
        );
    }

    #[test]
    fn only_a_known_version_of_macos_has_a_name() {
        assert_eq!(with_system_name("15.6.1", "15.6.1"), "Sequoia 15.6.1");
        assert_eq!(with_system_name("99.0", "99.0"), "99.0");
    }

    #[test]
    fn a_version_in_another_language_stays_unchanged() {
        let mut readings = fixtures::readings();
        readings.software.version = "バージョン26.7".to_owned();
        assert_eq!(
            section("macOS", &readings)[0],
            "Version: Tahoe バージョン26.7"
        );
    }

    /// Returns the rows for interfaces with a kernel name, a display name, a
    /// kind, and a state.
    fn network_rows(interfaces: &[(&str, &str, InterfaceKind, Option<bool>)]) -> Vec<String> {
        let interfaces: Vec<_> = interfaces
            .iter()
            .map(|&(name, display_name, kind, is_active)| InterfaceInfo {
                name: name.into(),
                display_name: display_name.into(),
                kind,
                is_active,
            })
            .collect();
        network(&interfaces).iter().map(Fact::to_string).collect()
    }

    #[test]
    fn interfaces_with_the_same_name_show_the_kernel_name() {
        use InterfaceKind::{Bridge, Ethernet, WiFi};
        let rows = network_rows(&[
            ("en10", "USB LAN", Ethernet, Some(false)),
            ("en9", "USB LAN", Ethernet, Some(false)),
            ("en8", "USB LAN", Ethernet, Some(true)),
            ("en1", "Thunderbolt 1", Ethernet, Some(false)),
            ("en0", "Wi-Fi", WiFi, Some(false)),
            ("bridge0", "Bridge", Bridge, Some(true)),
        ]);
        assert_eq!(
            rows,
            [
                "USB LAN (en8): Connected, Ethernet",
                "Bridge: Connected",
                "Wi-Fi: Not connected",
                "Inactive Ethernet: Thunderbolt 1, USB LAN (en9, en10)",
            ]
        );
    }

    #[test]
    fn only_an_inactive_bridge_or_modem_has_no_row() {
        use InterfaceKind::{Bridge, Ethernet, Other, WiFi};
        let rows = network_rows(&[
            ("en0", "Wi-Fi", WiFi, None),
            ("en5", "Adapter", Ethernet, None),
            ("ppp0", "Modem", Other, None),
            ("ppp1", "Second Modem", Other, Some(false)),
            ("bridge0", "Thunderbolt Bridge", Bridge, Some(false)),
        ]);
        assert_eq!(
            rows,
            [
                "Wi-Fi: Unknown state",
                "Adapter: Unknown state, Ethernet",
                "Modem: Unknown state",
            ]
        );
    }

    #[test]
    fn a_battery_can_lack_its_design_capacity() {
        let mut readings = fixtures::readings();
        let battery = readings.configuration.battery.as_mut().unwrap();
        battery.design_capacity_mah = None;
        battery.health = None;
        assert_eq!(
            section("Battery", &readings),
            ["Full capacity: 5,528 mAh", "Cycles: 128"]
        );
    }
}
