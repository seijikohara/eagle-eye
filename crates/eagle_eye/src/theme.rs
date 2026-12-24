//! Colors and type styles.
//!
//! The palette follows the way an eagle sees. The center of the view has color
//! and detail. The periphery is neutral and shows color only for a warning.

use gpui::{App, FontFeatures, Global, Hsla, WindowAppearance, rgb};

use crate::{alerts::Severity, history::Series, resource::Resource};

/// The typeface for large readings. macOS includes it.
pub const NUMERAL_FONT: &str = "DIN Alternate";

/// The colors of one appearance.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// The background of the sidebar.
    pub periphery: Hsla,
    /// The background of the focused resource and the process table.
    pub stage: Hsla,
    /// The background of controls and selected items.
    pub raised: Hsla,
    /// The background of tooltips and lists that cover other content.
    pub floating: Hsla,
    /// The background of an item below the pointer.
    pub hover: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    /// The color of axis labels and unavailable values.
    pub text_faint: Hsla,
    /// The color of sparklines outside the focus.
    pub neutral: Hsla,
    pub grid: Hsla,
    pub focus_ring: Hsla,
    pub warning: Hsla,
    pub critical: Hsla,
    pub shadow: Hsla,
    hues: Hues,
}

/// Chart colors.
///
/// Neighbors in each chart stay distinct for readers with a color vision
/// deficiency. The difference is at least 8 in OKLab, scaled by 100.
#[derive(Clone, Debug, PartialEq)]
struct Hues {
    blue: Hsla,
    violet: Hsla,
    magenta: Hsla,
    teal: Hsla,
    green: Hsla,
    lime: Hsla,
}

impl Global for Theme {}

impl Theme {
    /// Returns the theme that matches the appearance of macOS.
    pub fn for_appearance(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
        }
    }

    pub fn dark() -> Self {
        Self {
            periphery: color(0x14191E),
            stage: color(0x1C2329),
            raised: color(0x2A343D),
            floating: color(0x2A343D),
            hover: color(0x232C34),
            border: color(0x2E3942),
            text: color(0xE8EDF1),
            text_muted: color(0x9FACB7),
            text_faint: color(0x7F8C98),
            neutral: color(0x72808C),
            grid: color(0x2A343C),
            focus_ring: color(0x6DB3F5),
            warning: color(0xF0A93B),
            critical: color(0xF26B62),
            shadow: gpui::black().opacity(0.45),
            hues: Hues {
                blue: color(0x3E96EA),
                violet: color(0x9385EC),
                magenta: color(0xD0568A),
                teal: color(0x1FA68D),
                green: color(0x5FA83E),
                lime: color(0x8CA02A),
            },
        }
    }

    pub fn light() -> Self {
        Self {
            periphery: color(0xEBEFF2),
            stage: color(0xFFFFFF),
            raised: color(0xE3E9ED),
            floating: color(0xFFFFFF),
            hover: color(0xF1F4F6),
            border: color(0xD9E0E5),
            text: color(0x17212A),
            text_muted: color(0x51606C),
            text_faint: color(0x667480),
            neutral: color(0x8A98A4),
            grid: color(0xE8EDF0),
            focus_ring: color(0x1F6FC4),
            warning: color(0xA85B00),
            critical: color(0xC72E2E),
            shadow: color(0x17212A).opacity(0.18),
            hues: Hues {
                blue: color(0x2A7FDB),
                violet: color(0x6F5BDC),
                magenta: color(0xD0437E),
                teal: color(0x0E9C85),
                green: color(0x4C9A2A),
                lime: color(0x7C9012),
            },
        }
    }

    /// Returns the color that identifies `resource` while it is in focus.
    pub fn resource(&self, resource: Resource) -> Hsla {
        match resource {
            Resource::Cpu => self.hues.blue,
            Resource::Memory => self.hues.violet,
            Resource::Gpu => self.hues.magenta,
            Resource::Network => self.hues.teal,
            Resource::Disk => self.hues.green,
            Resource::Energy => self.hues.lime,
        }
    }

    /// Returns the color of a chart part.
    pub fn series(&self, series: Series) -> Hsla {
        match series {
            Series::CpuUser | Series::PowerCpu | Series::DiskWrite => self.hues.blue,
            Series::MemoryApp | Series::NetworkSend => self.hues.violet,
            Series::CpuSystem
            | Series::MemoryWired
            | Series::Gpu
            | Series::GpuRenderer
            | Series::GpuTiler
            | Series::PowerGpu => self.hues.magenta,
            Series::NetworkReceive => self.hues.teal,
            Series::DiskRead => self.hues.green,
            Series::MemoryCompressed | Series::PowerNeuralEngine | Series::ChipTemperature => {
                self.hues.lime
            }
        }
    }

    pub fn severity(&self, severity: Severity) -> Hsla {
        match severity {
            Severity::Warning => self.warning,
            Severity::Critical => self.critical,
        }
    }
}

/// Access to the current theme.
pub trait ActiveTheme {
    fn theme(&self) -> &Theme;
}

impl ActiveTheme for App {
    fn theme(&self) -> &Theme {
        self.global::<Theme>()
    }
}

/// Gives every digit the same width, so changing values do not shift.
pub fn tabular_digits() -> FontFeatures {
    FontFeatures(std::sync::Arc::new(vec![("tnum".to_owned(), 1)]))
}

fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}
