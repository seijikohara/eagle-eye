//! System and process metrics for Macs with Apple silicon.
//!
//! [`Sampler`] reads kernel counters directly through Mach, `sysctl`,
//! `libproc`, and the I/O Registry. It never starts a helper command, and it
//! does not require administrator rights.
//!
//! Each call to [`Sampler::sample`] returns a [`Snapshot`]. Rates in a snapshot
//! are averages since the previous call. A reading that the current Mac does
//! not provide is `None`, so callers can tell "zero" from "unavailable".
//!
//! [`SystemConfiguration::read`] describes the hardware and the system software
//! on demand.
//!
//! ```no_run
//! use std::{thread, time::Duration};
//!
//! use eagle_eye_metrics::Sampler;
//!
//! let mut sampler = Sampler::new();
//! thread::sleep(Duration::from_secs(1));
//! let snapshot = sampler.sample();
//! println!("CPU: {:.0}%", snapshot.cpu.total.busy_percent());
//! ```

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
compile_error!("eagle_eye_metrics supports only Macs with Apple silicon");

mod configuration;
mod cpu;
mod disk;
mod gpu;
mod host;
mod memory;
mod network;
mod power;
mod process;
mod rate;
mod sampler;
mod sys;

pub use configuration::SystemConfiguration;
pub use cpu::{CoreCluster, CoreGroup, CpuLoad, CpuSample};
pub use disk::{DiskSample, Drive, Volume};
pub use gpu::GpuSample;
pub use host::HostInfo;
pub use memory::{MemoryPressure, MemorySample};
pub use network::{Interface, InterfaceInfo, InterfaceKind, NetworkSample};
pub use power::{Battery, PowerSample, ThermalPressure};
pub use process::{
    ProcessDetails, ProcessId, ProcessIdentity, ProcessSample, ProcessState, ProcessTraffic,
    ProcessUsage, Termination, process_details, terminate,
};
pub use sampler::{Sampler, Snapshot};
