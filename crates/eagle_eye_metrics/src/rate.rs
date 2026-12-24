//! Conversion of cumulative counters into rates.

use std::time::Duration;

/// Bytes per second in each direction.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ByteRates {
    pub(crate) inbound: f64,
    pub(crate) outbound: f64,
}

/// Cumulative byte counters in each direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ByteCounters {
    pub(crate) inbound: u64,
    pub(crate) outbound: u64,
}

impl ByteCounters {
    pub(crate) fn rates_since(self, previous: Self, elapsed: Duration) -> ByteRates {
        ByteRates {
            inbound: per_second(self.inbound, previous.inbound, elapsed),
            outbound: per_second(self.outbound, previous.outbound, elapsed),
        }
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
}
