//! Chip energy counters from `libIOReport`.
//!
//! macOS exposes per-component energy only through this undocumented library.
//! `powermetrics` reads the same counters but requires administrator rights.
//! If the library or a symbol is missing, power readings are unavailable.

use std::{ffi::c_void, ptr, time::Instant};

use objc2_core_foundation::{
    CFArray, CFDictionary, CFMutableArray, CFMutableDictionary, CFRetained, CFString, CFType,
};

use super::{dynamic_library::DynamicLibrary, owned};

const LIBRARY: &std::ffi::CStr = c"/usr/lib/libIOReport.dylib";
const ENERGY_GROUP: &str = "Energy Model";
const CHANNELS_KEY: &str = "IOReportChannels";

type CopyChannels = unsafe extern "C" fn(
    group: &CFString,
    subgroup: *const CFString,
    u64,
    u64,
    u64,
) -> *mut CFMutableDictionary;
type CreateSubscription = unsafe extern "C" fn(
    *const c_void,
    channels: &CFMutableDictionary,
    subscribed: *mut *mut CFMutableDictionary,
    u64,
    *const c_void,
) -> *mut CFType;
type CreateSamples = unsafe extern "C" fn(
    subscription: &CFType,
    channels: &CFMutableDictionary,
    *const c_void,
) -> *mut CFDictionary;
type CreateSamplesDelta = unsafe extern "C" fn(
    before: &CFDictionary,
    after: &CFDictionary,
    *const c_void,
) -> *mut CFDictionary;
type ChannelText = unsafe extern "C" fn(channel: &CFDictionary) -> *const CFString;
type ChannelInteger = unsafe extern "C" fn(channel: &CFDictionary, *mut c_void) -> i64;

#[derive(Clone, Copy)]
struct Functions {
    copy_channels: CopyChannels,
    create_subscription: CreateSubscription,
    create_samples: CreateSamples,
    create_samples_delta: CreateSamplesDelta,
    channel_name: ChannelText,
    channel_unit: ChannelText,
    channel_value: ChannelInteger,
}

impl Functions {
    fn load() -> Option<Self> {
        let library = DynamicLibrary::open(LIBRARY)?;
        // SAFETY: Apple publishes no header for this library. The field types
        // follow the signatures that open source monitors such as macmon use.
        unsafe {
            Some(Self {
                copy_channels: library.function(c"IOReportCopyChannelsInGroup")?,
                create_subscription: library.function(c"IOReportCreateSubscription")?,
                create_samples: library.function(c"IOReportCreateSamples")?,
                create_samples_delta: library.function(c"IOReportCreateSamplesDelta")?,
                channel_name: library.function(c"IOReportChannelGetChannelName")?,
                channel_unit: library.function(c"IOReportChannelGetUnitLabel")?,
                channel_value: library.function(c"IOReportSimpleGetIntegerValue")?,
            })
        }
    }
}

impl Functions {
    /// Keeps only the channels that [`Component`] maps.
    ///
    /// The group contains a channel for every core and every bus. Leaving them
    /// out makes each sample several times cheaper.
    fn component_totals(
        &self,
        available: &CFMutableDictionary,
    ) -> Option<CFRetained<CFMutableDictionary>> {
        let totals = CFMutableArray::<CFDictionary>::empty();
        for channel in channels(available)?.iter() {
            // SAFETY: `channel` comes from the library's own channel list.
            let name = unsafe { text((self.channel_name)(&channel)) };
            if Component::from_channel(&name).is_some() {
                totals.append(&channel);
            }
        }
        // SAFETY: A missing allocator selects the default allocator.
        let requested = unsafe { CFMutableDictionary::new_copy(None, 0, Some(available)) }?;
        // SAFETY: Channel dictionaries use string keys and `CFType` values.
        unsafe { requested.cast_unchecked::<CFString, CFType>() }
            .set(&CFString::from_static_str(CHANNELS_KEY), &totals);
        Some(requested)
    }
}

/// Returns the channel list of a report or of a channel selection.
fn channels(report: &CFDictionary) -> Option<CFRetained<CFArray<CFDictionary>>> {
    // SAFETY: Report dictionaries use string keys and `CFType` values.
    let channels = unsafe { report.cast_unchecked::<CFString, CFType>() }
        .get(&CFString::from_static_str(CHANNELS_KEY))?
        .downcast::<CFArray>()
        .ok()?;
    // SAFETY: Each channel is a dictionary.
    Some(unsafe { CFRetained::cast_unchecked(channels) })
}

/// Average power per chip component, in watts, since the previous reading.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ChipPower {
    pub(crate) cpu: f32,
    pub(crate) gpu: f32,
    pub(crate) neural_engine: f32,
    pub(crate) memory: f32,
}

impl ChipPower {
    /// Adds the energy that a channel counted during `seconds`. Ignores channels
    /// with an unknown name or unit.
    fn add(&mut self, name: &str, unit: &str, value: i64, seconds: f64) {
        let Some(joules_per_unit) = joules_per_unit(unit.trim()) else {
            return;
        };
        let watts = (value as f64 * joules_per_unit / seconds) as f32;
        match Component::from_channel(name) {
            Some(Component::Cpu) => self.cpu += watts,
            Some(Component::Gpu) => self.gpu += watts,
            Some(Component::NeuralEngine) => self.neural_engine += watts,
            Some(Component::Memory) => self.memory += watts,
            None => {}
        }
    }
}

pub(crate) struct EnergyReport {
    functions: Functions,
    subscription: CFRetained<CFType>,
    channels: CFRetained<CFMutableDictionary>,
    previous: Option<(CFRetained<CFDictionary>, Instant)>,
}

// SAFETY: The report owns its Core Foundation objects exclusively and never
// hands out references. Core Foundation reference counts are atomic. Apple does
// not document the rules for threads. The code assumes that the library accepts
// calls from any thread, one at a time, because it receives no run loop.
unsafe impl Send for EnergyReport {}

impl EnergyReport {
    pub(crate) fn new() -> Option<Self> {
        let functions = Functions::load()?;
        let group = CFString::from_static_str(ENERGY_GROUP);
        // SAFETY: The library accepts a null subgroup. "Copy" and "Create"
        // functions return an owned reference or null.
        unsafe {
            let available = owned((functions.copy_channels)(&group, ptr::null(), 0, 0, 0))?;
            let requested = functions.component_totals(&available)?;
            let mut subscribed = ptr::null_mut();
            let subscription = owned((functions.create_subscription)(
                ptr::null(),
                &requested,
                &raw mut subscribed,
                0,
                ptr::null(),
            ))?;
            Some(Self {
                functions,
                subscription,
                channels: owned(subscribed)?,
                previous: None,
            })
        }
    }

    /// Returns average power since the previous call, or `None` on the first
    /// call.
    pub(crate) fn sample(&mut self) -> Option<ChipPower> {
        // SAFETY: The subscription and its channels stay alive in `self`.
        let current = unsafe {
            owned((self.functions.create_samples)(
                &self.subscription,
                &self.channels,
                ptr::null(),
            ))?
        };
        let now = Instant::now();
        let (previous, previous_at) = self.previous.replace((current.clone(), now))?;
        let seconds = now.duration_since(previous_at).as_secs_f64();
        if seconds <= 0.0 {
            return None;
        }

        // SAFETY: Both samples come from the same subscription.
        let delta = unsafe {
            owned((self.functions.create_samples_delta)(
                &previous,
                &current,
                ptr::null(),
            ))?
        };
        self.power(&delta, seconds)
    }

    fn power(&self, delta: &CFDictionary, seconds: f64) -> Option<ChipPower> {
        let mut power = ChipPower::default();
        for channel in channels(delta)?.iter() {
            // SAFETY: `channel` comes from the library's own report.
            let (name, unit, value) = unsafe {
                (
                    text((self.functions.channel_name)(&channel)),
                    text((self.functions.channel_unit)(&channel)),
                    (self.functions.channel_value)(&channel, ptr::null_mut()),
                )
            };
            power.add(&name, &unit, value, seconds);
        }
        Some(power)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Component {
    Cpu,
    Gpu,
    NeuralEngine,
    Memory,
}

impl Component {
    /// Maps a channel name to a component.
    ///
    /// Only the totals count. Ultra chips report one CPU total per die, such
    /// as `DIE_0_CPU Energy`. Per-core channels would count energy twice.
    fn from_channel(name: &str) -> Option<Self> {
        if name.ends_with("CPU Energy") {
            Some(Self::Cpu)
        } else if name.ends_with("GPU Energy") {
            Some(Self::Gpu)
        } else if name.starts_with("ANE") {
            Some(Self::NeuralEngine)
        } else if name.starts_with("DRAM") {
            Some(Self::Memory)
        } else {
            None
        }
    }
}

fn joules_per_unit(unit: &str) -> Option<f64> {
    match unit {
        "mJ" => Some(1e-3),
        "uJ" => Some(1e-6),
        "nJ" => Some(1e-9),
        _ => None,
    }
}

/// Copies a borrowed string. A null pointer becomes an empty string.
///
/// # Safety
///
/// `pointer` must be null or point to a live string.
unsafe fn text(pointer: *const CFString) -> String {
    // SAFETY: The caller guarantees validity.
    unsafe { pointer.as_ref() }
        .map(ToString::to_string)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_totals_and_ignores_per_core_channels() {
        assert_eq!(Component::from_channel("CPU Energy"), Some(Component::Cpu));
        assert_eq!(
            Component::from_channel("DIE_0_CPU Energy"),
            Some(Component::Cpu)
        );
        assert_eq!(Component::from_channel("GPU Energy"), Some(Component::Gpu));
        assert_eq!(
            Component::from_channel("ANE0"),
            Some(Component::NeuralEngine)
        );
        assert_eq!(Component::from_channel("DRAM"), Some(Component::Memory));
        assert_eq!(Component::from_channel("PACC0_CPU3"), None);
    }

    #[test]
    fn converts_the_energy_of_each_channel_into_power() {
        let mut power = ChipPower::default();
        for (name, unit, value) in [
            ("DIE_0_CPU Energy", "mJ", 5_000),
            ("DIE_1_CPU Energy", "mJ", 1_000),
            ("GPU Energy", "nJ", 4_000_000_000),
            // The library can add spaces to a unit.
            ("ANE0", "uJ ", 500_000),
            ("DRAM", "mJ", 250),
            ("PACC0_CPU3", "mJ", 9_000),
            ("CPU Energy", "events", 9_000),
        ] {
            power.add(name, unit, value, 2.0);
        }
        let expected = ChipPower {
            cpu: 3.0,
            gpu: 2.0,
            neural_engine: 0.25,
            memory: 0.125,
        };
        assert_eq!(power, expected);
    }

    #[test]
    fn converts_energy_units() {
        assert_eq!(joules_per_unit("mJ"), Some(1e-3));
        assert_eq!(joules_per_unit("nJ"), Some(1e-9));
        assert_eq!(joules_per_unit("events"), None);
    }
}
