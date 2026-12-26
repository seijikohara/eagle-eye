//! The settings that the app keeps between two starts.

use std::time::Duration;

use objc2::rc::Retained;
use objc2_foundation::{NSString, NSUserDefaults};

use crate::ui::layout::{Arrangement, Divider};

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

/// The choices of the user.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Settings {
    pub interval: UpdateInterval,
    pub motion: ChartMotion,
    pub lines: LineShape,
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
            interval: read(),
            motion: read(),
            lines: read(),
        }
    }

    /// Writes the settings to the user defaults of macOS.
    pub fn save(self) {
        write(self.interval);
        write(self.motion);
        write(self.lines);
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

fn read<T: Choice>() -> T {
    T::from_label(read_text(T::KEY).as_deref())
}

fn write<T: Choice>(choice: T) {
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
}
