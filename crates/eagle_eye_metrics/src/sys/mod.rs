//! Safe wrappers around the macOS interfaces that the collectors use.

use std::ptr::NonNull;

use mach2::{
    mach_init::mach_host_self, mach_port::mach_port_deallocate, port::mach_port_t,
    traps::mach_task_self,
};
use objc2_core_foundation::{CFRetained, Type};

pub(crate) mod connections;
pub(crate) mod dynamic_library;
pub(crate) mod energy_report;
pub(crate) mod network_interfaces;
pub(crate) mod process_info;
pub(crate) mod registry;
pub(crate) mod sysctl;
pub(crate) mod temperature;
pub(crate) mod thermal;

/// Logs that `source` is missing. The readings that need it are then `None`.
pub(crate) fn optional<T>(name: &str, source: Option<T>) -> Option<T> {
    if source.is_none() {
        log::warn!("This Mac does not provide the {name}");
    }
    source
}

/// Calls `call` with the port of the host and releases the port.
pub(crate) fn with_host_port<T>(call: impl FnOnce(mach_port_t) -> T) -> T {
    // SAFETY: The function has no preconditions.
    let host = unsafe { mach_host_self() };
    let result = call(host);
    // SAFETY: `mach_host_self` returned a send right that this function owns,
    // and `call` has returned.
    unsafe { mach_port_deallocate(mach_task_self(), host) };
    result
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
