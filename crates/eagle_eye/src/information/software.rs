//! The state of macOS.

use objc2_core_foundation::CFBundle;
use objc2_foundation::NSProcessInfo;

/// `CPU_TYPE_X86_64` from `mach/machine.h`.
const INTEL_64_BIT: i32 = 0x0100_0007;

/// The state of macOS that belongs to no resource.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Software {
    /// The version for people, such as "Version 26.7 (Build 25G77)". It is the
    /// only source with the letter of a security update.
    pub version: String,
    pub is_low_power_mode_on: bool,
    /// Whether Rosetta is installed, so that the Mac can run apps for Intel
    /// processors.
    pub has_rosetta: bool,
}

/// Returns the state of macOS.
pub fn read() -> Software {
    let process = NSProcessInfo::processInfo();
    Software {
        version: process.operatingSystemVersionString().to_string(),
        is_low_power_mode_on: process.isLowPowerModeEnabled(),
        has_rosetta: CFBundle::is_architecture_loadable(INTEL_64_BIT),
    }
}
