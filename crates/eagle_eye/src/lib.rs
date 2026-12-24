//! The Eagle Eye user interface.
#![allow(
    missing_docs,
    reason = "the library exists only for the app and its tests"
)]

#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;

pub mod actions;
pub mod alerts;
pub mod assets;
pub mod facts;
pub mod format;
pub mod history;
pub mod monitor;
pub mod process_list;
pub mod resource;
pub mod theme;
pub mod ui;

use gpui::{
    App, AppContext as _, Bounds, QuitMode, TaskExt as _, TitlebarOptions, WindowBounds,
    WindowOptions, point, px, size,
};

use crate::{assets::Assets, monitor::Monitor, theme::Theme, ui::Workspace};

/// Starts the app. The function returns when the app quits.
pub fn run() {
    gpui_platform::application()
        .with_assets(Assets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            cx.set_global(Theme::for_appearance(cx.window_appearance()));
            actions::init(cx);
            cx.open_window(window_options(cx), |window, cx| {
                let monitor = cx.new(Monitor::new);
                cx.new(|cx| Workspace::new(monitor, window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

fn window_options(cx: &App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(1_240.), px(840.)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(920.), px(640.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Eagle Eye".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(16.), px(15.))),
        }),
        app_owns_titlebar_drag: true,
        ..WindowOptions::default()
    }
}
