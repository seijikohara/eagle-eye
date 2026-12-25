//! Power draw, battery state, temperature, and thermal pressure.

use std::{
    ffi::c_char,
    time::{Duration, Instant},
};

use crate::sys::{
    energy_report::{ChipPower, EnergyReport},
    registry::{self, Entry},
    temperature::TemperatureSensors,
};

const BATTERY_CLASS: &std::ffi::CStr = c"AppleSmartBattery";
/// The battery driver reports this value while it still estimates the time.
const UNKNOWN_MINUTES: i64 = 65_535;
/// The battery driver can change its values one after the other, for example
/// while it negotiates the power of a new adapter.
const BATTERY_SETTLING_TIME: Duration = Duration::from_secs(10);

/// How much macOS limits performance to control heat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum ThermalPressure {
    /// Heat does not affect performance.
    #[default]
    Nominal,
    /// Heat is slightly elevated.
    Moderate,
    /// Heat is high, and macOS reduces performance.
    Heavy,
    /// Heat is critical, and the Mac needs to cool down.
    Critical,
}

/// Power and heat at one moment.
///
/// Power values are averages since the previous sample, in watts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PowerSample {
    /// Power draw of all CPU cores.
    pub cpu: Option<f32>,
    /// Power draw of the GPU.
    pub gpu: Option<f32>,
    /// Power draw of the Neural Engine.
    pub neural_engine: Option<f32>,
    /// Power draw of the RAM.
    pub memory: Option<f32>,
    /// Power draw of the whole Mac, including the display. Only portable Macs
    /// report this value.
    pub system: Option<f32>,
    /// The hottest sensor on the chip, in degrees Celsius.
    pub chip_celsius: Option<f32>,
    /// How much macOS limits performance to control heat.
    pub thermal_pressure: ThermalPressure,
    /// The internal battery, if the Mac has one.
    pub battery: Option<Battery>,
}

impl PowerSample {
    /// Returns the combined draw of the CPU, the GPU, and the Neural Engine.
    pub fn chip(&self) -> Option<f32> {
        Some(self.cpu? + self.gpu? + self.neural_engine?)
    }
}

/// The internal battery.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    /// Charge from 0 to 1.
    pub charge: f32,
    /// Whether the battery is charging.
    pub is_charging: bool,
    /// Whether a power adapter is connected.
    pub is_plugged_in: bool,
    /// Time until the battery is empty or full. `None` while macOS estimates.
    pub time_remaining: Option<Duration>,
    /// Full charge capacity compared with the design capacity, from 0 to 1.
    pub health: Option<f32>,
    /// Number of full charge cycles.
    pub cycle_count: Option<u32>,
    /// The rated power of the connected adapter, in watts.
    pub adapter_watts: Option<u32>,
}

pub(crate) struct PowerCollector {
    energy: Option<EnergyReport>,
    sensors: Option<TemperatureSensors>,
    battery: Option<BatteryReader>,
    thermal: Option<ThermalMonitor>,
}

impl PowerCollector {
    pub(crate) fn new() -> Self {
        let mut energy = EnergyReport::new();
        if let Some(energy) = &mut energy {
            // The first reading only sets the baseline.
            energy.sample();
        }
        Self {
            energy,
            sensors: TemperatureSensors::new(),
            battery: Entry::matching(BATTERY_CLASS)
                .next()
                .map(BatteryReader::new),
            thermal: ThermalMonitor::new(),
        }
    }

    pub(crate) fn sample(&mut self) -> PowerSample {
        let chip: Option<ChipPower> = self.energy.as_mut().and_then(EnergyReport::sample);
        let supply = self
            .battery
            .as_mut()
            .map(|battery| battery.read(Instant::now()));
        PowerSample {
            cpu: chip.map(|chip| chip.cpu),
            gpu: chip.map(|chip| chip.gpu),
            neural_engine: chip.map(|chip| chip.neural_engine),
            memory: chip.map(|chip| chip.memory),
            system: supply.and_then(|supply| supply.system_watts),
            chip_celsius: self.sensors.as_mut().and_then(TemperatureSensors::hottest),
            thermal_pressure: self
                .thermal
                .as_ref()
                .map_or_else(ThermalPressure::default, ThermalMonitor::pressure),
            battery: supply.and_then(|supply| supply.battery),
        }
    }
}

/// The values that the battery driver reports.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PowerSupply {
    system_watts: Option<f32>,
    battery: Option<Battery>,
}

/// Reads the battery driver when it has new values.
///
/// The driver updates its values once or twice per minute. A complete reading
/// costs eight times as much as the check for an update.
struct BatteryReader {
    entry: Entry,
    version: Option<BatteryVersion>,
    /// The time when the reader found `version`.
    found_at: Instant,
    supply: PowerSupply,
}

/// Identifies one update of the battery driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BatteryVersion {
    /// The time of the update, in seconds since 1970.
    updated_at: i64,
    is_plugged_in: bool,
}

impl BatteryVersion {
    fn read(entry: &Entry) -> Option<Self> {
        Some(Self {
            updated_at: entry.integer("UpdateTime")?,
            is_plugged_in: entry.boolean("ExternalConnected")?,
        })
    }
}

impl BatteryReader {
    fn new(entry: Entry) -> Self {
        Self {
            entry,
            version: None,
            found_at: Instant::now(),
            supply: PowerSupply::default(),
        }
    }

    fn read(&mut self, now: Instant) -> PowerSupply {
        let version = BatteryVersion::read(&self.entry);
        if version.is_none() || version != self.version {
            self.version = version;
            self.found_at = now;
        }
        if now.duration_since(self.found_at) < BATTERY_SETTLING_TIME {
            self.supply = PowerSupply {
                system_watts: system_watts(&self.entry),
                battery: read_battery(&self.entry),
            };
        }
        self.supply
    }
}

fn system_watts(battery: &Entry) -> Option<f32> {
    let telemetry = battery.dictionary("PowerTelemetryData")?;
    let milliwatts = registry::integer(&telemetry, "SystemLoad")?;
    (milliwatts > 0).then_some(milliwatts as f32 / 1_000.0)
}

fn read_battery(entry: &Entry) -> Option<Battery> {
    let current = entry.integer("CurrentCapacity")?;
    let maximum = entry
        .integer("MaxCapacity")
        .filter(|&maximum| maximum > 0)?;
    let health = entry
        .integer("NominalChargeCapacity")
        .zip(entry.integer("DesignCapacity").filter(|&design| design > 0))
        .map(|(full, design)| (full as f32 / design as f32).min(1.0));
    let is_plugged_in = entry.boolean("ExternalConnected").unwrap_or(false);
    Some(Battery {
        charge: (current as f32 / maximum as f32).clamp(0.0, 1.0),
        is_charging: entry.boolean("IsCharging").unwrap_or(false),
        is_plugged_in,
        time_remaining: entry.integer("TimeRemaining").and_then(minutes_to_duration),
        health,
        cycle_count: entry
            .integer("CycleCount")
            .and_then(|count| u32::try_from(count).ok()),
        adapter_watts: is_plugged_in
            .then(|| entry.dictionary("AdapterDetails"))
            .flatten()
            .and_then(|adapter| registry::integer(&adapter, "Watts"))
            .and_then(|watts| u32::try_from(watts).ok()),
    })
}

fn minutes_to_duration(minutes: i64) -> Option<Duration> {
    if minutes == UNKNOWN_MINUTES {
        return None;
    }
    Some(Duration::from_secs(u64::try_from(minutes).ok()? * 60))
}

unsafe extern "C" {
    fn notify_register_check(name: *const c_char, token: *mut i32) -> u32;
    fn notify_get_state(token: i32, state: *mut u64) -> u32;
    fn notify_cancel(token: i32) -> u32;
}

/// Reads `kOSThermalNotificationPressureLevelName`.
struct ThermalMonitor {
    token: i32,
}

impl ThermalMonitor {
    fn new() -> Option<Self> {
        let mut token = 0;
        // SAFETY: The name is NUL-terminated, and `token` is writable.
        let status = unsafe {
            notify_register_check(
                c"com.apple.system.thermalpressurelevel".as_ptr(),
                &mut token,
            )
        };
        (status == 0).then_some(Self { token })
    }

    fn pressure(&self) -> ThermalPressure {
        let mut level = 0;
        // SAFETY: The token is registered, and `level` is writable.
        let status = unsafe { notify_get_state(self.token, &mut level) };
        if status == 0 {
            thermal_pressure(level)
        } else {
            ThermalPressure::default()
        }
    }
}

impl Drop for ThermalMonitor {
    fn drop(&mut self) {
        // SAFETY: The token is registered and is not used again.
        unsafe { notify_cancel(self.token) };
    }
}

/// Maps `OSThermalPressureLevel` for macOS.
fn thermal_pressure(level: u64) -> ThermalPressure {
    match level {
        0 => ThermalPressure::Nominal,
        1 => ThermalPressure::Moderate,
        2 => ThermalPressure::Heavy,
        _ => ThermalPressure::Critical,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_an_unfinished_time_estimate() {
        assert_eq!(minutes_to_duration(UNKNOWN_MINUTES), None);
        assert_eq!(minutes_to_duration(-1), None);
        assert_eq!(minutes_to_duration(90), Some(Duration::from_secs(5_400)));
    }

    #[test]
    fn reads_the_battery_again_until_its_values_settle() {
        let Some(entry) = Entry::matching(BATTERY_CLASS).next() else {
            return;
        };
        let mut reader = BatteryReader::new(entry);
        let start = Instant::now();
        assert!(reader.read(start).battery.is_some());
        let version = reader.version;

        // The cleared values show whether the reader reads the driver again.
        reader.supply = PowerSupply::default();
        let settling = reader.read(start + BATTERY_SETTLING_TIME / 2);
        reader.supply = PowerSupply::default();
        let settled = reader.read(start + BATTERY_SETTLING_TIME);
        // The driver can update its values during the test.
        if version.is_some() && reader.version == version {
            assert!(settling.battery.is_some());
            assert_eq!(settled, PowerSupply::default());
        }
    }

    #[test]
    fn chip_power_requires_every_component() {
        let mut sample = PowerSample {
            cpu: Some(3.0),
            gpu: Some(1.5),
            ..PowerSample::default()
        };
        assert_eq!(sample.chip(), None);
        sample.neural_engine = Some(0.5);
        assert_eq!(sample.chip(), Some(5.0));
    }

    #[test]
    fn readings_are_plausible_on_this_mac() {
        let mut collector = PowerCollector::new();
        std::thread::sleep(Duration::from_millis(200));
        let sample = collector.sample();
        if let Some(watts) = sample.chip() {
            assert!((0.0..500.0).contains(&watts), "chip power: {watts} W");
        }
        if let Some(celsius) = sample.chip_celsius {
            assert!((1.0..150.0).contains(&celsius), "chip: {celsius} °C");
        }
        if let Some(battery) = sample.battery {
            assert!((0.0..=1.0).contains(&battery.charge));
        }
    }
}
