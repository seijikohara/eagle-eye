//! Running processes and their resource use.

use std::{
    collections::HashMap,
    ffi::{CStr, c_void},
    io,
    mem::{self, MaybeUninit, offset_of},
    path::Path,
    ptr,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::{
    host::system_time,
    rate::ByteCounters,
    rate::per_second,
    sys::connections::ConnectionMonitor,
    sys::{
        self,
        sysctl::{self, PlainData},
    },
};

/// `RUSAGE_INFO_V6` from `sys/resource.h`.
const RUSAGE_INFO_V6: i32 = 6;
/// The largest path that `proc_pidpath` returns.
const MAX_PATH_BYTES: usize = 4 * libc::MAXPATHLEN as usize;
/// The kernel fills the space between the executable path and the arguments up
/// to a multiple of the pointer size.
const ARGUMENT_ALIGNMENT: usize = size_of::<u64>();
/// `SSTOP` from `sys/proc.h`.
const STATE_STOPPED: u8 = 4;
/// `SZOMB` from `sys/proc.h`.
const STATE_ZOMBIE: u8 = 5;

/// Identifies one process for the life of the Mac.
///
/// macOS reuses process IDs. The start time tells two processes with the same
/// ID apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProcessId {
    /// The process ID that commands such as `kill` accept.
    pub pid: i32,
    /// Start time in microseconds since the Unix epoch.
    started_at_micros: u64,
}

impl ProcessId {
    /// Combines a process ID and a start time.
    pub fn new(pid: i32, started_at: SystemTime) -> Self {
        let elapsed = started_at.duration_since(UNIX_EPOCH).unwrap_or_default();
        Self {
            pid,
            started_at_micros: elapsed.as_micros() as u64,
        }
    }

    /// Returns the ID of the process that uses `pid` now.
    pub fn of_running(pid: i32) -> Option<Self> {
        let mut buffer = vec![0; size_of::<KernelProcess>()];
        let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, pid];
        let bytes = sysctl::read_list(&mut mib, &mut buffer).ok()?;
        sysctl::records::<KernelProcess>(bytes)
            .map(|kernel| kernel.id())
            .find(|id| id.pid == pid)
    }

    /// Returns whether the process started before `other`. The process IDs
    /// decide if both started at the same time.
    pub fn started_before(self, other: Self) -> bool {
        (self.started_at_micros, self.pid) < (other.started_at_micros, other.pid)
    }

    /// Returns whether the ID belongs to the kernel, which nobody can end.
    pub fn is_kernel(self) -> bool {
        self.pid <= 0
    }
}

/// Facts about a process that stay the same between samples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessIdentity {
    /// The process ID and start time.
    pub id: ProcessId,
    /// The file name of the executable.
    pub name: String,
    /// The full path of the executable.
    pub path: Option<String>,
    /// The account that owns the process.
    pub user: Arc<str>,
    /// When the process started.
    pub started_at: SystemTime,
}

/// Whether a process can run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProcessState {
    /// The process runs or waits for work.
    #[default]
    Active,
    /// A signal or a debugger paused the process.
    Stopped,
    /// The process ended, but its parent has not collected the exit status.
    Zombie,
}

/// Resource use since the previous sample.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProcessUsage {
    /// Processor time as a percentage of one core. A process that keeps two
    /// cores busy reports 200.
    pub cpu_percent: f32,
    /// Physical memory footprint in bytes, as Activity Monitor shows it.
    pub memory: u64,
    /// Bytes read from storage per second.
    pub disk_read_rate: f64,
    /// Bytes written to storage per second.
    pub disk_write_rate: f64,
    /// Average power that the process drew from the CPU, in watts.
    pub watts: f32,
}

impl ProcessUsage {
    /// Returns bytes read and written per second.
    pub fn disk_rate(&self) -> f64 {
        self.disk_read_rate + self.disk_write_rate
    }
}

/// Network traffic since the previous sample, without traffic inside the Mac.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProcessTraffic {
    /// Bytes received per second.
    pub receive_rate: f64,
    /// Bytes sent per second.
    pub send_rate: f64,
}

impl ProcessTraffic {
    /// Returns bytes received and sent per second.
    pub fn rate(&self) -> f64 {
        self.receive_rate + self.send_rate
    }
}

/// One process at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct ProcessSample {
    /// Facts that stay the same between samples.
    pub identity: Arc<ProcessIdentity>,
    /// The process ID of the parent.
    pub parent_pid: i32,
    /// Whether the process can run.
    pub state: ProcessState,
    /// Share of time that the GPU worked for this process, from 0 to 1.
    pub gpu: f32,
    /// Network traffic. `None` if another user owns the process, or if this
    /// version of macOS does not report traffic.
    pub network: Option<ProcessTraffic>,
    /// Resource use. `None` if another user owns the process, because macOS
    /// shows that data only to administrators.
    pub usage: Option<ProcessUsage>,
}

/// Extra facts about one process, read on demand.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessDetails {
    /// The command line, including the executable.
    pub arguments: Vec<String>,
    /// Number of threads.
    pub threads: Option<u32>,
    /// Processor time since the process started.
    pub cpu_time: Option<Duration>,
}

/// How to end a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Termination {
    /// Asks the process to quit (`SIGTERM`). The process can save its state.
    Quit,
    /// Ends the process immediately (`SIGKILL`). Unsaved changes are lost.
    Force,
}

/// The leading fields of `struct kinfo_proc` from `sys/sysctl.h`.
#[derive(Clone, Copy)]
#[repr(C)]
struct KernelProcess {
    start_time: libc::timeval,
    _addresses: [u64; 2],
    _flags: i32,
    state: u8,
    pid: i32,
    _scheduling: [u8; 199],
    command: [u8; 17],
    _credentials: [u8; 160],
    uid: u32,
    _groups_and_memory: [u8; 136],
    parent_pid: i32,
    _session: [u8; 84],
}

// SAFETY: The structure consists only of integers.
unsafe impl PlainData for KernelProcess {}

const _: () = {
    assert!(size_of::<KernelProcess>() == 648);
    assert!(offset_of!(KernelProcess, state) == 36);
    assert!(offset_of!(KernelProcess, pid) == 40);
    assert!(offset_of!(KernelProcess, command) == 243);
    assert!(offset_of!(KernelProcess, uid) == 420);
    assert!(offset_of!(KernelProcess, parent_pid) == 560);
};

impl KernelProcess {
    fn id(&self) -> ProcessId {
        ProcessId::new(self.pid, system_time(self.start_time))
    }

    fn state(&self) -> ProcessState {
        match self.state {
            STATE_STOPPED => ProcessState::Stopped,
            STATE_ZOMBIE => ProcessState::Zombie,
            _ => ProcessState::Active,
        }
    }

    fn command_name(&self) -> String {
        let end = self
            .command
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(self.command.len());
        String::from_utf8_lossy(&self.command[..end]).into_owned()
    }
}

/// `struct rusage_info_v6` from `sys/resource.h`.
#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct ResourceUsage {
    pub(crate) base: libc::rusage_info_v4,
    _flags: u64,
    _performance_core_counters: [u64; 4],
    energy_nanojoules: u64,
    _reserved: [u64; 15],
}

const _: () = {
    // 16 identifier bytes followed by 56 counters.
    assert!(size_of::<ResourceUsage>() == 16 + 56 * 8);
    assert!(offset_of!(ResourceUsage, energy_nanojoules) == 16 + 40 * 8);
};

/// Cumulative counters of one process.
#[derive(Clone, Copy, Debug, Default)]
struct Counters {
    cpu_nanoseconds: u64,
    bytes_read: u64,
    bytes_written: u64,
    energy_nanojoules: u64,
}

struct TrackedProcess {
    identity: Arc<ProcessIdentity>,
    command: [u8; 17],
    uid: u32,
    /// Whether macOS refuses to show the usage. The answer stays the same until
    /// the process gets a different user or a different executable.
    is_denied: bool,
    /// Zero for a process that started after the previous sample, which makes
    /// its first rates correct.
    counters: Counters,
    generation: u64,
}

pub(crate) struct ProcessCollector {
    buffer: Vec<u8>,
    tracked: HashMap<ProcessId, TrackedProcess>,
    users: HashMap<u32, Arc<str>>,
    timebase: Timebase,
    connections: Option<ConnectionMonitor>,
    generation: u64,
}

impl ProcessCollector {
    pub(crate) fn new() -> Self {
        Self {
            buffer: Vec::new(),
            tracked: HashMap::new(),
            users: HashMap::new(),
            timebase: Timebase::read(),
            connections: sys::optional("connection counters", ConnectionMonitor::start()),
            generation: 0,
        }
    }

    /// Returns every running process, or `None` if the kernel does not list
    /// them. `elapsed` is the time since the last call that returned a list.
    ///
    /// The first call sets the baseline, so its rates are not meaningful. The
    /// GPU load is zero until the GPU collector sets it.
    pub(crate) fn sample(&mut self, elapsed: Duration) -> Option<Vec<ProcessSample>> {
        self.generation += 1;
        let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL, 0];
        let bytes = match sysctl::read_list(&mut mib, &mut self.buffer) {
            Ok(bytes) => bytes,
            Err(error) => {
                log::warn!("Cannot list processes: {error}");
                return None;
            }
        };

        let traffic = self
            .connections
            .as_ref()
            .map(ConnectionMonitor::take_traffic);
        let elapsed_nanoseconds = elapsed.as_nanos().max(1) as f64;
        let mut samples = Vec::with_capacity(bytes.len() / size_of::<KernelProcess>());
        for kernel in sysctl::records::<KernelProcess>(bytes) {
            let id = kernel.id();
            let users = &mut self.users;
            let tracked = self.tracked.entry(id).or_insert_with(|| TrackedProcess {
                identity: Arc::new(identify(&kernel, users)),
                command: kernel.command,
                uid: kernel.uid,
                is_denied: false,
                counters: Counters::default(),
                generation: 0,
            });
            if tracked.command != kernel.command || tracked.uid != kernel.uid {
                // The process replaced its executable, as shells do with
                // `exec`, or its user, as `login` does.
                tracked.identity = Arc::new(identify(&kernel, users));
                tracked.command = kernel.command;
                tracked.uid = kernel.uid;
                tracked.is_denied = false;
            }
            tracked.generation = self.generation;

            let usage = if tracked.is_denied {
                None
            } else {
                read_usage(id.pid)
                    .inspect_err(|error| {
                        tracked.is_denied = error.raw_os_error() == Some(libc::EPERM);
                    })
                    .ok()
            };
            let usage = usage.map(|usage| {
                let current = Counters {
                    cpu_nanoseconds: self
                        .timebase
                        .to_nanoseconds(usage.base.ri_user_time + usage.base.ri_system_time),
                    bytes_read: usage.base.ri_diskio_bytesread,
                    bytes_written: usage.base.ri_diskio_byteswritten,
                    energy_nanojoules: usage.energy_nanojoules,
                };
                let previous = mem::replace(&mut tracked.counters, current);
                let cpu_delta = current
                    .cpu_nanoseconds
                    .saturating_sub(previous.cpu_nanoseconds);
                let energy_rate = per_second(
                    current.energy_nanojoules,
                    previous.energy_nanojoules,
                    elapsed,
                );
                ProcessUsage {
                    cpu_percent: (cpu_delta as f64 / elapsed_nanoseconds * 100.0) as f32,
                    memory: usage.base.ri_phys_footprint,
                    disk_read_rate: per_second(current.bytes_read, previous.bytes_read, elapsed),
                    disk_write_rate: per_second(
                        current.bytes_written,
                        previous.bytes_written,
                        elapsed,
                    ),
                    watts: (energy_rate / 1e9) as f32,
                }
            });

            samples.push(ProcessSample {
                identity: Arc::clone(&tracked.identity),
                parent_pid: kernel.parent_pid,
                state: kernel.state(),
                gpu: 0.0,
                network: usage.and(traffic.as_ref()).map(|traffic| {
                    let bytes = traffic.get(&id.pid).copied().unwrap_or_default();
                    let rates = bytes.rates_since(ByteCounters::default(), elapsed);
                    ProcessTraffic {
                        receive_rate: rates.inbound,
                        send_rate: rates.outbound,
                    }
                }),
                usage,
            });
        }

        let generation = self.generation;
        self.tracked
            .retain(|_, process| process.generation == generation);
        Some(samples)
    }
}

fn identify(kernel: &KernelProcess, users: &mut HashMap<u32, Arc<str>>) -> ProcessIdentity {
    let path = read_path(kernel.pid);
    let name = path
        .as_deref()
        .and_then(|path| Path::new(path).file_name())
        .map_or_else(
            || kernel.command_name(),
            |name| name.to_string_lossy().into_owned(),
        );
    let user = users
        .entry(kernel.uid)
        .or_insert_with(|| user_name(kernel.uid).into());
    ProcessIdentity {
        id: kernel.id(),
        name,
        path,
        user: Arc::clone(user),
        started_at: system_time(kernel.start_time),
    }
}

fn read_path(pid: i32) -> Option<String> {
    let mut buffer = [0_u8; MAX_PATH_BYTES];
    // SAFETY: `buffer` is writable for its full length.
    let length = unsafe {
        libc::proc_pidpath(
            pid,
            buffer.as_mut_ptr().cast::<c_void>(),
            buffer.len() as u32,
        )
    };
    let path = buffer.get(..usize::try_from(length).ok()?)?;
    (!path.is_empty()).then(|| String::from_utf8_lossy(path).into_owned())
}

/// Fails with `EPERM` if another user owns the process.
pub(crate) fn read_usage(pid: i32) -> io::Result<ResourceUsage> {
    let mut usage = MaybeUninit::<ResourceUsage>::zeroed();
    // SAFETY: `usage` has the size that this flavor requires.
    let status = unsafe { libc::proc_pid_rusage(pid, RUSAGE_INFO_V6, usage.as_mut_ptr().cast()) };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: The buffer started zeroed, and every field is an integer.
    Ok(unsafe { usage.assume_init() })
}

fn user_name(uid: u32) -> String {
    let mut record = MaybeUninit::<libc::passwd>::uninit();
    let mut buffer = [0; 1024];
    let mut found = ptr::null_mut();
    // SAFETY: Every pointer is writable for the given size.
    let status = unsafe {
        libc::getpwuid_r(
            uid,
            record.as_mut_ptr(),
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        )
    };
    // SAFETY: On success, `found` points to `record` or is null.
    match unsafe { found.as_ref() } {
        Some(record) if status == 0 => {
            // SAFETY: The name is a terminated string inside `buffer`.
            let name = unsafe { CStr::from_ptr(record.pw_name) };
            name.to_string_lossy().into_owned()
        }
        _ => uid.to_string(),
    }
}

/// Converts Mach time units.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timebase {
    numerator: u64,
    denominator: u64,
}

impl Timebase {
    pub(crate) fn read() -> Self {
        let mut info = mach2::mach_time::mach_timebase_info_data_t { numer: 0, denom: 0 };
        // SAFETY: `info` is writable.
        unsafe { mach2::mach_time::mach_timebase_info(&mut info) };
        Self {
            numerator: u64::from(info.numer.max(1)),
            denominator: u64::from(info.denom.max(1)),
        }
    }

    pub(crate) fn to_nanoseconds(self, units: u64) -> u64 {
        (u128::from(units) * u128::from(self.numerator) / u128::from(self.denominator)) as u64
    }
}

/// Reads extra facts about one process.
///
/// Returns `None` if the process has ended. For a process that another user
/// owns, only some fields are available.
pub fn process_details(id: ProcessId) -> Option<ProcessDetails> {
    if !is_running(id) {
        return None;
    }
    let task = read_task(id.pid);
    Some(ProcessDetails {
        arguments: read_arguments(id.pid).unwrap_or_default(),
        threads: task.and_then(|task| u32::try_from(task.pti_threadnum).ok()),
        cpu_time: task.map(|task| {
            Duration::from_nanos(
                Timebase::read().to_nanoseconds(task.pti_total_user + task.pti_total_system),
            )
        }),
    })
}

/// Ends a process.
///
/// The function checks the start time first, so it never signals a different
/// process that received the same ID. The function also refuses to end the
/// kernel. For `kill`, the ID of the kernel means "every process in the group
/// of the caller".
pub fn terminate(id: ProcessId, termination: Termination) -> io::Result<()> {
    if id.is_kernel() {
        return Err(io::Error::from_raw_os_error(libc::EPERM));
    }
    if !is_running(id) {
        return Err(io::Error::from_raw_os_error(libc::ESRCH));
    }
    let signal = match termination {
        Termination::Quit => libc::SIGTERM,
        Termination::Force => libc::SIGKILL,
    };
    // SAFETY: `kill` has no memory safety preconditions.
    if unsafe { libc::kill(id.pid, signal) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn is_running(id: ProcessId) -> bool {
    ProcessId::of_running(id.pid) == Some(id)
}

fn read_task(pid: i32) -> Option<libc::proc_taskinfo> {
    let mut task = MaybeUninit::<libc::proc_taskinfo>::zeroed();
    let size = size_of::<libc::proc_taskinfo>() as i32;
    // SAFETY: `task` is writable for `size` bytes.
    let filled = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTASKINFO,
            0,
            task.as_mut_ptr().cast::<c_void>(),
            size,
        )
    };
    // SAFETY: The buffer started zeroed, and every field is an integer.
    (filled == size).then(|| unsafe { task.assume_init() })
}

fn read_arguments(pid: i32) -> Option<Vec<String>> {
    let limit = usize::try_from(sysctl::read::<i32>(c"kern.argmax")?).ok()?;
    let mut buffer = vec![0; limit];
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    parse_arguments(sysctl::read_list(&mut mib, &mut buffer).ok()?)
}

/// Parses the `KERN_PROCARGS2` layout: the argument count, the executable
/// path, padding, and then the arguments.
///
/// The environment follows the arguments. It can contain secrets, so the
/// function never returns a part of it. An argument can be empty, so only the
/// alignment shows where the padding ends.
fn parse_arguments(bytes: &[u8]) -> Option<Vec<String>> {
    let (count, rest) = bytes.split_first_chunk::<4>()?;
    let count = usize::try_from(i32::from_ne_bytes(*count)).ok()?;
    let path_length = rest.iter().position(|&byte| byte == 0)?;
    let start = (path_length + 1).next_multiple_of(ARGUMENT_ALIGNMENT);
    if rest.get(path_length..start)?.iter().any(|&byte| byte != 0) {
        // Without the expected padding, the count could include the environment.
        return None;
    }
    Some(
        rest[start..]
            .split(|&byte| byte == 0)
            .take(count)
            .map(|argument| String::from_utf8_lossy(argument).into_owned())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use std::{
        hint::black_box, os::unix::process::CommandExt, process, process::Command, time::Instant,
    };

    use super::*;

    fn list_processes() -> Vec<ProcessSample> {
        ProcessCollector::new()
            .sample(Duration::from_secs(1))
            .unwrap()
    }

    fn find(samples: &[ProcessSample], pid: u32) -> &ProcessSample {
        samples
            .iter()
            .find(|sample| sample.identity.id.pid == pid as i32)
            .expect("the process is running")
    }

    #[test]
    fn identifies_the_current_process() {
        let samples = list_processes();
        let current = find(&samples, process::id());
        assert_eq!(
            current.parent_pid,
            std::os::unix::process::parent_id() as i32
        );
        assert_eq!(current.state, ProcessState::Active);
        let executable = std::env::current_exe().unwrap();
        assert_eq!(
            current.identity.name,
            executable.file_name().unwrap().to_string_lossy()
        );
        // SAFETY: `getuid` has no preconditions.
        let uid = unsafe { libc::getuid() };
        assert_eq!(&*current.identity.user, user_name(uid));
        assert!(current.identity.started_at <= SystemTime::now());
        assert!(current.usage.unwrap().memory > 0);
        assert!(current.network.is_some());
    }

    #[test]
    fn hides_usage_of_other_users() {
        // SAFETY: `getuid` has no preconditions.
        if unsafe { libc::getuid() } == 0 {
            return;
        }
        let samples = list_processes();
        let launchd = find(&samples, 1);
        assert_eq!(launchd.identity.name, "launchd");
        assert_eq!(launchd.usage, None);
    }

    #[test]
    fn measures_a_busy_thread_as_one_core() {
        let mut collector = ProcessCollector::new();
        collector.sample(Duration::from_secs(1));
        let start = Instant::now();
        let mut value = 0_u64;
        while start.elapsed() < Duration::from_millis(300) {
            value = black_box(value.wrapping_add(1));
        }
        let samples = collector.sample(start.elapsed()).unwrap();
        let cpu = find(&samples, process::id()).usage.unwrap().cpu_percent;
        assert!(cpu > 50.0, "one busy thread reported {cpu}%");
    }

    #[test]
    fn terminates_only_the_matching_process() {
        let mut child = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        let samples = list_processes();
        let id = find(&samples, child.id()).identity.id;
        assert_eq!(ProcessId::of_running(id.pid), Some(id));
        let own_id = ProcessId::of_running(process::id() as i32).unwrap();
        assert!(own_id.started_before(id) && !id.started_before(own_id));

        let stale = ProcessId {
            started_at_micros: id.started_at_micros - 1,
            ..id
        };
        let error = terminate(stale, Termination::Force).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::ESRCH));
        assert!(child.try_wait().unwrap().is_none());

        let details = process_details(id).unwrap();
        assert_eq!(details.arguments, ["/bin/sleep", "60"]);
        assert_eq!(details.threads, Some(1));

        terminate(id, Termination::Quit).unwrap();
        assert!(!child.wait().unwrap().success());
        assert_eq!(process_details(id), None);
    }

    #[test]
    fn never_ends_the_kernel() {
        let samples = list_processes();
        let kernel = find(&samples, 0).identity.id;
        assert!(kernel.is_kernel());
        let error = terminate(kernel, Termination::Quit).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::EPERM));
    }

    #[test]
    fn parses_arguments_without_the_environment() {
        let mut bytes = 2_i32.to_ne_bytes().to_vec();
        bytes.extend(b"/bin/echo\0\0\0\0\0\0\0echo\0hello world\0SECRET=1\0");
        assert_eq!(parse_arguments(&bytes).unwrap(), ["echo", "hello world"]);
        assert_eq!(parse_arguments(&[1, 0]), None);
    }

    #[test]
    fn keeps_an_empty_first_argument() {
        let mut bytes = 2_i32.to_ne_bytes().to_vec();
        bytes.extend(b"/bin/sleep\0\0\0\0\0\0\x005\0SECRET=1\0");
        assert_eq!(parse_arguments(&bytes).unwrap(), ["", "5"]);
    }

    #[test]
    fn rejects_an_unexpected_position_of_the_arguments() {
        let mut bytes = 2_i32.to_ne_bytes().to_vec();
        bytes.extend(b"/bin/sleep\0sleep\x005\0SECRET=1\0");
        assert_eq!(parse_arguments(&bytes), None);
    }

    #[test]
    fn never_returns_the_environment_of_a_process() {
        let mut child = Command::new("/bin/sleep")
            .arg0("")
            .arg("60")
            .env_clear()
            .env("SECRET", "1")
            .spawn()
            .unwrap();
        let details = ProcessId::of_running(child.id() as i32).and_then(process_details);
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(details.unwrap().arguments, ["", "60"]);
    }
}
