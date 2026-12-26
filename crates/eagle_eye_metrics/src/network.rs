//! Traffic per network interface.

use std::{
    collections::HashMap,
    ffi::c_void,
    mem,
    net::Ipv4Addr,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    ptr::{self, NonNull},
    sync::Arc,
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
    pub name: Arc<str>,
    /// The name that System Settings shows, such as "Wi-Fi".
    pub display_name: Option<Arc<str>>,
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
    interfaces: Vec<KnownInterface>,
    display_names: HashMap<String, Arc<str>>,
    /// A socket for questions about interfaces. It sends no data.
    socket: Option<OwnedFd>,
}

/// An interface that the previous sample contained.
struct KnownInterface {
    name: Arc<str>,
    display_name: Option<Arc<str>>,
    counters: ByteCounters,
}

impl NetworkCollector {
    pub(crate) fn new() -> Self {
        Self {
            buffer: Vec::new(),
            interfaces: Vec::new(),
            display_names: display_names(),
            socket: open_socket(),
        }
    }

    /// Returns the traffic. The first call sets the baseline, so its rates are
    /// zero.
    pub(crate) fn sample(&mut self, elapsed: Duration) -> NetworkSample {
        let mut sample = NetworkSample::default();
        let mut known = mem::take(&mut self.interfaces);
        for (name, counters) in read_counters(&mut self.buffer) {
            let name = sysctl::text(&name);
            // The kernel keeps the order of the interfaces, so the search ends
            // at the first element in most cases.
            let position = known
                .iter()
                .position(|interface| interface.name.as_bytes() == name);
            let (interface, rates) = match position {
                Some(position) => {
                    let mut interface = known.remove(position);
                    let previous = mem::replace(&mut interface.counters, counters);
                    (interface, counters.rates_since(previous, elapsed))
                }
                None => (self.describe(name, counters), ByteRates::default()),
            };
            if interface.name.starts_with(ADAPTER_PREFIX) {
                sample.receive_rate += rates.inbound;
                sample.send_rate += rates.outbound;
                sample.received_total += counters.inbound;
                sample.sent_total += counters.outbound;
            }
            if counters.inbound + counters.outbound > 0 {
                sample.interfaces.push(Interface {
                    name: Arc::clone(&interface.name),
                    display_name: interface.display_name.clone(),
                    address: self
                        .socket
                        .as_ref()
                        .and_then(|socket| address(socket, &interface.name)),
                    receive_rate: rates.inbound,
                    send_rate: rates.outbound,
                    received_total: counters.inbound,
                    sent_total: counters.outbound,
                });
            }
            self.interfaces.push(interface);
        }
        // Totals change slowly, so this order keeps rows from jumping around.
        sample.interfaces.sort_by_key(|interface| {
            std::cmp::Reverse(interface.received_total + interface.sent_total)
        });
        sample
    }

    fn describe(&self, name: &[u8], counters: ByteCounters) -> KnownInterface {
        let name = String::from_utf8_lossy(name);
        KnownInterface {
            display_name: self.display_names.get(&*name).cloned(),
            name: name.into(),
            counters,
        }
    }
}

type InterfaceName = [libc::c_char; libc::IFNAMSIZ];

/// Returns the byte counters of every interface except loopback.
///
/// The routing message list (`NET_RT_IFLIST2`) is more common, but macOS
/// truncates its counters to 32 bits for apps without an entitlement.
fn read_counters(buffer: &mut Vec<u8>) -> Vec<(InterfaceName, ByteCounters)> {
    let mut mib = [
        libc::CTL_NET,
        libc::PF_LINK,
        libc::NETLINK_GENERIC,
        libc::IFMIB_IFALLDATA,
        0,
        libc::IFDATA_GENERAL,
    ];
    match sysctl::read_list(&mut mib, buffer) {
        Ok(records) => parse_interfaces(records),
        Err(error) => {
            log::warn!("Cannot read network counters: {error}");
            Vec::new()
        }
    }
}

fn parse_interfaces(records: &[u8]) -> Vec<(InterfaceName, ByteCounters)> {
    sysctl::records::<libc::ifmibdata>(records)
        .filter(|interface| {
            interface.ifmd_flags & libc::IFF_LOOPBACK as u32 == 0 && interface.ifmd_name[0] != 0
        })
        .map(|interface| {
            (
                interface.ifmd_name,
                ByteCounters {
                    inbound: interface.ifmd_data.ifi_ibytes,
                    outbound: interface.ifmd_data.ifi_obytes,
                },
            )
        })
        .collect()
}

fn open_socket() -> Option<OwnedFd> {
    // SAFETY: The call has no memory safety preconditions.
    let socket = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0) };
    // SAFETY: The socket is open, and nothing else owns it.
    (socket >= 0).then(|| unsafe { OwnedFd::from_raw_fd(socket) })
}

/// Returns the first IPv4 address of an interface.
///
/// The more common function `getifaddrs` lists all addresses of all interfaces,
/// which takes several times as long.
fn address(socket: &OwnedFd, name: &str) -> Option<Ipv4Addr> {
    // SAFETY: Zero is a valid value for every field.
    let mut request: libc::ifreq = unsafe { mem::zeroed() };
    // The last byte stays zero to end the name.
    if name.len() >= request.ifr_name.len() {
        return None;
    }
    for (target, &byte) in request.ifr_name.iter_mut().zip(name.as_bytes()) {
        *target = byte as libc::c_char;
    }
    // SAFETY: The request requires a pointer to an `ifreq`.
    let status = unsafe { libc::ioctl(socket.as_raw_fd(), libc::SIOCGIFADDR, &mut request) };
    if status != 0 {
        return None;
    }
    // SAFETY: On success, the kernel stored an IPv4 socket address. Both
    // address structures have the same size.
    let address = unsafe {
        ptr::read_unaligned((&raw const request.ifr_ifru.ifru_addr).cast::<libc::sockaddr_in>())
    };
    Some(Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr)))
}

#[link(name = "SystemConfiguration", kind = "framework")]
unsafe extern "C" {
    fn SCNetworkInterfaceCopyAll() -> *mut CFArray<CFType>;
    fn SCNetworkInterfaceGetBSDName(interface: *const c_void) -> *const CFString;
    fn SCNetworkInterfaceGetLocalizedDisplayName(interface: *const c_void) -> *const CFString;
}

/// Returns the names that System Settings shows, keyed by kernel name.
fn display_names() -> HashMap<String, Arc<str>> {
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
                        .to_string()
                        .into(),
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
                .all(|interface| &*interface.name != "lo0")
        );
    }

    #[test]
    fn finds_the_address_of_an_interface() {
        let socket = open_socket().unwrap();
        assert_eq!(address(&socket, "lo0"), Some(Ipv4Addr::LOCALHOST));
        assert_eq!(address(&socket, "missing0"), None);
        assert_eq!(address(&socket, "a_name_that_is_too_long"), None);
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
