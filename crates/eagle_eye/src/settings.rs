//! The settings that the app keeps between two starts.

use std::time::Duration;

use objc2::rc::Retained;
use objc2_foundation::{NSString, NSUserDefaults};

use crate::{
    alerts::Condition,
    ui::layout::{Arrangement, Divider},
};

/// A setting with a fixed list of values.
pub trait Choice: Copy + Default + PartialEq + 'static {
    /// The name of the setting in the user defaults.
    const KEY: &'static str;
    const ALL: &'static [Self];

    /// Returns a short text. The user defaults contain the same text.
    fn label(self) -> &'static str;

    /// Returns the value with the given label, or the default value.
    fn from_label(label: Option<&str>) -> Self {
        Self::ALL
            .iter()
            .copied()
            .find(|choice| Some(choice.label()) == label)
            .unwrap_or_default()
    }
}

/// The time between two samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateInterval {
    HalfSecond,
    #[default]
    OneSecond,
    TwoSeconds,
    FiveSeconds,
}

impl Choice for UpdateInterval {
    const KEY: &'static str = "UpdateInterval";
    const ALL: &'static [Self] = &[
        Self::HalfSecond,
        Self::OneSecond,
        Self::TwoSeconds,
        Self::FiveSeconds,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::HalfSecond => "0.5 s",
            Self::OneSecond => "1 s",
            Self::TwoSeconds => "2 s",
            Self::FiveSeconds => "5 s",
        }
    }
}

impl UpdateInterval {
    pub fn duration(self) -> Duration {
        Duration::from_millis(match self {
            Self::HalfSecond => 500,
            Self::OneSecond => 1_000,
            Self::TwoSeconds => 2_000,
            Self::FiveSeconds => 5_000,
        })
    }
}

/// How the charts move between two samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChartMotion {
    /// The charts move when a sample arrives.
    #[default]
    WithSamples,
    UpTo30Frames,
    UpTo60Frames,
}

impl Choice for ChartMotion {
    const KEY: &'static str = "ChartMotion";
    const ALL: &'static [Self] = &[Self::WithSamples, Self::UpTo30Frames, Self::UpTo60Frames];

    fn label(self) -> &'static str {
        match self {
            Self::WithSamples => "Off",
            Self::UpTo30Frames => "30 fps",
            Self::UpTo60Frames => "60 fps",
        }
    }
}

impl ChartMotion {
    /// Returns the shortest time between two frames, or `None` if the charts
    /// move only when a sample arrives.
    pub fn frame_interval(self) -> Option<Duration> {
        let frames_per_second = match self {
            Self::WithSamples => return None,
            Self::UpTo30Frames => 30,
            Self::UpTo60Frames => 60,
        };
        Some(Duration::from_secs(1) / frames_per_second)
    }
}

/// How the charts connect two samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineShape {
    #[default]
    Straight,
    Curved,
}

impl Choice for LineShape {
    const KEY: &'static str = "ChartLines";
    const ALL: &'static [Self] = &[Self::Straight, Self::Curved];

    fn label(self) -> &'static str {
        match self {
            Self::Straight => "Straight",
            Self::Curved => "Curved",
        }
    }
}

/// The CPU load that counts as busy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CpuThreshold {
    Low,
    #[default]
    Medium,
    High,
}

impl Choice for CpuThreshold {
    const KEY: &'static str = "AlertCpuThreshold";
    const ALL: &'static [Self] = &[Self::Low, Self::Medium, Self::High];

    fn label(self) -> &'static str {
        match self {
            Self::Low => "70%",
            Self::Medium => "85%",
            Self::High => "95%",
        }
    }
}

impl CpuThreshold {
    /// Returns the load between 0 and 1.
    pub fn share(self) -> f32 {
        match self {
            Self::Low => 0.70,
            Self::Medium => 0.85,
            Self::High => 0.95,
        }
    }
}

/// The GPU load that counts as busy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GpuThreshold {
    Low,
    Medium,
    #[default]
    High,
}

impl Choice for GpuThreshold {
    const KEY: &'static str = "AlertGpuThreshold";
    const ALL: &'static [Self] = &[Self::Low, Self::Medium, Self::High];

    fn label(self) -> &'static str {
        match self {
            Self::Low => "70%",
            Self::Medium => "85%",
            Self::High => "95%",
        }
    }
}

impl GpuThreshold {
    /// Returns the load between 0 and 1.
    pub fn share(self) -> f32 {
        match self {
            Self::Low => 0.70,
            Self::Medium => 0.85,
            Self::High => 0.95,
        }
    }
}

/// How long the CPU or the GPU must stay busy before it raises an alert.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BusyTime {
    FiveSeconds,
    #[default]
    FifteenSeconds,
    ThirtySeconds,
    OneMinute,
}

impl Choice for BusyTime {
    const KEY: &'static str = "AlertBusyTime";
    const ALL: &'static [Self] = &[
        Self::FiveSeconds,
        Self::FifteenSeconds,
        Self::ThirtySeconds,
        Self::OneMinute,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::FiveSeconds => "5 s",
            Self::FifteenSeconds => "15 s",
            Self::ThirtySeconds => "30 s",
            Self::OneMinute => "1 min",
        }
    }
}

impl BusyTime {
    pub fn duration(self) -> Duration {
        Duration::from_secs(match self {
            Self::FiveSeconds => 5,
            Self::FifteenSeconds => 15,
            Self::ThirtySeconds => 30,
            Self::OneMinute => 60,
        })
    }
}

/// The available share of a volume that raises an alert.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VolumeThreshold {
    FivePercent,
    #[default]
    TenPercent,
    TwentyPercent,
}

impl Choice for VolumeThreshold {
    const KEY: &'static str = "AlertVolumeThreshold";
    const ALL: &'static [Self] = &[Self::FivePercent, Self::TenPercent, Self::TwentyPercent];

    fn label(self) -> &'static str {
        match self {
            Self::FivePercent => "5%",
            Self::TenPercent => "10%",
            Self::TwentyPercent => "20%",
        }
    }
}

impl VolumeThreshold {
    /// Returns the used share of the volume, between 0 and 1.
    pub fn used_share(self) -> f32 {
        match self {
            Self::FivePercent => 0.95,
            Self::TenPercent => 0.90,
            Self::TwentyPercent => 0.80,
        }
    }
}

/// The battery charge that raises an alert.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BatteryThreshold {
    FifteenPercent,
    #[default]
    TwentyPercent,
    ThirtyPercent,
}

impl Choice for BatteryThreshold {
    const KEY: &'static str = "AlertBatteryThreshold";
    const ALL: &'static [Self] = &[
        Self::FifteenPercent,
        Self::TwentyPercent,
        Self::ThirtyPercent,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::FifteenPercent => "15%",
            Self::TwentyPercent => "20%",
            Self::ThirtyPercent => "30%",
        }
    }
}

impl BatteryThreshold {
    /// Returns the charge between 0 and 1.
    pub fn charge(self) -> f32 {
        match self {
            Self::FifteenPercent => 0.15,
            Self::TwentyPercent => 0.20,
            Self::ThirtyPercent => 0.30,
        }
    }
}

/// When the app raises an alert.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlertSettings {
    /// Whether each condition raises an alert, in the order of
    /// [`Condition::ALL`].
    pub switches: [bool; Condition::ALL.len()],
    pub cpu: CpuThreshold,
    pub gpu: GpuThreshold,
    pub busy_time: BusyTime,
    pub volume: VolumeThreshold,
    pub battery: BatteryThreshold,
}

impl Default for AlertSettings {
    fn default() -> Self {
        Self {
            switches: [true; Condition::ALL.len()],
            cpu: CpuThreshold::default(),
            gpu: GpuThreshold::default(),
            busy_time: BusyTime::default(),
            volume: VolumeThreshold::default(),
            battery: BatteryThreshold::default(),
        }
    }
}

impl AlertSettings {
    /// Returns whether `condition` raises an alert.
    pub fn is_on(&self, condition: Condition) -> bool {
        self.switches[condition as usize]
    }

    pub fn switch(&mut self, condition: Condition, is_on: bool) {
        self.switches[condition as usize] = is_on;
    }

    /// Reads the settings with `read_text`, which returns the text of a key.
    fn load(read_text: impl Fn(&str) -> Option<String>) -> Self {
        Self {
            switches: Condition::ALL
                .map(|condition| is_switched_on(read_text(switch_key(condition)).as_deref())),
            cpu: read(&read_text),
            gpu: read(&read_text),
            busy_time: read(&read_text),
            volume: read(&read_text),
            battery: read(&read_text),
        }
    }

    /// Writes the settings with `write_text`, which receives a key and its text.
    fn save(self, mut write_text: impl FnMut(&str, &str)) {
        for condition in Condition::ALL {
            write_text(switch_key(condition), switch_label(self.is_on(condition)));
        }
        write(self.cpu, &mut write_text);
        write(self.gpu, &mut write_text);
        write(self.busy_time, &mut write_text);
        write(self.volume, &mut write_text);
        write(self.battery, &mut write_text);
    }
}

/// The choices of the user.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Settings {
    pub interval: UpdateInterval,
    pub motion: ChartMotion,
    pub lines: LineShape,
    pub alerts: AlertSettings,
    pub panels: Arrangement,
}

impl Settings {
    /// Reads the settings from the user defaults of macOS.
    pub fn load() -> Self {
        let defaults = NSUserDefaults::standardUserDefaults();
        let panels = Divider::ALL
            .into_iter()
            .fold(Arrangement::default(), |panels, divider| {
                // Zero means that the user defaults contain no position.
                let position = defaults.floatForKey(&divider_key(divider));
                panels.with(divider, (position > 0.).then_some(position))
            });
        Self {
            panels,
            interval: read(read_text),
            motion: read(read_text),
            lines: read(read_text),
            alerts: AlertSettings::load(read_text),
        }
    }

    /// Writes the settings to the user defaults of macOS.
    pub fn save(self) {
        write(self.interval, write_text);
        write(self.motion, write_text);
        write(self.lines, write_text);
        self.alerts.save(write_text);
        let defaults = NSUserDefaults::standardUserDefaults();
        for divider in Divider::ALL {
            let key = divider_key(divider);
            match self.panels.position(divider) {
                Some(position) => defaults.setFloat_forKey(position, &key),
                None => defaults.removeObjectForKey(&key),
            }
        }
    }
}

fn divider_key(divider: Divider) -> Retained<NSString> {
    NSString::from_str(match divider {
        Divider::TopRow => "DividerBelowTopRow",
        Divider::CpuAndGpu => "DividerCpuGpu",
        Divider::GpuAndEnergy => "DividerGpuEnergy",
        Divider::MemoryAndNetwork => "DividerMemoryNetwork",
        Divider::NetworkAndDisk => "DividerNetworkDisk",
        Divider::ProcessTable => "DividerProcessTable",
        Divider::Details => "DividerProcessDetails",
    })
}

/// Returns the name of the switch of `condition` in the user defaults.
fn switch_key(condition: Condition) -> &'static str {
    match condition {
        Condition::CpuLoad => "AlertCpuLoad",
        Condition::MemoryPressure => "AlertMemoryPressure",
        Condition::GpuLoad => "AlertGpuLoad",
        Condition::VolumeSpace => "AlertVolumeSpace",
        Condition::Heat => "AlertHeat",
        Condition::BatteryCharge => "AlertBatteryCharge",
    }
}

/// Returns the text of a switch. The user defaults contain the same text.
pub fn switch_label(is_on: bool) -> &'static str {
    if is_on { "On" } else { "Off" }
}

/// Reads the text of a switch, which is on by default.
fn is_switched_on(text: Option<&str>) -> bool {
    text != Some(switch_label(false))
}

fn read<T: Choice>(read_text: impl Fn(&str) -> Option<String>) -> T {
    T::from_label(read_text(T::KEY).as_deref())
}

fn write<T: Choice>(choice: T, mut write_text: impl FnMut(&str, &str)) {
    write_text(T::KEY, choice.label());
}

/// Reads a text from the user defaults.
pub fn read_text(key: &str) -> Option<String> {
    NSUserDefaults::standardUserDefaults()
        .stringForKey(&NSString::from_str(key))
        .map(|text| text.to_string())
}

/// Writes a text to the user defaults.
pub fn write_text(key: &str, text: &str) {
    let text = NSString::from_str(text);
    // SAFETY: The user defaults accept strings.
    unsafe {
        NSUserDefaults::standardUserDefaults()
            .setObject_forKey(Some(&text), &NSString::from_str(key));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn assert_labels_identify_the_choices<T: Choice + std::fmt::Debug>() {
        for &choice in T::ALL {
            assert_eq!(T::from_label(Some(choice.label())), choice);
        }
        assert_eq!(T::from_label(Some("Unknown")), T::default());
        assert_eq!(T::from_label(None), T::default());
    }

    #[test]
    fn labels_identify_the_choices() {
        assert_labels_identify_the_choices::<UpdateInterval>();
        assert_labels_identify_the_choices::<ChartMotion>();
        assert_labels_identify_the_choices::<LineShape>();
        assert_labels_identify_the_choices::<CpuThreshold>();
        assert_labels_identify_the_choices::<GpuThreshold>();
        assert_labels_identify_the_choices::<BusyTime>();
        assert_labels_identify_the_choices::<VolumeThreshold>();
        assert_labels_identify_the_choices::<BatteryThreshold>();
    }

    fn labels<T: Choice>() -> Vec<&'static str> {
        T::ALL.iter().map(|choice| choice.label()).collect()
    }

    /// The user defaults of earlier versions contain these texts. After a
    /// change, the app would silently return to the default values.
    #[test]
    fn the_stored_texts_stay_the_same() {
        assert_eq!(UpdateInterval::KEY, "UpdateInterval");
        assert_eq!(labels::<UpdateInterval>(), ["0.5 s", "1 s", "2 s", "5 s"]);
        assert_eq!(ChartMotion::KEY, "ChartMotion");
        assert_eq!(labels::<ChartMotion>(), ["Off", "30 fps", "60 fps"]);
        assert_eq!(LineShape::KEY, "ChartLines");
        assert_eq!(labels::<LineShape>(), ["Straight", "Curved"]);
        assert_eq!(CpuThreshold::KEY, "AlertCpuThreshold");
        assert_eq!(labels::<CpuThreshold>(), ["70%", "85%", "95%"]);
        assert_eq!(GpuThreshold::KEY, "AlertGpuThreshold");
        assert_eq!(labels::<GpuThreshold>(), ["70%", "85%", "95%"]);
        assert_eq!(BusyTime::KEY, "AlertBusyTime");
        assert_eq!(labels::<BusyTime>(), ["5 s", "15 s", "30 s", "1 min"]);
        assert_eq!(VolumeThreshold::KEY, "AlertVolumeThreshold");
        assert_eq!(labels::<VolumeThreshold>(), ["5%", "10%", "20%"]);
        assert_eq!(BatteryThreshold::KEY, "AlertBatteryThreshold");
        assert_eq!(labels::<BatteryThreshold>(), ["15%", "20%", "30%"]);
        assert_eq!(
            Condition::ALL.map(switch_key),
            [
                "AlertCpuLoad",
                "AlertMemoryPressure",
                "AlertGpuLoad",
                "AlertVolumeSpace",
                "AlertHeat",
                "AlertBatteryCharge",
            ]
        );
        assert_eq!([true, false].map(switch_label), ["On", "Off"]);
        assert_eq!(
            Divider::ALL.map(|divider| divider_key(divider).to_string()),
            [
                "DividerBelowTopRow",
                "DividerCpuGpu",
                "DividerGpuEnergy",
                "DividerMemoryNetwork",
                "DividerNetworkDisk",
                "DividerProcessTable",
                "DividerProcessDetails",
            ]
        );
    }

    #[test]
    fn an_alert_is_off_only_if_the_user_turned_it_off() {
        assert!(is_switched_on(None));
        assert!(is_switched_on(Some("Unknown")));
        for is_on in [true, false] {
            assert_eq!(is_switched_on(Some(switch_label(is_on))), is_on);
        }
    }

    #[test]
    fn the_settings_of_the_alerts_survive_a_restart() {
        let changed = AlertSettings {
            switches: [false; Condition::ALL.len()],
            cpu: CpuThreshold::High,
            gpu: GpuThreshold::Low,
            busy_time: BusyTime::OneMinute,
            volume: VolumeThreshold::TwentyPercent,
            battery: BatteryThreshold::ThirtyPercent,
        };
        let one_off = Condition::ALL.map(|condition| {
            let mut alerts = AlertSettings::default();
            alerts.switch(condition, false);
            alerts
        });
        for alerts in one_off
            .into_iter()
            .chain([changed, AlertSettings::default()])
        {
            let mut texts = HashMap::new();
            alerts.save(|key, text| {
                texts.insert(key.to_owned(), text.to_owned());
            });
            assert_eq!(AlertSettings::load(|key| texts.get(key).cloned()), alerts);
        }
    }

    /// Returns the label of each choice with the value that the app uses.
    fn values<T: Choice, V>(value: impl Fn(T) -> V) -> Vec<(&'static str, V)> {
        let choices = T::ALL.iter();
        choices
            .map(|&choice| (choice.label(), value(choice)))
            .collect()
    }

    #[test]
    fn the_labels_show_the_values() {
        assert_eq!(
            values(UpdateInterval::duration),
            [
                ("0.5 s", Duration::from_millis(500)),
                ("1 s", Duration::from_secs(1)),
                ("2 s", Duration::from_secs(2)),
                ("5 s", Duration::from_secs(5)),
            ]
        );
        assert_eq!(
            values(ChartMotion::frame_interval),
            [
                ("Off", None),
                ("30 fps", Some(Duration::from_secs(1) / 30)),
                ("60 fps", Some(Duration::from_secs(1) / 60)),
            ]
        );
        assert_eq!(
            values(CpuThreshold::share),
            [("70%", 0.70), ("85%", 0.85), ("95%", 0.95)]
        );
        assert_eq!(
            values(GpuThreshold::share),
            [("70%", 0.70), ("85%", 0.85), ("95%", 0.95)]
        );
        assert_eq!(
            values(BusyTime::duration),
            [
                ("5 s", Duration::from_secs(5)),
                ("15 s", Duration::from_secs(15)),
                ("30 s", Duration::from_secs(30)),
                ("1 min", Duration::from_secs(60)),
            ]
        );
        // The label shows the available share.
        assert_eq!(
            values(VolumeThreshold::used_share),
            [("5%", 0.95), ("10%", 0.90), ("20%", 0.80)]
        );
        assert_eq!(
            values(BatteryThreshold::charge),
            [("15%", 0.15), ("20%", 0.20), ("30%", 0.30)]
        );
    }

    /// Earlier versions had the same limits without a setting.
    #[test]
    fn the_default_limits_stay_the_same() {
        let alerts = AlertSettings::default();
        assert!(
            Condition::ALL
                .iter()
                .all(|&condition| alerts.is_on(condition))
        );
        assert_eq!(alerts.cpu.share(), 0.85);
        assert_eq!(alerts.gpu.share(), 0.95);
        assert_eq!(alerts.busy_time.duration(), Duration::from_secs(15));
        assert_eq!(alerts.volume.used_share(), 0.90);
        assert_eq!(alerts.battery.charge(), 0.20);
    }
}
