//! Information about processes from `sysctl` and `libproc`.

use std::{
    ffi::c_void,
    io,
    mem::{MaybeUninit, offset_of},
};

use super::sysctl::{self, PlainData};

/// `RUSAGE_INFO_V6` from `sys/resource.h`.
const RUSAGE_INFO_V6: i32 = 6;
/// The largest path that `proc_pidpath` returns.
const MAX_PATH_BYTES: usize = 4 * libc::MAXPATHLEN as usize;
/// The kernel fills the space between the executable path and the arguments up
/// to a multiple of the pointer size.
const ARGUMENT_ALIGNMENT: usize = size_of::<u64>();
/// `SSTOP` from `sys/proc.h`.
pub(crate) const STATE_STOPPED: u8 = 4;
/// `SZOMB` from `sys/proc.h`.
pub(crate) const STATE_ZOMBIE: u8 = 5;

/// The leading fields of `struct kinfo_proc` from `sys/sysctl.h`.
#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct KernelProcess {
    pub(crate) start_time: libc::timeval,
    _addresses: [u64; 2],
    _flags: i32,
    pub(crate) state: u8,
    pub(crate) pid: i32,
    _scheduling: [u8; 199],
    pub(crate) command: [u8; 17],
    _credentials: [u8; 160],
    pub(crate) uid: u32,
    _groups_and_memory: [u8; 136],
    pub(crate) parent_pid: i32,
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
    /// Returns the command name, which the kernel cuts off after 16 bytes.
    pub(crate) fn command_name(&self) -> String {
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
    pub(crate) energy_nanojoules: u64,
    _performance_core_energy: u64,
    _secure_times: [u64; 2],
    /// `ri_neural_footprint`. The field is reserved, and thus zero, before
    /// macOS 15.
    pub(crate) neural_engine_footprint: u64,
    _reserved: [u64; 11],
}

const _: () = {
    // 16 identifier bytes followed by 56 counters.
    assert!(size_of::<ResourceUsage>() == 16 + 56 * 8);
    assert!(offset_of!(ResourceUsage, energy_nanojoules) == 16 + 40 * 8);
    assert!(offset_of!(ResourceUsage, neural_engine_footprint) == 16 + 44 * 8);
};

/// Converts Mach time units.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timebase {
    pub(crate) numerator: u64,
    pub(crate) denominator: u64,
}

impl Timebase {
    pub(crate) fn read() -> Self {
        let mut info = mach2::mach_time::mach_timebase_info_data_t { numer: 0, denom: 0 };
        // SAFETY: `info` is writable.
        unsafe { mach2::mach_time::mach_timebase_info(&raw mut info) };
        Self {
            numerator: u64::from(info.numer.max(1)),
            denominator: u64::from(info.denom.max(1)),
        }
    }

    pub(crate) fn to_nanoseconds(self, units: u64) -> u64 {
        (u128::from(units) * u128::from(self.numerator) / u128::from(self.denominator)) as u64
    }
}

/// Returns every running process. The list uses `buffer`.
pub(crate) fn list(
    buffer: &mut Vec<u8>,
) -> io::Result<impl ExactSizeIterator<Item = KernelProcess>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL, 0];
    Ok(sysctl::records(sysctl::read_list(&mut mib, buffer)?))
}

/// Returns the process that uses `pid` now.
pub(crate) fn find(pid: i32) -> Option<KernelProcess> {
    let mut buffer = vec![0; size_of::<KernelProcess>()];
    let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, pid];
    let bytes = sysctl::read_list(&mut mib, &mut buffer).ok()?;
    sysctl::records::<KernelProcess>(bytes).find(|kernel| kernel.pid == pid)
}

/// Returns the path of the executable.
pub(crate) fn read_path(pid: i32) -> Option<String> {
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

/// Returns the resource use of a process since it started.
///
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

pub(crate) fn read_task(pid: i32) -> Option<libc::proc_taskinfo> {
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

/// Returns the command line of a process.
pub(crate) fn read_arguments(pid: i32) -> Option<Vec<String>> {
    let limit = usize::try_from(sysctl::read::<i32>(c"kern.argmax")?).ok()?;
    let mut buffer = vec![0; limit];
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    parse_arguments(sysctl::read_list(&mut mib, &mut buffer).ok()?)
}

/// Parses the `KERN_PROCARGS2` layout: the argument count, the executable
/// path, padding, and then the arguments.
///
/// The environment follows the arguments. It can contain secrets, and the count
/// alone does not separate it: a process that writes a long title over its
/// arguments, as Node.js does, joins several of them. Nothing shows where the
/// environment then starts, so the result ends before the first text that looks
/// like a variable. The result can therefore lack arguments such as `CC=clang`
/// and everything after them.
///
/// An argument can be empty, so only the alignment shows where the padding ends.
fn parse_arguments(bytes: &[u8]) -> Option<Vec<String>> {
    let (count, rest) = bytes.split_first_chunk::<4>()?;
    let count = usize::try_from(i32::from_ne_bytes(*count)).ok()?;
    let path_length = rest.iter().position(|&byte| byte == 0)?;
    let start = (path_length + 1).next_multiple_of(ARGUMENT_ALIGNMENT);
    if rest.get(path_length..start)?.iter().any(|&byte| byte != 0) {
        // Without the expected padding, the count could include the environment.
        return None;
    }
    // The first text is the name of the program or its title.
    Some(
        rest[start..]
            .split(|&byte| byte == 0)
            .take(count)
            .enumerate()
            .take_while(|&(index, argument)| index == 0 || !is_like_variable(argument))
            .map(|(_, argument)| String::from_utf8_lossy(argument).into_owned())
            .collect(),
    )
}

/// Returns whether `argument` has the form `NAME=value`. An option such as
/// `--name=value` does not count.
///
/// A name can contain almost any character. For example, npm uses the address
/// of a server in the name of the variable that holds its access token.
fn is_like_variable(argument: &[u8]) -> bool {
    argument.first() != Some(&b'-') && argument.contains(&b'=')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_arguments_without_the_environment() {
        let mut bytes = 2_i32.to_ne_bytes().to_vec();
        bytes.extend(b"/bin/echo\0\0\0\0\0\0\0echo\0hello world\0SECRET=1\0");
        assert_eq!(parse_arguments(&bytes).unwrap(), ["echo", "hello world"]);
        assert_eq!(parse_arguments(&[1, 0]), None);
    }

    #[test]
    fn a_long_title_does_not_reveal_the_environment() {
        // The title replaces the arguments "node" and "server.js".
        let mut bytes = 2_i32.to_ne_bytes().to_vec();
        bytes.extend(b"/bin/node\0\0\0\0\0\0\0next-server (v\0SECRET=1\0");
        assert_eq!(parse_arguments(&bytes).unwrap(), ["next-server (v"]);
    }

    #[test]
    fn tells_options_from_variables() {
        assert!(is_like_variable(b"SECRET=1"));
        assert!(is_like_variable(b"npm_config_//example.com/:_authToken=1"));
        assert!(!is_like_variable(b"--port=80"));
        assert!(!is_like_variable(b"server.js"));
        assert!(!is_like_variable(b""));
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
}
