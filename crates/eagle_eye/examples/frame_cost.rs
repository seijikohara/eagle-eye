//! Measures the time that the window needs to show a new sample, to follow the
//! pointer in a chart, and to move the charts between two samples.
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
    resource::TimeRange,
    settings::{ChartMotion, LineShape, Settings},
    theme::Theme,
    ui::Workspace,
    window_frame::{MIN_SIZE, PREFERRED_SIZE},
};
use gpui::{
    AppContext as _, HeadlessAppContext, MouseMoveEvent, Pixels, PlatformInput, Size, point, px,
    size,
};

/// The number of samples in the history. One hour is the longest history.
const RECORDED_SECONDS: u64 = 3_600;
/// The first frames fill the caches, so the result ignores them.
const WARM_UP_FRAMES: u64 = 20;
const MEASURED_FRAMES: u64 = 200;
/// A window that fills a 4K display.
const FULL_SCREEN: Size<Pixels> = size(px(3_840.), px(2_130.));

/// The frame times for each event.
struct Measurement {
    samples: Vec<Duration>,
    pointer_moves: Vec<Duration>,
    movements: Vec<Duration>,
}

fn main() -> Result<()> {
    println!(
        "{:<14}{:<10}{:<12}{:<12}{:>10}{:>10}",
        "Window", "Range", "Lines", "Event", "Median", "Slowest"
    );
    for window in [MIN_SIZE, PREFERRED_SIZE, FULL_SCREEN] {
        for (range, lines) in [
            (TimeRange::FiveMinutes, LineShape::Straight),
            (TimeRange::FiveMinutes, LineShape::Curved),
            (TimeRange::OneHour, LineShape::Straight),
        ] {
            let measurement = measure(window, range, lines)?;
            for (event, mut frames) in [
                ("Sample", measurement.samples),
                ("Pointer", measurement.pointer_moves),
                ("Movement", measurement.movements),
            ] {
                frames.sort_unstable();
                println!(
                    "{:<14}{:<10}{:<12}{event:<12}{:>10.2?}{:>10.2?}",
                    format!("{} x {}", window.width.as_f32(), window.height.as_f32()),
                    range.label(),
                    format!("{lines:?}"),
                    frames[frames.len() / 2],
                    frames[frames.len() - 1],
                );
            }
        }
    }
    Ok(())
}

fn measure(size: Size<Pixels>, range: TimeRange, lines: LineShape) -> Result<Measurement> {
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
        cx.new(|cx| Workspace::new(monitor.clone(), window, cx))
    })?;
    cx.run_until_parked();

    let mut samples = Vec::new();
    for frame in 0..WARM_UP_FRAMES + MEASURED_FRAMES {
        let snapshot = fixtures::snapshot(RECORDED_SECONDS + frame);
        let start = Instant::now();
        cx.update(|cx| monitor.update(cx, |monitor, cx| monitor.record(snapshot, cx)));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
        if frame >= WARM_UP_FRAMES {
            samples.push(start.elapsed());
        }
    }

    let mut pointer_moves = Vec::new();
    for frame in 0..WARM_UP_FRAMES + MEASURED_FRAMES {
        // The pointer stays in the chart of the CPU panel.
        let position = point(px(40. + frame as f32), px(150.));
        let start = Instant::now();
        cx.update_window(window.into(), |_, window, cx| {
            let event = MouseMoveEvent {
                position,
                ..MouseMoveEvent::default()
            };
            window.dispatch_event(PlatformInput::MouseMove(event), cx);
        })?;
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
        if frame >= WARM_UP_FRAMES {
            pointer_moves.push(start.elapsed());
        }
    }

    cx.update(|cx| {
        monitor.update(cx, |monitor, cx| {
            let settings = Settings {
                motion: ChartMotion::UpTo60Frames,
                ..monitor.settings()
            };
            monitor.change_settings(settings, cx);
        });
    });
    let mut movements = Vec::new();
    for frame in 0..WARM_UP_FRAMES + MEASURED_FRAMES {
        cx.run_until_parked();
        // The timer of the next movement ends.
        cx.advance_clock(Duration::from_secs(10));
        cx.run_until_parked();
        let start = Instant::now();
        let callbacks = cx.update_window(window.into(), |_, window, cx| {
            let callbacks = window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
            callbacks
        })?;
        assert!(callbacks > 0, "the charts do not move");
        if frame >= WARM_UP_FRAMES {
            movements.push(start.elapsed());
        }
    }
    Ok(Measurement {
        samples,
        pointer_moves,
        movements,
    })
}
