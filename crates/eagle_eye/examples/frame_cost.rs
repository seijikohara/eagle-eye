//! Measures the time that the window needs to show a new sample.
//!
//! The result covers the state update, the layout, and the scene. The result
//! does not cover the sampling and the work of the GPU.
//!
//! ```sh
//! cargo run --release --example frame_cost --features fixtures
//! ```

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::Result;
use eagle_eye::{
    actions,
    assets::Assets,
    fixtures,
    monitor::Monitor,
    resource::{Resource, TimeRange},
    theme::Theme,
    ui::Workspace,
};
use gpui::{AppContext as _, HeadlessAppContext, px, size};

/// The number of samples in the history. One hour is the longest history.
const RECORDED_SECONDS: u64 = 3_600;
/// The first frames fill the caches, so the result ignores them.
const WARM_UP_FRAMES: u64 = 20;
const MEASURED_FRAMES: u64 = 200;

fn main() -> Result<()> {
    println!(
        "{:<10}{:<10}{:>10}{:>10}",
        "Resource", "Range", "Median", "Slowest"
    );
    for resource in Resource::ALL {
        for range in [TimeRange::FiveMinutes, TimeRange::OneHour] {
            let mut frames = measure(resource, range)?;
            frames.sort_unstable();
            println!(
                "{:<10}{:<10}{:>10.2?}{:>10.2?}",
                format!("{resource:?}"),
                range.label(),
                frames[frames.len() / 2],
                frames[frames.len() - 1],
            );
        }
    }
    Ok(())
}

fn measure(resource: Resource, range: TimeRange) -> Result<Vec<Duration>> {
    let text_system = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(Assets), || {
        gpui_platform::current_headless_renderer()
    });
    cx.update(|cx| {
        cx.set_global(Theme::dark());
        actions::init(cx);
    });
    let monitor = cx.update(|cx| {
        let samples = (0..RECORDED_SECONDS).map(fixtures::snapshot);
        cx.new(|_| Monitor::with_recording(fixtures::host(), samples))
    });
    cx.update(|cx| {
        monitor.update(cx, |monitor, cx| {
            monitor.set_focus(resource, cx);
            monitor.set_range(range, cx);
        });
    });
    let window = cx.open_window(size(px(1_240.), px(840.)), |window, cx| {
        cx.new(|cx| Workspace::new(monitor.clone(), window, cx))
    })?;
    cx.run_until_parked();

    let mut frames = Vec::new();
    for frame in 0..WARM_UP_FRAMES + MEASURED_FRAMES {
        let snapshot = fixtures::snapshot(RECORDED_SECONDS + frame);
        let start = Instant::now();
        cx.update(|cx| monitor.update(cx, |monitor, cx| monitor.record(snapshot, cx)));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
        if frame >= WARM_UP_FRAMES {
            frames.push(start.elapsed());
        }
    }
    Ok(frames)
}
