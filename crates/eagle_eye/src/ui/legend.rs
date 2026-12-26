//! The value and the color of each part of a chart, drawn by one element.

use gpui::{Bounds, Hsla, IntoElement, Pixels, Window, canvas, fill, point, prelude::*, px, size};

use super::text::{Line, TextFormat};
use crate::{resource::PartValue, theme::Theme};

const TEXT_SIZE: Pixels = px(11.5);
const ROW_HEIGHT: Pixels = px(15.5);
const SWATCH_SIZE: Pixels = px(7.);
/// The space between the color, the label, and the value of a part.
const GAP: Pixels = px(6.);
/// The space between two parts.
const PART_GAP: Pixels = px(10.);
/// With more rows, the legend would take more height than a small chart.
const MAX_ROWS: usize = 2;

/// One part of a chart with its current value.
pub struct Part {
    pub color: Hsla,
    pub label: &'static str,
    pub value: PartValue,
}

/// A part and its place in the legend.
struct Entry {
    color: Hsla,
    label: Line,
    value: Line,
    left: Pixels,
    row: usize,
}

impl Entry {
    fn width(&self) -> Pixels {
        SWATCH_SIZE + GAP + self.label.width() + GAP + self.value.width()
    }
}

pub struct Legend(Vec<Entry>);

impl Legend {
    /// Places the parts side by side. A part that does not fit into `width`
    /// starts a new row.
    ///
    /// If the parts need too many rows, the legend omits their common unit. The
    /// current value of the resource also shows it.
    pub fn new(parts: impl Iterator<Item = Part>, width: Pixels, window: &Window) -> Self {
        let parts: Vec<Part> = parts.collect();
        let format = TextFormat::new(window).tabular().size(TEXT_SIZE);
        let legend = Self::place(&parts, PartValue::to_string, width, &format, window);
        if legend.rows() > MAX_ROWS {
            Self::place(&parts, |value| value.text.clone(), width, &format, window)
        } else {
            legend
        }
    }

    fn place(
        parts: &[Part],
        text: fn(&PartValue) -> String,
        width: Pixels,
        format: &TextFormat,
        window: &Window,
    ) -> Self {
        let (mut left, mut row) = (px(0.), 0);
        let entries = parts.iter().map(|part| {
            let mut entry = Entry {
                color: part.color,
                label: format.shape(part.label, window),
                value: format.shape(text(&part.value), window),
                left,
                row,
            };
            if left > px(0.) && left + entry.width() > width {
                row += 1;
                (entry.left, entry.row) = (px(0.), row);
            }
            left = entry.left + entry.width() + PART_GAP;
            entry
        });
        Self(entries.collect())
    }

    fn rows(&self) -> usize {
        self.0.last().map_or(0, |entry| entry.row + 1)
    }

    pub fn height(&self) -> Pixels {
        ROW_HEIGHT * self.rows() as f32
    }

    pub fn render(self, theme: &Theme) -> impl IntoElement + use<> {
        let height = self.height();
        let width = self
            .0
            .iter()
            .map(|entry| entry.left + entry.width())
            .fold(px(0.), Pixels::max);
        let (label_color, value_color) = (theme.text_muted, theme.text);
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                for entry in self.0 {
                    let left = bounds.left() + entry.left;
                    let center = bounds.top() + ROW_HEIGHT * (entry.row as f32 + 0.5);
                    let swatch = Bounds::new(
                        point(left, center - SWATCH_SIZE / 2.),
                        size(SWATCH_SIZE, SWATCH_SIZE),
                    );
                    window.paint_quad(fill(swatch, entry.color).corner_radii(px(2.)));
                    let left = left + SWATCH_SIZE + GAP;
                    entry.label.paint(left, center, label_color, window);
                    let left = left + entry.label.width() + GAP;
                    entry.value.paint(left, center, value_color, window);
                }
            },
        )
        .flex_none()
        .w(width)
        .h(height)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Empty, TestAppContext};

    use super::*;

    #[gpui::test]
    fn a_narrow_legend_omits_the_common_unit(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| Empty);
        cx.update(|window, _| {
            let legend = |width| {
                let parts = ["CPU", "GPU", "Neural Engine"].map(|label| Part {
                    color: Hsla::default(),
                    label,
                    value: PartValue {
                        text: "6.4".to_owned(),
                        common_unit: Some("W"),
                    },
                });
                Legend::new(parts.into_iter(), width, window)
            };
            let wide = legend(px(1_000.));
            assert_eq!(wide.rows(), 1);
            let value_width = wide.0[0].value.width();
            let two_parts = wide.0[1].left + wide.0[1].width();

            let medium = legend(two_parts);
            assert_eq!(medium.rows(), 2);
            assert_eq!(medium.0[0].value.width(), value_width);

            let narrow = legend(two_parts - px(1.));
            assert_eq!(narrow.rows(), 2);
            assert!(narrow.0[0].value.width() < value_width);
        });
    }
}
