//! Network interfaces from the `SystemConfiguration` framework.

use std::{ffi::c_void, sync::Arc};

use objc2_core_foundation::{CFArray, CFString, CFType};

use super::owned;

#[link(name = "SystemConfiguration", kind = "framework")]
unsafe extern "C" {
    fn SCNetworkInterfaceCopyAll() -> *mut CFArray<CFType>;
    fn SCNetworkInterfaceGetBSDName(interface: *const c_void) -> *const CFString;
    fn SCNetworkInterfaceGetInterfaceType(interface: *const c_void) -> *const CFString;
    fn SCNetworkInterfaceGetLocalizedDisplayName(interface: *const c_void) -> *const CFString;
}

/// A network interface that System Settings shows.
#[derive(Debug)]
pub(crate) struct NetworkInterface {
    /// The kernel name, such as `en0`.
    pub(crate) name: String,
    pub(crate) display_name: Arc<str>,
    /// The interface type, such as "IEEE80211".
    pub(crate) kind: Option<String>,
}

/// Returns the interfaces that System Settings shows. The list does not contain
/// tunnels and other interfaces that macOS creates for itself.
pub(crate) fn list() -> Vec<NetworkInterface> {
    // SAFETY: The function returns an owned array or null.
    let Some(interfaces) = (unsafe { owned(SCNetworkInterfaceCopyAll()) }) else {
        return Vec::new();
    };
    interfaces
        .iter()
        .filter_map(|interface| {
            let interface = &raw const *interface;
            // SAFETY: The interface is alive for the whole closure. Each
            // function returns a borrowed string or null.
            let (name, display_name, kind) = unsafe {
                (
                    SCNetworkInterfaceGetBSDName(interface.cast()).as_ref()?,
                    SCNetworkInterfaceGetLocalizedDisplayName(interface.cast()).as_ref()?,
                    SCNetworkInterfaceGetInterfaceType(interface.cast()).as_ref(),
                )
            };
            Some(NetworkInterface {
                name: name.to_string(),
                display_name: display_name.to_string().into(),
                kind: kind.map(ToString::to_string),
            })
        })
        .collect()
}
