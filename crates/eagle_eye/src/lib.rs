//! The Eagle Eye user interface.
#![allow(
    missing_docs,
    reason = "the library exists only for the app and its tests"
)]

#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;

pub mod actions;
pub mod alerts;
pub mod app_icon;
pub mod assets;
pub mod facts;
pub mod format;
pub mod history;
pub mod information;
pub mod monitor;
pub mod process_list;
pub mod resource;
pub mod settings;
pub mod single_instance;
pub mod theme;
pub mod trends;
pub mod ui;
pub mod window_frame;

use gpui::{
    App, AppContext as _, Entity, QuitMode, TaskExt as _, TitlebarOptions, Window, WindowBounds,
    WindowOptions, point, px,
};

use crate::{
    actions::SystemInformation,
    assets::Assets,
    monitor::Monitor,
    settings::Settings,
    theme::Theme,
    ui::Workspace,
    window_frame::{MIN_SIZE, PREFERRED_SIZE, WindowFrame, default_size},
};

/// Starts the app. The function returns when the app quits, or immediately if
/// the app already runs.
pub fn run() {
    if single_instance::show_earlier_instance() {
        return;
    }
    gpui_platform::application()
        .with_assets(Assets)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.set_global(Theme::for_appearance(cx.window_appearance()));
            actions::init(cx);
            cx.on_action(|_: &SystemInformation, cx| ui::information::show(information::read, cx));
            quit_with_main_window(cx);
            let window = cx.open_window(window_options(cx), |window, cx| {
                let monitor = cx.new(Monitor::new);
                keep_settings(&monitor, cx);
                cx.new(|cx| Workspace::new(monitor, window, cx))
            });
            cx.spawn(async move |cx| {
                let window = window.await?;
                let frame = window.update(cx, |_, window, _| WindowFrame::new(window))?;
                if let Some(frame) = frame {
                    frame.restore();
                    frame.show();
                }
                window.update(cx, |_, window, cx| {
                    cx.observe_window_bounds(window, |_, window, _| save_frame(window))
                        .detach();
                })
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

/// Quits the app when the main window closes. No command opens the main window
/// again, so the app must not continue with only another window.
fn quit_with_main_window(cx: &App) {
    cx.on_window_closed(|cx, _| {
        if !has_main_window(cx) {
            cx.quit();
        }
    })
    .detach();
}

fn has_main_window(cx: &App) -> bool {
    cx.windows()
        .iter()
        .any(|window| window.downcast::<Workspace>().is_some())
}

/// Restores the settings of the previous start, and saves all later changes.
fn keep_settings(monitor: &Entity<Monitor>, cx: &mut App) {
    let mut saved = Settings::load();
    monitor.update(cx, |monitor, cx| monitor.change_settings(saved, cx));
    cx.observe(monitor, move |monitor, cx| {
        let settings = monitor.read(cx).settings();
        if settings != saved {
            settings.save();
            saved = settings;
        }
    })
    .detach();
}

/// A window in full-screen mode has no position, so the last frame stays saved.
fn save_frame(window: &Window) {
    if !window.is_fullscreen()
        && let Some(frame) = WindowFrame::new(window)
    {
        frame.save();
    }
}

fn window_options(cx: &App) -> WindowOptions {
    let size = cx.primary_display().map_or(PREFERRED_SIZE, |display| {
        default_size(display.visible_bounds().size)
    });
    WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size, cx)),
        // The window appears after it has the frame of the previous start.
        show: false,
        window_min_size: Some(MIN_SIZE),
        titlebar: Some(TitlebarOptions {
            title: Some("Eagle Eye".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(16.), px(15.))),
        }),
        app_owns_titlebar_drag: true,
        ..WindowOptions::default()
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Task, TestAppContext, px, size};

    use super::*;
    use crate::ui::information::InformationWindow;

    #[gpui::test]
    fn the_app_needs_its_main_window(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Theme::dark());
            actions::init(cx);
        });
        let window_size = size(px(1_440.), px(900.));
        let monitor = cx.new(|_| Monitor::with_recording(fixtures::host(), []));
        let weak_monitor = monitor.downgrade();
        let main = cx.open_window(window_size, |window, cx| {
            Workspace::new(monitor, window, cx)
        });
        let other = cx.open_window(window_size, |window, cx| {
            InformationWindow::new(|_| Task::ready(fixtures::readings()), window, cx)
        });
        cx.run_until_parked();
        assert!(cx.update(|cx| has_main_window(cx)));

        cx.simulate_keystrokes(main.into(), "cmd-w");
        assert_eq!(cx.windows(), [other.into()]);
        assert!(!cx.update(|cx| has_main_window(cx)));
        assert!(
            weak_monitor.upgrade().is_none(),
            "the measurement must stop"
        );
    }
}
