//! Conversion of measurements into display text.

use std::time::{Duration, SystemTime};

use jiff::{Timestamp, tz::TimeZone};

/// Shown in place of a reading that macOS does not provide.
pub const UNAVAILABLE: &str = "–";

const DECIMAL_STEP: f64 = 1_000.0;
const BINARY_STEP: f64 = 1_024.0;
const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];

/// Formats a memory size. Like Activity Monitor, 1 KB is 1,024 bytes.
pub fn memory(bytes: u64) -> String {
    scaled(bytes as f64, BINARY_STEP)
}

/// Formats the size of a memory component, such as "32 GB" or "192 KB". These
/// sizes are whole numbers.
pub fn memory_component(bytes: u64) -> String {
    let step = BINARY_STEP as u64;
    let mut value = bytes;
    let mut unit = 0;
    while value >= step && value.is_multiple_of(step) && unit < UNITS.len() - 1 {
        value /= step;
        unit += 1;
    }
    if value < step {
        format!("{value} {}", UNITS[unit])
    } else {
        memory(bytes)
    }
}

/// Formats a storage size. Like Finder, 1 KB is 1,000 bytes.
pub fn storage(bytes: u64) -> String {
    scaled(bytes as f64, DECIMAL_STEP)
}

/// Formats a transfer rate.
pub fn rate(bytes_per_second: f64) -> String {
    format!("{}/s", scaled(bytes_per_second, DECIMAL_STEP))
}

/// Formats a share between 0 and 1 as a whole percentage.
pub fn percent(fraction: f32) -> String {
    format!("{:.0}%", fraction * 100.0)
}

/// Formats the processor use of one process. Values can exceed 100%.
pub fn process_percent(percent: f32) -> String {
    format!("{percent:.1}")
}

/// Formats a number of events with thousands separators.
pub fn count(count: f64) -> String {
    let digits = format!("{:.0}", count.max(0.0));
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// The unit of power.
pub const WATT: &str = "W";

/// Formats power in watts.
pub fn watts(watts: f32) -> String {
    format!("{} {WATT}", watts_without_unit(watts))
}

/// Formats power in watts for a place that shows the unit separately.
pub fn watts_without_unit(watts: f32) -> String {
    format!("{watts:.1}")
}

/// Formats a temperature in degrees Celsius.
pub fn celsius(celsius: f32) -> String {
    format!("{celsius:.0} °C")
}

/// Formats a frequency in hertz with up to two decimals.
pub fn hertz(hertz: f64) -> String {
    format!("{} Hz", (hertz * 100.0).round() / 100.0)
}

/// Formats the local time of day with seconds.
pub fn clock(time: SystemTime) -> String {
    local(time, "%H:%M:%S")
}

/// Formats the local time of day without seconds.
pub fn short_clock(time: SystemTime) -> String {
    local(time, "%H:%M")
}

/// Formats a local date and time.
pub fn date_time(time: SystemTime) -> String {
    local(time, "%b %-d, %H:%M")
}

/// Formats a local date and time with the year.
pub fn full_date_time(time: SystemTime) -> String {
    local(time, "%b %-d, %Y, %H:%M")
}

fn local(time: SystemTime, format: &str) -> String {
    Timestamp::try_from(time).map_or_else(
        |_| UNAVAILABLE.to_owned(),
        |timestamp| {
            timestamp
                .to_zoned_datetime(TimeZone::system())
                .strftime(format)
                .to_string()
        },
    )
}

/// Formats a duration with its two largest units, such as "3 d 9 h".
pub fn duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3_600 % 24, seconds / 60 % 60);
    if days > 0 {
        format!("{days} d {hours} h")
    } else if hours > 0 {
        format!("{hours} h {minutes} min")
    } else if minutes > 0 {
        format!("{minutes} min {} s", seconds % 60)
    } else {
        format!("{seconds} s")
    }
}

/// Keeps three significant digits, so the text width stays stable.
fn scaled(value: f64, step: f64) -> String {
    let mut value = value.max(0.0);
    let mut unit = 0;
    // 999.5 would round up to "1000" instead of moving to the next unit.
    while value >= 999.5 && unit < UNITS.len() - 1 {
        value /= step;
        unit += 1;
    }
    let decimals = match value {
        _ if unit == 0 => 0,
        value if value < 9.995 => 2,
        value if value < 99.95 => 1,
        _ => 0,
    };
    format!("{value:.decimals$} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_three_significant_digits() {
        assert_eq!(storage(0), "0 B");
        assert_eq!(storage(999), "999 B");
        assert_eq!(storage(1_000), "1.00 KB");
        assert_eq!(storage(53_686_125), "53.7 MB");
        assert_eq!(storage(494_384_795_648), "494 GB");
        assert_eq!(rate(9_881.1), "9.88 KB/s");
    }

    #[test]
    fn moves_to_the_next_unit_before_four_digits() {
        assert_eq!(storage(999_600), "1.00 MB");
        assert_eq!(memory(1_023 * 1_024), "1.00 MB");
    }

    #[test]
    fn uses_binary_steps_for_memory() {
        assert_eq!(memory(34_359_738_368), "32.0 GB");
    }

    #[test]
    fn a_memory_component_has_no_decimals() {
        assert_eq!(memory_component(34_359_738_368), "32 GB");
        assert_eq!(memory_component(196_608), "192 KB");
        assert_eq!(memory_component(512), "512 B");
        // A size that is not a whole number keeps three digits.
        assert_eq!(memory_component(1_610_612_736), "1.50 GB");
    }

    #[test]
    fn shows_the_two_largest_units() {
        assert_eq!(duration(Duration::from_secs(42)), "42 s");
        assert_eq!(duration(Duration::from_secs(125)), "2 min 5 s");
        assert_eq!(duration(Duration::from_secs(3_700)), "1 h 1 min");
        assert_eq!(duration(Duration::from_secs(293_000)), "3 d 9 h");
    }

    #[test]
    fn a_full_date_contains_the_year() {
        // The middle of a year has the same year in every time zone.
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_782_907_200);
        assert!(full_date_time(time).contains(", 2026, "));
        assert!(!date_time(time).contains("2026"));
    }

    #[test]
    fn separates_thousands() {
        assert_eq!(count(0.4), "0");
        assert_eq!(count(999.0), "999");
        assert_eq!(count(7_890.2), "7,890");
        assert_eq!(count(1_234_567.0), "1,234,567");
    }

    #[test]
    fn a_frequency_has_decimals_only_if_necessary() {
        assert_eq!(hertz(120.0), "120 Hz");
        assert_eq!(hertz(59.940_06), "59.94 Hz");
    }

    #[test]
    fn rounds_percentages() {
        assert_eq!(percent(0.336), "34%");
        assert_eq!(process_percent(163.24), "163.2");
    }
}
