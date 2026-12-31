//! Measures the time that the window needs to show a new sample, to follow the
//! pointer, to scroll the processes, and to move the charts between two samples.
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
    assets::Assets,
    fixtures,
    monitor::Monitor,
    resource::TimeRange,
    settings::{ChartMotion, LineShape, Settings},
    theme,
    ui::Workspace,
    window_frame::{MIN_SIZE, PREFERRED_SIZE},
};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, HeadlessAppContext, MouseMoveEvent, Pixels, PlatformInput,
    Point, ScrollDelta, ScrollEvent, Size, WindowAppearance, base::Root, point, px, size,
};

/// The number of samples in the history. One hour is the longest history.
const RECORDED_SECONDS: u64 = 3_600;
/// The number of background services in addition to the usual processes.
const SERVICES: usize = 400;
/// The first frames fill the caches, so the result ignores them.
const WARM_UP_FRAMES: u64 = 20;
const MEASURED_FRAMES: u64 = 200;
/// Windows that fill common displays.
const LARGE_SIZES: [Size<Pixels>; 3] = [
    size(px(1_920.), px(1_050.)),
    size(px(2_560.), px(1_410.)),
    size(px(3_840.), px(2_130.)),
];

fn main() -> Result<()> {
    println!(
        "{:<14}{:<8}{:<10}{:<10}{:>10}{:>10}",
        "Window", "Range", "Lines", "Event", "Median", "Slowest"
    );
    for window in [MIN_SIZE, PREFERRED_SIZE].into_iter().chain(LARGE_SIZES) {
        measure(window, TimeRange::FiveMinutes, LineShape::Straight)?;
    }
    measure(PREFERRED_SIZE, TimeRange::FiveMinutes, LineShape::Curved)?;
    measure(PREFERRED_SIZE, TimeRange::OneHour, LineShape::Straight)
}

/// Prints the frame times for each event. A headless window draws a frame at the
/// end of each update that changes a view.
fn measure(size: Size<Pixels>, range: TimeRange, lines: LineShape) -> Result<()> {
    let text_system = gpui_kit::platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(Assets), || {
        gpui_kit::platform::current_headless_renderer()
    });
    cx.update(|cx| {
        eagle_eye::init(cx);
        theme::apply(WindowAppearance::Dark, cx);
    });
    let snapshot = |seconds| fixtures::busy_snapshot(seconds, SERVICES);
    let monitor = cx.update(|cx| {
        let samples = (0..RECORDED_SECONDS).map(snapshot);
        cx.new(|_| Monitor::with_recording(fixtures::host(), samples))
    });
    cx.update(|cx| {
        monitor.update(cx, |monitor, cx| {
            monitor.set_range(range, cx);
            monitor.change_settings(
                Settings {
                    lines,
                    ..Settings::default()
                },
                cx,
            );
        });
    });
    let window = cx.open_window(size, |window, cx| {
        let workspace = cx.new(|cx| Workspace::new(monitor.clone(), window, cx));
        cx.new(|cx| Root::new(workspace, window, cx))
    })?;
    cx.run_until_parked();

    let report = |event: &str, mut frames: Vec<Duration>| {
        frames.sort_unstable();
        println!(
            "{:<14}{:<8}{:<10}{event:<10}{:>10.2?}{:>10.2?}",
            format!("{} x {}", size.width.as_f32(), size.height.as_f32()),
            range.label(),
            format!("{lines:?}"),
            frames[frames.len() / 2],
            frames[frames.len() - 1],
        );
    };

    let samples = measure_frames(|frame| {
        let snapshot = snapshot(RECORDED_SECONDS + frame);
        let start = Instant::now();
        cx.update(|cx| monitor.update(cx, |monitor, cx| monitor.record(snapshot, cx)));
        cx.run_until_parked();
        Ok(start.elapsed())
    })?;
    report("Sample", samples);

    // The pointer stays in the chart of the CPU panel.
    let pointer_moves = measure_frames(|frame| {
        let position = point(px(40. + (frame * 8 % 240) as f32), px(150.));
        send(&mut cx, window.into(), pointer(position))
    })?;
    report("Pointer", pointer_moves);

    let in_table = point(size.width * 0.7, size.height * 0.75);
    let row_changes = measure_frames(|frame| {
        let position = in_table + point(px(0.), px(24. * (frame % 6) as f32));
        send(&mut cx, window.into(), pointer(position))
    })?;
    report("Rows", row_changes);

    // The list scrolls down and then back to the top.
    let scrolls = measure_frames(|frame| {
        let is_first_half = frame < (WARM_UP_FRAMES + MEASURED_FRAMES) / 2;
        let distance = if is_first_half { -31. } else { 31. };
        let event = ScrollEvent {
            position: in_table,
            delta: ScrollDelta::Pixels(point(px(0.), px(distance))),
            ..ScrollEvent::default()
        };
        send(&mut cx, window.into(), PlatformInput::Scroll(event))
    })?;
    report("Scroll", scrolls);

    cx.update(|cx| {
        monitor.update(cx, |monitor, cx| {
            let settings = Settings {
                motion: ChartMotion::UpTo60Frames,
                ..monitor.settings()
            };
            monitor.change_settings(settings, cx);
        });
    });
    let movements = measure_frames(|_| {
        cx.run_until_parked();
        // The timer of the next movement ends.
        cx.advance_clock(Duration::from_secs(10));
        cx.run_until_parked();
        let start = Instant::now();
        let callbacks = cx.update_window(window.into(), |_, window, cx| {
            window.simulate_next_frame(cx)
        })?;
        assert!(callbacks > 0, "the charts do not move");
        Ok(start.elapsed())
    })?;
    report("Movement", movements);
    Ok(())
}

/// Calls `draw` for each frame and returns the times after the warm-up.
fn measure_frames(mut draw: impl FnMut(u64) -> Result<Duration>) -> Result<Vec<Duration>> {
    for frame in 0..WARM_UP_FRAMES {
        draw(frame)?;
    }
    (WARM_UP_FRAMES..WARM_UP_FRAMES + MEASURED_FRAMES)
        .map(draw)
        .collect()
}

fn pointer(position: Point<Pixels>) -> PlatformInput {
    PlatformInput::MouseMove(MouseMoveEvent {
        position,
        ..MouseMoveEvent::default()
    })
}

/// Sends an input to the window and returns the time until the next frame is
/// ready.
fn send(
    cx: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    input: PlatformInput,
) -> Result<Duration> {
    let start = Instant::now();
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(input, cx);
    })?;
    cx.run_until_parked();
    Ok(start.elapsed())
}
