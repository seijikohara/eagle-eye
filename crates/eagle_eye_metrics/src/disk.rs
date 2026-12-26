//! Storage throughput and volume capacity.

use std::{ffi::CStr, fs, path::Path, sync::Arc, time::Duration};

use crate::{
    rate::Counters,
    sys::{
        registry::{self, Entry, KnownEntries},
        sysctl,
    },
};

const DRIVER_CLASS: &CStr = c"IOBlockStorageDriver";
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

/// Counters of the storage drivers. Reads are inbound, and writes are outbound.
#[derive(Clone, Copy, Debug, Default)]
struct DriverCounters {
    bytes: Counters,
    operations: Counters,
}

pub(crate) struct DiskCollector {
    /// The storage drivers. The value is whether the driver serves a disk
    /// image.
    drivers: KnownEntries<bool>,
    previous: DriverCounters,
    volumes: VolumeReader,
}

impl DiskCollector {
    pub(crate) fn new() -> Self {
        Self {
            drivers: KnownEntries::new(),
            previous: DriverCounters::default(),
            volumes: VolumeReader::new(),
        }
    }

    /// Returns the storage activity.
    ///
    /// The first call sets the baseline, so its rates are not meaningful.
    pub(crate) fn sample(&mut self, elapsed: Duration) -> DiskSample {
        let current = read_counters(&mut self.drivers);
        let previous = std::mem::replace(&mut self.previous, current);
        let bytes = current.bytes.rates_since(previous.bytes, elapsed);
        let operations = current.operations.rates_since(previous.operations, elapsed);
        DiskSample {
            read_rate: bytes.inbound,
            write_rate: bytes.outbound,
            read_total: current.bytes.inbound,
            written_total: current.bytes.outbound,
            read_operations: operations.inbound,
            write_operations: operations.outbound,
            volumes: self.volumes.read(),
        }
    }
}

fn read_counters(drivers: &mut KnownEntries<bool>) -> DriverCounters {
    drivers.update(Entry::matching(DRIVER_CLASS), is_disk_image);
    let mut counters = DriverCounters::default();
    for (driver, is_disk_image) in drivers.iter_mut() {
        // The physical drive that stores the image already counts its traffic.
        if *is_disk_image {
            continue;
        }
        let Some(statistics) = driver.dictionary("Statistics") else {
            continue;
        };
        let value = |key| {
            registry::integer(&statistics, key)
                .and_then(|value| u64::try_from(value).ok())
                .unwrap_or(0)
        };
        counters.bytes += Counters {
            inbound: value("Bytes (Read)"),
            outbound: value("Bytes (Write)"),
        };
        counters.operations += Counters {
            inbound: value("Operations (Read)"),
            outbound: value("Operations (Write)"),
        };
    }
    counters
}

/// Returns whether a driver serves a disk image.
fn is_disk_image(driver: &Entry) -> bool {
    driver
        .inherited_dictionary("Protocol Characteristics")
        .and_then(|protocol| registry::string(&protocol, "Physical Interconnect"))
        .is_some_and(|interconnect| interconnect == "Virtual Interface")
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
        assert!(sample.read_total > 0);
    }

    #[test]
    fn hides_internal_volumes() {
        assert!(is_visible(libc::MNT_LOCAL as u32));
        assert!(!is_visible((libc::MNT_LOCAL | libc::MNT_DONTBROWSE) as u32));
        assert!(!is_visible(0));
    }
}
