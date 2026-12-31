//! The movement of the charts between two samples.

use std::time::{Duration, Instant, SystemTime};

use gpui_kit::{Context, Entity, Pixels, Subscription, Window, px};

use crate::{history::millis, monitor::Monitor, resource::Resource, ui::layout::Layout};

/// The distance that the charts move in one frame, if the frame rate allows
/// it. A shorter distance is not visible, so it needs no frame.
const STEP: Pixels = px(0.25);
/// The time between two frames of most displays.
const DEFAULT_REFRESH_INTERVAL: Duration = Duration::from_nanos(16_666_667);

/// Requests the frames that move the charts between two samples.
///
/// The state is separate from the monitor. A frame therefore redraws the charts
/// and nothing else. GPUI delivers no frames to a hidden window, so the
/// movement stops there.
pub struct Scroller {
    monitor: Entity<Monitor>,
    is_running: bool,
    _observation: Subscription,
}

impl Scroller {
    pub fn new(monitor: Entity<Monitor>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let observation = cx.observe_in(&monitor, window, |this, _, window, cx| {
            if !this.is_running {
                this.move_charts(window, cx);
            }
        });
        Self {
            monitor,
            is_running: false,
            _observation: observation,
        }
    }

    /// Moves the charts to the current time and requests the next frame.
    fn move_charts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let start = Instant::now();
        let now = millis(SystemTime::now());
        let shortest_interval = self.monitor.update(cx, |monitor, _| monitor.advance(now));
        self.is_running = shortest_interval.is_some();
        let Some(shortest_interval) = shortest_interval else {
            return;
        };
        cx.notify();

        let monitor = self.monitor.read(cx);
        let layout = Layout::new(window.viewport_size(), monitor.settings().panels);
        // All charts have the same speed or are slower than the widest one.
        let width = Resource::ALL
            .map(|resource| layout.panel(resource).width)
            .into_iter()
            .fold(STEP, Pixels::max);
        let range = monitor.range().duration();
        let interval = shortest_interval.max(range.mul_f32(STEP / width));
        // The display shows a frame only at fixed times. The timer ends between
        // two of these times, so a small delay does not skip a frame.
        let refresh_interval = window
            .refresh_interval(cx)
            .unwrap_or(DEFAULT_REFRESH_INTERVAL);
        let wait = interval.saturating_sub(refresh_interval / 2);
        cx.spawn_in(window, async move |this, cx| {
            let timer = cx
                .background_executor()
                .timer(wait.saturating_sub(start.elapsed()));
            timer.await;
            this.update_in(cx, |_, window, cx| {
                cx.on_next_frame(window, Self::move_charts);
            })
            .ok();
        })
        .detach();
    }
}
