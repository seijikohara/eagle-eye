//! The dialog that saves the recorded history.

use std::{
    fs::{self, File},
    io::{self, Write as _},
    os::fd::AsRawFd as _,
    path::Path,
    process,
    sync::Arc,
};

use eagle_eye_metrics::Snapshot;
use gpui_kit::{App, AppContext as _, Task};
use jiff::tz::TimeZone;

use crate::export::Subject;

/// Asks for a file, and saves the values of `subject` in `snapshots` there.
///
/// The task ends when the file is complete, or when the user cancels the
/// dialog. Its error is a text for the user. The work happens on the background
/// executor, because an hour contains thousands of samples.
pub fn export(
    subject: Subject,
    snapshots: Vec<Arc<Snapshot>>,
    cx: &App,
) -> Task<Result<(), String>> {
    let time_zone = TimeZone::system();
    let name = subject.file_name(&snapshots, &time_zone);
    // Without a folder, macOS chooses the first folder of the dialog.
    let answer = cx.prompt_for_new_path(Path::new(""), Some(&name));
    cx.background_spawn(async move {
        let file = match answer.await {
            Ok(Ok(Some(file))) => file,
            Ok(Err(error)) => return Err(error.to_string()),
            Ok(Ok(None)) | Err(_) => return Ok(()),
        };
        let csv = subject.csv(&snapshots, &time_zone);
        replace(&file, |target| target.write_all(csv.as_bytes())).map_err(|error| error.to_string())
    })
}

/// Saves the content that `write` produces as `file`.
///
/// A failure leaves an existing file as it was. The content therefore goes to a
/// hidden file first. Both files are in the same folder, because a file can
/// replace another one only on the same volume.
pub(super) fn replace(
    file: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let temporary = file.with_file_name(format!(".eagle-eye-{}.tmp", process::id()));
    let mut target = File::create_new(&temporary)?;
    let result = write(&mut target)
        .and_then(|()| flush(&target))
        .and_then(|()| fs::rename(&temporary, file));
    if result.is_err()
        && let Err(error) = fs::remove_file(&temporary)
    {
        log::warn!("Cannot remove {}: {error}", temporary.display());
    }
    result
}

/// Waits until the volume stores the content of `file`.
///
/// Some network volumes cannot empty the memory of their disk. For such a
/// volume, the function waits until the server has the content.
fn flush(file: &File) -> io::Result<()> {
    flush_with(|| file.sync_all(), || sync(file))
}

/// Calls `complete`, which also empties the memory of the disk. If the volume
/// does not support the function, calls `simple`.
fn flush_with(
    complete: impl FnOnce() -> io::Result<()>,
    simple: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    match complete() {
        Err(error) if is_unsupported(&error) => simple(),
        result => result,
    }
}

fn is_unsupported(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::Unsupported
        || matches!(
            error.raw_os_error(),
            // The file system of WebDAV returns `ENOTTY`.
            Some(libc::ENOTTY | libc::ENOTSUP | libc::EOPNOTSUPP)
        )
}

/// Sends the content of `file` to its volume. The standard library has no such
/// function, because `sync_all` always uses `F_FULLFSYNC` on macOS.
fn sync(file: &File) -> io::Result<()> {
    loop {
        // SAFETY: The descriptor stays open, because `file` is borrowed.
        if unsafe { libc::fsync(file.as_raw_fd()) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_volume_without_the_complete_function_uses_the_simple_function() {
        for code in [libc::ENOTTY, libc::ENOTSUP, libc::EOPNOTSUPP] {
            let complete = || Err(io::Error::from_raw_os_error(code));
            flush_with(complete, || Ok(())).unwrap();
            let failure = || Err(io::Error::from_raw_os_error(libc::EIO));
            let error = flush_with(complete, failure).unwrap_err();
            assert_eq!(error.raw_os_error(), Some(libc::EIO), "{code}");
        }
    }

    #[test]
    fn another_failure_of_the_complete_function_stays() {
        let simple = || -> io::Result<()> { panic!("the simple function") };
        flush_with(|| Ok(()), simple).unwrap();
        for code in [libc::EIO, libc::ENOSPC, libc::EINVAL] {
            let complete = || Err(io::Error::from_raw_os_error(code));
            let error = flush_with(complete, simple).unwrap_err();
            assert_eq!(error.raw_os_error(), Some(code));
        }
    }

    #[test]
    fn the_simple_function_accepts_a_local_file() {
        sync(&File::open("Cargo.toml").unwrap()).unwrap();
    }
}
