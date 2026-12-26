//! Typed access to `sysctl` values.

use std::{
    ffi::{CStr, c_char, c_int, c_void},
    io,
    mem::{self, MaybeUninit},
    ptr, slice,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Extra room for list-style queries. The list can grow between the call that
/// reports its size and the call that copies it.
const LIST_HEADROOM_BYTES: usize = 32 * 1024;

/// A plain C value that is valid for every bit pattern.
///
/// # Safety
///
/// Implementors must accept any initialized bytes as a valid value.
pub(crate) unsafe trait PlainData: Copy {}

// SAFETY: Integers accept every bit pattern.
unsafe impl PlainData for i32 {}
// SAFETY: Integers accept every bit pattern.
unsafe impl PlainData for u32 {}
// SAFETY: Integers accept every bit pattern.
unsafe impl PlainData for u64 {}
// SAFETY: The structure consists only of integers.
unsafe impl PlainData for libc::timeval {}
// SAFETY: The structure consists only of integers.
unsafe impl PlainData for libc::xsw_usage {}
// SAFETY: The structure consists only of integers.
unsafe impl PlainData for libc::ifmibdata {}

/// Splits the result of a list-style query into its records.
///
/// The iterator ignores an incomplete record at the end.
pub(crate) fn records<T: PlainData>(bytes: &[u8]) -> impl ExactSizeIterator<Item = T> {
    let count = bytes.len() / size_of::<T>();
    (0..count).map(move |index| {
        let record = &bytes[index * size_of::<T>()..][..size_of::<T>()];
        // SAFETY: The slice has the size of `T`, and `T` accepts every bit
        // pattern. The read does not require alignment.
        unsafe { ptr::read_unaligned(record.as_ptr().cast::<T>()) }
    })
}

/// Returns the bytes of a C string without its terminator.
pub(crate) fn text(characters: &[c_char]) -> &[u8] {
    // SAFETY: Both types are single bytes.
    let bytes =
        unsafe { slice::from_raw_parts(characters.as_ptr().cast::<u8>(), characters.len()) };
    bytes
        .iter()
        .position(|&byte| byte == 0)
        .map_or(bytes, |end| &bytes[..end])
}

/// Converts a time of the kernel.
pub(crate) fn system_time(time: libc::timeval) -> SystemTime {
    let seconds = u64::try_from(time.tv_sec).unwrap_or(0);
    let microseconds = u64::try_from(time.tv_usec).unwrap_or(0);
    UNIX_EPOCH + Duration::from_secs(seconds) + Duration::from_micros(microseconds)
}

/// Reads a fixed-size value by name.
///
/// Returns `None` if the name is unknown or if the kernel reports a different
/// size than `T`.
pub(crate) fn read<T: PlainData>(name: &CStr) -> Option<T> {
    let mut value = MaybeUninit::<T>::zeroed();
    let mut length = mem::size_of::<T>();
    // SAFETY: `value` is writable for `length` bytes, and `name` is
    // NUL-terminated.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            value.as_mut_ptr().cast::<c_void>(),
            &raw mut length,
            ptr::null_mut(),
            0,
        )
    };
    if status != 0 || length != mem::size_of::<T>() {
        return None;
    }
    // SAFETY: The buffer started zeroed, and `PlainData` accepts any bytes.
    Some(unsafe { value.assume_init() })
}

/// Reads a text value by name.
pub(crate) fn read_string(name: &CStr) -> Option<String> {
    let mut length = 0;
    // SAFETY: A null output pointer asks the kernel for the required size.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            ptr::null_mut(),
            &raw mut length,
            ptr::null_mut(),
            0,
        )
    };
    if status != 0 || length == 0 {
        return None;
    }

    let mut bytes = vec![0_u8; length];
    // SAFETY: `bytes` is writable for `length` bytes.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            bytes.as_mut_ptr().cast::<c_void>(),
            &raw mut length,
            ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return None;
    }
    let text = CStr::from_bytes_until_nul(&bytes).ok()?;
    Some(text.to_string_lossy().into_owned())
}

/// Copies a variable-length list into `buffer` and returns the filled part.
///
/// `buffer` keeps its allocation between calls, so repeated queries do not
/// allocate after the first few samples.
pub(crate) fn read_list<'a>(mib: &mut [c_int], buffer: &'a mut Vec<u8>) -> io::Result<&'a [u8]> {
    let mut length = buffer.len();
    if length == 0 || !copy_list(mib, buffer, &mut length)? {
        let mut required = 0;
        // SAFETY: A null output pointer asks the kernel for the required size.
        let status = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                mib.len() as u32,
                ptr::null_mut(),
                &raw mut required,
                ptr::null_mut(),
                0,
            )
        };
        if status != 0 {
            return Err(io::Error::last_os_error());
        }
        buffer.resize(required + LIST_HEADROOM_BYTES, 0);
        length = buffer.len();
        if !copy_list(mib, buffer, &mut length)? {
            return Err(io::Error::from_raw_os_error(libc::ENOMEM));
        }
    }
    Ok(&buffer[..length])
}

/// Copies the list. Returns `false` if `buffer` is too small.
fn copy_list(mib: &mut [c_int], buffer: &mut [u8], length: &mut usize) -> io::Result<bool> {
    // SAFETY: `buffer` is writable for `length` bytes.
    let status = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            buffer.as_mut_ptr().cast::<c_void>(),
            length,
            ptr::null_mut(),
            0,
        )
    };
    if status == 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ENOMEM) {
        Ok(false)
    } else {
        Err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_fixed_size_values() {
        let cpus = read::<i32>(c"hw.logicalcpu").expect("every Mac reports its CPU count");
        assert!(cpus > 0);
    }

    #[test]
    fn rejects_a_size_mismatch() {
        assert_eq!(read::<u32>(c"hw.memsize"), None);
    }

    #[test]
    fn returns_none_for_an_unknown_name() {
        assert_eq!(read::<u32>(c"eagle_eye.does_not_exist"), None);
        assert_eq!(read_string(c"eagle_eye.does_not_exist"), None);
    }

    #[test]
    fn reuses_the_list_buffer() {
        let mut buffer = Vec::new();
        let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL, 0];
        assert!(!read_list(&mut mib, &mut buffer).unwrap().is_empty());
        let capacity = buffer.capacity();
        assert!(!read_list(&mut mib, &mut buffer).unwrap().is_empty());
        assert_eq!(buffer.capacity(), capacity);
    }
}
