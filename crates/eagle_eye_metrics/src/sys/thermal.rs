//! Thermal pressure from the `notify` interface.

use std::ffi::{CStr, c_char};

/// `kOSThermalNotificationPressureLevelName` from
/// `libkern/OSThermalNotification.h`.
const PRESSURE_LEVEL_NAME: &CStr = c"com.apple.system.thermalpressurelevel";

unsafe extern "C" {
    fn notify_register_check(name: *const c_char, token: *mut i32) -> u32;
    fn notify_get_state(token: i32, state: *mut u64) -> u32;
    fn notify_cancel(token: i32) -> u32;
}

/// Reads the level that macOS publishes for the thermal pressure.
pub(crate) struct ThermalMonitor {
    token: i32,
}

impl ThermalMonitor {
    pub(crate) fn new() -> Option<Self> {
        let mut token = 0;
        // SAFETY: The name is NUL-terminated, and `token` is writable.
        let status = unsafe { notify_register_check(PRESSURE_LEVEL_NAME.as_ptr(), &raw mut token) };
        (status == 0).then_some(Self { token })
    }

    /// Returns a value of `OSThermalPressureLevel`.
    pub(crate) fn level(&self) -> Option<u64> {
        let mut level = 0;
        // SAFETY: The token is registered, and `level` is writable.
        let status = unsafe { notify_get_state(self.token, &raw mut level) };
        (status == 0).then_some(level)
    }
}

impl Drop for ThermalMonitor {
    fn drop(&mut self) {
        // SAFETY: The token is registered and is not used again.
        unsafe { notify_cancel(self.token) };
    }
}
