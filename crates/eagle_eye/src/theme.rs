//! Colors and type styles.
//!
//! Each resource has its own hue, so its panel is easy to find. The parts of a
//! chart are shades of that hue. The power chart is an exception: its parts are
//! other components, so they use the hues of those components. The color of the
//! energy itself is therefore almost neutral. It appears in the battery bar and
//! in the power charts of the processes.

use gpui::{App, Context, FontFeatures, Global, Hsla, Subscription, Window, WindowAppearance, rgb};

use crate::{alerts::Severity, history::Series, resource::Resource};

/// The typeface for large readings. macOS includes it.
pub const NUMERAL_FONT: &str = "DIN Alternate";

/// The colors of one appearance.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// The background of the title bar.
    pub title_bar: Hsla,
    /// The background of the panels.
    pub panel: Hsla,
    /// The background of controls. The color is translucent, because controls
    /// appear on several surfaces.
    pub control: Hsla,
    /// The background of selected items and labels.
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
/// deficiency. The difference is at least 8 in OKLab, scaled by 100. The first
/// shade identifies the resource.
#[derive(Clone, Debug, PartialEq)]
struct Hues {
    cpu: [Hsla; 2],
    memory: [Hsla; 3],
    gpu: Hsla,
    network: [Hsla; 2],
    disk: [Hsla; 2],
    /// The process table shows the power beside the disk use, so this color also
    /// keeps the distance to the disk hue.
    energy: Hsla,
    neural_engine: Hsla,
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
            title_bar: color(0x14191E),
            panel: color(0x1C2329),
            control: color(0xE8EDF1).opacity(0.1),
            raised: color(0x2A343D),
            floating: color(0x2A343D),
            hover: color(0x232C34),
            border: color(0x2E3942),
            text: color(0xE8EDF1),
            text_muted: color(0x9FACB7),
            text_faint: color(0x7F8C98),
            grid: color(0x2A343C),
            focus_ring: color(0x6DB3F5),
            warning: color(0xF0A93B),
            critical: color(0xF26B62),
            shadow: gpui::black().opacity(0.45),
            hues: Hues {
                cpu: [color(0x3E96EA), color(0xA9D3FB)],
                memory: [color(0x7A69E3), color(0xAEA3F4), color(0xDCD7FC)],
                gpu: color(0xD0568A),
                network: [color(0x1FA68D), color(0x93E2D2)],
                disk: [color(0x8CA02A), color(0xDCE79A)],
                energy: color(0x94AEC8),
                neural_engine: color(0x5FA83E),
            },
        }
    }

    pub fn light() -> Self {
        Self {
            title_bar: color(0xEBEFF2),
            panel: color(0xFFFFFF),
            control: color(0x17212A).opacity(0.1),
            raised: color(0xE3E9ED),
            floating: color(0xFFFFFF),
            hover: color(0xF1F4F6),
            border: color(0xD9E0E5),
            text: color(0x17212A),
            text_muted: color(0x51606C),
            text_faint: color(0x667480),
            grid: color(0xE8EDF0),
            focus_ring: color(0x1F6FC4),
            warning: color(0xA85B00),
            critical: color(0xC72E2E),
            shadow: color(0x17212A).opacity(0.18),
            hues: Hues {
                cpu: [color(0x3B8CE4), color(0x174A89)],
                memory: [color(0x8F7EE8), color(0x5E49CC), color(0x33227F)],
                gpu: color(0xD0437E),
                network: [color(0x0E9C85), color(0x07564A)],
                disk: [color(0x7C9012), color(0x3D4806)],
                energy: color(0x5F7488),
                neural_engine: color(0x4C9A2A),
            },
        }
    }

    /// Returns the color that identifies `resource`.
    pub fn resource(&self, resource: Resource) -> Hsla {
        match resource {
            Resource::Cpu => self.hues.cpu[0],
            Resource::Memory => self.hues.memory[0],
            Resource::Gpu => self.hues.gpu,
            Resource::Network => self.hues.network[0],
            Resource::Disk => self.hues.disk[0],
            Resource::Energy => self.hues.energy,
        }
    }

    /// Returns the color of a chart part.
    pub fn series(&self, series: Series) -> Hsla {
        match series {
            Series::CpuUser | Series::PowerCpu => self.hues.cpu[0],
            Series::CpuSystem => self.hues.cpu[1],
            Series::MemoryApp => self.hues.memory[0],
            Series::MemoryWired => self.hues.memory[1],
            Series::MemoryCompressed => self.hues.memory[2],
            Series::Gpu | Series::PowerGpu => self.hues.gpu,
            Series::NetworkReceive => self.hues.network[0],
            Series::NetworkSend => self.hues.network[1],
            Series::DiskRead => self.hues.disk[0],
            Series::DiskWrite => self.hues.disk[1],
            Series::PowerNeuralEngine => self.hues.neural_engine,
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

/// Keeps the theme in step with the appearance of macOS. The root view of every
/// window needs a subscription, because macOS reports the change to each window.
pub fn follow_appearance<T: 'static>(window: &mut Window, cx: &mut Context<T>) -> Subscription {
    cx.observe_window_appearance(window, |_, window, cx| {
        let theme = Theme::for_appearance(window.appearance());
        if *cx.theme() != theme {
            cx.set_global(theme);
            // Every window uses the theme, and cached views do not observe it.
            cx.refresh_windows();
        }
    })
}

/// Gives every digit the same width, so changing values do not shift.
pub fn tabular_digits() -> FontFeatures {
    FontFeatures(std::sync::Arc::new(vec![("tnum".to_owned(), 1)]))
}

fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

#[cfg(test)]
mod tests {
    use gpui::Rgba;

    use super::*;

    /// The contrast that WCAG 2 requires for small text.
    const MIN_TEXT_CONTRAST: f32 = 4.5;

    fn luminance(color: Hsla) -> f32 {
        let Rgba { r, g, b, .. } = color.into();
        let [r, g, b] = [r, g, b].map(|channel| {
            if channel <= 0.040_45 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn quiet_texts_are_readable() {
        for theme in [Theme::dark(), Theme::light()] {
            for (text, background) in [
                (theme.text_faint, theme.panel),
                (theme.text_muted, theme.panel),
                (theme.text_muted, theme.hover),
                // Selected rows and text fields
                (theme.text_muted, theme.raised),
            ] {
                let contrast = contrast(text, background);
                assert!(
                    contrast >= MIN_TEXT_CONTRAST,
                    "{text} on {background}: {contrast}"
                );
            }
        }
    }
}
