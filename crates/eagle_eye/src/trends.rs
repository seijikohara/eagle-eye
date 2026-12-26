//! The latest use of each process, for the small charts in the process table and
//! for the charts in the process details.

use std::collections::HashMap;

use eagle_eye_metrics::{ProcessId, Snapshot};

use crate::process_list::Column;

/// The number of bars in one chart.
pub const BARS: usize = 15;
const SAMPLES_PER_BAR: usize = 4;
/// The number of samples in one chart.
pub const SAMPLES: usize = BARS * SAMPLES_PER_BAR;

/// The height of each bar as a share of the chart height, oldest first.
pub type Trend = [f32; BARS];

/// The use of one process in each of the latest samples as a share of the chart
/// height, oldest first. `None` if the sample does not contain the process.
///
/// A past sample contains only the busiest processes. A missing process can
/// therefore have used the resource, so its use is not zero.
pub type RecentUse = [Option<f32>; SAMPLES];

/// The latest samples of one process. Sample `n` is at index `n % SAMPLES`.
#[derive(Clone, Debug)]
struct Track {
    values: [[f32; SAMPLES]; Column::MEASUREMENTS.len()],
    /// The samples that contain the process, with one bit for each index.
    present: u64,
    /// The number of samples when the process was last present.
    last_seen: usize,
}

const _: () = assert!(SAMPLES <= u64::BITS as usize);

impl Track {
    fn new() -> Self {
        Self {
            values: [[0.; SAMPLES]; Column::MEASUREMENTS.len()],
            present: 0,
            last_seen: 0,
        }
    }

    fn contains(&self, index: usize) -> bool {
        self.present & (1 << index) != 0
    }
}

/// The latest [`SAMPLES`] samples of all processes.
///
/// The history keeps only the busiest processes of a past sample, so it cannot
/// fill the charts of all rows.
#[derive(Clone, Debug, Default)]
pub struct Trends {
    tracks: HashMap<ProcessId, Box<Track>>,
    /// The number of samples since the start.
    count: usize,
    /// The highest memory use of a process in these samples.
    largest_memory: f32,
}

impl Trends {
    /// Collects the trends from up to [`SAMPLES`] samples, oldest first.
    pub fn from_samples<'a>(snapshots: impl IntoIterator<Item = &'a Snapshot>) -> Self {
        let mut trends = Self::default();
        for snapshot in snapshots {
            trends.add(snapshot);
        }
        debug_assert!(trends.count <= SAMPLES);
        trends.find_largest_memory();
        trends
    }

    /// Adds the newest sample and removes the processes that ended.
    pub fn record(&mut self, snapshot: &Snapshot) {
        self.add(snapshot);
        self.tracks.retain(|_, track| track.last_seen == self.count);
        self.find_largest_memory();
    }

    fn add(&mut self, snapshot: &Snapshot) {
        let index = self.count % SAMPLES;
        self.count += 1;
        for process in &snapshot.processes {
            let track = self
                .tracks
                .entry(process.identity.id)
                .or_insert_with(|| Box::new(Track::new()));
            track.last_seen = self.count;
            track.present |= 1 << index;
            for (values, column) in track.values.iter_mut().zip(Column::MEASUREMENTS) {
                values[index] = column.value(process).unwrap_or(0.) as f32;
            }
        }
    }

    fn find_largest_memory(&mut self) {
        let memory = position(Column::Memory);
        self.largest_memory = self
            .tracks
            .values()
            .filter_map(|track| track.values.get(memory?))
            .flatten()
            .copied()
            .fold(0., f32::max);
    }

    /// Returns the chart of `column` for the total use of `processes`. The
    /// result is `None` for a column that does not measure resource use.
    ///
    /// A bar shows the highest of its samples, so short peaks stay visible. The
    /// samples of a bar never change, except for the newest bar. Otherwise the
    /// shape would change with every sample.
    pub fn trend(
        &self,
        processes: impl IntoIterator<Item = ProcessId>,
        column: Column,
    ) -> Option<Trend> {
        let position = position(column)?;
        let mut totals = [0.; SAMPLES];
        for track in processes.into_iter().filter_map(|id| self.tracks.get(&id)) {
            for (total, value) in totals.iter_mut().zip(&track.values[position]) {
                *total += value;
            }
        }

        let mut trend = [0_f32; BARS];
        // The newest bar can be incomplete, so the chart can start later than
        // the oldest sample.
        let end = self.count.next_multiple_of(SAMPLES_PER_BAR);
        for sample in end.saturating_sub(SAMPLES)..self.count {
            let bar = BARS - 1 - (end - 1 - sample) / SAMPLES_PER_BAR;
            trend[bar] = trend[bar].max(totals[sample % SAMPLES]);
        }
        self.scale(&mut trend, column);
        Some(trend)
    }

    /// Returns the use of the process `id` in each of the latest samples. The
    /// result is `None` if no sample contains the process, and for a column
    /// that does not measure resource use.
    pub fn recent_use(&self, id: ProcessId, column: Column) -> Option<RecentUse> {
        let track = self.tracks.get(&id)?;
        let mut values = track.values[position(column)?];
        self.scale(&mut values, column);
        let mut recent = [None; SAMPLES];
        for sample in self.count.saturating_sub(SAMPLES)..self.count {
            let index = sample % SAMPLES;
            recent[sample + SAMPLES - self.count] = track.contains(index).then_some(values[index]);
        }
        Some(recent)
    }

    /// Converts the values of `column` into shares of the chart height.
    fn scale(&self, values: &mut [f32], column: Column) {
        let highest = values.iter().copied().fold(0., f32::max);
        let full_height = highest.max(self.smallest_full_height(column));
        if full_height > 0. {
            for value in values {
                *value /= full_height;
            }
        }
    }

    /// Returns the smallest value that fills the height of a chart.
    ///
    /// Each chart has its own scale. A common scale would depend on the highest
    /// peak of all processes, and almost all other charts would be flat. The
    /// limit keeps the noise of an idle process small.
    ///
    /// The memory use of a process changes slowly, so its own scale would show
    /// a full chart for each process. These charts share one scale.
    fn smallest_full_height(&self, column: Column) -> f32 {
        const CPU_PERCENT: f32 = 10.;
        const GPU_SHARE: f32 = 0.1;
        const NETWORK_BYTES_PER_SECOND: f32 = 100e3;
        const DISK_BYTES_PER_SECOND: f32 = 1e6;
        const WATTS: f32 = 0.5;
        match column {
            Column::Cpu => CPU_PERCENT,
            Column::Memory => self.largest_memory,
            Column::Gpu => GPU_SHARE,
            Column::Network => NETWORK_BYTES_PER_SECOND,
            Column::Disk => DISK_BYTES_PER_SECOND,
            Column::Power => WATTS,
            Column::Name | Column::Pid | Column::User | Column::Path => 0.,
        }
    }
}

/// Returns the position of `column` in the values of a [`Track`].
fn position(column: Column) -> Option<usize> {
    Column::MEASUREMENTS
        .iter()
        .position(|&measurement| measurement == column)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use eagle_eye_metrics::ProcessSample;

    fn sample(processes: Vec<ProcessSample>) -> Snapshot {
        Snapshot {
            processes,
            ..fixtures::snapshot(0)
        }
    }

    /// Records samples of one process with the given CPU use.
    fn record(trends: &mut Trends, cpu: impl IntoIterator<Item = f32>) -> ProcessId {
        let process = |cpu| fixtures::process(500, 1, "worker", Some(cpu));
        for cpu in cpu {
            trends.record(&sample(vec![process(cpu)]));
        }
        process(0.).identity.id
    }

    fn cpu(trends: &Trends, id: ProcessId) -> Trend {
        trends.trend([id], Column::Cpu).unwrap()
    }

    #[test]
    fn the_newest_sample_is_at_the_right_edge() {
        let mut trends = Trends::default();
        let id = record(&mut trends, [20., 20., 20., 20., 80.]);
        let trend = cpu(&trends, id);
        assert_eq!(trend[BARS - 2..], [0.25, 1.]);
        assert_eq!(trend[..BARS - 2], [0.; BARS - 2]);
    }

    #[test]
    fn old_samples_leave_the_chart() {
        let mut trends = Trends::default();
        let id = record(&mut trends, [100.]);
        for added in 1..=SAMPLES {
            assert_eq!(
                cpu(&trends, id)
                    .iter()
                    .filter(|&&share| share == 1.)
                    .count(),
                1,
                "after {added} samples"
            );
            record(&mut trends, [20.]);
        }
        assert_eq!(cpu(&trends, id), [1.; BARS]);
    }

    #[test]
    fn a_peak_keeps_its_bar_and_its_neighbors() {
        let mut trends = Trends::default();
        let load = (0..SAMPLES).map(|sample| (sample * 7 % 90) as f32);
        let id = record(&mut trends, load);
        let before = cpu(&trends, id);
        record(&mut trends, [0.; SAMPLES_PER_BAR]);
        assert_eq!(cpu(&trends, id)[..BARS - 1], before[1..]);
    }

    #[test]
    fn an_idle_process_has_a_low_chart() {
        let mut trends = Trends::default();
        let id = record(&mut trends, [1.; SAMPLES]);
        assert_eq!(cpu(&trends, id), [0.1; BARS]);
    }

    #[test]
    fn memory_charts_share_one_scale() {
        let mut trends = Trends::default();
        let with_memory = |pid, memory| {
            let mut process = fixtures::process(pid, 1, "worker", Some(0.));
            process.usage.as_mut().unwrap().memory = memory;
            process
        };
        let (large, small) = (with_memory(500, 4_000), with_memory(501, 1_000));
        let ids = [large.identity.id, small.identity.id];
        trends.record(&sample(vec![large, small]));
        let newest = |ids: &[ProcessId]| {
            trends.trend(ids.iter().copied(), Column::Memory).unwrap()[BARS - 1]
        };
        assert_eq!(newest(&ids[..1]), 1.);
        assert_eq!(newest(&ids[1..]), 0.25);
        // A hidden subtree can use more memory than each single process.
        assert_eq!(newest(&ids), 1.);
    }

    #[test]
    fn a_group_shows_its_total_use() {
        let mut trends = Trends::default();
        let processes = [30., 50.].map(|cpu| {
            let pid = 500 + cpu as i32;
            fixtures::process(pid, 1, "worker", Some(cpu))
        });
        let ids = processes.each_ref().map(|process| process.identity.id);
        for _ in 0..SAMPLES_PER_BAR {
            trends.record(&sample(processes.to_vec()));
        }
        let mut quiet = processes;
        quiet[1].usage.as_mut().unwrap().cpu_percent = 10.;
        trends.record(&sample(quiet.to_vec()));
        assert_eq!(
            trends.trend(ids, Column::Cpu).unwrap()[BARS - 2..],
            [1., 0.5]
        );
    }

    #[test]
    fn a_process_that_ended_uses_no_memory() {
        let mut trends = Trends::default();
        record(&mut trends, [50.; 3]);
        trends.record(&sample(Vec::new()));
        assert!(trends.tracks.is_empty());
    }

    #[test]
    fn a_past_chart_keeps_the_gaps() {
        let process = fixtures::process(500, 1, "worker", Some(40.));
        let id = process.identity.id;
        let present = sample(vec![process]);
        let absent = sample(Vec::new());
        let samples = [&present, &absent, &present]
            .into_iter()
            .flat_map(|sample| [sample; SAMPLES_PER_BAR]);
        let trends = Trends::from_samples(samples);
        assert_eq!(cpu(&trends, id)[BARS - 3..], [1., 0., 1.]);
    }

    #[test]
    fn the_recent_use_ends_with_the_newest_sample() {
        let mut trends = Trends::default();
        let id = record(&mut trends, [20., 40., 80.]);
        let recent = trends.recent_use(id, Column::Cpu).unwrap();
        assert_eq!(recent[SAMPLES - 3..], [0.25, 0.5, 1.].map(Some));
        assert_eq!(recent[..SAMPLES - 3], [None; SAMPLES - 3]);

        record(&mut trends, [80.; SAMPLES - 1]);
        record(&mut trends, [40.]);
        let recent = trends.recent_use(id, Column::Cpu).unwrap();
        assert_eq!(recent[SAMPLES - 1], Some(0.5));
        assert_eq!(recent[..SAMPLES - 1], [Some(1.); SAMPLES - 1]);
    }

    #[test]
    fn the_recent_use_tells_a_missing_sample_from_no_use() {
        let process = |cpu| fixtures::process(500, 1, "worker", Some(cpu));
        let samples = [vec![process(40.)], Vec::new(), vec![process(0.)]].map(sample);
        let trends = Trends::from_samples(&samples);
        let id = process(0.).identity.id;
        let cpu = trends.recent_use(id, Column::Cpu).unwrap();
        assert_eq!(cpu[SAMPLES - 3..], [Some(1.), None, Some(0.)]);
    }

    #[test]
    fn the_recent_use_needs_a_known_process_and_a_measurement() {
        let mut trends = Trends::default();
        let id = record(&mut trends, [20.]);
        let unknown = fixtures::process(501, 1, "other", Some(0.)).identity.id;
        assert_eq!(trends.recent_use(id, Column::Path), None);
        assert_eq!(trends.recent_use(unknown, Column::Cpu), None);
    }

    #[test]
    fn only_measurements_have_a_chart() {
        let trends = Trends::default();
        for column in Column::ALL {
            assert_eq!(
                trends.trend([], column).is_some(),
                column.is_measurement(),
                "{column:?}"
            );
        }
    }
}
