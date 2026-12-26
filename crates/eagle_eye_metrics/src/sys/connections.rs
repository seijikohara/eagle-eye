//! Traffic of each process from the `NetworkStatistics` framework.
//!
//! macOS has no public interface for this value. `nettop` uses the same
//! undocumented framework. If the framework or a symbol is missing, the
//! reading is unavailable.

use std::{
    cell::Cell,
    collections::HashMap,
    ffi::{CStr, c_void},
    mem,
    ptr::{self, NonNull},
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    time::Duration,
};

use block2::{Block, RcBlock};
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType};

use super::dynamic_library::DynamicLibrary;
use crate::rate::Counters;

const LIBRARY: &CStr =
    c"/System/Library/PrivateFrameworks/NetworkStatistics.framework/NetworkStatistics";
const LOOPBACK: &CStr = c"lo0";
/// The index that means that the interface is unknown.
const NO_INTERFACE: i64 = 0;

/// The longest time to wait for the counters. A query usually takes 1 to 8 ms.
/// Counters that arrive later become part of the next sample.
const TIMEOUT: Duration = Duration::from_millis(100);

type Connection = NonNull<c_void>;
/// The object that observes the connections.
#[derive(Clone, Copy)]
#[repr(transparent)]
struct Manager(NonNull<c_void>);

// SAFETY: Apple does not document the rules for threads. The code assumes that
// the framework accepts calls from any thread, because the framework receives a
// queue for its own work.
unsafe impl Send for Manager {}

type AddedBlock = Block<dyn Fn(Connection, *mut c_void)>;
type CountersBlock = Block<dyn Fn(NonNull<CFDictionary>)>;
type DoneBlock = Block<dyn Fn()>;

#[derive(Clone, Copy)]
struct Functions {
    create: unsafe extern "C" fn(
        allocator: *const c_void,
        queue: &DispatchQueue,
        added: &AddedBlock,
    ) -> Option<Manager>,
    destroy: unsafe extern "C" fn(Manager),
    add_tcp: unsafe extern "C" fn(Manager),
    add_udp: unsafe extern "C" fn(Manager),
    query: unsafe extern "C" fn(Manager, done: &DoneBlock),
    set_counts_block: unsafe extern "C" fn(Connection, &CountersBlock),
    query_description: unsafe extern "C" fn(Connection),
}

impl Functions {
    fn load() -> Option<Self> {
        let library = DynamicLibrary::open(LIBRARY)?;
        // SAFETY: Apple publishes no header for this framework. The field types
        // follow the signatures that open source monitors such as Netiquette
        // use.
        unsafe {
            Some(Self {
                create: library.function(c"NStatManagerCreate")?,
                destroy: library.function(c"NStatManagerDestroy")?,
                add_tcp: library.function(c"NStatManagerAddAllTCP")?,
                add_udp: library.function(c"NStatManagerAddAllUDP")?,
                query: library.function(c"NStatManagerQueryAllSources")?,
                set_counts_block: library.function(c"NStatSourceSetCountsBlock")?,
                query_description: library.function(c"NStatSourceQueryDescription")?,
            })
        }
    }
}

/// The keys of the values that the framework reports for a connection.
struct Keys {
    pid: CFRetained<CFString>,
    interface: CFRetained<CFString>,
    adapter_bytes: [CFRetained<CFString>; 6],
    received: CFRetained<CFString>,
    sent: CFRetained<CFString>,
}

impl Keys {
    fn new() -> Self {
        Self {
            pid: CFString::from_static_str("processID"),
            interface: CFString::from_static_str("interface"),
            adapter_bytes: [
                "rxWiFiBytes",
                "txWiFiBytes",
                "rxWiredBytes",
                "txWiredBytes",
                "rxCellularBytes",
                "txCellularBytes",
            ]
            .map(CFString::from_static_str),
            received: CFString::from_static_str("rxBytes"),
            sent: CFString::from_static_str("txBytes"),
        }
    }
}

/// The state that the blocks on the queue share with the sampler.
struct Shared {
    keys: Keys,
    /// Whether connections inside the Mac count.
    includes_loopback: bool,
    loopback_index: i64,
    collected: Mutex<Collected>,
}

// SAFETY: The strings never change, and Core Foundation counts references
// atomically. A mutex protects all other data that changes.
unsafe impl Send for Shared {}
// SAFETY: See above.
unsafe impl Sync for Shared {}

/// What the monitor remembers about one connection.
struct ConnectionState {
    /// The latest counters. `None` before the first counters of a connection
    /// that is older than the monitor.
    previous: Cell<Option<Counters>>,
    /// Whether the connection used an interface other than loopback. `None`
    /// before the framework reported the interface.
    is_external: Cell<Option<bool>>,
}

#[derive(Default)]
struct Collected {
    /// Whether the connections that existed at the start have a baseline.
    has_baseline: bool,
    /// The bytes that each process transferred since the last call of
    /// [`ConnectionMonitor::take_traffic`].
    traffic: HashMap<i32, Counters>,
}

impl ConnectionState {
    /// Returns the state of a connection without a report. A new connection
    /// starts at zero. For a connection that is older than the monitor, the
    /// first counters are the baseline.
    fn unreported(is_new: bool) -> Self {
        Self {
            previous: Cell::new(is_new.then(Counters::default)),
            is_external: Cell::new(None),
        }
    }
}

impl Shared {
    fn collected(&self) -> MutexGuard<'_, Collected> {
        self.collected
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds the increase of the counters of one connection to its process.
    fn record(&self, values: &CFDictionary, connection: &ConnectionState) {
        // SAFETY: The framework uses string keys and `CFType` values.
        let values = unsafe { values.cast_unchecked::<CFString, CFType>() };
        let number = |key: &CFString| values.get(key)?.downcast::<CFNumber>().ok()?.as_i64();
        let bytes = |key: &CFString| number(key).and_then(|bytes| u64::try_from(bytes).ok());
        let (Some(inbound), Some(outbound)) = (bytes(&self.keys.received), bytes(&self.keys.sent))
        else {
            return;
        };
        let current = Counters { inbound, outbound };
        if connection.is_external.get().is_some() && connection.previous.get() == Some(current) {
            // Many connections transfer nothing between two queries. The code
            // then misses a change of the interface, but the next counters with
            // new bytes report it, unless they are the final ones.
            return;
        }
        // The first counters of a connection can arrive before its owner. The
        // next counters then contain the complete increase.
        let Some(pid) = number(&self.keys.pid)
            .and_then(|pid| i32::try_from(pid).ok())
            .filter(|&pid| pid > 0)
        else {
            return;
        };
        // The totals of the network adapters do not contain the traffic inside
        // the Mac either.
        match number(&self.keys.interface) {
            Some(index) if index != NO_INTERFACE => {
                connection
                    .is_external
                    .set(Some(index != self.loopback_index));
            }
            // The final counters of a connection do not contain the interface.
            _ => {
                if self
                    .keys
                    .adapter_bytes
                    .iter()
                    .any(|key| bytes(key).is_some_and(|bytes| bytes > 0))
                {
                    connection.is_external.set(Some(true));
                }
            }
        }
        if connection.is_external.get() != Some(true) && !self.includes_loopback {
            return;
        }
        let Some(previous) = connection.previous.replace(Some(current)) else {
            return;
        };
        let increase = current.increase_since(previous);
        if increase != Counters::default() {
            *self.collected().traffic.entry(pid).or_default() += increase;
        }
    }
}

/// Observes the TCP and UDP connections of the current user. macOS shows the
/// connections of other users only to its own tools.
pub(crate) struct ConnectionMonitor {
    functions: Functions,
    manager: Manager,
    /// The queue on which the framework calls all blocks.
    queue: DispatchRetained<DispatchQueue>,
    shared: Arc<Shared>,
}

impl ConnectionMonitor {
    /// Starts to count the traffic of all interfaces except loopback.
    pub(crate) fn start() -> Option<Self> {
        Self::start_with_loopback(false)
    }

    fn start_with_loopback(includes_loopback: bool) -> Option<Self> {
        let functions = Functions::load()?;
        let shared = Arc::new(Shared {
            keys: Keys::new(),
            includes_loopback,
            // SAFETY: The name is NUL-terminated.
            loopback_index: i64::from(unsafe { libc::if_nametoindex(LOOPBACK.as_ptr()) }),
            collected: Mutex::default(),
        });
        let queue = DispatchQueue::new("io.github.seijikohara.eagle-eye.connections", None);
        let added = {
            let shared = Arc::clone(&shared);
            RcBlock::new(move |connection: Connection, _: *mut c_void| {
                let shared = Arc::clone(&shared);
                let state = ConnectionState::unreported(shared.collected().has_baseline);
                let record = RcBlock::new(move |values: NonNull<CFDictionary>| {
                    // SAFETY: The dictionary is valid during the call.
                    shared.record(unsafe { values.as_ref() }, &state);
                });
                // SAFETY: The connection is valid during the call. The framework
                // copies the block and calls it only on the serial queue, so no
                // two calls use the cell at the same time. When a connection
                // ends, the framework reports its final counters.
                unsafe {
                    (functions.set_counts_block)(connection, &record);
                    // Without this request, the framework reports no counters.
                    (functions.query_description)(connection);
                }
            })
        };
        // SAFETY: A missing allocator selects the default allocator. The
        // framework retains the queue and copies the block.
        let manager = unsafe { (functions.create)(ptr::null(), &queue, &added) }?;
        let monitor = Self {
            functions,
            manager,
            queue,
            shared,
        };
        // SAFETY: The manager is valid until `drop`.
        unsafe {
            (functions.add_tcp)(manager);
            (functions.add_udp)(manager);
        }
        monitor.query();
        Some(monitor)
    }

    /// Returns the bytes that each process transferred since the last call.
    pub(crate) fn take_traffic(&self) -> HashMap<i32, Counters> {
        self.query();
        mem::take(&mut self.shared.collected().traffic)
    }

    /// Requests the counters of all connections and waits for them.
    fn query(&self) {
        let (sender, receiver) = mpsc::sync_channel(1);
        let shared = Arc::clone(&self.shared);
        let done = RcBlock::new(move || {
            // The framework calls this block after the blocks of all counters,
            // so every connection that existed at the start has a baseline. The
            // counters can arrive after the timeout.
            shared.collected().has_baseline = true;
            // The receiver is gone after a timeout.
            let _ = sender.try_send(());
        });
        // SAFETY: The manager is valid until `drop`. The framework copies the
        // block.
        unsafe { (self.functions.query)(self.manager, &done) };
        if receiver.recv_timeout(TIMEOUT).is_err() {
            log::debug!("The connection counters arrive late");
        }
    }
}

impl Drop for ConnectionMonitor {
    fn drop(&mut self) {
        // No block runs while the queue executes this call.
        let (destroy, manager) = (self.functions.destroy, self.manager);
        self.queue.exec_sync(move || {
            // SAFETY: Nothing uses the manager after this call.
            unsafe { destroy(manager) };
        });
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        thread,
    };

    use super::*;

    fn exchange(bytes: usize) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let sender = thread::spawn(move || {
            TcpStream::connect(address)
                .unwrap()
                .write_all(&vec![0; bytes])
                .unwrap();
        });
        let mut received = Vec::new();
        listener
            .accept()
            .unwrap()
            .0
            .read_to_end(&mut received)
            .unwrap();
        sender.join().unwrap();
        assert_eq!(received.len(), bytes);
    }

    fn own_traffic(monitor: &ConnectionMonitor) -> Counters {
        monitor
            .take_traffic()
            .remove(&(std::process::id() as i32))
            .unwrap_or_default()
    }

    /// Reports `reports` for one connection and returns the traffic. The
    /// interface with the index 1 is loopback.
    fn record(is_new: bool, reports: &[&[(&'static str, i64)]]) -> HashMap<i32, Counters> {
        let shared = Shared {
            keys: Keys::new(),
            includes_loopback: false,
            loopback_index: 1,
            collected: Mutex::default(),
        };
        let connection = ConnectionState::unreported(is_new);
        for values in reports {
            let values: Vec<_> = values
                .iter()
                .map(|&(key, value)| (CFString::from_static_str(key), CFNumber::new_i64(value)))
                .collect();
            let (keys, numbers): (Vec<_>, Vec<_>) =
                values.iter().map(|(key, value)| (&**key, &**value)).unzip();
            shared.record(
                CFDictionary::from_slices(&keys, &numbers).as_opaque(),
                &connection,
            );
        }
        mem::take(&mut shared.collected().traffic)
    }

    #[test]
    fn adds_only_new_bytes() {
        let report = |received, sent| {
            [
                ("processID", 7),
                ("interface", 5),
                ("rxBytes", received),
                ("txBytes", sent),
            ]
        };
        let traffic = |is_new| {
            let reports = [report(300, 20), report(300, 20), report(310, 25)];
            record(is_new, &reports.each_ref().map(|report| &report[..]))
        };
        let expected = |inbound, outbound| HashMap::from([(7, Counters { inbound, outbound })]);
        assert_eq!(traffic(true), expected(310, 25));
        // The older bytes of a connection do not belong to the first sample.
        assert_eq!(traffic(false), expected(10, 5));
    }

    #[test]
    fn remembers_the_interface_from_before_the_first_byte() {
        // The final counters of a connection do not contain the interface.
        let last = [("processID", 7), ("rxBytes", 300), ("txBytes", 20)];
        let first = |interface| {
            [
                ("processID", 7),
                ("interface", interface),
                ("rxBytes", 0),
                ("txBytes", 0),
            ]
        };
        let expected = Counters {
            inbound: 300,
            outbound: 20,
        };
        assert_eq!(
            record(true, &[&first(5), &last]),
            HashMap::from([(7, expected)])
        );
        assert_eq!(record(true, &[&first(1), &last]), HashMap::new());
    }

    #[test]
    fn counts_connections_that_already_ended() {
        const BYTES: usize = 300_000;
        // A test cannot depend on an external server.
        let monitor = ConnectionMonitor::start_with_loopback(true).unwrap();
        exchange(BYTES);
        let traffic = own_traffic(&monitor);
        assert!(traffic.inbound >= BYTES as u64, "{traffic:?}");
        assert!(traffic.outbound >= BYTES as u64, "{traffic:?}");
        // Each call returns only the traffic since the previous call. The other
        // tests of this process transfer less data.
        let traffic = own_traffic(&monitor);
        assert!(traffic.inbound < BYTES as u64, "{traffic:?}");
    }

    #[test]
    fn ignores_traffic_inside_the_mac() {
        let monitor = ConnectionMonitor::start().unwrap();
        exchange(1_000);
        assert_eq!(own_traffic(&monitor), Counters::default());
    }

    #[test]
    fn starts_and_stops_repeatedly() {
        for _ in 0..20 {
            let monitor = ConnectionMonitor::start().unwrap();
            monitor.take_traffic();
        }
    }
}
