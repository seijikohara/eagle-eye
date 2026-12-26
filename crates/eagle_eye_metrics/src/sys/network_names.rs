//! Names of the network interfaces from the `SystemConfiguration` framework.

use std::{collections::HashMap, ffi::c_void, sync::Arc};

use objc2_core_foundation::{CFArray, CFString, CFType};

use super::owned;

#[link(name = "SystemConfiguration", kind = "framework")]
unsafe extern "C" {
    fn SCNetworkInterfaceCopyAll() -> *mut CFArray<CFType>;
    fn SCNetworkInterfaceGetBSDName(interface: *const c_void) -> *const CFString;
    fn SCNetworkInterfaceGetLocalizedDisplayName(interface: *const c_void) -> *const CFString;
}

/// Returns the names that System Settings shows, keyed by kernel name.
pub(crate) fn display_names() -> HashMap<String, Arc<str>> {
    // SAFETY: The function returns an owned array or null.
    let Some(interfaces) = (unsafe { owned(SCNetworkInterfaceCopyAll()) }) else {
        return HashMap::new();
    };
    interfaces
        .iter()
        .filter_map(|interface| {
            let interface: *const CFType = &*interface;
            // SAFETY: The interface is alive for the whole closure. Both
            // functions return a borrowed string or null.
            unsafe {
                Some((
                    SCNetworkInterfaceGetBSDName(interface.cast())
                        .as_ref()?
                        .to_string(),
                    SCNetworkInterfaceGetLocalizedDisplayName(interface.cast())
                        .as_ref()?
                        .to_string()
                        .into(),
                ))
            }
        })
        .collect()
}
