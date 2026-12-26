//! Running processes and their resource use.

use std::{
    collections::HashMap,
    ffi::CStr,
    io,
    mem::{self, MaybeUninit},
    path::Path,
    ptr,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::{
    rate::{self, per_second},
    sys::{
        self,
        connections::ConnectionMonitor,
        process_info::{self, KernelProcess, ResourceUsage, Timebase},
        sysctl,
    },
};

/// The value of `sysconf(_SC_GETPW_R_SIZE_MAX)` on macOS.
const USER_RECORD_BYTES: usize = 4_096;

/// Identifies one process for the life of the Mac.
///
/// macOS reuses process IDs. The start time tells two processes with the same
/// ID apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProcessId {
    pid: i32,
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
        process_info::find(pid).map(|kernel| Self::of(&kernel))
    }

    fn of(kernel: &KernelProcess) -> Self {
        Self::new(kernel.pid, sysctl::system_time(kernel.start_time))
    }

    /// Returns the process ID that commands such as `kill` accept.
    pub fn pid(self) -> i32 {
        self.pid
    }

    /// Returns when the process started.
    pub fn started_at(self) -> SystemTime {
        UNIX_EPOCH + Duration::from_micros(self.started_at_micros)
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

impl ProcessState {
    fn of(kernel: &KernelProcess) -> Self {
        match kernel.state {
            process_info::STATE_STOPPED => Self::Stopped,
            process_info::STATE_ZOMBIE => Self::Zombie,
            _ => Self::Active,
        }
    }
}

/// Resource use since the previous sample.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProcessUsage {
    /// Processor time as a percentage of one core. A process that keeps two
    /// cores busy reports 200.
    pub cpu_percent: f32,
    /// Physical memory footprint in bytes, as Activity Monitor shows it.
    pub memory: u64,
    /// Memory in bytes that the process holds for the Neural Engine. Zero if
    /// it holds none, and on versions before macOS 15, which do not report it.
    ///
    /// The value does not show activity, because the memory can stay allocated
    /// while the process is idle. [`Self::memory`] can include it or not.
    pub neural_engine_memory: u64,
    /// Bytes read from storage per second.
    pub disk_read_rate: f64,
    /// Bytes written to storage per second.
    pub disk_write_rate: f64,
    /// Average power that the process drew from the CPU, in watts.
    pub watts: f32,
}

impl ProcessUsage {
    /// Adds the memory, which no counter contains, to the use since `previous`.
    fn new(
        usage: &ResourceUsage,
        current: Counters,
        previous: Counters,
        elapsed: Duration,
    ) -> Self {
        Self {
            memory: usage.base.ri_phys_footprint,
            neural_engine_memory: usage.neural_engine_footprint,
            ..current.usage_since(previous, elapsed)
        }
    }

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
    /// Returns the traffic for an increase that took the time `elapsed`.
    fn new(increase: rate::Counters, elapsed: Duration) -> Self {
        let rates = increase.averaged_over(elapsed);
        Self {
            receive_rate: rates.inbound,
            send_rate: rates.outbound,
        }
    }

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
    /// The command line, including the executable. It ends before the first
    /// argument that can be an environment variable, such as `CC=clang`,
    /// because macOS does not always separate them.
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

/// Cumulative counters of one process.
#[derive(Clone, Copy, Debug, Default)]
struct Counters {
    cpu_nanoseconds: u64,
    bytes_read: u64,
    bytes_written: u64,
    energy_nanojoules: u64,
}

impl Counters {
    fn new(usage: &ResourceUsage, timebase: Timebase) -> Self {
        let cpu_time = usage.base.ri_user_time + usage.base.ri_system_time;
        Self {
            cpu_nanoseconds: timebase.to_nanoseconds(cpu_time),
            bytes_read: usage.base.ri_diskio_bytesread,
            bytes_written: usage.base.ri_diskio_byteswritten,
            energy_nanojoules: usage.energy_nanojoules,
        }
    }

    /// Returns the use since `previous`. The memory stays zero, because no
    /// counter contains it.
    fn usage_since(self, previous: Self, elapsed: Duration) -> ProcessUsage {
        let rate =
            |counter: fn(&Self) -> u64| per_second(counter(&self), counter(&previous), elapsed);
        ProcessUsage {
            cpu_percent: (rate(|counters| counters.cpu_nanoseconds) / 1e9 * 100.0) as f32,
            disk_read_rate: rate(|counters| counters.bytes_read),
            disk_write_rate: rate(|counters| counters.bytes_written),
            watts: (rate(|counters| counters.energy_nanojoules) / 1e9) as f32,
            ..ProcessUsage::default()
        }
    }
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
    /// The first call sets the baseline. Its rates are zero only if `elapsed` is
    /// zero. The GPU load is zero until the GPU collector sets it.
    pub(crate) fn sample(&mut self, elapsed: Duration) -> Option<Vec<ProcessSample>> {
        self.generation += 1;
        let processes = match process_info::list(&mut self.buffer) {
            Ok(processes) => processes,
            Err(error) => {
                log::warn!("Cannot list processes: {error}");
                return None;
            }
        };

        let traffic = self
            .connections
            .as_ref()
            .map(ConnectionMonitor::take_traffic);
        let mut samples = Vec::with_capacity(processes.len());
        for kernel in processes {
            let id = ProcessId::of(&kernel);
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
                process_info::read_usage(id.pid)
                    .inspect_err(|error| {
                        tracked.is_denied = error.raw_os_error() == Some(libc::EPERM);
                    })
                    .ok()
            };
            let usage = usage.map(|usage| {
                let current = Counters::new(&usage, self.timebase);
                let previous = mem::replace(&mut tracked.counters, current);
                ProcessUsage::new(&usage, current, previous, elapsed)
            });

            samples.push(ProcessSample {
                identity: Arc::clone(&tracked.identity),
                parent_pid: kernel.parent_pid,
                state: ProcessState::of(&kernel),
                gpu: 0.0,
                network: usage.and(traffic.as_ref()).map(|traffic| {
                    let increase = traffic.get(&id.pid).copied().unwrap_or_default();
                    ProcessTraffic::new(increase, elapsed)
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
    let path = process_info::read_path(kernel.pid);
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
        id: ProcessId::of(kernel),
        name,
        path,
        user: Arc::clone(user),
    }
}

/// Returns the name of an account, or its ID if the account has no name.
fn user_name(uid: u32) -> String {
    let mut record = MaybeUninit::<libc::passwd>::uninit();
    let mut buffer = [0; USER_RECORD_BYTES];
    let mut found = ptr::null_mut();
    // SAFETY: Every pointer is writable for the given size.
    let status = unsafe {
        libc::getpwuid_r(
            uid,
            record.as_mut_ptr(),
            buffer.as_mut_ptr(),
            buffer.len(),
            &raw mut found,
        )
    };
    if status != 0 {
        let error = io::Error::from_raw_os_error(status);
        log::warn!("Cannot read the name of an account: {error}");
        return uid.to_string();
    }
    // SAFETY: After a success, `found` points to `record` or is null.
    match unsafe { found.as_ref() } {
        Some(record) => {
            // SAFETY: The name is a terminated string inside `buffer`.
            let name = unsafe { CStr::from_ptr(record.pw_name) };
            name.to_string_lossy().into_owned()
        }
        None => uid.to_string(),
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
    let task = process_info::read_task(id.pid);
    Some(ProcessDetails {
        arguments: process_info::read_arguments(id.pid).unwrap_or_default(),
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
/// The function checks the start time first. It therefore refuses an ID that a
/// different process received, unless the process ends between the check and
/// the signal. The function also refuses to end the kernel. For `kill`, the ID
/// of the kernel means "every process in the group of the caller".
///
/// # Errors
///
/// Returns `EPERM` for the kernel and for a process that the current user must
/// not end. Returns `ESRCH` if the process has ended.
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

#[cfg(test)]
mod tests {
    use std::{
        hint::black_box,
        io::Write as _,
        os::unix::process::CommandExt,
        process,
        process::{Command, Stdio},
        thread,
        time::Instant,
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
        assert!(current.identity.id.started_at() <= SystemTime::now());
        let usage = current.usage.unwrap();
        assert!(usage.memory > 0);
        assert!(current.network.is_some());
    }

    #[test]
    fn keeps_the_start_time_in_the_id() {
        let started_at = UNIX_EPOCH + Duration::from_micros(1_767_225_600_123_456);
        let id = ProcessId::new(7, started_at);
        assert_eq!(id.pid(), 7);
        assert_eq!(id.started_at(), started_at);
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
    fn calculates_the_use_between_two_readings() {
        let previous = Counters {
            cpu_nanoseconds: 1_000_000_000,
            bytes_read: 500,
            bytes_written: 9_000,
            energy_nanojoules: 2_000_000_000,
        };
        let current = Counters {
            cpu_nanoseconds: 4_000_000_000,
            bytes_read: 2_500,
            bytes_written: 13_000,
            energy_nanojoules: 5_000_000_000,
        };
        let usage = current.usage_since(previous, Duration::from_secs(2));
        assert_eq!(
            usage,
            ProcessUsage {
                cpu_percent: 150.0,
                disk_read_rate: 1_000.0,
                disk_write_rate: 2_000.0,
                watts: 1.5,
                ..ProcessUsage::default()
            }
        );
        let idle = ProcessUsage::default();
        assert_eq!(current.usage_since(previous, Duration::ZERO), idle);
        assert_eq!(previous.usage_since(current, Duration::from_secs(2)), idle);
    }

    #[test]
    fn reads_each_field_of_the_resource_use() {
        // SAFETY: Every field is an integer.
        let mut usage: ResourceUsage = unsafe { mem::zeroed() };
        usage.base.ri_user_time = 1_000_000_000;
        usage.base.ri_system_time = 500_000_000;
        usage.base.ri_diskio_bytesread = 4_000;
        usage.base.ri_diskio_byteswritten = 600;
        usage.base.ri_phys_footprint = 70_000;
        usage.energy_nanojoules = 8_000_000_000;
        usage.neural_engine_footprint = 9_000;
        let timebase = Timebase {
            numerator: 2,
            denominator: 1,
        };
        let current = Counters::new(&usage, timebase);
        let elapsed = Duration::from_secs(2);
        assert_eq!(
            ProcessUsage::new(&usage, current, Counters::default(), elapsed),
            ProcessUsage {
                cpu_percent: 150.0,
                memory: 70_000,
                neural_engine_memory: 9_000,
                disk_read_rate: 2_000.0,
                disk_write_rate: 300.0,
                watts: 4.0,
            }
        );
    }

    #[test]
    fn averages_the_traffic_in_each_direction() {
        let increase = rate::Counters {
            inbound: 3_000,
            outbound: 200,
        };
        assert_eq!(
            ProcessTraffic::new(increase, Duration::from_secs(2)),
            ProcessTraffic {
                receive_rate: 1_500.0,
                send_rate: 100.0,
            }
        );
    }

    #[test]
    fn a_process_can_replace_its_executable() {
        const TIMEOUT: Duration = Duration::from_secs(10);
        let mut child = Command::new("/bin/sh")
            .args(["-c", "read -r line; exec /bin/sleep 60"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id();
        let mut collector = ProcessCollector::new();
        let mut is_sleep = || {
            let samples = collector.sample(Duration::from_secs(1)).unwrap();
            find(&samples, pid).identity.name == "sleep"
        };
        assert!(!is_sleep());

        child.stdin.take().unwrap().write_all(b"\n").unwrap();
        let start = Instant::now();
        while !is_sleep() && start.elapsed() < TIMEOUT {
            thread::sleep(Duration::from_millis(10));
        }
        let is_replaced = is_sleep();
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(is_replaced);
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
    fn does_not_return_the_environment_of_a_process() {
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
