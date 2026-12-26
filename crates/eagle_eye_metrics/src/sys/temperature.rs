//! Chip temperature from the HID event system.
//!
//! Apple silicon publishes its die sensors as HID services. The client
//! functions are undocumented, so a missing symbol disables the reading.

use std::{ffi::c_void, ptr};

use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType};

use super::{dynamic_library::DynamicLibrary, owned};

const LIBRARY: &std::ffi::CStr = c"/System/Library/Frameworks/IOKit.framework/IOKit";

/// `kHIDPage_AppleVendor`.
const APPLE_VENDOR_PAGE: i32 = 0xff00;
/// `kHIDUsage_AppleVendor_TemperatureSensor`.
const TEMPERATURE_SENSOR_USAGE: i32 = 0x0005;
/// `kIOHIDEventTypeTemperature`.
const TEMPERATURE_EVENT: i64 = 15;
/// `IOHIDEventFieldBase(kIOHIDEventTypeTemperature)`.
const TEMPERATURE_LEVEL_FIELD: i32 = (TEMPERATURE_EVENT as i32) << 16;

/// The name that Apple silicon gives to sensors on the CPU and GPU die.
const DIE_SENSOR_MARKER: &str = "tdie";

/// The number of sensors to read per sample.
///
/// One read takes almost a millisecond, and a chip has dozens of sensors. Die
/// temperature changes slowly, so each sample refreshes only a few of them.
const SENSORS_PER_SAMPLE: usize = 4;

/// Readings outside this range come from sensors that are powered down.
const PLAUSIBLE_CELSIUS: std::ops::Range<f64> = 1.0..150.0;

type CreateClient = unsafe extern "C" fn(*const c_void) -> *mut CFType;
type SetMatching = unsafe extern "C" fn(client: &CFType, matching: &CFDictionary) -> i32;
type CopyServices = unsafe extern "C" fn(client: &CFType) -> *mut CFArray<CFType>;
type CopyProperty = unsafe extern "C" fn(service: &CFType, key: &CFString) -> *mut CFType;
type CopyEvent = unsafe extern "C" fn(service: &CFType, kind: i64, i32, i64) -> *mut CFType;
type FloatValue = unsafe extern "C" fn(event: &CFType, field: i32) -> f64;

pub(crate) struct TemperatureSensors {
    copy_event: CopyEvent,
    float_value: FloatValue,
    die_sensors: Vec<Sensor>,
    next: usize,
    /// The services are valid only while their client exists.
    _client: CFRetained<CFType>,
}

struct Sensor {
    service: CFRetained<CFType>,
    celsius: Option<f32>,
}

// SAFETY: The struct owns its Core Foundation objects exclusively and never
// hands out references. Core Foundation reference counts are atomic. Apple does
// not document the rules for threads. The code assumes that the client accepts
// calls from any thread, one at a time, because it receives no run loop.
unsafe impl Send for TemperatureSensors {}

impl TemperatureSensors {
    pub(crate) fn new() -> Option<Self> {
        let library = DynamicLibrary::open(LIBRARY)?;
        // SAFETY: Each type matches the signature in Apple's open source
        // IOHIDFamily project.
        let (create_client, set_matching, copy_services, copy_property, copy_event, float_value) = unsafe {
            (
                library.function::<CreateClient>(c"IOHIDEventSystemClientCreate")?,
                library.function::<SetMatching>(c"IOHIDEventSystemClientSetMatching")?,
                library.function::<CopyServices>(c"IOHIDEventSystemClientCopyServices")?,
                library.function::<CopyProperty>(c"IOHIDServiceClientCopyProperty")?,
                library.function::<CopyEvent>(c"IOHIDServiceClientCopyEvent")?,
                library.function::<FloatValue>(c"IOHIDEventGetFloatValue")?,
            )
        };

        let matching = CFDictionary::<CFString, CFNumber>::from_slices(
            &[
                &*CFString::from_static_str("PrimaryUsagePage"),
                &*CFString::from_static_str("PrimaryUsage"),
            ],
            &[
                &*CFNumber::new_i32(APPLE_VENDOR_PAGE),
                &*CFNumber::new_i32(TEMPERATURE_SENSOR_USAGE),
            ],
        );
        let product_key = CFString::from_static_str("Product");

        // SAFETY: A missing allocator selects the default allocator. The
        // function returns an owned reference or null.
        let client = unsafe { owned(create_client(ptr::null())) }?;
        // SAFETY: Both arguments outlive the call.
        unsafe { set_matching(&client, matching.as_opaque()) };
        // SAFETY: The client outlives the call. The function returns an owned
        // reference or null.
        let services = unsafe { owned(copy_services(&client)) }?;
        let is_die_sensor = |service: &CFType| {
            // SAFETY: Both arguments outlive the call. The function returns an
            // owned reference or null.
            unsafe { owned(copy_property(service, &product_key)) }
                .and_then(|name| name.downcast::<CFString>().ok())
                .is_some_and(|name| name.to_string().contains(DIE_SENSOR_MARKER))
        };
        let die_sensors: Vec<_> = services
            .iter()
            .filter(|service| is_die_sensor(service))
            .map(|service| Sensor {
                service,
                celsius: None,
            })
            .collect();
        if die_sensors.is_empty() {
            return None;
        }
        let mut sensors = Self {
            copy_event,
            float_value,
            next: 0,
            _client: client,
            die_sensors,
        };
        sensors.refresh(sensors.die_sensors.len());
        Some(sensors)
    }

    /// Returns the hottest die sensor reading in degrees Celsius.
    ///
    /// Each call refreshes some of the sensors in turn.
    pub(crate) fn hottest(&mut self) -> Option<f32> {
        self.refresh(SENSORS_PER_SAMPLE.min(self.die_sensors.len()));
        self.die_sensors
            .iter()
            .filter_map(|sensor| sensor.celsius)
            .max_by(f32::total_cmp)
    }

    fn refresh(&mut self, count: usize) {
        for _ in 0..count {
            let sensor = &mut self.die_sensors[self.next];
            // SAFETY: The service stays alive in `sensor`, and the event
            // reference is released on drop.
            sensor.celsius = unsafe {
                owned((self.copy_event)(&sensor.service, TEMPERATURE_EVENT, 0, 0))
                    .map(|event| (self.float_value)(&event, TEMPERATURE_LEVEL_FIELD))
            }
            .filter(|celsius| PLAUSIBLE_CELSIUS.contains(celsius))
            .map(|celsius| celsius as f32);
            self.next = (self.next + 1) % self.die_sensors.len();
        }
    }
}
