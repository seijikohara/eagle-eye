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
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            cx.set_global(Theme::for_appearance(cx.window_appearance()));
            actions::init(cx);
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
