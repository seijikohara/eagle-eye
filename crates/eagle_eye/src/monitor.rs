//! The state that all views share.

use std::{sync::Arc, time::Duration};

use eagle_eye_metrics::{HostInfo, Sampler, Snapshot};
use gpui::{AppContext as _, Context, EventEmitter, Task};

use crate::{
    alerts::{AlertLog, Severity},
    history::{History, Millis, TimeWindow, millis},
    resource::{Resource, TimeRange},
};

/// The time between two samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateInterval {
    #[default]
    OneSecond,
    TwoSeconds,
    FiveSeconds,
}

impl UpdateInterval {
    pub const ALL: [Self; 3] = [Self::OneSecond, Self::TwoSeconds, Self::FiveSeconds];

    pub fn label(self) -> &'static str {
        match self {
            Self::OneSecond => "Every second",
            Self::TwoSeconds => "Every 2 seconds",
            Self::FiveSeconds => "Every 5 seconds",
        }
    }

    pub fn duration(self) -> Duration {
        Duration::from_secs(match self {
            Self::OneSecond => 1,
            Self::TwoSeconds => 2,
            Self::FiveSeconds => 5,
        })
    }
}

/// A change that some views handle separately from a new sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonitorEvent {
    FocusChanged(Resource),
}

/// A past moment that the window shows instead of live data.
#[derive(Clone, Debug)]
struct Pin {
    time: Millis,
    /// The right edge of the charts. It stays fixed while the moment is pinned.
    window_end: Millis,
    /// The pinned sample. The history can drop it during a long pause.
    snapshot: Arc<Snapshot>,
    /// Whether `snapshot` contains every process.
    is_complete: bool,
}

/// Collects samples and holds the choices that affect the whole window.
pub struct Monitor {
    host: Option<HostInfo>,
    history: History,
    alerts: AlertLog,
    focus: Resource,
    range: TimeRange,
    interval: UpdateInterval,
    pin: Option<Pin>,
    /// Stops the collection when the monitor is dropped.
    _sampling: Task<()>,
}

impl EventEmitter<MonitorEvent> for Monitor {}

impl Monitor {
    /// Creates a monitor that samples this Mac until it is dropped.
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut monitor = Self::idle();
        monitor._sampling = Self::sample_repeatedly(cx);
        monitor
    }

    /// Creates a monitor that shows recorded data and collects nothing.
    #[cfg(any(test, feature = "fixtures"))]
    pub fn with_recording(host: HostInfo, snapshots: impl IntoIterator<Item = Snapshot>) -> Self {
        let mut monitor = Self::idle();
        monitor.host = Some(host);
        for snapshot in snapshots {
            monitor.store(snapshot);
        }
        monitor
    }

    fn idle() -> Self {
        Self {
            host: None,
            history: History::default(),
            alerts: AlertLog::default(),
            focus: Resource::default(),
            range: TimeRange::default(),
            interval: UpdateInterval::default(),
            pin: None,
            _sampling: Task::ready(()),
        }
    }

    /// Samples on the background executor, so slow system calls never delay a
    /// frame.
    fn sample_repeatedly(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            let mut sampler = cx.background_spawn(async { Sampler::new() }).await;
            let host = sampler.host().clone();
            if this.update(cx, |this, _| this.host = Some(host)).is_err() {
                return;
            }
            // Rates need two measurements. A short first interval avoids an
            // empty window without distorting the first rates.
            let mut wait = cx.background_executor().timer(Duration::from_millis(250));
            loop {
                wait.await;
                let Ok(interval) = this.read_with(cx, |this, _| this.interval) else {
                    return;
                };
                // The timer starts before the sample. The collection time
                // therefore does not add to the interval.
                wait = cx.background_executor().timer(interval.duration());
                let (used, snapshot) = cx
                    .background_spawn(async move {
                        let snapshot = sampler.sample();
                        (sampler, snapshot)
                    })
                    .await;
                sampler = used;
                if this
                    .update(cx, |this, cx| this.record(snapshot, cx))
                    .is_err()
                {
                    return;
                }
            }
        })
    }

    /// Adds a new sample.
    pub fn record(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        let is_first = self.history.is_empty();
        let alerts_changed = self.store(snapshot);
        // A pinned window does not change when a new sample arrives.
        if self.pin.is_none() || alerts_changed || is_first {
            cx.notify();
        }
    }

    /// Adds a sample to the history and the alerts. Returns whether the alerts
    /// changed.
    fn store(&mut self, snapshot: Snapshot) -> bool {
        let latest = self.history.latest_time();
        if latest.is_some_and(|latest| millis(snapshot.taken_at) < latest) {
            // Somebody set the clock back. A time axis cannot show a moment
            // twice, so the recording starts again.
            log::warn!("The clock moved back. The history starts again.");
            self.history = History::default();
            self.alerts = AlertLog::default();
            self.pin = None;
        }
        let alerts_changed = self.alerts.update(&snapshot);
        self.history.push(Arc::new(snapshot));
        alerts_changed
    }

    pub fn host(&self) -> Option<&HostInfo> {
        self.host.as_ref()
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn alerts(&self) -> &AlertLog {
        &self.alerts
    }

    pub fn severity(&self, resource: Resource) -> Option<Severity> {
        self.alerts.severity(resource)
    }

    pub fn focus(&self) -> Resource {
        self.focus
    }

    pub fn set_focus(&mut self, resource: Resource, cx: &mut Context<Self>) {
        if self.focus != resource {
            self.focus = resource;
            cx.emit(MonitorEvent::FocusChanged(resource));
            cx.notify();
        }
    }

    pub fn range(&self) -> TimeRange {
        self.range
    }

    pub fn set_range(&mut self, range: TimeRange, cx: &mut Context<Self>) {
        if self.range != range {
            self.range = range;
            self.reveal_pin();
            cx.notify();
        }
    }

    pub fn interval(&self) -> UpdateInterval {
        self.interval
    }

    pub fn set_interval(&mut self, interval: UpdateInterval, cx: &mut Context<Self>) {
        self.interval = interval;
        cx.notify();
    }

    /// Returns the sample that the window shows.
    pub fn snapshot(&self) -> Option<&Arc<Snapshot>> {
        match &self.pin {
            Some(pin) => Some(&pin.snapshot),
            None => self.history.latest(),
        }
    }

    /// Returns whether [`Self::snapshot`] contains every process. Most past
    /// samples contain only the busiest processes.
    pub fn shows_every_process(&self) -> bool {
        self.pin.as_ref().is_none_or(|pin| pin.is_complete)
    }

    /// Returns the part of the history that the charts show.
    pub fn window(&self) -> TimeWindow {
        let end = self
            .pin
            .as_ref()
            .map(|pin| pin.window_end)
            .or(self.history.latest_time())
            .unwrap_or(0);
        TimeWindow::ending_at(end, self.range.duration())
    }

    /// Returns the pinned moment, or `None` while the window shows live data.
    pub fn pinned_time(&self) -> Option<Millis> {
        self.pin.as_ref().map(|pin| pin.time)
    }

    /// Shows the sample closest to `time` and stops the charts.
    pub fn pin(&mut self, time: Millis, cx: &mut Context<Self>) {
        let Some((time, snapshot)) = self.history.nearest(time) else {
            return;
        };
        if self.pinned_time() == Some(time) {
            return;
        }
        self.pin = Some(Pin {
            time,
            window_end: self.window().end,
            snapshot: snapshot.clone(),
            is_complete: self.history.latest_time() == Some(time),
        });
        self.reveal_pin();
        cx.notify();
    }

    /// Moves the pinned moment by `offset` samples. If nothing is pinned, the
    /// movement starts at the latest sample.
    pub fn step(&mut self, offset: isize, cx: &mut Context<Self>) {
        let from = self.pinned_time().or(self.history.latest_time());
        if let Some(time) = from.and_then(|time| self.history.step(time, offset)) {
            self.pin(time, cx);
        }
    }

    /// Returns to live data.
    pub fn resume(&mut self, cx: &mut Context<Self>) {
        if self.pin.take().is_some() {
            cx.notify();
        }
    }

    /// Pauses at the latest sample, or returns to live data.
    pub fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        if self.pin.is_some() {
            self.resume(cx);
        } else if let Some(latest) = self.history.latest_time() {
            self.pin(latest, cx);
        }
    }

    /// Moves the chart window if the pinned moment is outside it.
    fn reveal_pin(&mut self) {
        let length = self.range.duration().as_millis() as Millis;
        if let Some(pin) = &mut self.pin {
            pin.window_end = pin.window_end.clamp(pin.time, pin.time + length);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use gpui::{Entity, TestAppContext};

    fn monitor(cx: &mut TestAppContext, seconds: u64) -> Entity<Monitor> {
        cx.new(|_| Monitor::with_recording(fixtures::host(), (0..seconds).map(fixtures::snapshot)))
    }

    fn latest(monitor: &Monitor) -> Millis {
        monitor.history.latest_time().unwrap()
    }

    #[gpui::test]
    fn pinned_charts_do_not_move(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 120);
        monitor.update(cx, |monitor, cx| {
            let end = latest(monitor);
            monitor.pin(end - 30_000, cx);
            monitor.record(fixtures::snapshot(120), cx);
            assert_eq!(monitor.window().end, end);
            assert_eq!(monitor.pinned_time(), Some(end - 30_000));

            monitor.resume(cx);
            assert_eq!(monitor.window().end, end + 1_000);
        });
    }

    #[gpui::test]
    fn the_whole_window_shows_the_pinned_sample(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 120);
        monitor.update(cx, |monitor, cx| {
            monitor.pin(latest(monitor) - 60_400, cx);
            let shown = monitor.snapshot().unwrap();
            assert_eq!(shown.taken_at, fixtures::snapshot(59).taken_at);
        });
    }

    #[gpui::test]
    fn a_long_pause_keeps_the_pinned_sample(cx: &mut TestAppContext) {
        const LONGER_THAN_THE_HISTORY: u64 = 4_000;
        let monitor = monitor(cx, 10);
        monitor.update(cx, |monitor, cx| {
            monitor.toggle_pause(cx);
            let shown = monitor.snapshot().unwrap().clone();
            for second in 10..LONGER_THAN_THE_HISTORY {
                monitor.record(fixtures::snapshot(second), cx);
            }
            assert!(Arc::ptr_eq(monitor.snapshot().unwrap(), &shown));
            assert!(monitor.shows_every_process());
        });
    }

    #[gpui::test]
    fn the_recording_starts_again_if_the_clock_moves_back(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 600);
        monitor.update(cx, |monitor, cx| {
            monitor.toggle_pause(cx);
            monitor.record(fixtures::snapshot(30), cx);
            assert_eq!(monitor.pinned_time(), None);
            assert_eq!(monitor.history.oldest_time(), Some(latest(monitor)));
        });
    }

    #[gpui::test]
    fn stepping_past_the_left_edge_moves_the_charts(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 600);
        monitor.update(cx, |monitor, cx| {
            monitor.set_range(TimeRange::OneMinute, cx);
            monitor.step(-90, cx);
            let pinned = monitor.pinned_time().unwrap();
            assert_eq!(pinned, latest(monitor) - 90_000);
            assert_eq!(monitor.window().start, pinned);
        });
    }

    #[gpui::test]
    fn a_shorter_range_keeps_the_pinned_moment_visible(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 600);
        monitor.update(cx, |monitor, cx| {
            monitor.pin(latest(monitor) - 200_000, cx);
            monitor.set_range(TimeRange::OneMinute, cx);
            let position = monitor.window().position(monitor.pinned_time().unwrap());
            assert!((0.0..=1.0).contains(&position));
        });
    }

    #[gpui::test]
    fn pause_toggles_between_the_latest_sample_and_live_data(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 10);
        monitor.update(cx, |monitor, cx| {
            monitor.toggle_pause(cx);
            assert_eq!(monitor.pinned_time(), Some(latest(monitor)));
            monitor.toggle_pause(cx);
            assert_eq!(monitor.pinned_time(), None);
        });
    }

    #[gpui::test]
    fn an_empty_history_cannot_be_paused(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 0);
        monitor.update(cx, |monitor, cx| {
            monitor.toggle_pause(cx);
            monitor.step(-1, cx);
            assert_eq!(monitor.pinned_time(), None);
            assert!(monitor.snapshot().is_none());
        });
    }

    #[gpui::test]
    fn announces_a_focus_change_once(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 1);
        let mut events = cx.events(&monitor);
        monitor.update(cx, |monitor, cx| {
            monitor.set_focus(Resource::Memory, cx);
            monitor.set_focus(Resource::Memory, cx);
        });
        assert_eq!(
            events.try_recv().ok(),
            Some(MonitorEvent::FocusChanged(Resource::Memory))
        );
        assert!(events.try_recv().is_err());
    }
}
