//! Drawing of single lines of text at places that the caller computes.
//!
//! GPUI measures and places every text element in several passes. A view that
//! changes with every sample, and that knows the places of its texts, needs
//! much less time to draw them directly.

use std::{collections::HashMap, mem, sync::Arc};

use gpui_kit::{
    Font, Hsla, LineLayout, Pixels, SharedString, TextRun, TruncateFrom, Window, point,
};

use crate::theme::tabular_digits;

const ELLIPSIS: &str = "…";

/// The font and the size of a text.
///
/// GPUI Kit has only text elements, which GPUI lays out in every frame.
#[derive(Clone)]
pub struct TextFormat {
    font: Font,
    size: Pixels,
}

impl TextFormat {
    /// Returns the format of the text elements at the current place.
    pub fn new(window: &Window) -> Self {
        let style = window.text_style();
        Self {
            font: style.font(),
            size: style.font_size.to_pixels(window.rem_size()),
        }
    }

    pub fn size(self, size: Pixels) -> Self {
        Self { size, ..self }
    }

    pub fn family(mut self, family: &'static str) -> Self {
        self.font.family = family.into();
        self
    }

    /// Gives every digit the same width, so changing values do not shift.
    pub fn tabular(mut self) -> Self {
        self.font.features = tabular_digits();
        self
    }

    /// Prepares a text for drawing.
    pub fn shape(&self, text: impl Into<SharedString>, window: &Window) -> Line {
        let text = text.into();
        let run = self.run(&text);
        Line(
            window
                .text_system()
                .layout_line(text, self.size, &[run], None),
        )
    }

    /// Prepares a text for drawing. An ellipsis replaces the part beyond
    /// `width`.
    pub fn shape_within(
        &self,
        width: Pixels,
        text: impl Into<SharedString>,
        window: &Window,
    ) -> Line {
        let text = text.into();
        let runs = [self.run(&text)];
        let text_system = window.text_system();
        let mut wrapper = text_system.line_wrapper(self.font.clone(), self.size);
        let (text, runs) = wrapper.truncate_line(text, width, ELLIPSIS, &runs, TruncateFrom::End);
        Line(text_system.layout_line(text, self.size, &runs, None))
    }

    fn run(&self, text: &str) -> TextRun {
        TextRun {
            len: text.len(),
            font: self.font.clone(),
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        }
    }
}

/// A text that is ready for drawing.
#[derive(Clone)]
pub struct Line(Arc<LineLayout>);

impl Line {
    pub fn width(&self) -> Pixels {
        self.0.width
    }

    /// Returns the distance between the center of the line and its baseline.
    pub fn baseline(&self) -> Pixels {
        (self.0.ascent - self.0.descent) / 2.
    }

    /// Draws the text. `center` is the vertical center of the line.
    pub fn paint(&self, left: Pixels, center: Pixels, color: Hsla, window: &mut Window) {
        // The glyphs do not overlap, so they can share one layer.
        window.paint_layer(|window| self.paint_in_layer(left, center, color, window));
    }

    /// Draws the text as [`Self::paint`] does, for a caller that already draws
    /// in a layer. GPUI looks for the shapes below each additional layer.
    pub fn paint_in_layer(&self, left: Pixels, center: Pixels, color: Hsla, window: &mut Window) {
        let layout = &self.0;
        let baseline = center + self.baseline();
        let result = layout.runs.iter().try_for_each(|run| {
            run.glyphs.iter().try_for_each(|glyph| {
                let origin = point(left + glyph.position.x, baseline);
                if glyph.is_emoji {
                    window.paint_emoji(origin, run.font_id, glyph.id, layout.font_size)
                } else {
                    window.paint_glyph(origin, run.font_id, glyph.id, layout.font_size, color)
                }
            })
        });
        if let Err(error) = result {
            log::error!("Failed to draw a text: {error:#}");
        }
    }
}

/// Keeps the texts with the same format that a view drew recently.
///
/// GPUI forgets a text that one frame does not show. The values in the process
/// list change often and return often, and the preparation of a text takes much
/// longer than its drawing.
#[derive(Default)]
pub struct RecentTexts {
    recent: HashMap<SharedString, Line>,
    /// The texts that were recent before. An unused text disappears when the
    /// recent texts become the older ones.
    older: HashMap<SharedString, Line>,
}

impl RecentTexts {
    /// The largest number of recent texts and of older texts.
    const CAPACITY: usize = 1_000;

    /// Returns `text`. Calls `shape` if the text is not a recent one.
    pub fn get(&mut self, text: SharedString, shape: impl FnOnce(SharedString) -> Line) -> Line {
        if let Some(line) = self.recent.get(&text) {
            return line.clone();
        }
        let line = self
            .older
            .remove(&text)
            .unwrap_or_else(|| shape(text.clone()));
        if self.recent.len() == Self::CAPACITY {
            self.older = mem::take(&mut self.recent);
        }
        self.recent.insert(text, line.clone());
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(index: usize) -> SharedString {
        index.to_string().into()
    }

    #[test]
    fn prepares_a_recent_text_once() {
        let mut texts = RecentTexts::default();
        let mut prepared = Vec::new();
        for index in [1, 2, 1, 2, 3, 1] {
            texts.get(number(index), |text| {
                prepared.push(text);
                Line(Arc::default())
            });
        }
        assert_eq!(prepared, [1, 2, 3].map(number));
    }

    #[test]
    fn forgets_only_unused_texts() {
        let mut texts = RecentTexts::default();
        let mut prepare = |index| {
            let mut is_new = false;
            texts.get(number(index), |_| {
                is_new = true;
                Line(Arc::default())
            });
            is_new
        };
        assert!(prepare(0));
        for index in 1..10 * RecentTexts::CAPACITY {
            assert!(prepare(index));
            assert!(!prepare(0));
        }
        assert!(prepare(1));
        assert!(texts.recent.len() + texts.older.len() <= 2 * RecentTexts::CAPACITY);
    }
}
