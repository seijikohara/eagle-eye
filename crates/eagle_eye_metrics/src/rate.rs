//! Conversion of cumulative counters into rates.

use std::{ops::AddAssign, time::Duration};

/// The average increase per second in each direction.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rates {
    pub(crate) inbound: f64,
    pub(crate) outbound: f64,
}

/// Cumulative counters in each direction, for example of bytes or operations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counters {
    pub(crate) inbound: u64,
    pub(crate) outbound: u64,
}

impl Counters {
    /// Returns the increase since `previous`. It is zero after a reset.
    pub(crate) fn increase_since(self, previous: Self) -> Self {
        Self {
            inbound: self.inbound.saturating_sub(previous.inbound),
            outbound: self.outbound.saturating_sub(previous.outbound),
        }
    }

    pub(crate) fn rates_since(self, previous: Self, elapsed: Duration) -> Rates {
        self.increase_since(previous).averaged_over(elapsed)
    }

    /// Returns the rates of an increase that took the time `elapsed`.
    pub(crate) fn averaged_over(self, elapsed: Duration) -> Rates {
        Rates {
            inbound: per_second(self.inbound, 0, elapsed),
            outbound: per_second(self.outbound, 0, elapsed),
        }
    }
}

impl AddAssign for Counters {
    fn add_assign(&mut self, other: Self) {
        self.inbound += other.inbound;
        self.outbound += other.outbound;
    }
}

/// Measures the time that the increase of cumulative counters covers.
///
/// The counters are not always available. Their next increase then also covers
/// the time of the failed reading.
#[derive(Debug, Default)]
pub(crate) struct Interval {
    /// The time since the last successful reading. `None` before the first one.
    since_reading: Option<Duration>,
}

impl Interval {
    /// Calls `read` with the time since the last successful reading. `elapsed`
    /// is the time since the last call of this function.
    ///
    /// The first successful reading is the baseline. It receives a time of
    /// zero, so its rates are zero.
    pub(crate) fn measure<T>(
        &mut self,
        elapsed: Duration,
        read: impl FnOnce(Duration) -> Option<T>,
    ) -> Option<T> {
        if let Some(time) = &mut self.since_reading {
            *time += elapsed;
        }
        let result = read(self.since_reading.unwrap_or_default())?;
        self.since_reading = Some(Duration::ZERO);
        Some(result)
    }
}

/// Returns the average increase per second.
///
/// A counter that moved backward was reset, for example because a device was
/// replaced. The function reports zero instead of a large bogus rate.
pub(crate) fn per_second(current: u64, previous: u64, elapsed: Duration) -> f64 {
    let seconds = elapsed.as_secs_f64();
    if seconds <= 0.0 {
        return 0.0;
    }
    current.saturating_sub(previous) as f64 / seconds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn averages_over_the_elapsed_time() {
        assert_eq!(per_second(3_000, 1_000, Duration::from_secs(2)), 1_000.0);
    }

    #[test]
    fn reports_zero_after_a_counter_reset() {
        assert_eq!(per_second(10, 1_000, Duration::from_secs(1)), 0.0);
    }

    #[test]
    fn reports_zero_without_elapsed_time() {
        assert_eq!(per_second(10, 0, Duration::ZERO), 0.0);
    }

    #[test]
    fn an_interval_also_covers_a_failed_reading() {
        let mut interval = Interval::default();
        let second = Duration::from_secs(1);
        let mut read = |is_available: bool| {
            interval.measure(second, |elapsed| is_available.then_some(elapsed))
        };
        assert_eq!(read(false), None);
        assert_eq!(read(true), Some(Duration::ZERO));
        assert_eq!(read(true), Some(second));
        assert_eq!(read(false), None);
        assert_eq!(read(false), None);
        assert_eq!(read(true), Some(3 * second));
        assert_eq!(read(true), Some(second));
    }

    #[test]
    fn measures_each_direction_separately() {
        let previous = Counters {
            inbound: 1_000,
            outbound: 9_000,
        };
        let current = Counters {
            inbound: 3_000,
            outbound: 100,
        };
        assert_eq!(
            current.increase_since(previous),
            Counters {
                inbound: 2_000,
                outbound: 0,
            }
        );
        assert_eq!(
            current.rates_since(previous, Duration::from_secs(4)),
            Rates {
                inbound: 500.0,
                outbound: 0.0,
            }
        );
    }
}
