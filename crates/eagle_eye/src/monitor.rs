//! The state that all views share.

use std::{sync::Arc, time::Duration};

use eagle_eye_metrics::{HostInfo, Sampler, Snapshot};
use gpui_kit::{AppContext as _, Context, Task};

use crate::{
    alerts::{AlertLog, Severity},
    history::{History, Millis, TimeWindow, millis},
    resource::{Resource, TimeRange},
    settings::Settings,
    trends::{self, Trends},
};

/// The time that a new sample needs to reach the history.
const COLLECTION_TIME: Millis = 100;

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
    /// The trends of the processes at the pinned moment.
    trends: Trends,
}

/// Collects samples and holds the choices that affect the whole window.
#[derive(Debug)]
pub struct Monitor {
    host: Option<HostInfo>,
    history: History,
    trends: Trends,
    alerts: AlertLog,
    range: TimeRange,
    settings: Settings,
    /// The right edge of live charts that move between two samples.
    moving_end: Option<Millis>,
    pin: Option<Pin>,
    /// Stops the collection when the monitor is dropped.
    _sampling: Task<()>,
}

impl Monitor {
    /// Creates a monitor that samples this Mac until it is dropped.
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            _sampling: Self::sample_repeatedly(cx),
            ..Self::idle()
        }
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
            trends: Trends::default(),
            alerts: AlertLog::default(),
            range: TimeRange::default(),
            settings: Settings::default(),
            moving_end: None,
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
                let Ok(interval) = this.read_with(cx, |this, _| this.settings.interval) else {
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
            self.trends = Trends::default();
            self.alerts = AlertLog::default();
            self.moving_end = None;
            self.pin = None;
        }
        let alerts_changed = self.alerts.update(&snapshot, &self.settings.alerts);
        self.trends.record(&snapshot);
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

    pub fn settings(&self) -> Settings {
        self.settings
    }

    pub fn change_settings(&mut self, settings: Settings, cx: &mut Context<Self>) {
        self.settings = settings;
        cx.notify();
    }

    /// Moves the live charts to their position at the time `now`. Returns the
    /// shortest time until the next movement, or `None` if the charts move only
    /// when a sample arrives.
    ///
    /// The charts show each sample one update interval late. The next sample
    /// is then known before its position reaches the right edge.
    ///
    /// The function does not notify the observers, because only the charts
    /// change.
    pub fn advance(&mut self, now: Millis) -> Option<Duration> {
        let frame_interval = self.settings.motion.frame_interval();
        let latest = self.history.latest_time();
        let (Some(frame_interval), Some(latest), None) = (frame_interval, latest, &self.pin) else {
            self.moving_end = None;
            return None;
        };
        let delay = self.settings.interval.duration().as_millis() as Millis + COLLECTION_TIME;
        // After a change of the interval, the charts wait. They never go back.
        let end = (now - delay).max(self.moving_end.unwrap_or(Millis::MIN));
        self.moving_end = Some(end.min(latest));
        Some(frame_interval)
    }

    /// Returns the sample that the window shows.
    pub fn snapshot(&self) -> Option<&Arc<Snapshot>> {
        match &self.pin {
            Some(pin) => Some(&pin.snapshot),
            None => self.history.latest(),
        }
    }

    /// Returns the trends of the processes up to [`Self::snapshot`].
    pub fn trends(&self) -> &Trends {
        self.pin.as_ref().map_or(&self.trends, |pin| &pin.trends)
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
            .or(self.moving_end)
            .or(self.history.latest_time())
            .unwrap_or(0);
        TimeWindow::ending_at(end, self.range.duration())
    }

    /// Returns the part of the history that the charts need until the next
    /// sample arrives.
    pub fn window_until_next_sample(&self) -> TimeWindow {
        let mut window = self.window();
        if let (None, Some(latest)) = (&self.pin, self.history.latest_time()) {
            window.end = latest;
        }
        window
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
        let is_complete = self.history.latest_time() == Some(time);
        self.pin = Some(Pin {
            time,
            window_end: self.window().end,
            snapshot: snapshot.clone(),
            is_complete,
            trends: if is_complete {
                self.trends.clone()
            } else {
                Trends::from_samples(self.history.until(time, trends::SAMPLES))
            },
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
    use crate::{alerts::Condition, fixtures, process_list::Column, settings::ChartMotion};
    use eagle_eye_metrics::MemoryPressure;
    use gpui_kit::{Entity, TestAppContext};

    fn monitor(cx: &mut TestAppContext, seconds: u64) -> Entity<Monitor> {
        cx.new(|_| Monitor::with_recording(fixtures::host(), (0..seconds).map(fixtures::snapshot)))
    }

    fn latest(monitor: &Monitor) -> Millis {
        monitor.history.latest_time().unwrap()
    }

    #[gpui_kit::test]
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

    #[gpui_kit::test]
    fn live_charts_move_between_two_samples(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 120);
        monitor.update(cx, |monitor, cx| {
            let latest = latest(monitor);
            assert_eq!(monitor.advance(latest), None);
            assert_eq!(monitor.window().end, latest);

            let settings = Settings {
                motion: ChartMotion::UpTo60Frames,
                ..Settings::default()
            };
            monitor.change_settings(settings, cx);
            assert!(monitor.advance(latest + 600).is_some());
            assert_eq!(monitor.window().end, latest - 500);
            assert_eq!(monitor.window_until_next_sample().end, latest);
            // The charts neither go back nor move beyond the latest sample.
            monitor.advance(latest + 500);
            assert_eq!(monitor.window().end, latest - 500);
            monitor.advance(latest + 60_000);
            assert_eq!(monitor.window().end, latest);
        });
    }

    #[gpui_kit::test]
    fn pinned_charts_do_not_move_between_two_samples(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 120);
        monitor.update(cx, |monitor, cx| {
            let latest = latest(monitor);
            let settings = Settings {
                motion: ChartMotion::UpTo30Frames,
                ..Settings::default()
            };
            monitor.change_settings(settings, cx);
            monitor.advance(latest + 600);
            monitor.pin(latest - 30_000, cx);
            assert_eq!(monitor.advance(latest + 900), None);
            assert_eq!(monitor.window().end, latest - 500);
        });
    }

    #[gpui_kit::test]
    fn the_whole_window_shows_the_pinned_sample(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 120);
        monitor.update(cx, |monitor, cx| {
            monitor.pin(latest(monitor) - 60_400, cx);
            let shown = monitor.snapshot().unwrap();
            assert_eq!(shown.taken_at, fixtures::snapshot(59).taken_at);
        });
    }

    #[gpui_kit::test]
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

    #[gpui_kit::test]
    fn the_process_charts_end_at_the_displayed_sample(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 120);
        monitor.update(cx, |monitor, cx| {
            let busiest = |monitor: &Monitor| {
                let snapshot = monitor.snapshot().unwrap();
                let id = snapshot.processes[0].identity.id;
                monitor.trends().trend([id], Column::Cpu).unwrap()
            };
            let live = busiest(monitor);
            monitor.toggle_pause(cx);
            monitor.record(fixtures::snapshot(120), cx);
            assert_eq!(busiest(monitor), live);

            monitor.pin(latest(monitor) - 60_000, cx);
            let samples: Vec<_> = (1..=60).map(fixtures::snapshot).collect();
            let expected = Trends::from_samples(&samples);
            let id = monitor.snapshot().unwrap().processes[0].identity.id;
            assert_eq!(Some(busiest(monitor)), expected.trend([id], Column::Cpu));
        });
    }

    #[gpui_kit::test]
    fn the_recording_starts_again_if_the_clock_moves_back(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 600);
        monitor.update(cx, |monitor, cx| {
            monitor.toggle_pause(cx);
            monitor.record(fixtures::snapshot(30), cx);
            assert_eq!(monitor.pinned_time(), None);
            assert_eq!(monitor.history.oldest_time(), Some(latest(monitor)));
        });
    }

    #[gpui_kit::test]
    fn a_changed_alert_setting_applies_to_the_next_sample(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 0);
        monitor.update(cx, |monitor, cx| {
            let snapshot = |second| {
                let mut snapshot = fixtures::snapshot(second);
                snapshot.memory.pressure = Some(MemoryPressure::Warning);
                snapshot
            };
            monitor.record(snapshot(0), cx);
            let before: Vec<_> = monitor.alerts().iter().cloned().collect();
            assert_eq!(before.len(), 1);

            let mut settings = Settings::default();
            settings.alerts.switch(Condition::MemoryPressure, false);
            monitor.change_settings(settings, cx);
            let after: Vec<_> = monitor.alerts().iter().cloned().collect();
            assert_eq!(after, before);

            monitor.record(snapshot(1), cx);
            assert_eq!(monitor.severity(Resource::Memory), None);
            assert_eq!(monitor.alerts().iter().count(), 1);
        });
    }

    #[gpui_kit::test]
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

    #[gpui_kit::test]
    fn a_shorter_range_keeps_the_pinned_moment_visible(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 600);
        monitor.update(cx, |monitor, cx| {
            monitor.pin(latest(monitor) - 200_000, cx);
            monitor.set_range(TimeRange::OneMinute, cx);
            let position = monitor.window().position(monitor.pinned_time().unwrap());
            assert!((0.0..=1.0).contains(&position));
        });
    }

    #[gpui_kit::test]
    fn pause_toggles_between_the_latest_sample_and_live_data(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 10);
        monitor.update(cx, |monitor, cx| {
            monitor.toggle_pause(cx);
            assert_eq!(monitor.pinned_time(), Some(latest(monitor)));
            monitor.toggle_pause(cx);
            assert_eq!(monitor.pinned_time(), None);
        });
    }

    #[gpui_kit::test]
    fn an_empty_history_cannot_be_paused(cx: &mut TestAppContext) {
        let monitor = monitor(cx, 0);
        monitor.update(cx, |monitor, cx| {
            monitor.toggle_pause(cx);
            monitor.step(-1, cx);
            assert_eq!(monitor.pinned_time(), None);
            assert!(monitor.snapshot().is_none());
        });
    }
}
