//! Traffic per network interface.

use std::{
    collections::HashMap,
    mem,
    net::Ipv4Addr,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    ptr,
    sync::Arc,
    time::Duration,
};

use crate::{
    rate::{Counters, Rates},
    sys::{network_interfaces, sysctl},
};

/// The interface name prefix for built-in and external network adapters.
///
/// Totals include only these interfaces. Traffic on tunnels and bridges also
/// passes through an adapter, so including them would count it twice.
const ADAPTER_PREFIX: &str = "en";

/// `SIOCGIFMEDIA` from `sys/sockio.h`. The number contains the size of the
/// request.
const SIOCGIFMEDIA: libc::c_ulong = 0xc02c_6938;
/// `IFM_AVALID` from `net/if_media.h`: the interface reports its link.
const LINK_IS_KNOWN: i32 = 1;
/// `IFM_ACTIVE` from `net/if_media.h`: the interface has a link.
const LINK_IS_ACTIVE: i32 = 2;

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

/// A network interface that System Settings shows, with or without traffic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InterfaceInfo {
    /// The kernel name, such as `en0`.
    pub name: Arc<str>,
    /// The name that System Settings shows, such as "Wi-Fi". Two adapters of
    /// the same type can have the same name.
    pub display_name: Arc<str>,
    /// What the interface connects to.
    pub kind: InterfaceKind,
    /// Whether the interface has a link, such as a connected cable or a Wi-Fi
    /// network. `None` if the interface does not report it.
    pub is_active: Option<bool>,
}

/// What a network interface connects to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterfaceKind {
    /// A Wi-Fi network.
    WiFi,
    /// A cable. Many adapters and docks present themselves as Ethernet.
    Ethernet,
    /// Other interfaces of the Mac, which the bridge combines.
    Bridge,
    /// Anything else, such as a modem.
    Other,
}

impl InterfaceKind {
    /// Maps the interface types of the `SystemConfiguration` framework.
    fn of(interface_type: Option<&str>) -> Self {
        match interface_type {
            Some("IEEE80211") => Self::WiFi,
            Some("Ethernet") => Self::Ethernet,
            Some("Bridge") => Self::Bridge,
            _ => Self::Other,
        }
    }
}

/// Returns the interfaces that System Settings shows.
pub(crate) fn interfaces() -> Vec<InterfaceInfo> {
    let socket = open_socket();
    network_interfaces::list()
        .into_iter()
        .map(|interface| InterfaceInfo {
            kind: InterfaceKind::of(interface.kind.as_deref()),
            is_active: socket
                .as_ref()
                .and_then(|socket| is_link_active(socket, &interface.name)),
            name: interface.name.into(),
            display_name: interface.display_name,
        })
        .collect()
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
    counters: Counters,
}

impl NetworkCollector {
    pub(crate) fn new() -> Self {
        Self {
            buffer: Vec::new(),
            interfaces: Vec::new(),
            display_names: network_interfaces::list()
                .into_iter()
                .map(|interface| (interface.name, interface.display_name))
                .collect(),
            socket: open_socket(),
        }
    }

    /// Returns the traffic. The first call sets the baseline, so its rates are
    /// zero.
    pub(crate) fn sample(&mut self, elapsed: Duration) -> NetworkSample {
        let counters = read_counters(&mut self.buffer);
        self.measure(counters, elapsed)
    }

    /// Returns the traffic since the previous counters of each interface.
    fn measure(
        &mut self,
        counters: Vec<(InterfaceName, Counters)>,
        elapsed: Duration,
    ) -> NetworkSample {
        let mut sample = NetworkSample::default();
        let mut known = mem::take(&mut self.interfaces);
        for (name, counters) in counters {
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
                None => (self.describe(name, counters), Rates::default()),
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

    fn describe(&self, name: &[u8], counters: Counters) -> KnownInterface {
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
fn read_counters(buffer: &mut Vec<u8>) -> Vec<(InterfaceName, Counters)> {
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

fn parse_interfaces(records: &[u8]) -> Vec<(InterfaceName, Counters)> {
    sysctl::records::<libc::ifmibdata>(records)
        .filter(|interface| {
            interface.ifmd_flags & libc::IFF_LOOPBACK as u32 == 0 && interface.ifmd_name[0] != 0
        })
        .map(|interface| {
            (
                interface.ifmd_name,
                Counters {
                    inbound: interface.ifmd_data.ifi_ibytes,
                    outbound: interface.ifmd_data.ifi_obytes,
                },
            )
        })
        .collect()
}

/// Returns a name in the form of a kernel request. `None` if it is too long.
fn interface_name(name: &str) -> Option<InterfaceName> {
    let mut buffer = [0; libc::IFNAMSIZ];
    // The last byte stays zero to end the name.
    if name.len() >= buffer.len() {
        return None;
    }
    for (target, &byte) in buffer.iter_mut().zip(name.as_bytes()) {
        *target = byte as libc::c_char;
    }
    Some(buffer)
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
    request.ifr_name = interface_name(name)?;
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

/// `struct ifmediareq` from `net/if.h`.
#[repr(C, packed(4))]
struct MediaRequest {
    name: InterfaceName,
    current: i32,
    mask: i32,
    status: i32,
    active: i32,
    /// The number of elements in `media_types`.
    count: i32,
    media_types: *mut i32,
}

const _: () = {
    assert!(size_of::<MediaRequest>() == 44);
    assert!(size_of::<MediaRequest>() as libc::c_ulong == (SIOCGIFMEDIA >> 16) & 0x1fff);
    assert!(mem::offset_of!(MediaRequest, status) == 24);
};

/// Returns whether an interface has a link. `None` if it does not report it.
///
/// The flag `IFF_RUNNING` does not answer the question. An adapter without a
/// cable also has it.
fn is_link_active(socket: &OwnedFd, name: &str) -> Option<bool> {
    let mut request = MediaRequest {
        name: interface_name(name)?,
        current: 0,
        mask: 0,
        status: 0,
        active: 0,
        count: 0,
        media_types: ptr::null_mut(),
    };
    // SAFETY: The request requires a pointer to an `ifmediareq`. The kernel
    // writes no media types, because the list has space for none.
    let result = unsafe { libc::ioctl(socket.as_raw_fd(), SIOCGIFMEDIA, &raw mut request) };
    if result != 0 {
        return None;
    }
    link_state(request.status)
}

fn link_state(status: i32) -> Option<bool> {
    (status & LINK_IS_KNOWN != 0).then_some(status & LINK_IS_ACTIVE != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_an_incomplete_record() {
        assert!(parse_interfaces(&[1; 8]).is_empty());
        assert!(parse_interfaces(&[]).is_empty());
    }

    /// Returns the record of the kernel for an interface.
    fn record(name: &str, received: u64, sent: u64) -> Vec<u8> {
        // SAFETY: Zero is a valid value for every field.
        let mut data: libc::ifmibdata = unsafe { mem::zeroed() };
        data.ifmd_name = interface_name(name).unwrap();
        data.ifmd_data.ifi_ibytes = received;
        data.ifmd_data.ifi_obytes = sent;
        // SAFETY: The structure is readable for its full size, and a zeroed
        // structure has no uninitialized bytes.
        unsafe {
            std::slice::from_raw_parts((&raw const data).cast::<u8>(), size_of_val(&data)).to_vec()
        }
    }

    #[test]
    fn measures_each_adapter_since_the_previous_sample() {
        let mut collector = NetworkCollector {
            buffer: Vec::new(),
            interfaces: Vec::new(),
            display_names: HashMap::from([("en0".to_owned(), "Wi-Fi".into())]),
            socket: None,
        };
        let mut measure = |records: [Vec<u8>; 3]| {
            let counters = parse_interfaces(&records.concat());
            collector.measure(counters, Duration::from_secs(2))
        };
        let first = measure([
            record("en0", 9_000, 700),
            record("en1", 0, 0),
            record("utun0", 8_000, 600),
        ]);
        assert_eq!((first.receive_rate, first.send_rate), (0.0, 0.0));
        assert_eq!((first.received_total, first.sent_total), (9_000, 700));

        let second = measure([
            record("en0", 10_000, 720),
            record("en1", 0, 0),
            record("utun0", 8_900, 610),
        ]);
        assert_eq!((second.receive_rate, second.send_rate), (500.0, 10.0));
        assert_eq!((second.received_total, second.sent_total), (10_000, 720));
        let interfaces: Vec<_> = second
            .interfaces
            .iter()
            .map(|interface| {
                let rates = (interface.receive_rate, interface.send_rate);
                (&*interface.name, interface.display_name.as_deref(), rates)
            })
            .collect();
        assert_eq!(
            interfaces,
            [
                ("en0", Some("Wi-Fi"), (500.0, 10.0)),
                ("utun0", None, (450.0, 5.0)),
            ]
        );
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
    fn reads_the_link_state() {
        assert_eq!(link_state(LINK_IS_KNOWN | LINK_IS_ACTIVE), Some(true));
        assert_eq!(link_state(LINK_IS_KNOWN), Some(false));
        assert_eq!(link_state(LINK_IS_ACTIVE), None);

        let socket = open_socket().unwrap();
        assert_eq!(is_link_active(&socket, "missing0"), None);
        assert_eq!(is_link_active(&socket, "a_name_that_is_too_long"), None);
    }

    #[test]
    fn maps_interface_types() {
        assert_eq!(InterfaceKind::of(Some("IEEE80211")), InterfaceKind::WiFi);
        assert_eq!(InterfaceKind::of(Some("Ethernet")), InterfaceKind::Ethernet);
        assert_eq!(InterfaceKind::of(Some("Bridge")), InterfaceKind::Bridge);
        assert_eq!(InterfaceKind::of(Some("PPP")), InterfaceKind::Other);
        assert_eq!(InterfaceKind::of(None), InterfaceKind::Other);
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
