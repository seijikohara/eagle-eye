//! The value and the color of each part of a chart, drawn by one element.

use gpui::{Bounds, Hsla, IntoElement, Pixels, Window, canvas, fill, point, prelude::*, px, size};

use super::text::{Line, TextFormat};
use crate::theme::Theme;

const TEXT_SIZE: Pixels = px(11.5);
const ROW_HEIGHT: Pixels = px(15.5);
const SWATCH_SIZE: Pixels = px(7.);
/// The space between the color, the label, and the value of a part.
const GAP: Pixels = px(6.);
/// The space between two parts.
const PART_GAP: Pixels = px(10.);

/// One part of a chart with its current value.
pub struct Part {
    pub color: Hsla,
    pub label: &'static str,
    pub value: String,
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
    pub fn new(parts: impl Iterator<Item = Part>, width: Pixels, window: &Window) -> Self {
        let format = TextFormat::new(window).tabular().size(TEXT_SIZE);
        let (mut left, mut row) = (px(0.), 0);
        let entries = parts.map(|part| {
            let mut entry = Entry {
                color: part.color,
                label: format.shape(part.label, window),
                value: format.shape(part.value, window),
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

    pub fn render(self, theme: &Theme) -> impl IntoElement + use<> {
        let rows = self.0.last().map_or(0, |entry| entry.row + 1);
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
        .h(ROW_HEIGHT * rows as f32)
    }
}
