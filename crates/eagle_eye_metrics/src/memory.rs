//! Physical memory, compression, and swap.

use std::mem::{self, MaybeUninit};

use mach2::{kern_return::KERN_SUCCESS, mach_host::host_statistics64};

use crate::sys::{self, registry::Entry, sysctl};

/// How much the kernel struggles to satisfy memory requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MemoryPressure {
    /// Memory is available.
    Normal,
    /// The kernel compresses or swaps memory to free space.
    Warning,
    /// The kernel can terminate processes to free space.
    Critical,
}

/// Memory use at one moment, in bytes.
///
/// The categories match Activity Monitor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemorySample {
    /// Installed physical memory.
    pub total: u64,
    /// Memory that processes allocated and that cannot be discarded.
    pub app: u64,
    /// Memory that must stay in RAM.
    pub wired: u64,
    /// RAM that the compressor occupies.
    pub compressed: u64,
    /// Recently used files that the kernel can discard.
    pub cached: u64,
    /// Swap space in use.
    pub swap_used: u64,
    /// Swap space that the kernel has allocated.
    pub swap_total: u64,
    /// The kernel's own assessment of memory availability.
    pub pressure: Option<MemoryPressure>,
}

impl MemorySample {
    /// Returns memory that is not available to other processes.
    pub fn used(&self) -> u64 {
        self.app + self.wired + self.compressed
    }

    /// Returns the used share of physical memory, from 0 to 1.
    pub fn used_fraction(&self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        self.used() as f32 / self.total as f32
    }
}

pub(crate) struct MemoryCollector {
    total: u64,
    page_size: u64,
}

impl MemoryCollector {
    pub(crate) fn new() -> Self {
        Self {
            total: sysctl::read(c"hw.memsize").unwrap_or(0),
            page_size: page_size().unwrap_or(0),
        }
    }

    pub(crate) fn sample(&self) -> MemorySample {
        let swap = sysctl::read::<libc::xsw_usage>(c"vm.swapusage");
        let mut sample = MemorySample {
            total: self.total,
            swap_used: swap.map_or(0, |swap| swap.xsu_used),
            swap_total: swap.map_or(0, |swap| swap.xsu_total),
            pressure: sysctl::read(c"kern.memorystatus_vm_pressure_level").and_then(pressure),
            ..MemorySample::default()
        };
        if let Some(pages) = read_pages() {
            let bytes = |count: u32| u64::from(count) * self.page_size;
            // Purgeable memory belongs to a process, but the kernel can discard
            // it. Activity Monitor counts it as cached.
            let purgeable = bytes(pages.purgeable_count);
            sample.app = bytes(pages.internal_page_count).saturating_sub(purgeable);
            sample.wired = bytes(pages.wire_count);
            sample.compressed = bytes(pages.compressor_page_count);
            sample.cached = bytes(pages.external_page_count) + purgeable;
        }
        sample
    }
}

/// Returns the size of a memory page, in bytes.
pub(crate) fn page_size() -> Option<u64> {
    // SAFETY: `sysconf` has no preconditions.
    u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok()
}

/// Returns the type of the RAM, such as "LPDDR5".
///
/// The entry also holds a hardware address. Never read all of its properties.
pub(crate) fn memory_type() -> Option<String> {
    Entry::at_path(c"IODeviceTree:/chosen")?.device_tree_text("dram-type")
}

fn pressure(level: i32) -> Option<MemoryPressure> {
    match level {
        1 => Some(MemoryPressure::Normal),
        2 => Some(MemoryPressure::Warning),
        4 => Some(MemoryPressure::Critical),
        _ => None,
    }
}

fn read_pages() -> Option<libc::vm_statistics64> {
    let mut pages = MaybeUninit::<libc::vm_statistics64>::zeroed();
    let mut count = (mem::size_of::<libc::vm_statistics64>() / mem::size_of::<i32>()) as u32;
    let status = sys::with_host_port(|host| {
        // SAFETY: The port is valid, and `pages` is writable for `count`
        // integers.
        unsafe {
            host_statistics64(
                host,
                libc::HOST_VM_INFO64,
                pages.as_mut_ptr().cast(),
                &raw mut count,
            )
        }
    });
    if status != KERN_SUCCESS {
        log::warn!("Cannot read the memory statistics: Mach error {status}");
        return None;
    }
    // SAFETY: The buffer started zeroed, and every field is an integer.
    Some(unsafe { pages.assume_init() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_fit_in_physical_memory() {
        let sample = MemoryCollector::new().sample();
        assert!(sample.total > 0);
        assert!(sample.app > 0 && sample.wired > 0);
        assert!(sample.used() <= sample.total);
        assert!((0.0..=1.0).contains(&sample.used_fraction()));
    }

    #[test]
    fn maps_kernel_pressure_levels() {
        assert_eq!(pressure(1), Some(MemoryPressure::Normal));
        assert_eq!(pressure(2), Some(MemoryPressure::Warning));
        assert_eq!(pressure(4), Some(MemoryPressure::Critical));
        assert_eq!(pressure(0), None);
    }
}
