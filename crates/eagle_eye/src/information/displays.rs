//! The connected displays.

use objc2::MainThreadMarker;
use objc2_app_kit::NSScreen;
use objc2_core_foundation::{CFArray, CFRetained, CGSize};
use objc2_core_graphics::{
    CGDirectDisplayID, CGDisplayBounds, CGDisplayCopyAllDisplayModes, CGDisplayCopyDisplayMode,
    CGDisplayIsBuiltin, CGDisplayMode, CGDisplayScreenSize,
};
use objc2_foundation::{NSNumber, NSString};

/// `kDisplayModeNativeFlag` from `IOKit/graphics/IOGraphicsTypes.h`: the mode
/// uses every pixel of the panel.
const NATIVE_MODE: u32 = 0x0200_0000;

const MILLIMETERS_PER_INCH: f64 = 25.4;
/// The density that CoreGraphics assumes for a display that does not report its
/// size.
const ASSUMED_POINTS_PER_INCH: f64 = 72.0;
/// The largest difference between two densities that count as equal.
const DENSITY_TOLERANCE: f64 = 0.5;

/// A connected display.
#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    /// The name that System Settings shows. The user can choose the name of
    /// some displays.
    pub name: String,
    pub is_built_in: bool,
    /// The width and the height of the desktop, in points.
    pub resolution: Option<(usize, usize)>,
    /// In hertz.
    pub refresh_rate: Option<f64>,
    /// The width and the height of the panel, in pixels.
    pub native_resolution: Option<(usize, usize)>,
    /// The diagonal in inches.
    pub diagonal: Option<f64>,
}

/// Returns the connected displays. The list is empty outside the main thread,
/// because AppKit names the displays only there.
pub fn read() -> Vec<Display> {
    let Some(main_thread) = MainThreadMarker::new() else {
        return Vec::new();
    };
    NSScreen::screens(main_thread)
        .iter()
        .filter_map(|screen| display(&screen))
        .collect()
}

fn display(screen: &NSScreen) -> Option<Display> {
    let id = screen
        .deviceDescription()
        .objectForKey(&NSString::from_str("NSScreenNumber"))?
        .downcast::<NSNumber>()
        .ok()?
        .unsignedIntValue();
    let mode = CGDisplayCopyDisplayMode(id);
    let mode = mode.as_deref();
    Some(Display {
        name: screen.localizedName().to_string(),
        is_built_in: CGDisplayIsBuiltin(id),
        resolution: mode.map(|_| (CGDisplayMode::width(mode), CGDisplayMode::height(mode))),
        // The rate is 0 if the display does not report it.
        refresh_rate: Some(CGDisplayMode::refresh_rate(mode)).filter(|&rate| rate > 0.0),
        native_resolution: native_resolution(id),
        diagonal: diagonal(CGDisplayScreenSize(id), CGDisplayBounds(id).size),
    })
}

fn native_resolution(id: CGDirectDisplayID) -> Option<(usize, usize)> {
    // SAFETY: The call passes no options, so their types do not matter.
    let modes = unsafe { CGDisplayCopyAllDisplayModes(id, None) }?;
    // SAFETY: CoreGraphics documents that the array contains display modes.
    let modes: CFRetained<CFArray<CGDisplayMode>> = unsafe { CFRetained::cast_unchecked(modes) };
    modes
        .iter()
        .filter(|mode| CGDisplayMode::io_flags(Some(mode)) & NATIVE_MODE != 0)
        .map(|mode| {
            let mode = Some(&*mode);
            (
                CGDisplayMode::pixel_width(mode),
                CGDisplayMode::pixel_height(mode),
            )
        })
        .max()
}

/// Returns the diagonal in inches of a display with the given size in
/// millimeters.
///
/// For a display that does not report its size, CoreGraphics calculates a size
/// from the resolution in points. Such a size is not a measurement.
fn diagonal(millimeters: CGSize, points: CGSize) -> Option<f64> {
    let inches = millimeters.width.hypot(millimeters.height) / MILLIMETERS_PER_INCH;
    if inches <= 0.0 {
        return None;
    }
    let points_per_inch = points.width.hypot(points.height) / inches;
    ((points_per_inch - ASSUMED_POINTS_PER_INCH).abs() > DENSITY_TOLERANCE).then_some(inches)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_diagonal_needs_a_measured_size() {
        let points = CGSize::new(2_560.0, 1_440.0);
        let inches = diagonal(CGSize::new(597.0, 336.0), points).unwrap();
        assert_eq!(format!("{inches:.1}"), "27.0");
        assert_eq!(diagonal(CGSize::ZERO, points), None);
        // CoreGraphics assumes 2.835 points for each millimeter.
        let assumed = CGSize::new(points.width / 2.835, points.height / 2.835);
        assert_eq!(diagonal(assumed, points), None);
    }
}
