//! Colors and type styles.
//!
//! The file `theme.json` contains the colors of the components of GPUI Kit. The
//! module adds the colors of the parts that the app draws itself.
//!
//! Each resource has its own hue, so its panel is easy to find. The parts of a
//! chart are shades of that hue. The power chart is an exception: its parts are
//! other components, so they use the hues of those components. The color of the
//! energy itself is therefore almost neutral. It appears in the battery bar and
//! in the power charts of the processes.

use std::rc::Rc;

use gpui_kit::{
    App, Context, FontFeatures, Global, Hsla, Pixels, Subscription, Window, WindowAppearance,
    component::{Theme, ThemeConfig, ThemeMode, ThemeSet, input::CursorBlink},
    px, rgb,
};

use crate::{alerts::Severity, history::Series, resource::Resource};

/// The typeface for large readings. macOS includes it.
pub const NUMERAL_FONT: &str = "DIN Alternate";

/// The text size of titles.
pub const TITLE: Pixels = px(14.);
/// The text size of lists and controls.
pub const BODY: Pixels = px(12.5);
/// The text size of secondary information.
pub const CAPTION: Pixels = px(11.);

const THEMES: &str = include_str!("../assets/theme.json");

/// The themes of the light and the dark appearance.
struct Themes {
    light: Rc<ThemeConfig>,
    dark: Rc<ThemeConfig>,
}

impl Global for Themes {}

/// Installs the colors that match the appearance of macOS.
///
/// Call the function once, after `gpui_kit::init`.
pub fn init(cx: &mut App) {
    let set: ThemeSet = serde_json::from_str(THEMES).expect("the embedded themes are valid");
    let find = |mode| {
        let theme = set.themes.iter().find(|theme| theme.mode == mode);
        Rc::new(theme.expect("the file contains both themes").clone())
    };
    cx.set_global(Themes {
        light: find(ThemeMode::Light),
        dark: find(ThemeMode::Dark),
    });
    apply(cx.window_appearance(), cx);
}

/// Changes the colors of every window to an appearance.
pub fn apply(appearance: WindowAppearance, cx: &mut App) {
    let themes = cx.global::<Themes>();
    let (light, dark) = (themes.light.clone(), themes.dark.clone());
    Theme::update(cx, |theme| {
        theme.light_theme = light;
        theme.dark_theme = dark;
        // A cursor that blinks would draw the list of processes twice per second.
        theme.cursor_blink = CursorBlink::steady();
    });
    Theme::change(appearance, None, cx);
}

/// Keeps the theme in step with the appearance of macOS. The first view of every
/// window needs a subscription, because macOS reports the change to each window.
pub fn follow_appearance<T: 'static>(window: &mut Window, cx: &mut Context<T>) -> Subscription {
    cx.observe_window_appearance(window, |_, window, cx| {
        let appearance = window.appearance();
        if Theme::global(cx).mode != ThemeMode::from(appearance) {
            apply(appearance, cx);
        }
    })
}

/// Chart colors.
///
/// Neighbors in each chart stay distinct for readers with a color vision
/// deficiency. The difference is at least 8 in OKLab, scaled by 100. The first
/// shade identifies the resource.
struct Hues {
    cpu: [u32; 2],
    memory: [u32; 3],
    gpu: u32,
    network: [u32; 2],
    disk: [u32; 2],
    /// The process table shows the power beside the disk use, so this color also
    /// keeps the distance to the disk hue.
    energy: u32,
    neural_engine: u32,
}

const DARK_HUES: Hues = Hues {
    cpu: [0x3E96EA, 0xA9D3FB],
    memory: [0x7A69E3, 0xAEA3F4, 0xDCD7FC],
    gpu: 0xD0568A,
    network: [0x1FA68D, 0x93E2D2],
    disk: [0x8CA02A, 0xDCE79A],
    energy: 0x94AEC8,
    neural_engine: 0x5FA83E,
};
const LIGHT_HUES: Hues = Hues {
    cpu: [0x3B8CE4, 0x174A89],
    memory: [0x8F7EE8, 0x5E49CC, 0x33227F],
    gpu: 0xD0437E,
    network: [0x0E9C85, 0x07564A],
    disk: [0x7C9012, 0x3D4806],
    energy: 0x5F7488,
    neural_engine: 0x4C9A2A,
};

const DARK_FAINT: u32 = 0x7F8C98;
const LIGHT_FAINT: u32 = 0x667480;

/// The colors of the parts that the app draws itself.
pub trait DrawingColors {
    /// Returns the color that identifies `resource`.
    fn resource(&self, resource: Resource) -> Hsla;

    /// Returns the color of a chart part.
    fn series(&self, series: Series) -> Hsla;

    /// Returns the color of an alert.
    fn severity(&self, severity: Severity) -> Hsla;

    /// Returns the color of axis labels and unavailable values.
    fn faint(&self) -> Hsla;
}

impl DrawingColors for Theme {
    fn resource(&self, resource: Resource) -> Hsla {
        let hues = hues(self);
        color(match resource {
            Resource::Cpu => hues.cpu[0],
            Resource::Memory => hues.memory[0],
            Resource::Gpu => hues.gpu,
            Resource::Network => hues.network[0],
            Resource::Disk => hues.disk[0],
            Resource::Energy => hues.energy,
        })
    }

    fn series(&self, series: Series) -> Hsla {
        let hues = hues(self);
        color(match series {
            Series::CpuUser | Series::PowerCpu => hues.cpu[0],
            Series::CpuSystem => hues.cpu[1],
            Series::MemoryApp => hues.memory[0],
            Series::MemoryWired => hues.memory[1],
            Series::MemoryCompressed => hues.memory[2],
            Series::Gpu | Series::PowerGpu => hues.gpu,
            Series::NetworkReceive => hues.network[0],
            Series::NetworkSend => hues.network[1],
            Series::DiskRead => hues.disk[0],
            Series::DiskWrite => hues.disk[1],
            Series::PowerNeuralEngine => hues.neural_engine,
        })
    }

    fn severity(&self, severity: Severity) -> Hsla {
        match severity {
            Severity::Warning => self.warning,
            Severity::Critical => self.danger,
        }
    }

    fn faint(&self) -> Hsla {
        color(if self.is_dark() {
            DARK_FAINT
        } else {
            LIGHT_FAINT
        })
    }
}

fn hues(theme: &Theme) -> &'static Hues {
    if theme.is_dark() {
        &DARK_HUES
    } else {
        &LIGHT_HUES
    }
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
    use gpui_kit::{Rgba, TestAppContext, component::ActiveTheme as _};

    use super::*;

    /// The contrast that WCAG 2 requires for small text.
    const TEXT: f32 = 4.5;
    /// The contrast that WCAG 2 requires for the parts of a control and for
    /// graphics.
    const MARK: f32 = 3.;
    /// The contrast that keeps a selected row visible. The details next to the list
    /// also show the selection, so the value can be low.
    const SURFACE: f32 = 1.2;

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

    #[gpui_kit::test]
    fn every_text_and_every_mark_is_readable(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
            for appearance in [WindowAppearance::Light, WindowAppearance::Dark] {
                apply(appearance, cx);
                let theme = cx.theme();
                assert_eq!(theme.mode, ThemeMode::from(appearance));
                // GPUI Kit limits the opacity of the background of a selected row.
                let selected = theme.background.blend(theme.list_active);
                let surfaces = [
                    theme.background,
                    theme.title_bar,
                    theme.popover,
                    theme.list_hover,
                    selected,
                ];
                let on_surfaces = surfaces.into_iter().flat_map(|surface| {
                    [
                        (theme.foreground, surface, TEXT),
                        (theme.muted_foreground, surface, TEXT),
                    ]
                });
                let others = [
                    (selected, theme.background, SURFACE),
                    (theme.faint(), theme.background, TEXT),
                    (theme.warning, theme.background, TEXT),
                    (theme.danger, theme.background, TEXT),
                    (theme.danger, theme.popover, TEXT),
                    (theme.primary_foreground, theme.primary, TEXT),
                    (theme.danger_foreground, theme.danger, TEXT),
                    (theme.ring, theme.background, MARK),
                    (theme.ring, theme.title_bar, MARK),
                    (theme.switch, theme.popover, MARK),
                    (theme.input, theme.background, MARK),
                    (theme.warning, theme.title_bar, MARK),
                    (theme.danger, theme.title_bar, MARK),
                ];
                for (color, surface, required) in on_surfaces.chain(others) {
                    let contrast = contrast(color, surface);
                    assert!(
                        contrast >= required,
                        "{appearance:?}: {color} on {surface} has {contrast:.2}"
                    );
                }
            }
        });
    }
}
