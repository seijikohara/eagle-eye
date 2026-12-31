//! Recorded samples and the time axis that charts share.

use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use eagle_eye_metrics::{ProcessSample, Snapshot};

use crate::process_list::Column;

/// The age of the oldest sample. The longest time range is one hour. The
/// additional minute fills the left edge of a chart that shows the past.
const RETENTION: Millis = 61 * 60 * 1_000;

/// The number of processes to keep per measurement in a past snapshot.
///
/// A full process list for every second of an hour would take more than
/// 100 MB. The busiest processes answer the question "what caused this?".
const RECORDED_PER_MEASUREMENT: usize = 12;

/// The largest number of series in one chart.
pub const MAX_SERIES: usize = 3;

/// A longer time between two samples breaks the chart line, for example after
/// the Mac wakes from sleep. The longest update interval is five seconds.
const LONGEST_GAP: Millis = 15_000;

/// Milliseconds since the Unix epoch.
pub type Millis = i64;

/// Converts a system time into chart time.
pub fn millis(time: SystemTime) -> Millis {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as Millis)
}

/// Converts chart time into a system time.
pub fn system_time(time: Millis) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(time.max(0).unsigned_abs())
}

/// One plotted measurement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Series {
    CpuUser,
    CpuSystem,
    MemoryApp,
    MemoryWired,
    MemoryCompressed,
    Gpu,
    NetworkReceive,
    NetworkSend,
    DiskRead,
    DiskWrite,
    PowerCpu,
    PowerGpu,
    PowerNeuralEngine,
}

impl Series {
    const COUNT: usize = Self::PowerNeuralEngine as usize + 1;

    const ALL: [Self; Self::COUNT] = [
        Self::CpuUser,
        Self::CpuSystem,
        Self::MemoryApp,
        Self::MemoryWired,
        Self::MemoryCompressed,
        Self::Gpu,
        Self::NetworkReceive,
        Self::NetworkSend,
        Self::DiskRead,
        Self::DiskWrite,
        Self::PowerCpu,
        Self::PowerGpu,
        Self::PowerNeuralEngine,
    ];

    /// Reads the plotted value. `None` if the sample has no reading.
    pub fn value(self, snapshot: &Snapshot) -> Option<f32> {
        let memory = &snapshot.memory;
        let memory_share = |bytes: u64| bytes as f32 / memory.total.max(1) as f32;
        let power = &snapshot.power;
        Some(match self {
            Self::CpuUser => snapshot.cpu.total.user,
            Self::CpuSystem => snapshot.cpu.total.system,
            Self::MemoryApp => memory_share(memory.app),
            Self::MemoryWired => memory_share(memory.wired),
            Self::MemoryCompressed => memory_share(memory.compressed),
            Self::Gpu => snapshot.gpu?.device,
            Self::NetworkReceive => snapshot.network.receive_rate as f32,
            Self::NetworkSend => snapshot.network.send_rate as f32,
            Self::DiskRead => snapshot.disk.read_rate as f32,
            Self::DiskWrite => snapshot.disk.write_rate as f32,
            Self::PowerCpu => power.cpu?,
            Self::PowerGpu => power.gpu?,
            Self::PowerNeuralEngine => power.neural_engine?,
        })
    }
}

/// The part of the history that charts show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeWindow {
    pub start: Millis,
    pub end: Millis,
}

impl TimeWindow {
    pub fn ending_at(end: Millis, length: Duration) -> Self {
        Self {
            start: end - length.as_millis() as Millis,
            end,
        }
    }

    /// Returns the horizontal position of `time`, where 0 is the left edge and
    /// 1 is the right edge.
    pub fn position(self, time: Millis) -> f32 {
        (time - self.start) as f32 / (self.end - self.start).max(1) as f32
    }

    /// Returns the time at a horizontal position.
    pub fn time_at(self, position: f32) -> Millis {
        let offset = (self.end - self.start) as f32 * position.clamp(0.0, 1.0);
        self.start + offset.round() as Millis
    }

    /// Returns the length of time that one chart point covers.
    ///
    /// Buckets start at multiples of their length, not at the window edge.
    /// Points therefore keep their values while the window moves.
    pub fn bucket(self, max_points: usize) -> Millis {
        ((self.end - self.start) / max_points as Millis).max(1)
    }
}

/// One horizontal position in a chart and the value of each series.
///
/// Values without a series are zero. A sample without a reading has no point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChartPoint {
    pub time: Millis,
    pub values: [f32; MAX_SERIES],
}

impl ChartPoint {
    pub fn total(&self) -> f32 {
        self.values.iter().sum()
    }
}

/// An unbroken chart line.
pub type Segment = Vec<ChartPoint>;

/// Recorded samples, oldest first.
///
/// Plotted values live in one column per series. Drawing a chart reads only the
/// columns that it needs.
#[derive(Debug, Default)]
pub struct History {
    times: VecDeque<Millis>,
    columns: [VecDeque<Option<f32>>; Series::COUNT],
    cores: Vec<VecDeque<Option<f32>>>,
    snapshots: VecDeque<Arc<Snapshot>>,
}

impl History {
    /// Appends the newest sample.
    ///
    /// The history keeps the full process list only for the newest sample. Times
    /// must not decrease, because the lookups use binary search.
    pub fn push(&mut self, snapshot: Arc<Snapshot>) {
        debug_assert!(self.latest_time() <= Some(millis(snapshot.taken_at)));
        if let Some(previous) = self.snapshots.back_mut() {
            *previous = Arc::new(summarize(previous));
        }
        let oldest = millis(snapshot.taken_at) - RETENTION;
        while self.times.front().is_some_and(|&time| time < oldest) {
            self.times.pop_front();
            self.snapshots.pop_front();
            for column in self.columns.iter_mut().chain(&mut self.cores) {
                column.pop_front();
            }
        }

        self.times.push_back(millis(snapshot.taken_at));
        for series in Series::ALL {
            self.columns[series as usize].push_back(series.value(&snapshot));
        }
        if self.cores.is_empty() {
            self.cores
                .resize_with(snapshot.cpu.cores.len(), VecDeque::new);
        }
        for (core, column) in self.cores.iter_mut().enumerate() {
            column.push_back(snapshot.cpu.cores.get(core).map(|load| load.busy()));
        }
        self.snapshots.push_back(snapshot);
    }

    pub fn is_empty(&self) -> bool {
        self.times.is_empty()
    }

    pub fn latest(&self) -> Option<&Arc<Snapshot>> {
        self.snapshots.back()
    }

    /// Returns all samples, oldest first.
    pub fn snapshots(&self) -> impl Iterator<Item = &Arc<Snapshot>> {
        self.snapshots.iter()
    }

    pub fn oldest_time(&self) -> Option<Millis> {
        self.times.front().copied()
    }

    pub fn latest_time(&self) -> Option<Millis> {
        self.times.back().copied()
    }

    /// Returns the sample closest to `time`.
    pub fn nearest(&self, time: Millis) -> Option<(Millis, &Arc<Snapshot>)> {
        let after = self.times.partition_point(|&sampled| sampled < time);
        let index = match (after.checked_sub(1), self.times.get(after)) {
            (Some(before), Some(&next)) if time - self.times[before] <= next - time => before,
            (Some(before), None) => before,
            (_, Some(_)) => after,
            (None, None) => return None,
        };
        Some((self.times[index], &self.snapshots[index]))
    }

    /// Returns up to `count` samples, oldest first. The last one is the sample
    /// at `time`.
    pub fn until(&self, time: Millis, count: usize) -> impl Iterator<Item = &Snapshot> {
        let end = self.times.partition_point(|&sampled| sampled <= time);
        self.snapshots
            .range(end.saturating_sub(count)..end)
            .map(AsRef::as_ref)
    }

    /// Returns the time of the sample that is `offset` samples away from
    /// `time`. The result stays inside the history.
    pub fn step(&self, time: Millis, offset: isize) -> Option<Millis> {
        let index = self
            .times
            .partition_point(|&sampled| sampled < time)
            .min(self.times.len().checked_sub(1)?);
        let target = index
            .saturating_add_signed(offset)
            .min(self.times.len() - 1);
        self.times.get(target).copied()
    }

    /// Returns chart points for up to [`MAX_SERIES`] series inside `window`.
    ///
    /// If several samples share a `bucket`, the sample with the largest total
    /// represents them. Short peaks stay visible in long windows. The point is
    /// at the time of the latest of these samples.
    ///
    /// The line breaks at a sample that lacks the reading of a series.
    pub fn points(
        &self,
        series: impl IntoIterator<Item = Series>,
        window: TimeWindow,
        bucket: Millis,
    ) -> Vec<Segment> {
        let mut columns = [None; MAX_SERIES];
        for (column, series) in columns.iter_mut().zip(series) {
            *column = Some(&self.columns[series as usize]);
        }
        self.segments(columns, window, bucket)
    }

    /// Returns the busy share of one processor core inside `window`.
    pub fn core_points(&self, core: usize, window: TimeWindow, bucket: Millis) -> Vec<Segment> {
        let mut columns = [None; MAX_SERIES];
        columns[0] = self.cores.get(core);
        self.segments(columns, window, bucket)
    }

    fn segments(
        &self,
        columns: [Option<&VecDeque<Option<f32>>>; MAX_SERIES],
        window: TimeWindow,
        bucket: Millis,
    ) -> Vec<Segment> {
        // The nearest samples outside the window let the line reach both edges.
        // The first bucket is complete, so its value stays the same until it
        // leaves the window.
        let first_bucket_start = window.start.div_euclid(bucket) * bucket;
        let first = self
            .times
            .partition_point(|&time| time < first_bucket_start)
            .saturating_sub(1);
        let last = self
            .times
            .partition_point(|&time| time < window.end)
            .saturating_add(1)
            .min(self.times.len());
        if first >= last {
            return Vec::new();
        }

        let mut segments = Vec::new();
        let mut segment = Segment::new();
        for index in first..last {
            let values = columns.map(|column| column.map_or(Some(0.0), |column| column[index]));
            let [Some(a), Some(b), Some(c)] = values else {
                if !segment.is_empty() {
                    segments.push(std::mem::take(&mut segment));
                }
                continue;
            };
            let point = ChartPoint {
                time: self.times[index],
                values: [a, b, c],
            };
            match segment.last_mut() {
                Some(last) if point.time - last.time > LONGEST_GAP => {
                    segments.push(std::mem::take(&mut segment));
                    segment.push(point);
                }
                Some(last) if last.time / bucket == point.time / bucket => {
                    last.time = point.time;
                    if point.total() > last.total() {
                        last.values = point.values;
                    }
                }
                _ => segment.push(point),
            }
        }
        if !segment.is_empty() {
            segments.push(segment);
        }
        segments
    }
}

/// Copies a snapshot but keeps only the busiest processes.
fn summarize(snapshot: &Snapshot) -> Snapshot {
    Snapshot {
        processes: busiest(&snapshot.processes),
        cpu: snapshot.cpu.clone(),
        network: snapshot.network.clone(),
        disk: snapshot.disk.clone(),
        power: snapshot.power.clone(),
        ..*snapshot
    }
}

fn busiest(processes: &[ProcessSample]) -> Vec<ProcessSample> {
    if processes.len() <= RECORDED_PER_MEASUREMENT {
        return processes.to_vec();
    }
    let mut order: Vec<usize> = (0..processes.len()).collect();
    let mut selected: Vec<usize> =
        Vec::with_capacity(Column::MEASUREMENTS.len() * RECORDED_PER_MEASUREMENT);
    for measure in Column::MEASUREMENTS.into_iter().filter_map(Column::measure) {
        let measure = |process: &ProcessSample| measure(process).unwrap_or(0.0);
        order.select_nth_unstable_by(RECORDED_PER_MEASUREMENT, |&a, &b| {
            measure(&processes[b]).total_cmp(&measure(&processes[a]))
        });
        selected.extend(
            order[..RECORDED_PER_MEASUREMENT]
                .iter()
                .filter(|&&index| measure(&processes[index]) > 0.0),
        );
    }
    selected.sort_unstable();
    selected.dedup();
    selected
        .into_iter()
        .map(|index| processes[index].clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{fixtures, resource::Resource};

    fn history(times: &[Millis], user: impl Fn(usize) -> f32) -> History {
        let mut history = History::default();
        for (index, &time) in times.iter().enumerate() {
            let mut snapshot = fixtures::snapshot(index as u64);
            snapshot.taken_at = system_time(time);
            snapshot.cpu.total.user = user(index);
            snapshot.cpu.total.system = 0.0;
            history.push(Arc::new(snapshot));
        }
        history
    }

    #[test]
    fn a_chart_shows_each_recorded_series() {
        for series in Series::ALL {
            let mut parts = Resource::ALL.into_iter().flat_map(Resource::parts);
            assert!(parts.any(|part| part.series == series), "{series:?}");
        }
    }

    #[test]
    fn finds_the_nearest_sample() {
        let history = history(&[1_000, 2_000, 5_000], |_| 0.0);
        assert_eq!(history.nearest(0).unwrap().0, 1_000);
        assert_eq!(history.nearest(1_400).unwrap().0, 1_000);
        assert_eq!(history.nearest(1_600).unwrap().0, 2_000);
        assert_eq!(history.nearest(9_000).unwrap().0, 5_000);
        assert!(History::default().nearest(0).is_none());
    }

    #[test]
    fn returns_the_samples_before_a_moment() {
        let history = history(&[1_000, 2_000, 3_000, 4_000], |_| 0.0);
        let times = |time, count| -> Vec<Millis> {
            history
                .until(time, count)
                .map(|snapshot| millis(snapshot.taken_at))
                .collect()
        };
        assert_eq!(times(3_000, 2), [2_000, 3_000]);
        assert_eq!(times(2_000, 60), [1_000, 2_000]);
        assert!(times(500, 60).is_empty());
    }

    #[test]
    fn steps_stay_inside_the_history() {
        let history = history(&[1_000, 2_000, 3_000], |_| 0.0);
        assert_eq!(history.step(2_000, -1), Some(1_000));
        assert_eq!(history.step(1_000, -1), Some(1_000));
        assert_eq!(history.step(3_000, 5), Some(3_000));
        assert_eq!(History::default().step(0, 1), None);
    }

    #[test]
    fn drops_samples_after_the_longest_time_range() {
        const INTERVAL: Millis = 5_000;
        let newest = RETENTION + 2 * INTERVAL;
        let times: Vec<_> = (0..=newest / INTERVAL).map(|n| n * INTERVAL).collect();
        let history = history(&times, |_| 0.0);
        let count = times.len() - 2;
        assert_eq!(history.times.len(), count);
        assert_eq!(history.snapshots.len(), count);
        assert_eq!(history.oldest_time(), Some(2 * INTERVAL));
        assert!(history.columns.iter().all(|column| column.len() == count));
        assert!(history.cores.iter().all(|column| column.len() == count));
    }

    #[test]
    fn keeps_peaks_when_samples_share_a_point() {
        let times: Vec<_> = (0..3_600).map(|n| n * 1_000).collect();
        let history = history(&times, |index| if index == 1_801 { 0.9 } else { 0.1 });
        let window = TimeWindow::ending_at(3_599_000, Duration::from_secs(3_600));
        let segments = history.points([Series::CpuUser], window, window.bucket(450));
        assert_eq!(segments.len(), 1);
        assert!(segments[0].len() <= 451);
        assert!(segments[0].iter().any(|point| point.values[0] == 0.9));
    }

    #[test]
    fn the_line_reaches_both_edges_of_the_window() {
        let history = history(&[1_000, 2_000, 3_000, 4_000, 5_000], |_| 0.5);
        let window = TimeWindow {
            start: 2_500,
            end: 3_500,
        };
        let times = |window| -> Vec<Millis> {
            let segments = history.points([Series::CpuUser], window, 1);
            segments[0].iter().map(|point| point.time).collect()
        };
        assert_eq!(times(window), [2_000, 3_000, 4_000]);
        // A sample on the edge needs no neighbor.
        let window = TimeWindow {
            start: 2_500,
            end: 4_000,
        };
        assert_eq!(times(window), [2_000, 3_000, 4_000]);
    }

    #[test]
    fn a_shared_point_is_at_its_latest_sample() {
        let times: Vec<_> = (0..=10).map(|n| n * 1_000).collect();
        let history = history(&times, |index| index as f32);
        // The first bucket starts before the window and is still complete.
        let window = TimeWindow {
            start: 5_500,
            end: 10_000,
        };
        let segments = history.points([Series::CpuUser], window, 4_000);
        let points: Vec<_> = segments[0]
            .iter()
            .map(|point| (point.time, point.values[0]))
            .collect();
        assert_eq!(points, [(3_000, 3.), (7_000, 7.), (10_000, 10.)]);
    }

    #[test]
    fn breaks_the_line_at_a_gap() {
        let history = history(&[1_000, 2_000, 3_000, 60_000, 61_000], |_| 0.5);
        let window = TimeWindow::ending_at(61_000, Duration::from_secs(60));
        let segments = history.points([Series::CpuUser], window, window.bucket(450));
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[1][0].time, 60_000);
    }

    #[test]
    fn breaks_the_line_at_a_missing_reading() {
        let mut history = History::default();
        for second in 0..6 {
            let mut snapshot = fixtures::snapshot(second);
            if second == 3 {
                snapshot.gpu = None;
                snapshot.power.neural_engine = None;
            }
            history.push(Arc::new(snapshot));
        }
        let end = history.latest_time().unwrap();
        let window = TimeWindow::ending_at(end, Duration::from_secs(60));
        let lengths = |resource: Resource| -> Vec<usize> {
            let series = resource.parts().iter().map(|part| part.series);
            let segments = history.points(series, window, 1);
            segments.iter().map(Vec::len).collect()
        };
        assert_eq!(lengths(Resource::Gpu), [3, 2]);
        assert_eq!(lengths(Resource::Energy), [3, 2]);
        assert_eq!(lengths(Resource::Cpu), [6]);
    }

    #[test]
    fn a_resource_without_readings_has_no_line() {
        let mut snapshot = fixtures::snapshot(0);
        snapshot.gpu = None;
        let time = millis(snapshot.taken_at);
        let mut history = History::default();
        history.push(Arc::new(snapshot));
        let window = TimeWindow::ending_at(time, Duration::from_secs(60));
        assert!(history.points([Series::Gpu], window, 1).is_empty());
    }

    #[test]
    fn breaks_the_line_at_a_gap_that_is_shorter_than_a_shared_point() {
        let history = history(&[1_000, 2_000, 30_000, 31_000], |_| 0.5);
        let window = TimeWindow::ending_at(31_000, Duration::from_secs(60));
        let segments = history.points([Series::CpuUser], window, 60_000);
        let times: Vec<_> = segments
            .iter()
            .map(|segment| segment.iter().map(|point| point.time).collect::<Vec<_>>())
            .collect();
        assert_eq!(times, [[2_000], [31_000]]);
    }

    #[test]
    fn keeps_the_full_process_list_only_for_the_newest_sample() {
        let history = history(&[1_000, 2_000], |_| 0.0);
        let full = fixtures::snapshot(0).processes.len();
        assert!(full > RECORDED_PER_MEASUREMENT * 2);
        assert_eq!(history.latest().unwrap().processes.len(), full);
        assert!(history.nearest(1_000).unwrap().1.processes.len() < full);
    }

    #[test]
    fn records_the_busiest_process_of_each_measurement() {
        let processes = fixtures::snapshot(0).processes;
        let recorded = busiest(&processes);
        for column in Column::MEASUREMENTS {
            let value = |process: &ProcessSample| column.value(process).unwrap_or(0.0);
            let busiest = processes
                .iter()
                .max_by(|a, b| value(a).total_cmp(&value(b)))
                .unwrap();
            assert!(recorded.contains(busiest), "{column:?}");
        }
    }

    #[test]
    fn the_position_of_a_sample_leads_back_to_the_sample() {
        for minutes in [1, 5, 15, 60] {
            let window =
                TimeWindow::ending_at(1_767_225_600_000, Duration::from_secs(minutes * 60));
            for time in (window.start..=window.end).step_by(499) {
                assert_eq!(window.time_at(window.position(time)), time);
            }
        }
    }

    #[test]
    fn converts_between_time_and_position() {
        let window = TimeWindow::ending_at(10_000, Duration::from_secs(10));
        assert_eq!(window.position(5_000), 0.5);
        assert_eq!(window.time_at(0.5), 5_000);
        assert_eq!(window.time_at(2.0), 10_000);
    }
}
