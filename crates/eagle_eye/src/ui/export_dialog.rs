//! The dialog that saves the recorded history.

use std::{
    fs::{self, File},
    io::{self, Write as _},
    path::Path,
    process,
    sync::Arc,
};

use eagle_eye_metrics::Snapshot;
use gpui::{App, AppContext as _, Task};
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
fn flush(file: &File) -> io::Result<()> {
    match file.sync_all() {
        // The command is optional for a file system. The write succeeded, so
        // the export is complete.
        Err(error) if error.kind() == io::ErrorKind::Unsupported => {
            log::warn!("The volume cannot flush the history: {error}");
            Ok(())
        }
        result => result,
    }
}
