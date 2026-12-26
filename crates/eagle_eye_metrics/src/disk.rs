//! Storage throughput and volume capacity.

use std::{borrow::Cow, ffi::CStr, fs, mem, ops::AddAssign, path::Path, sync::Arc, time::Duration};

use crate::{
    rate::{Counters, Interval},
    sys::{
        registry::{self, Entries, Entry, KnownEntries, Properties, SERVICE_PLANE},
        sysctl,
    },
};

const DRIVER_CLASS: &CStr = c"IOBlockStorageDriver";
const DEVICE_KEY: &str = "Device Characteristics";
const PROTOCOL_KEY: &str = "Protocol Characteristics";
const FALLBACK_SYSTEM_VOLUME_NAME: &str = "Macintosh HD";

/// Storage activity since the previous sample.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiskSample {
    /// Bytes read per second, across all physical drives.
    pub read_rate: f64,
    /// Bytes written per second, across all physical drives.
    pub write_rate: f64,
    /// Bytes read since startup.
    pub read_total: u64,
    /// Bytes written since startup.
    pub written_total: u64,
    /// Read operations per second.
    pub read_operations: f64,
    /// Write operations per second.
    pub write_operations: f64,
    /// Volumes that Finder shows.
    pub volumes: Vec<Volume>,
}

/// A mounted volume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    /// The name that Finder shows.
    pub name: Arc<str>,
    /// The folder where the volume is mounted.
    pub mount_point: Arc<str>,
    /// The name that Disk Utility shows for the file system, such as "APFS".
    /// For a less common file system, the name that the kernel uses.
    pub file_system: Cow<'static, str>,
    /// Capacity in bytes.
    pub total: u64,
    /// Bytes available to the current user.
    pub available: u64,
    /// Whether nobody can write to the volume, as on most disk images.
    ///
    /// The startup volume counts as writable. macOS seals its system files, but
    /// user data shares its space.
    pub is_read_only: bool,
}

impl Volume {
    /// Returns the used share of the capacity, from 0 to 1.
    pub fn used_fraction(&self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        self.total.saturating_sub(self.available) as f32 / self.total as f32
    }
}

/// A physical storage drive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    /// The product name, such as "APPLE SSD AP0512Z".
    pub name: Option<String>,
    /// What stores the data, such as "Solid State".
    pub medium: Option<String>,
    /// How the drive is connected, such as "Apple Fabric" or "USB".
    pub connection: Option<String>,
    /// Whether the drive is inside the Mac.
    pub is_internal: Option<bool>,
    /// Whether the medium can leave the drive, as a memory card can.
    pub is_removable: Option<bool>,
    /// Capacity in bytes. `None` if the drive contains no medium.
    pub capacity: Option<u64>,
}

impl Drive {
    /// The dictionaries also hold the serial number of the drive. Never read
    /// all of their values.
    fn read(driver: &Entry) -> Self {
        let device = driver.inherited_dictionary(DEVICE_KEY);
        let protocol = driver.inherited_dictionary(PROTOCOL_KEY);
        let device = |key| non_empty(registry::string(device.as_deref()?, key)?);
        let protocol = |key| non_empty(registry::string(protocol.as_deref()?, key)?);
        let medium = driver
            .children(SERVICE_PLANE)
            .and_then(|mut media| media.next());
        Self {
            name: device("Product Name"),
            medium: device("Medium Type"),
            connection: protocol("Physical Interconnect"),
            is_internal: protocol("Physical Interconnect Location")
                .and_then(|location| is_internal(&location)),
            is_removable: medium
                .as_ref()
                .and_then(|medium| medium.boolean("Removable")),
            capacity: medium.as_ref().and_then(|medium| medium.integer("Size")),
        }
    }
}

/// Counters of the storage drivers. Reads are inbound, and writes are outbound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct DriverCounters {
    bytes: Counters,
    operations: Counters,
}

impl DriverCounters {
    fn read(statistics: &Properties) -> Self {
        let value = |key| registry::integer(statistics, key).unwrap_or(0);
        Self {
            bytes: Counters {
                inbound: value("Bytes (Read)"),
                outbound: value("Bytes (Write)"),
            },
            operations: Counters {
                inbound: value("Operations (Read)"),
                outbound: value("Operations (Write)"),
            },
        }
    }

    fn increase_since(self, previous: Self) -> Self {
        Self {
            bytes: self.bytes.increase_since(previous.bytes),
            operations: self.operations.increase_since(previous.operations),
        }
    }
}

impl AddAssign for DriverCounters {
    fn add_assign(&mut self, other: Self) {
        self.bytes += other.bytes;
        self.operations += other.operations;
    }
}

pub(crate) struct DiskCollector {
    /// The storage drivers with their latest counters. A driver that serves a
    /// disk image has none.
    drivers: KnownEntries<Option<DriverCounters>>,
    /// The time between two readings of the drivers.
    interval: Interval,
    volumes: VolumeReader,
}

impl DiskCollector {
    pub(crate) fn new() -> Self {
        Self {
            drivers: KnownEntries::new(),
            interval: Interval::default(),
            volumes: VolumeReader::new(),
        }
    }

    /// Returns the storage activity.
    ///
    /// The first call sets the baseline, so its rates are zero. They are also
    /// zero if the kernel does not list the drivers.
    pub(crate) fn sample(&mut self, elapsed: Duration) -> DiskSample {
        DiskSample {
            volumes: self.volumes.read(),
            ..self.measure(Entry::matching(DRIVER_CLASS), elapsed)
        }
    }

    /// Returns the activity of the drivers without the volumes.
    fn measure(&mut self, drivers: Option<Entries>, elapsed: Duration) -> DiskSample {
        let known = &mut self.drivers;
        let (increase, elapsed) = self
            .interval
            .measure(elapsed, |elapsed| {
                known.update(drivers?, |driver| {
                    initial_counters(driver.inherited_dictionary(PROTOCOL_KEY).as_deref())
                });
                Some((read_increase(known), elapsed))
            })
            .unwrap_or_default();
        let mut total = DriverCounters::default();
        for (_, counters) in known.iter_mut() {
            total += counters.unwrap_or_default();
        }
        activity(total, increase, elapsed)
    }
}

/// Reads the counters of all drivers. Returns their increase since the last
/// reading.
fn read_increase(drivers: &mut KnownEntries<Option<DriverCounters>>) -> DriverCounters {
    let mut increase = DriverCounters::default();
    for (driver, counters) in drivers.iter_mut() {
        let Some(counters) = counters else {
            continue;
        };
        if let Some(statistics) = driver.dictionary("Statistics") {
            let current = DriverCounters::read(&statistics);
            increase += current.increase_since(mem::replace(counters, current));
        }
    }
    increase
}

/// Returns the sample for an increase that took the time `elapsed`.
fn activity(total: DriverCounters, increase: DriverCounters, elapsed: Duration) -> DiskSample {
    let bytes = increase.bytes.averaged_over(elapsed);
    let operations = increase.operations.averaged_over(elapsed);
    DiskSample {
        read_rate: bytes.inbound,
        write_rate: bytes.outbound,
        read_total: total.bytes.inbound,
        written_total: total.bytes.outbound,
        read_operations: operations.inbound,
        write_operations: operations.outbound,
        volumes: Vec::new(),
    }
}

/// Returns the counters of a new driver, or `None` if it serves a disk image.
/// The physical drive that stores the image already counts its traffic.
fn initial_counters(protocol: Option<&Properties>) -> Option<DriverCounters> {
    (!is_disk_image(protocol)).then(DriverCounters::default)
}

/// Returns whether a driver with these protocol characteristics serves a disk
/// image.
fn is_disk_image(protocol: Option<&Properties>) -> bool {
    protocol
        .and_then(|protocol| registry::string(protocol, "Physical Interconnect"))
        .is_some_and(|interconnect| interconnect == "Virtual Interface")
}

/// Returns the physical drives. A disk image is a file on one of them.
pub(crate) fn drives() -> Vec<Drive> {
    Entry::matching(DRIVER_CLASS)
        .into_iter()
        .flatten()
        .filter(|driver| !is_disk_image(driver.inherited_dictionary(PROTOCOL_KEY).as_deref()))
        .map(|driver| Drive::read(&driver))
        .collect()
}

/// The firmware of a drive can return an empty name.
fn non_empty(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

/// Returns `None` for a connector that is neither inside nor outside only.
fn is_internal(location: &str) -> Option<bool> {
    match location {
        "Internal" => Some(true),
        "External" => Some(false),
        _ => None,
    }
}

/// Returns the volumes that Finder shows.
pub(crate) fn volumes() -> Vec<Volume> {
    VolumeReader::new().read()
}

/// Returns the name that Disk Utility shows for a file system of the kernel.
fn file_system_name(kernel_name: &[u8]) -> Cow<'static, str> {
    match kernel_name {
        b"apfs" => "APFS".into(),
        b"hfs" => "Mac OS Extended".into(),
        b"exfat" => "ExFAT".into(),
        b"msdos" => "MS-DOS (FAT)".into(),
        _ => String::from_utf8_lossy(kernel_name).into_owned().into(),
    }
}

/// Finds the name of the startup volume.
///
/// macOS places a link to `/` in `/Volumes` under the volume's name.
fn system_volume_name() -> Option<String> {
    fs::read_dir("/Volumes")
        .ok()?
        .flatten()
        .find(|entry| fs::read_link(entry.path()).is_ok_and(|target| target == Path::new("/")))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
}

/// Reads the mounted file systems.
struct VolumeReader {
    system_volume_name: Arc<str>,
    /// Has space for one more file system than the last reading found.
    file_systems: Vec<libc::statfs>,
    /// The volumes of the last reading. The next reading uses their names again.
    volumes: Vec<Volume>,
}

impl VolumeReader {
    fn new() -> Self {
        Self {
            system_volume_name: system_volume_name()
                .unwrap_or_else(|| FALLBACK_SYSTEM_VOLUME_NAME.to_owned())
                .into(),
            file_systems: Vec::with_capacity(32),
            volumes: Vec::new(),
        }
    }

    fn read(&mut self) -> Vec<Volume> {
        self.read_file_systems();
        let volumes = self
            .file_systems
            .iter()
            .filter(|file_system| is_visible(file_system.f_flags) && file_system.f_blocks > 0)
            .map(|file_system| {
                let mount_point = sysctl::text(&file_system.f_mntonname);
                let known = self
                    .volumes
                    .iter()
                    .find(|volume| volume.mount_point.as_bytes() == mount_point);
                let (name, mount_point) = known.map_or_else(
                    || self.names(&String::from_utf8_lossy(mount_point)),
                    |volume| (Arc::clone(&volume.name), Arc::clone(&volume.mount_point)),
                );
                let block_size = u64::from(file_system.f_bsize);
                Volume {
                    is_read_only: file_system.f_flags & libc::MNT_RDONLY as u32 != 0
                        && &*mount_point != "/",
                    name,
                    mount_point,
                    file_system: file_system_name(sysctl::text(&file_system.f_fstypename)),
                    total: file_system.f_blocks * block_size,
                    available: file_system.f_bavail * block_size,
                }
            })
            .collect();
        self.volumes.clone_from(&volumes);
        volumes
    }

    /// Returns the name of a volume and its mount point.
    fn names(&self, mount_point: &str) -> (Arc<str>, Arc<str>) {
        let name = if mount_point == "/" {
            Arc::clone(&self.system_volume_name)
        } else {
            mount_point.rsplit('/').next().unwrap_or(mount_point).into()
        };
        (name, mount_point.into())
    }

    fn read_file_systems(&mut self) {
        loop {
            self.file_systems.clear();
            let capacity = self.file_systems.capacity();
            // SAFETY: The buffer is writable for the size that the call
            // receives.
            let filled = unsafe {
                libc::getfsstat(
                    self.file_systems.as_mut_ptr(),
                    (capacity * size_of::<libc::statfs>()) as i32,
                    libc::MNT_NOWAIT,
                )
            };
            let filled = usize::try_from(filled).unwrap_or(0).min(capacity);
            // SAFETY: The kernel initialized the first `filled` entries.
            unsafe { self.file_systems.set_len(filled) };
            // A full buffer can hide more file systems.
            if filled < capacity {
                return;
            }
            self.file_systems.reserve(2 * capacity);
        }
    }
}

/// Returns whether Finder shows a volume with these mount flags.
fn is_visible(flags: u32) -> bool {
    flags & libc::MNT_LOCAL as u32 != 0 && flags & libc::MNT_DONTBROWSE as u32 == 0
}

#[cfg(test)]
mod tests {
    use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType};

    use super::*;

    #[test]
    fn lists_the_startup_volume() {
        let sample = DiskCollector::new().sample(Duration::from_secs(1));
        let startup = sample
            .volumes
            .iter()
            .find(|volume| &*volume.mount_point == "/")
            .expect("the startup volume is always mounted");
        assert!(!startup.name.is_empty());
        assert!(startup.available < startup.total);
        assert!(!startup.is_read_only);
        assert_eq!(startup.file_system, "APFS");
        assert!(sample.read_total > 0);
    }

    #[test]
    fn a_failed_reading_does_not_become_a_burst() {
        let second = Duration::from_secs(1);
        let mut collector = DiskCollector::new();
        let mut measure = |drivers| collector.measure(drivers, second);
        let baseline = measure(Entry::matching(DRIVER_CLASS));
        assert!(baseline.read_total > 0);
        assert_eq!(baseline.read_rate, 0.0);

        assert_eq!(measure(None), baseline);
        let next = measure(Entry::matching(DRIVER_CLASS));
        let increase = next.read_total - baseline.read_total;
        assert_eq!(next.read_rate, increase as f64 / 2.0);
    }

    fn properties(values: &[(&'static str, CFRetained<CFType>)]) -> CFRetained<Properties> {
        let keys: Vec<_> = values
            .iter()
            .map(|(key, _)| CFString::from_static_str(key))
            .collect();
        let keys: Vec<&CFString> = keys.iter().map(|key| &**key).collect();
        let values: Vec<&CFType> = values.iter().map(|(_, value)| &**value).collect();
        CFDictionary::from_slices(&keys, &values)
    }

    #[test]
    fn reads_bytes_and_operations_in_both_directions() {
        let statistics = [
            ("Bytes (Read)", 1_000),
            ("Bytes (Write)", 200),
            ("Operations (Read)", 30),
            ("Operations (Write)", 4),
        ]
        .map(|(key, value)| (key, CFNumber::new_i64(value).into()));
        let total = DriverCounters::read(&properties(&statistics));
        let sample = activity(total, total, Duration::from_secs(2));
        let expected = DiskSample {
            read_rate: 500.0,
            write_rate: 100.0,
            read_total: 1_000,
            written_total: 200,
            read_operations: 15.0,
            write_operations: 2.0,
            volumes: Vec::new(),
        };
        assert_eq!(sample, expected);
    }

    #[test]
    fn a_disk_image_has_no_counters() {
        let protocol = |interconnect| {
            let value = CFString::from_static_str(interconnect).into();
            properties(&[("Physical Interconnect", value)])
        };
        let counters = |interconnect| initial_counters(Some(&protocol(interconnect)));
        assert_eq!(counters("Virtual Interface"), None);
        assert_eq!(counters("USB"), Some(DriverCounters::default()));
        assert_eq!(initial_counters(None), Some(DriverCounters::default()));
    }

    #[test]
    fn hides_internal_volumes() {
        assert!(is_visible(libc::MNT_LOCAL as u32));
        assert!(!is_visible((libc::MNT_LOCAL | libc::MNT_DONTBROWSE) as u32));
        assert!(!is_visible(0));
    }

    #[test]
    fn names_a_file_system_as_disk_utility_does() {
        assert_eq!(file_system_name(b"hfs"), "Mac OS Extended");
        assert_eq!(file_system_name(b"msdos"), "MS-DOS (FAT)");
        assert_eq!(file_system_name(b"udf"), "udf");
    }

    #[test]
    fn locates_only_a_drive_with_a_clear_position() {
        assert_eq!(is_internal("Internal"), Some(true));
        assert_eq!(is_internal("External"), Some(false));
        assert_eq!(is_internal("Internal/External"), None);
    }
}
