//! Storage throughput and volume capacity.

use std::{ffi::CStr, fs, mem::MaybeUninit, path::Path, time::Duration};

use crate::{
    rate::{ByteCounters, per_second},
    sys::registry::{self, Entry},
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
    pub name: String,
    /// The folder where the volume is mounted.
    pub mount_point: String,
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

#[derive(Clone, Copy, Debug, Default)]
struct Counters {
    bytes: ByteCounters,
    operations: ByteCounters,
}

pub(crate) struct DiskCollector {
    previous: Counters,
    system_volume_name: String,
}

impl DiskCollector {
    pub(crate) fn new() -> Self {
        Self {
            previous: read_counters(),
            system_volume_name: system_volume_name()
                .unwrap_or_else(|| FALLBACK_SYSTEM_VOLUME_NAME.to_owned()),
        }
    }

    pub(crate) fn sample(&mut self, elapsed: Duration) -> DiskSample {
        let current = read_counters();
        let previous = std::mem::replace(&mut self.previous, current);
        let bytes = current.bytes.rates_since(previous.bytes, elapsed);
        let operations = current.operations;
        DiskSample {
            read_rate: bytes.inbound,
            write_rate: bytes.outbound,
            read_total: current.bytes.inbound,
            written_total: current.bytes.outbound,
            read_operations: per_second(operations.inbound, previous.operations.inbound, elapsed),
            write_operations: per_second(
                operations.outbound,
                previous.operations.outbound,
                elapsed,
            ),
            volumes: read_volumes(&self.system_volume_name),
        }
    }
}

fn read_counters() -> Counters {
    let mut counters = Counters::default();
    for driver in Entry::matching(DRIVER_CLASS) {
        if is_disk_image(&driver) {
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
        counters.bytes.inbound += value("Bytes (Read)");
        counters.bytes.outbound += value("Bytes (Write)");
        counters.operations.inbound += value("Operations (Read)");
        counters.operations.outbound += value("Operations (Write)");
    }
    counters
}

/// Returns whether a driver serves a disk image.
///
/// The physical drive that stores the image already counts its traffic.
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

fn read_volumes(system_volume_name: &str) -> Vec<Volume> {
    // SAFETY: A null buffer asks for the number of mounted file systems.
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    let Ok(count) = usize::try_from(count) else {
        return Vec::new();
    };
    let mut file_systems = vec![MaybeUninit::<libc::statfs>::uninit(); count];
    // SAFETY: The buffer is writable for the size that the call receives.
    let filled = unsafe {
        libc::getfsstat(
            file_systems.as_mut_ptr().cast(),
            size_of_val(file_systems.as_slice()) as i32,
            libc::MNT_NOWAIT,
        )
    };
    file_systems
        .iter()
        .take(usize::try_from(filled).unwrap_or(0))
        // SAFETY: The kernel initialized the first `filled` entries.
        .map(|file_system| unsafe { file_system.assume_init_ref() })
        .filter(|file_system| is_visible(file_system.f_flags))
        .map(|file_system| {
            let mount_point = text(&file_system.f_mntonname);
            let block_size = u64::from(file_system.f_bsize);
            Volume {
                is_read_only: file_system.f_flags & libc::MNT_RDONLY as u32 != 0
                    && mount_point != "/",
                name: if mount_point == "/" {
                    system_volume_name.to_owned()
                } else {
                    mount_point
                        .rsplit('/')
                        .next()
                        .unwrap_or(&mount_point)
                        .to_owned()
                },
                mount_point,
                total: file_system.f_blocks * block_size,
                available: file_system.f_bavail * block_size,
            }
        })
        .filter(|volume| volume.total > 0)
        .collect()
}

/// Returns whether Finder shows a volume with these mount flags.
fn is_visible(flags: u32) -> bool {
    flags & libc::MNT_LOCAL as u32 != 0 && flags & libc::MNT_DONTBROWSE as u32 == 0
}

fn text(characters: &[libc::c_char]) -> String {
    let bytes: Vec<u8> = characters
        .iter()
        .take_while(|&&character| character != 0)
        .map(|&character| character as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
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
            .find(|volume| volume.mount_point == "/")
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
