//! The size and the position of the window between two starts of the app.
//!
//! AppKit can also store the frame of a window. If a display other than the main
//! display shows the menu bar, AppKit does not recognize that display at the
//! next start and moves the window to the main display.

use gpui_kit::{Pixels, Size, Window, px, size};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSScreen, NSView, NSWindow};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::{settings, ui::layout::TITLE_BAR_HEIGHT};

/// The size of a new window. At this size, most panels show every reading.
pub const PREFERRED_SIZE: Size<Pixels> = size(px(1_440.), px(900.));
pub const MIN_SIZE: Size<Pixels> = size(px(960.), px(640.));
/// The share of a small display that a new window takes.
const MAX_DISPLAY_SHARE: f32 = 0.92;
/// The name of the frame in the user defaults.
const FRAME_KEY: &str = "WindowFrame";

/// Returns the size of the new main window on a display with the given size.
pub fn default_size(display: Size<Pixels>) -> Size<Pixels> {
    fit(PREFERRED_SIZE, display)
}

/// Reduces the preferred size of a new window to fit a small display.
pub fn fit(preferred: Size<Pixels>, display: Size<Pixels>) -> Size<Pixels> {
    preferred.min(&display.map(|length| length * MAX_DISPLAY_SHARE))
}

/// The AppKit window behind a GPUI window.
///
/// [`Self::restore`], [`Self::show`], and [`Self::reset`] make AppKit call GPUI
/// immediately. Use them only while GPUI does not update the app, for example
/// in a spawned task.
#[derive(Debug)]
pub struct WindowFrame {
    window: Retained<NSWindow>,
    main_thread: MainThreadMarker,
}

impl WindowFrame {
    /// Returns `None` if `window` has no AppKit window, for example in a test.
    pub fn new(window: &Window) -> Option<Self> {
        let main_thread = MainThreadMarker::new()?;
        let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
        else {
            return None;
        };
        // SAFETY: GPUI returns a pointer to the view of an open window. This
        // code runs on the main thread, which owns the view.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        Some(Self {
            window: view.window()?,
            main_thread,
        })
    }

    /// Writes the frame to the user defaults.
    pub fn save(&self) {
        let NSRect { origin, size } = self.window.frame();
        let values = [origin.x, origin.y, size.width, size.height];
        settings::write_text(FRAME_KEY, &values.map(|value| value.to_string()).join(" "));
    }

    /// Returns the window to the saved frame. The window keeps its default
    /// frame if no display shows the saved title bar.
    pub fn restore(&self) {
        let displays: Vec<NSRect> = NSScreen::screens(self.main_thread)
            .iter()
            .map(|screen| screen.visibleFrame())
            .collect();
        let saved = settings::read_text(FRAME_KEY)
            .and_then(|text| parse_frame(&text))
            .filter(|&frame| shows_title_bar(frame, &displays));
        if let Some(frame) = saved {
            self.window.setFrame_display(frame, true);
        }
    }

    /// Shows the window in front of all others.
    pub fn show(&self) {
        self.window.makeKeyAndOrderFront(None);
    }

    /// Moves the window to the center of its display with the default size.
    pub fn reset(&self) {
        if let Some(screen) = self.window.screen() {
            self.window
                .setFrame_display(default_frame(screen.visibleFrame()), true);
        }
    }
}

/// Reads the position and the size from four numbers.
fn parse_frame(text: &str) -> Option<NSRect> {
    let numbers: Vec<f64> = text
        .split(' ')
        .map(|number| {
            number
                .parse()
                .ok()
                .filter(|number: &f64| number.is_finite())
        })
        .collect::<Option<_>>()?;
    let [x, y, width, height] = numbers[..] else {
        return None;
    };
    let size = NSSize::new(
        width.max(MIN_SIZE.width.to_f64()),
        height.max(MIN_SIZE.height.to_f64()),
    );
    Some(NSRect::new(NSPoint::new(x, y), size))
}

/// Returns whether a display shows a part of the title bar that is large enough
/// to move the window.
fn shows_title_bar(frame: NSRect, displays: &[NSRect]) -> bool {
    const REACHABLE_WIDTH: f64 = 100.;
    let title_bar_height = TITLE_BAR_HEIGHT.to_f64();
    let left = frame.origin.x;
    let right = left + frame.size.width;
    let top = frame.origin.y + frame.size.height;
    displays.iter().any(|display| {
        let visible_width =
            right.min(display.origin.x + display.size.width) - left.max(display.origin.x);
        visible_width >= REACHABLE_WIDTH
            && top - title_bar_height >= display.origin.y
            && top - title_bar_height / 2. <= display.origin.y + display.size.height
    })
}

/// Returns the default frame in the visible area of a display.
fn default_frame(area: NSRect) -> NSRect {
    let default = default_size(size(
        px(area.size.width as f32),
        px(area.size.height as f32),
    ));
    let size = NSSize::new(default.width.to_f64(), default.height.to_f64());
    let origin = NSPoint::new(
        area.origin.x + (area.size.width - size.width) / 2.,
        area.origin.y + (area.size.height - size.height) / 2.,
    );
    NSRect::new(origin, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_frame_is_in_the_center_of_the_display() {
        let area = NSRect::new(NSPoint::new(-3_840., 100.), NSSize::new(3_840., 2_000.));
        let frame = default_frame(area);
        assert_eq!(frame.size, NSSize::new(1_440., 900.));
        assert_eq!(frame.origin, NSPoint::new(-2_640., 650.));
    }

    #[test]
    fn reads_a_saved_frame() {
        let frame = parse_frame("-3000 660.5 1700 1000").unwrap();
        assert_eq!(frame.origin, NSPoint::new(-3_000., 660.5));
        assert_eq!(frame.size, NSSize::new(1_700., 1_000.));
        assert_eq!(
            parse_frame("0 0 1 1").unwrap().size,
            NSSize::new(960., 640.)
        );
        for text in ["", "1 2 3", "1 2 3 4 5", "1 2 3 x", "NaN 2 3 4"] {
            assert_eq!(parse_frame(text), None, "{text}");
        }
    }

    #[test]
    fn a_window_needs_a_visible_title_bar() {
        let rect =
            |x, y, width, height| NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
        let displays = [rect(0., 0., 1_920., 1_050.), rect(1_920., 0., 1_280., 800.)];
        let is_visible = |x, y| shows_title_bar(rect(x, y, 1_000., 700.), &displays);
        assert!(is_visible(0., 0.));
        assert!(is_visible(1_500., 100.));
        assert!(is_visible(3_000., 0.));
        // The body can leave the display, but the title bar cannot.
        assert!(is_visible(0., -600.));
        assert!(!is_visible(0., -690.));
        assert!(!is_visible(0., 500.));
        assert!(!is_visible(-950., 0.));
        assert!(!is_visible(3_150., 0.));
    }

    #[test]
    fn a_small_display_limits_the_default_size() {
        let default = default_size(size(px(1_000.), px(700.)));
        assert_eq!(default, size(px(920.), px(644.)));
    }
}
