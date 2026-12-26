//! Safe wrappers around the macOS interfaces that the collectors use.

use std::ptr::NonNull;

use objc2_core_foundation::{CFRetained, Type};

pub(crate) mod connections;
pub(crate) mod dynamic_library;
pub(crate) mod energy_report;
pub(crate) mod registry;
pub(crate) mod sysctl;
pub(crate) mod temperature;

/// Logs that `source` is missing. The readings that need it are then `None`.
pub(crate) fn optional<T>(name: &str, source: Option<T>) -> Option<T> {
    if source.is_none() {
        log::warn!("This Mac does not provide the {name}");
    }
    source
}

/// Takes ownership of a reference that a "Copy" or "Create" function returned.
///
/// # Safety
///
/// `pointer` must be null or carry a reference that the caller owns.
unsafe fn owned<T: Type>(pointer: *mut T) -> Option<CFRetained<T>> {
    // SAFETY: The caller guarantees ownership.
    NonNull::new(pointer).map(|pointer| unsafe { CFRetained::from_raw(pointer) })
}
