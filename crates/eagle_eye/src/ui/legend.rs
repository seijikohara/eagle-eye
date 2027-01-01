//! The value and the color of each part of a chart, drawn by one element.

use gpui_kit::{
    Bounds, Hsla, IntoElement, Pixels, SharedString, Window, canvas, component::Theme, div, fill,
    point, prelude::*, px, size,
};

use super::{
    components::drawn_text,
    text::{Line, TextFormat},
};
use crate::resource::PartValue;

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
    /// The label and the value as text.
    text: [SharedString; 2],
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

/// The parts of a chart with their colors and values.
///
/// GPUI Kit creates several elements for each part of a legend. One element for all
/// parts takes less time in every sample.
pub struct Legend(Vec<Entry>);

impl Legend {
    /// Places the parts side by side. A part that does not fit into `width`
    /// starts a new row.
    ///
    /// The test for a new row uses the width of `widest`, which is the widest
    /// usual value. Otherwise a value with one more digit would add a row, and
    /// the chart below the legend would jump.
    ///
    /// If the parts need too many rows, the legend omits their common unit. The
    /// current value of the resource also shows it.
    pub fn new(
        parts: impl Iterator<Item = Part>,
        widest: &PartValue,
        width: Pixels,
        window: &Window,
    ) -> Self {
        let parts: Vec<Part> = parts.collect();
        let format = TextFormat::new(window).tabular().size(TEXT_SIZE);
        let place = |text| Self::place(&parts, widest, text, width, &format, window);
        let legend = place(PartValue::to_string);
        if legend.rows() > MAX_ROWS {
            place(|value| value.text.clone())
        } else {
            legend
        }
    }

    fn place(
        parts: &[Part],
        widest: &PartValue,
        text: fn(&PartValue) -> String,
        width: Pixels,
        format: &TextFormat,
        window: &Window,
    ) -> Self {
        let reserved = format.shape(text(widest), window).width();
        // The end of the row with the real values and with the widest ones.
        let (mut left, mut widest_left) = (px(0.), px(0.));
        let mut row = 0;
        let entries = parts.iter().map(|part| {
            let text = [part.label.into(), text(&part.value).into()];
            let [label, value] = text.clone();
            let mut entry = Entry {
                color: part.color,
                text,
                label: format.shape(label, window),
                value: format.shape(value, window),
                left,
                row,
            };
            let widest_width = entry.width() + (reserved - entry.value.width()).max(px(0.));
            if left > px(0.) && widest_left + widest_width > width {
                row += 1;
                (entry.left, entry.row) = (px(0.), row);
                widest_left = px(0.);
            }
            left = entry.left + entry.width() + PART_GAP;
            widest_left += widest_width + PART_GAP;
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

    /// Creates an element with the name for VoiceOver above each part.
    fn render_names(&self) -> impl Iterator<Item = impl IntoElement + use<>> {
        self.0.iter().enumerate().map(|(index, entry)| {
            let [label, value] = &entry.text;
            drawn_text(("part", index), format!("{label}: {value}"))
                .absolute()
                .left(entry.left)
                .top(ROW_HEIGHT * entry.row as f32)
                .w(entry.width())
                .h(ROW_HEIGHT)
        })
    }

    pub fn render(self, theme: &Theme, window: &Window) -> impl IntoElement + use<> {
        let height = self.height();
        let width = self
            .0
            .iter()
            .map(|entry| entry.left + entry.width())
            .fold(px(0.), Pixels::max);
        let names = window
            .is_a11y_active()
            .then(|| self.render_names().collect::<Vec<_>>());
        let (label_color, value_color) = (theme.muted_foreground, theme.foreground);
        let drawing = canvas(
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
        );
        div()
            .relative()
            .flex_none()
            .w(width)
            .h(height)
            .child(drawing.size_full())
            .children(names.into_iter().flatten())
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Empty, TestAppContext};

    use super::*;

    fn power_legend(values: [&str; 3], widest: &str, width: Pixels, window: &Window) -> Legend {
        let value = |text: &str| PartValue {
            text: text.to_owned(),
            common_unit: Some("W"),
        };
        let parts = ["CPU", "GPU", "Neural Engine"]
            .into_iter()
            .zip(values)
            .map(|(label, text)| Part {
                color: Hsla::default(),
                label,
                value: value(text),
            });
        Legend::new(parts, &value(widest), width, window)
    }

    #[gpui_kit::test]
    fn a_new_digit_does_not_add_a_row(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| Empty);
        cx.update(|window, _| {
            for width in (150..400).map(|width| px(width as f32)) {
                let rows = |cpu| {
                    let legend = power_legend([cpu, "3.7", "0.5"], "88.8", width, window);
                    for entry in &legend.0 {
                        assert!(entry.left + entry.width() <= width, "{width}");
                    }
                    legend.rows()
                };
                assert_eq!(rows("9.9"), rows("10.0"), "{width}");
            }
        });
    }

    #[gpui_kit::test]
    fn a_narrow_legend_omits_the_common_unit(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| Empty);
        cx.update(|window, _| {
            let legend = |width| power_legend(["6.4"; 3], "6.4", width, window);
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
