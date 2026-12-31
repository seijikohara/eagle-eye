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
pub mod export;
pub mod facts;
pub mod format;
pub mod history;
pub mod information;
pub mod login_item;
pub mod monitor;
pub mod process_list;
pub mod resource;
pub mod settings;
pub mod single_instance;
pub mod theme;
pub mod trends;
pub mod ui;
pub mod window_frame;

use gpui_kit::{
    App, AppContext as _, Entity, QuitMode, TaskExt as _, TitlebarOptions, Window, WindowBounds,
    WindowOptions, component::TitleBar, point, px,
};

use crate::{
    actions::{SystemInformation, ToggleSettings},
    assets::Assets,
    monitor::Monitor,
    settings::Settings,
    ui::Workspace,
    window_frame::{MIN_SIZE, PREFERRED_SIZE, WindowFrame, default_size},
};

/// Starts the app. The function returns when the app quits, or immediately if
/// the app already runs.
pub fn run() {
    if single_instance::show_earlier_instance() {
        return;
    }
    gpui_kit::application()
        .with_assets(Assets)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            init(cx);
            handle_commands_of_every_window(cx);
            on_main_window_closed(cx, App::quit);
            let window = gpui_kit::open_window(window_options(cx), cx, |window, cx| {
                let monitor = cx.new(Monitor::new);
                keep_settings(&monitor, cx);
                cx.new(|cx| Workspace::new(monitor, window, cx))
            });
            cx.spawn(async move |cx| {
                let (window, workspace) = window.await?;
                let frame = window.update(cx, |_, window, _| WindowFrame::new(window))?;
                if let Some(frame) = frame {
                    frame.restore();
                    frame.show();
                }
                window.update(cx, |_, window, cx| {
                    workspace.update(cx, |_, cx| {
                        cx.observe_window_bounds(window, |_, window, _| save_frame(window))
                            .detach();
                    });
                })
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

/// Prepares the components, the colors, and the commands. Every window needs
/// them.
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    theme::init(cx);
    actions::init(cx);
}

/// Handles the commands of the app menu that open a window or a part of one.
fn handle_commands_of_every_window(cx: &mut App) {
    cx.on_action(|_: &SystemInformation, cx| ui::information::show(information::read, cx));
    // The main window handles this command itself while it is active.
    cx.on_action(|_: &ToggleSettings, cx| ui::show_settings(cx));
}

/// Calls `quit` when the main window closes. No command opens the main window
/// again, so the app must not continue with only another window.
fn on_main_window_closed(cx: &App, quit: impl Fn(&App) + 'static) {
    cx.on_window_closed(move |cx, _| {
        if !ui::has_main_window(cx) {
            quit(cx);
        }
    })
    .detach();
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
            traffic_light_position: Some(point(px(16.), px(15.))),
            ..TitleBar::title_bar_options()
        }),
        ..TitleBar::window_options()
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use gpui_kit::{Task, TestAppContext, base::Root, px, size};

    use super::*;
    use crate::ui::information::InformationWindow;

    #[gpui_kit::test]
    fn the_app_quits_with_its_main_window(cx: &mut TestAppContext) {
        cx.update(|cx| {
            init(cx);
        });
        let quits = Rc::new(Cell::new(0));
        cx.update(|cx| {
            let quits = quits.clone();
            on_main_window_closed(cx, move |_| quits.set(quits.get() + 1));
        });
        let window_size = size(px(1_440.), px(900.));
        let monitor = cx.new(|_| Monitor::with_recording(fixtures::host(), []));
        let weak_monitor = monitor.downgrade();
        let main = cx.open_window(window_size, |window, cx| {
            let workspace = cx.new(|cx| Workspace::new(monitor, window, cx));
            Root::new(workspace, window, cx)
        });
        let [closed_first, other] = [(); 2].map(|()| {
            cx.open_window(window_size, |window, cx| {
                let content = cx.new(|cx| {
                    InformationWindow::new(|_| Task::ready(fixtures::readings()), window, cx)
                });
                Root::new(content, window, cx)
            })
        });
        cx.run_until_parked();

        cx.simulate_keystrokes(closed_first.into(), "cmd-w");
        assert_eq!(cx.windows().len(), 2);
        assert_eq!(quits.get(), 0);

        cx.simulate_keystrokes(main.into(), "cmd-w");
        assert_eq!(cx.windows(), [other.into()]);
        assert_eq!(quits.get(), 1);
        assert!(
            weak_monitor.upgrade().is_none(),
            "the measurement must stop"
        );
    }
}
