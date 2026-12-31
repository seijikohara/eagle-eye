//! Detection and logging of resource shortages.

use std::{collections::VecDeque, time::Duration};

use eagle_eye_metrics::{MemoryPressure, Snapshot, ThermalPressure};

use crate::{
    format,
    history::{Millis, millis},
    resource::Resource,
    settings::AlertSettings,
};

/// The longest time between two samples that still counts as continuous. Longer
/// gaps occur when the Mac sleeps.
const LONGEST_GAP: Duration = Duration::from_secs(12);

/// The number of ended alerts to keep.
const LOG_LENGTH: usize = 50;

// The limits of a critical alert. The settings contain the limits of a warning,
// and every selectable value is below the critical one.
const CPU_CRITICAL: f32 = 0.97;
const VOLUME_CRITICAL: f32 = 0.97;
const BATTERY_CRITICAL: f32 = 0.10;

/// How urgent an alert is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Warning,
    Critical,
}

/// The condition that an alert describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    CpuLoad,
    MemoryPressure,
    GpuLoad,
    VolumeSpace,
    Heat,
    BatteryCharge,
}

impl Condition {
    pub const ALL: [Self; 6] = [
        Self::CpuLoad,
        Self::MemoryPressure,
        Self::GpuLoad,
        Self::VolumeSpace,
        Self::Heat,
        Self::BatteryCharge,
    ];

    /// Returns the name of the condition in the settings.
    pub fn label(self) -> &'static str {
        match self {
            Self::CpuLoad => "CPU load",
            Self::MemoryPressure => "Memory pressure",
            Self::GpuLoad => "GPU load",
            Self::VolumeSpace => "Volume space",
            Self::Heat => "Heat",
            Self::BatteryCharge => "Battery charge",
        }
    }

    /// Returns the resource that explains the condition.
    pub fn resource(self) -> Resource {
        match self {
            Self::CpuLoad => Resource::Cpu,
            Self::MemoryPressure => Resource::Memory,
            Self::GpuLoad => Resource::Gpu,
            Self::VolumeSpace => Resource::Disk,
            Self::Heat | Self::BatteryCharge => Resource::Energy,
        }
    }

    /// Returns how long the condition must hold before it raises an alert.
    fn delay(self, settings: &AlertSettings) -> Duration {
        match self {
            Self::CpuLoad | Self::GpuLoad => settings.busy_time.duration(),
            // macOS smooths these states before it reports them.
            Self::MemoryPressure | Self::VolumeSpace | Self::Heat | Self::BatteryCharge => {
                Duration::ZERO
            }
        }
    }

    fn evaluate(self, snapshot: &Snapshot, settings: &AlertSettings) -> Option<(Severity, String)> {
        if !settings.is_on(self) {
            return None;
        }
        let above = |value: f32, warning: f32, critical: f32| {
            if value >= critical {
                Some(Severity::Critical)
            } else {
                (value >= warning).then_some(Severity::Warning)
            }
        };
        match self {
            Self::CpuLoad => above(
                snapshot.cpu.total.busy(),
                settings.cpu.share(),
                CPU_CRITICAL,
            )
            .map(|severity| (severity, "High CPU load".to_owned())),
            Self::GpuLoad => (snapshot.gpu?.device >= settings.gpu.share())
                .then(|| (Severity::Warning, "High GPU load".to_owned())),
            Self::MemoryPressure => match snapshot.memory.pressure? {
                MemoryPressure::Normal => None,
                MemoryPressure::Warning => {
                    Some((Severity::Warning, "Memory is running low".to_owned()))
                }
                MemoryPressure::Critical => {
                    Some((Severity::Critical, "Memory is almost exhausted".to_owned()))
                }
            },
            Self::VolumeSpace => {
                // A read-only volume, such as a disk image, is always full.
                let volume = snapshot
                    .disk
                    .volumes
                    .iter()
                    .filter(|volume| !volume.is_read_only)
                    .max_by(|a, b| a.used_fraction().total_cmp(&b.used_fraction()))?;
                above(
                    volume.used_fraction(),
                    settings.volume.used_share(),
                    VOLUME_CRITICAL,
                )
                .map(|severity| {
                    let available = format::storage(volume.available);
                    (severity, format!("{available} left on {}", volume.name))
                })
            }
            Self::Heat => match snapshot.power.thermal_pressure? {
                ThermalPressure::Nominal | ThermalPressure::Moderate => None,
                ThermalPressure::Heavy => {
                    Some((Severity::Warning, "Heat reduces performance".to_owned()))
                }
                ThermalPressure::Critical => {
                    Some((Severity::Critical, "The Mac is overheating".to_owned()))
                }
            },
            Self::BatteryCharge => {
                let battery = snapshot
                    .power
                    .battery
                    .filter(|battery| !battery.is_plugged_in)?;
                above(
                    1.0 - battery.charge,
                    1.0 - settings.battery.charge(),
                    1.0 - BATTERY_CRITICAL,
                )
                .map(|severity| {
                    (
                        severity,
                        format!("{} battery left", format::percent(battery.charge)),
                    )
                })
            }
        }
    }
}

/// A period during which a condition held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub condition: Condition,
    pub severity: Severity,
    pub message: String,
    pub started_at: Millis,
    /// `None` while the condition holds.
    pub ended_at: Option<Millis>,
}

/// Tracks conditions over time.
#[derive(Debug, Default)]
pub struct AlertLog {
    /// When each condition began, including conditions that have not raised an
    /// alert yet.
    pending: [Option<Millis>; Condition::ALL.len()],
    updated_at: Option<Millis>,
    active: Vec<Alert>,
    ended: VecDeque<Alert>,
}

impl AlertLog {
    /// Evaluates every condition. Returns whether the log changed.
    ///
    /// The alert of a condition that is off ends and stays in the log.
    pub fn update(&mut self, snapshot: &Snapshot, settings: &AlertSettings) -> bool {
        let now = millis(snapshot.taken_at);
        let previous = self.updated_at.replace(now).unwrap_or(now);
        if now - previous > LONGEST_GAP.as_millis() as Millis {
            // Nobody knows the load during the gap.
            self.pending = Default::default();
        }
        let mut changed = false;
        for (index, condition) in Condition::ALL.into_iter().enumerate() {
            let position = self
                .active
                .iter()
                .position(|alert| alert.condition == condition);
            let Some((severity, message)) = condition.evaluate(snapshot, settings) else {
                self.pending[index] = None;
                if let Some(position) = position {
                    let mut alert = self.active.remove(position);
                    alert.ended_at = Some(now);
                    self.ended.push_front(alert);
                    self.ended.truncate(LOG_LENGTH);
                    changed = true;
                }
                continue;
            };

            let started_at = *self.pending[index].get_or_insert(now);
            if let Some(position) = position {
                let alert = &mut self.active[position];
                // An alert keeps its highest severity until it ends.
                changed |= alert.message != message || severity > alert.severity;
                alert.severity = alert.severity.max(severity);
                alert.message = message;
            } else if now - started_at >= condition.delay(settings).as_millis() as Millis {
                self.active.push(Alert {
                    condition,
                    severity,
                    message,
                    started_at,
                    ended_at: None,
                });
                changed = true;
            }
        }
        changed
    }

    /// Returns all alerts. Active alerts come first, then the newest.
    pub fn iter(&self) -> impl Iterator<Item = &Alert> {
        self.active.iter().rev().chain(&self.ended)
    }

    /// Returns the highest severity that currently affects `resource`.
    pub fn severity(&self, resource: Resource) -> Option<Severity> {
        self.active
            .iter()
            .filter(|alert| alert.condition.resource() == resource)
            .map(|alert| alert.severity)
            .max()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        fixtures,
        history::system_time,
        settings::{BatteryThreshold, BusyTime, CpuThreshold, GpuThreshold, VolumeThreshold},
    };

    fn snapshot(seconds: Millis, load: f32) -> Snapshot {
        let mut snapshot = fixtures::snapshot(0);
        snapshot.taken_at = system_time(seconds * 1_000);
        snapshot.cpu.total.user = load;
        snapshot.cpu.total.system = 0.0;
        snapshot
    }

    #[test]
    fn ignores_a_short_peak() {
        let mut log = AlertLog::default();
        assert!(!log.update(&snapshot(0, 0.9), &AlertSettings::default()));
        assert!(!log.update(&snapshot(10, 0.9), &AlertSettings::default()));
        assert!(!log.update(&snapshot(11, 0.2), &AlertSettings::default()));
        assert!(!log.update(&snapshot(12, 0.9), &AlertSettings::default()));
        assert!(!log.update(&snapshot(20, 0.9), &AlertSettings::default()));
        assert_eq!(log.iter().count(), 0);
    }

    #[test]
    fn dates_a_sustained_load_from_its_beginning() {
        let mut log = AlertLog::default();
        log.update(&snapshot(100, 0.9), &AlertSettings::default());
        assert!(!log.update(&snapshot(110, 0.9), &AlertSettings::default()));
        assert!(log.update(&snapshot(115, 0.9), &AlertSettings::default()));
        let alert = log.iter().next().unwrap();
        assert_eq!(alert.started_at, 100_000);
        assert_eq!(alert.ended_at, None);
        assert_eq!(log.severity(Resource::Cpu), Some(Severity::Warning));

        assert!(log.update(&snapshot(130, 0.1), &AlertSettings::default()));
        assert_eq!(log.iter().next().unwrap().ended_at, Some(130_000));
        assert_eq!(log.severity(Resource::Cpu), None);
    }

    #[test]
    fn sleep_does_not_count_as_sustained_load() {
        const HOUR: Millis = 3_600;
        let mut log = AlertLog::default();
        log.update(&snapshot(0, 0.9), &AlertSettings::default());
        assert!(!log.update(&snapshot(8 * HOUR, 0.9), &AlertSettings::default()));
        assert!(!log.update(&snapshot(8 * HOUR + 10, 0.9), &AlertSettings::default()));
        assert!(log.update(&snapshot(8 * HOUR + 15, 0.9), &AlertSettings::default()));
        assert_eq!(log.iter().next().unwrap().started_at, 8 * HOUR * 1_000);
    }

    #[test]
    fn ignores_full_read_only_volumes() {
        let mut snapshot = snapshot(0, 0.1);
        let volume = &mut snapshot.disk.volumes[1];
        volume.available = 0;
        volume.is_read_only = true;
        assert!(!AlertLog::default().update(&snapshot, &AlertSettings::default()));
    }

    #[test]
    fn keeps_the_highest_severity() {
        let mut log = AlertLog::default();
        log.update(&snapshot(0, 0.99), &AlertSettings::default());
        log.update(&snapshot(10, 0.99), &AlertSettings::default());
        log.update(&snapshot(15, 0.99), &AlertSettings::default());
        assert!(!log.update(&snapshot(16, 0.9), &AlertSettings::default()));
        assert_eq!(log.severity(Resource::Cpu), Some(Severity::Critical));
    }

    #[test]
    fn warns_about_the_battery_only_without_an_adapter() {
        let mut snapshot = snapshot(0, 0.1);
        let battery = snapshot.power.battery.as_mut().unwrap();
        battery.charge = 0.15;
        battery.is_plugged_in = true;
        let mut log = AlertLog::default();
        assert!(!log.update(&snapshot, &AlertSettings::default()));

        snapshot.power.battery.as_mut().unwrap().is_plugged_in = false;
        assert!(log.update(&snapshot, &AlertSettings::default()));
        assert_eq!(log.iter().next().unwrap().message, "15% battery left");
    }

    #[test]
    fn names_the_fullest_volume() {
        let mut snapshot = snapshot(0, 0.1);
        let volume = &mut snapshot.disk.volumes[0];
        volume.total = 500_000_000_000;
        volume.available = 10_000_000_000;
        let mut log = AlertLog::default();
        assert!(log.update(&snapshot, &AlertSettings::default()));
        let alert = log.iter().next().unwrap();
        assert_eq!(alert.severity, Severity::Critical);
        assert_eq!(alert.message, "10.0 GB left on Macintosh HD");
    }

    fn without(condition: Condition) -> AlertSettings {
        let mut settings = AlertSettings::default();
        settings.switch(condition, false);
        settings
    }

    /// Returns a sample in which every condition except the loads exists.
    fn exhausted_snapshot() -> Snapshot {
        let mut snapshot = snapshot(0, 0.1);
        snapshot.memory.pressure = Some(MemoryPressure::Critical);
        snapshot.power.thermal_pressure = Some(ThermalPressure::Critical);
        snapshot.disk.volumes[0].available = 0;
        let battery = snapshot.power.battery.as_mut().unwrap();
        battery.charge = 0.05;
        battery.is_plugged_in = false;
        snapshot
    }

    #[test]
    fn a_condition_that_is_off_raises_no_alert() {
        let conditions = |settings: &AlertSettings| {
            let mut log = AlertLog::default();
            let mut snapshot = exhausted_snapshot();
            snapshot.cpu.total.user = 1.0;
            snapshot.gpu.as_mut().unwrap().device = 1.0;
            for second in [0, 10, 20] {
                snapshot.taken_at = system_time(second * 1_000);
                log.update(&snapshot, settings);
            }
            let conditions = Condition::ALL.into_iter();
            conditions
                .filter(|&condition| log.iter().any(|alert| alert.condition == condition))
                .collect::<Vec<_>>()
        };
        assert_eq!(conditions(&AlertSettings::default()), Condition::ALL);
        for condition in Condition::ALL {
            let mut others = Condition::ALL.to_vec();
            others.retain(|&other| other != condition);
            assert_eq!(conditions(&without(condition)), others);
        }
    }

    #[test]
    fn an_alert_ends_with_the_next_sample_after_its_condition_is_off() {
        let mut log = AlertLog::default();
        let mut snapshot = exhausted_snapshot();
        log.update(&snapshot, &AlertSettings::default());
        let count = log.iter().count();

        snapshot.taken_at = system_time(1_000);
        assert!(log.update(&snapshot, &without(Condition::Heat)));
        assert_eq!(log.iter().count(), count, "the list keeps the alert");
        let ended: Vec<_> = log
            .iter()
            .filter(|alert| alert.ended_at.is_some())
            .collect();
        assert_eq!(ended.len(), 1);
        assert_eq!(ended[0].condition, Condition::Heat);
        assert_eq!(ended[0].started_at, 0);
        assert_eq!(ended[0].ended_at, Some(1_000));
    }

    #[test]
    fn the_load_needs_the_selected_threshold_and_time() {
        let settings = AlertSettings {
            cpu: CpuThreshold::Low,
            gpu: GpuThreshold::Low,
            busy_time: BusyTime::FiveSeconds,
            ..AlertSettings::default()
        };
        let busy = |seconds| {
            let mut snapshot = snapshot(seconds, 0.75);
            snapshot.gpu.as_mut().unwrap().device = 0.75;
            snapshot
        };
        let mut log = AlertLog::default();
        assert!(!log.update(&busy(0), &settings));
        assert!(!log.update(&busy(4), &settings));
        assert!(log.update(&busy(5), &settings));
        assert_eq!(log.severity(Resource::Cpu), Some(Severity::Warning));
        assert_eq!(log.severity(Resource::Gpu), Some(Severity::Warning));

        // The default threshold is higher, so both alerts end.
        assert!(log.update(&busy(6), &AlertSettings::default()));
        assert_eq!(log.severity(Resource::Cpu), None);
        assert_eq!(log.severity(Resource::Gpu), None);
        assert_eq!(log.iter().count(), 2);
    }

    #[test]
    fn a_volume_and_the_battery_have_a_threshold() {
        let mut snapshot = snapshot(0, 0.1);
        let volume = &mut snapshot.disk.volumes[0];
        volume.available = volume.total / 100 * 15;
        let battery = snapshot.power.battery.as_mut().unwrap();
        battery.charge = 0.25;
        battery.is_plugged_in = false;
        assert!(!AlertLog::default().update(&snapshot, &AlertSettings::default()));

        let settings = AlertSettings {
            volume: VolumeThreshold::TwentyPercent,
            battery: BatteryThreshold::ThirtyPercent,
            ..AlertSettings::default()
        };
        let mut log = AlertLog::default();
        log.update(&snapshot, &settings);
        assert_eq!(log.severity(Resource::Disk), Some(Severity::Warning));
        assert_eq!(log.severity(Resource::Energy), Some(Severity::Warning));
    }

    #[test]
    fn every_threshold_is_below_the_critical_limit() {
        use crate::settings::Choice as _;
        assert!(
            CpuThreshold::ALL
                .iter()
                .all(|cpu| cpu.share() < CPU_CRITICAL)
        );
        let volumes = VolumeThreshold::ALL;
        assert!(
            volumes
                .iter()
                .all(|volume| volume.used_share() < VOLUME_CRITICAL)
        );
        let batteries = BatteryThreshold::ALL;
        assert!(
            batteries
                .iter()
                .all(|battery| battery.charge() > BATTERY_CRITICAL)
        );
    }
}
