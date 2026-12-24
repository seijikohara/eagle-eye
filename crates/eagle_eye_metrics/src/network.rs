//! Traffic per network interface.

use std::{
    collections::HashMap,
    ffi::{CStr, c_void},
    net::Ipv4Addr,
    ptr::{self, NonNull},
    time::Duration,
};

use objc2_core_foundation::{CFArray, CFRetained, CFString, CFType};

use crate::{
    rate::{ByteCounters, ByteRates},
    sys::sysctl,
};

/// The interface name prefix for built-in and external network adapters.
///
/// Totals include only these interfaces. Traffic on tunnels and bridges also
/// passes through an adapter, so including them would count it twice.
const ADAPTER_PREFIX: &str = "en";

/// Network activity since the previous sample.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetworkSample {
    /// Bytes received per second, across all adapters.
    pub receive_rate: f64,
    /// Bytes sent per second, across all adapters.
    pub send_rate: f64,
    /// Bytes received since startup, across all adapters.
    pub received_total: u64,
    /// Bytes sent since startup, across all adapters.
    pub sent_total: u64,
    /// Interfaces that carried traffic since startup, busiest first.
    pub interfaces: Vec<Interface>,
}

/// A network interface.
#[derive(Clone, Debug, PartialEq)]
pub struct Interface {
    /// The kernel name, such as `en0`.
    pub name: String,
    /// The name that System Settings shows, such as "Wi-Fi".
    pub display_name: Option<String>,
    /// The first IPv4 address, if the interface has one.
    pub address: Option<Ipv4Addr>,
    /// Bytes received per second.
    pub receive_rate: f64,
    /// Bytes sent per second.
    pub send_rate: f64,
    /// Bytes received since startup.
    pub received_total: u64,
    /// Bytes sent since startup.
    pub sent_total: u64,
}

pub(crate) struct NetworkCollector {
    buffer: Vec<u8>,
    previous: HashMap<String, ByteCounters>,
    display_names: HashMap<String, String>,
}

impl NetworkCollector {
    pub(crate) fn new() -> Self {
        let mut collector = Self {
            buffer: Vec::new(),
            previous: HashMap::new(),
            display_names: display_names(),
        };
        collector.previous = collector.read_counters().into_iter().collect();
        collector
    }

    pub(crate) fn sample(&mut self, elapsed: Duration) -> NetworkSample {
        let current = self.read_counters();
        let addresses = addresses();
        let mut sample = NetworkSample::default();
        for (name, counters) in &current {
            let rates = self
                .previous
                .get(name)
                .map_or_else(ByteRates::default, |&previous| {
                    counters.rates_since(previous, elapsed)
                });
            if name.starts_with(ADAPTER_PREFIX) {
                sample.receive_rate += rates.inbound;
                sample.send_rate += rates.outbound;
                sample.received_total += counters.inbound;
                sample.sent_total += counters.outbound;
            }
            if counters.inbound + counters.outbound > 0 {
                sample.interfaces.push(Interface {
                    name: name.clone(),
                    display_name: self.display_names.get(name).cloned(),
                    address: addresses.get(name).copied(),
                    receive_rate: rates.inbound,
                    send_rate: rates.outbound,
                    received_total: counters.inbound,
                    sent_total: counters.outbound,
                });
            }
        }
        // Totals change slowly, so this order keeps rows from jumping around.
        sample.interfaces.sort_by_key(|interface| {
            std::cmp::Reverse(interface.received_total + interface.sent_total)
        });
        self.previous = current.into_iter().collect();
        sample
    }

    /// Returns the byte counters of every interface except loopback.
    ///
    /// The routing message list (`NET_RT_IFLIST2`) is more common, but macOS
    /// truncates its counters to 32 bits for apps without an entitlement.
    fn read_counters(&mut self) -> Vec<(String, ByteCounters)> {
        let mut mib = [
            libc::CTL_NET,
            libc::PF_LINK,
            libc::NETLINK_GENERIC,
            libc::IFMIB_IFALLDATA,
            0,
            libc::IFDATA_GENERAL,
        ];
        match sysctl::read_list(&mut mib, &mut self.buffer) {
            Ok(records) => parse_interfaces(records),
            Err(error) => {
                log::warn!("Cannot read network counters: {error}");
                Vec::new()
            }
        }
    }
}

fn parse_interfaces(records: &[u8]) -> Vec<(String, ByteCounters)> {
    sysctl::records::<libc::ifmibdata>(records)
        .filter_map(|interface| {
            if interface.ifmd_flags & libc::IFF_LOOPBACK as u32 != 0 {
                return None;
            }
            let name: String = interface
                .ifmd_name
                .iter()
                .take_while(|&&character| character != 0)
                .map(|&character| char::from(character as u8))
                .collect();
            let counters = ByteCounters {
                inbound: interface.ifmd_data.ifi_ibytes,
                outbound: interface.ifmd_data.ifi_obytes,
            };
            (!name.is_empty()).then_some((name, counters))
        })
        .collect()
}

fn addresses() -> HashMap<String, Ipv4Addr> {
    let mut addresses = HashMap::new();
    let mut list = ptr::null_mut();
    // SAFETY: `list` is writable. A successful call transfers ownership of the
    // list, which `freeifaddrs` releases below.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return addresses;
    }
    let mut cursor = list;
    // SAFETY: Each node stays valid until `freeifaddrs`.
    while let Some(node) = unsafe { cursor.as_ref() } {
        cursor = node.ifa_next;
        // SAFETY: A non-null address points to a valid `sockaddr`.
        let Some(address) = (unsafe { node.ifa_addr.as_ref() }) else {
            continue;
        };
        if i32::from(address.sa_family) != libc::AF_INET {
            continue;
        }
        // SAFETY: The address family identifies the structure, and the name is
        // NUL-terminated.
        let (name, address) = unsafe {
            (
                CStr::from_ptr(node.ifa_name).to_string_lossy().into_owned(),
                ptr::read_unaligned(node.ifa_addr.cast::<libc::sockaddr_in>()),
            )
        };
        addresses
            .entry(name)
            .or_insert_with(|| Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr)));
    }
    // SAFETY: `list` came from `getifaddrs`, and no reference to it remains.
    unsafe { libc::freeifaddrs(list) };
    addresses
}

#[link(name = "SystemConfiguration", kind = "framework")]
unsafe extern "C" {
    fn SCNetworkInterfaceCopyAll() -> *mut CFArray<CFType>;
    fn SCNetworkInterfaceGetBSDName(interface: *const c_void) -> *const CFString;
    fn SCNetworkInterfaceGetLocalizedDisplayName(interface: *const c_void) -> *const CFString;
}

/// Returns the names that System Settings shows, keyed by kernel name.
fn display_names() -> HashMap<String, String> {
    // SAFETY: The function returns an owned array or null.
    let Some(interfaces) = NonNull::new(unsafe { SCNetworkInterfaceCopyAll() })
        .map(|interfaces| unsafe { CFRetained::from_raw(interfaces) })
    else {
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
                        .to_string(),
                ))
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_an_incomplete_record() {
        assert!(parse_interfaces(&[1; 8]).is_empty());
        assert!(parse_interfaces(&[]).is_empty());
    }

    #[test]
    fn excludes_loopback() {
        let sample = NetworkCollector::new().sample(Duration::from_secs(1));
        assert!(
            sample
                .interfaces
                .iter()
                .all(|interface| interface.name != "lo0")
        );
    }

    #[test]
    fn totals_cover_only_adapters() {
        let sample = NetworkCollector::new().sample(Duration::from_secs(1));
        let received: u64 = sample
            .interfaces
            .iter()
            .filter(|interface| interface.name.starts_with(ADAPTER_PREFIX))
            .map(|interface| interface.received_total)
            .sum();
        assert_eq!(sample.received_total, received);
    }
}
