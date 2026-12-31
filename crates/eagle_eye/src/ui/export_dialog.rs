//! The dialog that saves the recorded history.

use std::{fs, path::Path, sync::Arc};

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
        fs::write(file, subject.csv(&snapshots, &time_zone)).map_err(|error| error.to_string())
    })
}
