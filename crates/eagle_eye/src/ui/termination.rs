//! The dialog that ends a process.

use std::io::ErrorKind;

use eagle_eye_metrics::{ProcessSample, Termination, terminate};
use gpui_kit::{App, PromptButton, PromptLevel, Window};

/// Ends `process` after a confirmation. Does nothing for the kernel, which
/// nobody can end.
///
/// The dialog belongs to macOS. It stays above the window, and its keys are the keys
/// of every other app.
pub fn confirm_termination(
    process: &ProcessSample,
    termination: Termination,
    window: &mut Window,
    cx: &mut App,
) {
    let id = process.identity.id;
    if id.is_kernel() {
        return;
    }
    let name = &process.identity.name;
    let (title, detail, answer) = match termination {
        Termination::Quit => (
            format!("Quit “{name}”?"),
            "The process can save its state before it quits.",
            "Quit",
        ),
        Termination::Force => (
            format!("Force quit “{name}”?"),
            "The process stops immediately. You lose unsaved changes.",
            "Force Quit",
        ),
    };
    let answers = [PromptButton::ok(answer), PromptButton::cancel("Cancel")];
    let confirmation = window.prompt(PromptLevel::Warning, &title, Some(detail), &answers, cx);
    let failure_title = format!("“{name}” did not quit");
    window
        .spawn(cx, async move |cx| {
            if confirmation.await != Ok(0) {
                return;
            }
            let Err(error) = terminate(id, termination) else {
                return;
            };
            let reason = match error.kind() {
                ErrorKind::PermissionDenied => {
                    "The process belongs to another user. Only an administrator can end it."
                        .to_owned()
                }
                _ => error.to_string(),
            };
            let answers = [PromptButton::ok("OK")];
            let message = cx.update(|window, cx| {
                window.prompt(
                    PromptLevel::Critical,
                    &failure_title,
                    Some(&reason),
                    &answers,
                    cx,
                )
            });
            if let Ok(message) = message {
                message.await.ok();
            }
        })
        .detach();
}
