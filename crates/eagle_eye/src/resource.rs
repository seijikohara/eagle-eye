//! The resources that the app monitors.

use std::{fmt, time::Duration};

use eagle_eye_metrics::Snapshot;

use crate::{format, history::Series};

/// A monitored resource. The window shows one panel for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Resource {
    Cpu,
    Memory,
    Gpu,
    Network,
    Disk,
    Energy,
}

/// How a chart combines its series.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartStyle {
    /// Parts of a whole, drawn on top of each other.
    Stacked,
    /// Two directions, drawn above and below a common baseline.
    Mirrored,
}

/// The vertical range of a chart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scale {
    /// A share from 0% to 100%.
    Share,
    /// A transfer rate that fits the highest value in view.
    Rate,
    /// Power that fits the highest value in view.
    Power,
}

impl Scale {
    /// The smallest upper bounds. Without them, background noise would fill the
    /// whole chart.
    const MINIMUM_RATE: f32 = 100_000.0;
    const MINIMUM_POWER: f32 = 5.0;
    /// The smallest ratio between the bounds of two directions. A lower ratio
    /// would leave too little height for the shape of the smaller direction.
    const MINIMUM_SHARE: f32 = 0.25;

    /// Returns the upper bound for a chart whose highest value is `peak`.
    pub fn upper_bound(self, peak: f32) -> f32 {
        match self {
            Self::Share => 1.0,
            Self::Rate => round_up(peak.max(Self::MINIMUM_RATE)),
            Self::Power => round_up(peak.max(Self::MINIMUM_POWER)),
        }
    }

    /// Returns the upper bounds for a chart with two directions, whose highest
    /// values are `peaks`.
    ///
    /// A bound is at least `MINIMUM_SHARE` of the other one, so both
    /// directions stay visible.
    pub fn mirrored_bounds(self, peaks: [f32; 2]) -> [f32; 2] {
        let bounds = peaks.map(|peak| self.upper_bound(peak));
        let smallest = bounds[0].max(bounds[1]) * Self::MINIMUM_SHARE;
        // The second rounding keeps the label of a raised bound short.
        bounds.map(|bound| self.upper_bound(bound.max(smallest)))
    }

    /// Formats a value on the axis. The direction shows the sign.
    pub fn axis_label(self, value: f32) -> String {
        self.label(value.abs())
    }

    /// Formats a value.
    pub fn label(self, value: f32) -> String {
        match self {
            Self::Share => format::percent(value),
            Self::Rate => format::rate(f64::from(value)),
            Self::Power if value.fract() == 0.0 => format!("{value:.0} W"),
            Self::Power => format!("{value:.1} W"),
        }
    }
}

/// Rounds up to a number with at most two significant digits.
fn round_up(value: f32) -> f32 {
    let magnitude = 10_f32.powf(value.log10().floor());
    [1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0]
        .into_iter()
        .map(|step| step * magnitude)
        .find(|&bound| bound >= value * 0.999)
        .unwrap_or(value)
}

/// One labeled part of a chart.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub label: &'static str,
    pub series: Series,
}

/// The current value of a [`Part`] as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartValue {
    pub text: String,
    /// The unit that every part of the resource always has. `text` contains any
    /// other unit, because the parts can then have different ones.
    pub common_unit: Option<&'static str>,
}

impl fmt::Display for PartValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.text)?;
        match self.common_unit {
            Some(unit) => write!(formatter, " {unit}"),
            None => Ok(()),
        }
    }
}

impl Resource {
    pub const ALL: [Self; 6] = [
        Self::Cpu,
        Self::Memory,
        Self::Gpu,
        Self::Network,
        Self::Disk,
        Self::Energy,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Memory => "Memory",
            Self::Gpu => "GPU",
            Self::Network => "Network",
            Self::Disk => "Disk",
            Self::Energy => "Energy",
        }
    }

    pub fn parts(self) -> &'static [Part] {
        const fn part(label: &'static str, series: Series) -> Part {
            Part { label, series }
        }
        match self {
            Self::Cpu => {
                const {
                    &[
                        part("User", Series::CpuUser),
                        part("System", Series::CpuSystem),
                    ]
                }
            }
            Self::Memory => {
                const {
                    &[
                        part("App", Series::MemoryApp),
                        part("Wired", Series::MemoryWired),
                        part("Compressed", Series::MemoryCompressed),
                    ]
                }
            }
            Self::Gpu => const { &[part("GPU", Series::Gpu)] },
            Self::Network => {
                const {
                    &[
                        part("Received", Series::NetworkReceive),
                        part("Sent", Series::NetworkSend),
                    ]
                }
            }
            Self::Disk => {
                const {
                    &[
                        part("Read", Series::DiskRead),
                        part("Written", Series::DiskWrite),
                    ]
                }
            }
            Self::Energy => {
                const {
                    &[
                        part("CPU", Series::PowerCpu),
                        part("GPU", Series::PowerGpu),
                        part("Neural Engine", Series::PowerNeuralEngine),
                    ]
                }
            }
        }
    }

    pub fn chart_style(self) -> ChartStyle {
        match self {
            Self::Network | Self::Disk => ChartStyle::Mirrored,
            Self::Cpu | Self::Memory | Self::Gpu | Self::Energy => ChartStyle::Stacked,
        }
    }

    pub fn scale(self) -> Scale {
        match self {
            Self::Cpu | Self::Memory | Self::Gpu => Scale::Share,
            Self::Network | Self::Disk => Scale::Rate,
            Self::Energy => Scale::Power,
        }
    }

    /// Returns the single most useful reading, such as "34%".
    pub fn headline(self, snapshot: &Snapshot) -> String {
        match self {
            Self::Cpu => format::percent(snapshot.cpu.total.busy()),
            Self::Memory => format::memory(snapshot.memory.used()),
            Self::Gpu => snapshot
                .gpu
                .map_or_else(unavailable, |gpu| format::percent(gpu.device)),
            Self::Network => {
                format::rate(snapshot.network.receive_rate + snapshot.network.send_rate)
            }
            Self::Disk => format::rate(snapshot.disk.read_rate + snapshot.disk.write_rate),
            Self::Energy => snapshot
                .power
                .chip()
                .map_or_else(unavailable, format::watts),
        }
    }

    /// Returns a text that is as wide as the widest usual value of a chart part.
    /// Every digit has the same width.
    pub fn widest_part_value(self) -> PartValue {
        let (text, common_unit) = match self {
            Self::Cpu | Self::Gpu => ("100%", None),
            Self::Memory => ("88.8 MB", None),
            Self::Network | Self::Disk => ("88.8 MB/s", None),
            Self::Energy => ("88.8", Some(format::WATT)),
        };
        PartValue {
            text: text.to_owned(),
            common_unit,
        }
    }

    /// Formats the value of one chart part.
    pub fn part_value(self, part: Part, snapshot: &Snapshot) -> PartValue {
        let value = part.series.value(snapshot);
        let (text, common_unit) = match (self, value) {
            (Self::Memory, _) => {
                let memory = &snapshot.memory;
                let bytes = match part.series {
                    Series::MemoryApp => memory.app,
                    Series::MemoryWired => memory.wired,
                    _ => memory.compressed,
                };
                (format::memory(bytes), None)
            }
            (Self::Energy, _) if snapshot.power.chip().is_none() => (unavailable(), None),
            (_, None) => (unavailable(), None),
            (Self::Energy, Some(watts)) => (format::watts_without_unit(watts), Some(format::WATT)),
            (_, Some(value)) => (self.scale().label(value), None),
        };
        PartValue { text, common_unit }
    }
}

fn unavailable() -> String {
    format::UNAVAILABLE.to_owned()
}

/// The length of time that charts show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimeRange {
    OneMinute,
    #[default]
    FiveMinutes,
    FifteenMinutes,
    OneHour,
}

impl TimeRange {
    pub const ALL: [Self; 4] = [
        Self::OneMinute,
        Self::FiveMinutes,
        Self::FifteenMinutes,
        Self::OneHour,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::OneMinute => "1 min",
            Self::FiveMinutes => "5 min",
            Self::FifteenMinutes => "15 min",
            Self::OneHour => "1 h",
        }
    }

    pub fn duration(self) -> Duration {
        Duration::from_secs(match self {
            Self::OneMinute => 60,
            Self::FiveMinutes => 5 * 60,
            Self::FifteenMinutes => 15 * 60,
            Self::OneHour => 60 * 60,
        })
    }

    /// Returns the time between two axis labels.
    pub fn tick(self) -> Duration {
        Duration::from_secs(match self {
            Self::OneMinute => 10,
            Self::FiveMinutes => 60,
            Self::FifteenMinutes => 3 * 60,
            Self::OneHour => 10 * 60,
        })
    }

    /// Returns the next longer range, or `self` if none exists.
    pub fn longer(self) -> Self {
        self.neighbor(1)
    }

    /// Returns the next shorter range, or `self` if none exists.
    pub fn shorter(self) -> Self {
        self.neighbor(-1)
    }

    fn neighbor(self, offset: isize) -> Self {
        Self::ALL
            .iter()
            .position(|&range| range == self)
            .and_then(|index| index.checked_add_signed(offset))
            .and_then(|index| Self::ALL.get(index).copied())
            .unwrap_or(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    #[test]
    fn rounds_axis_bounds_to_short_numbers() {
        assert_eq!(round_up(1.0), 1.0);
        assert_eq!(round_up(13.0), 15.0);
        assert_eq!(round_up(22.0), 25.0);
        assert_eq!(round_up(36.9), 40.0);
        assert_eq!(round_up(730_000.0), 800_000.0);
        assert_eq!(round_up(830_000.0), 1_000_000.0);
    }

    #[test]
    fn quiet_charts_keep_a_minimum_scale() {
        assert_eq!(Scale::Rate.upper_bound(12.0), 100_000.0);
        assert_eq!(Scale::Power.upper_bound(0.0), 5.0);
        assert_eq!(Scale::Share.upper_bound(0.1), 1.0);
    }

    #[test]
    fn both_directions_of_a_chart_stay_visible() {
        let bounds = |peaks| Scale::Rate.mirrored_bounds(peaks);
        assert_eq!(bounds([9e6, 2e6]), [10e6, 2.5e6]);
        assert_eq!(bounds([9e6, 0.0]), [10e6, 2.5e6]);
        assert_eq!(bounds([4e6, 5.5e6]), [4e6, 6e6]);
        assert_eq!(bounds([0.0, 5e6]), [1.5e6, 5e6]);
        assert_eq!(bounds([0.0, 0.0]), [1e5, 1e5]);
    }

    #[test]
    fn only_the_parts_of_the_power_share_a_unit() {
        let snapshot = fixtures::snapshot(0);
        for resource in Resource::ALL {
            for &part in resource.parts() {
                let unit = resource.part_value(part, &snapshot).common_unit;
                assert_eq!(unit.is_some(), resource == Resource::Energy);
            }
        }
        let value = PartValue {
            text: "6.4".to_owned(),
            common_unit: Some("W"),
        };
        assert_eq!(value.to_string(), "6.4 W");
    }

    #[test]
    fn the_widest_value_has_the_form_of_the_usual_values() {
        let mut snapshot = fixtures::snapshot(0);
        snapshot.memory.app = 88_800 << 10;
        snapshot.network.receive_rate = 88.8e6;
        snapshot.disk.read_rate = 88.8e6;
        snapshot.power.cpu = Some(88.8);
        snapshot.cpu.total.user = 1.0;
        for resource in Resource::ALL {
            let widest = resource.widest_part_value();
            let value = resource.part_value(resource.parts()[0], &snapshot);
            assert_eq!(value.common_unit, widest.common_unit, "{resource:?}");
            assert!(value.text.len() <= widest.text.len(), "{resource:?}");
        }
    }

    #[test]
    fn shows_a_dash_for_a_missing_reading() {
        let mut snapshot = fixtures::snapshot(0);
        snapshot.gpu = None;
        snapshot.power.cpu = None;
        assert_eq!(Resource::Gpu.headline(&snapshot), format::UNAVAILABLE);
        assert_eq!(Resource::Energy.headline(&snapshot), format::UNAVAILABLE);
        for resource in [Resource::Gpu, Resource::Energy] {
            for &part in resource.parts() {
                let value = resource.part_value(part, &snapshot);
                assert_eq!(value.to_string(), format::UNAVAILABLE);
            }
        }
    }

    #[test]
    fn ranges_stop_at_both_ends() {
        assert_eq!(TimeRange::OneMinute.shorter(), TimeRange::OneMinute);
        assert_eq!(TimeRange::OneMinute.longer(), TimeRange::FiveMinutes);
        assert_eq!(TimeRange::OneHour.longer(), TimeRange::OneHour);
    }
}
