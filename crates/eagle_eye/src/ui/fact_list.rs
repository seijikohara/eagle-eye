//! The readings beside or below a chart, drawn by one element.

use gpui::{
    App, Bounds, Corners, Hsla, IntoElement, Pixels, Window, canvas, fill, point, prelude::*, px,
    size,
};

use super::text::TextFormat;
use crate::{
    facts::{Fact, Leader},
    theme::{ActiveTheme as _, Theme},
};

pub const LINE_HEIGHT: Pixels = px(17.);
pub const GAP: Pixels = px(8.);
const DETAIL_HEIGHT: Pixels = px(15.);
const DETAIL_SIZE: Pixels = px(11.);
/// The space between a label and its value.
const VALUE_GAP: Pixels = px(8.);

const LEVEL_THICKNESS: Pixels = px(3.);
/// The height of a level bar together with the space above it.
const LEVEL_HEIGHT: Pixels = px(7.);

const CORE_BAR_HEIGHT: Pixels = px(18.);
/// The space between two core bars and above the bars.
const CORE_GAP: Pixels = px(3.);
const CORE_LABEL_HEIGHT: Pixels = px(13.);
const CORE_LABEL_SIZE: Pixels = px(10.);
/// More cores leave no space for a number below each bar.
const MAX_LABELED_CORES: usize = 8;

/// The space between the parts of the line about the busiest process.
const LEADER_GAP: Pixels = px(6.);

/// The readings of a resource.
pub struct FactList {
    facts: Vec<Fact>,
    leader: Option<Leader>,
}

impl FactList {
    /// Selects the readings that fit into `height`. The leader always stays.
    pub fn new(facts: Vec<Fact>, leader: Option<Leader>, height: Pixels) -> Self {
        let height = match leader {
            Some(_) => height - LINE_HEIGHT - GAP,
            None => height,
        };
        Self {
            facts: fitting(facts, height),
            leader,
        }
    }

    fn height(&self) -> Pixels {
        let facts = self.facts.iter().map(fact_height);
        let leader = self.leader.iter().map(|_| LINE_HEIGHT);
        let height = facts
            .chain(leader)
            .fold(px(0.), |sum, height| sum + height + GAP);
        (height - GAP).max(px(0.))
    }

    /// Shows the readings below each other. The bars have the given `color`.
    pub fn render(self, color: Hsla) -> impl IntoElement {
        let height = self.height();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| self.paint(bounds, color, window, cx),
        )
        .flex_none()
        .w_full()
        .h(height)
    }

    fn paint(self, bounds: Bounds<Pixels>, color: Hsla, window: &mut Window, cx: &mut App) {
        let text = TextFormat::new(window);
        let painter = Painter {
            values: text.clone().tabular(),
            text,
            theme: cx.theme().clone(),
            color,
        };
        let mut area = bounds;
        // Only the bars overlap, and GPUI draws the shapes of one kind in their
        // order. The readings can therefore share one layer.
        window.paint_layer(|window| {
            for fact in self.facts {
                area.size.height = fact_height(&fact);
                painter.paint_fact(fact, area, window);
                area.origin.y += area.size.height + GAP;
            }
            if let Some(leader) = self.leader {
                painter.paint_leader(leader, area, window);
            }
        });
    }
}

struct Painter {
    text: TextFormat,
    values: TextFormat,
    theme: Theme,
    color: Hsla,
}

impl Painter {
    fn paint_fact(&self, fact: Fact, area: Bounds<Pixels>, window: &mut Window) {
        let theme = &self.theme;
        let (left, right) = (area.left(), area.right());
        let mut top = area.top();

        let center = top + LINE_HEIGHT / 2.;
        let value = self.values.shape(fact.value, window);
        let value_left = right - value.width();
        value.paint_in_layer(value_left, center, theme.text, window);
        let width = value_left - VALUE_GAP - left;
        let label = self.text.shape_within(width, fact.label, window);
        label.paint_in_layer(left, center, theme.text_muted, window);
        top += LINE_HEIGHT;

        if let Some(level) = fact.level {
            top += LEVEL_HEIGHT;
            let bar = |share: f32, color: Hsla| {
                let size = size(area.size.width * share, LEVEL_THICKNESS);
                let bounds = Bounds::new(point(left, top - LEVEL_THICKNESS), size);
                let radii = Corners::all(LEVEL_THICKNESS / 2.).clamp_radii_for_quad_size(size);
                fill(bounds, color).corner_radii(radii)
            };
            window.paint_quad(bar(1., theme.grid));
            window.paint_quad(bar(level.clamp(0., 1.), self.color));
        }
        if !fact.cores.is_empty() {
            self.paint_cores(&fact.cores, area, top + CORE_GAP, window);
            top += cores_height(&fact.cores);
        }
        if let Some(detail) = fact.detail {
            let format = self.text.clone().size(DETAIL_SIZE);
            let detail = format.shape_within(area.size.width, detail, window);
            detail.paint_in_layer(left, top + DETAIL_HEIGHT / 2., theme.text_faint, window);
        }
    }

    /// Draws one bar for each processor core.
    fn paint_cores(&self, cores: &[f32], area: Bounds<Pixels>, top: Pixels, window: &mut Window) {
        let count = cores.len() as f32;
        let width = (area.size.width - CORE_GAP * (count - 1.)) / count;
        let bottom = top + CORE_BAR_HEIGHT;
        let labels = self.values.clone().size(CORE_LABEL_SIZE);
        for (index, &load) in cores.iter().enumerate() {
            let left = area.left() + (width + CORE_GAP) * index as f32;
            let bar = Bounds::new(point(left, top), size(width, CORE_BAR_HEIGHT));
            window.paint_quad(fill(bar, self.color.opacity(0.12)).corner_radii(px(2.)));
            let height = CORE_BAR_HEIGHT * load.clamp(0., 1.);
            let bar = Bounds::new(point(left, bottom - height), size(width, height));
            window.paint_quad(fill(bar, self.color));
            if cores.len() <= MAX_LABELED_CORES {
                let label = labels.shape(format!("{:.0}", load * 100.), window);
                let left = left + (width - label.width()) / 2.;
                let center = bottom + CORE_LABEL_HEIGHT / 2.;
                label.paint_in_layer(left, center, self.theme.text_faint, window);
            }
        }
    }

    fn paint_leader(&self, leader: Leader, area: Bounds<Pixels>, window: &mut Window) {
        let theme = &self.theme;
        let center = area.top() + LINE_HEIGHT / 2.;
        let title = self.values.shape("Top", window);
        title.paint_in_layer(area.left(), center, theme.text_faint, window);
        let value = self.values.shape(leader.value, window);
        let value_left = area.right() - value.width();
        value.paint_in_layer(value_left, center, theme.text, window);
        let left = area.left() + title.width() + LEADER_GAP;
        let width = value_left - LEADER_GAP - left;
        let name = self.values.shape_within(width, leader.name, window);
        name.paint_in_layer(left, center, theme.text_muted, window);
    }
}

/// Returns the height of the core bars with their labels.
fn cores_height(cores: &[f32]) -> Pixels {
    match cores.len() {
        0 => px(0.),
        1..=MAX_LABELED_CORES => CORE_GAP + CORE_BAR_HEIGHT + CORE_LABEL_HEIGHT,
        _ => CORE_GAP + CORE_BAR_HEIGHT,
    }
}

/// Returns the height of a reading.
fn fact_height(fact: &Fact) -> Pixels {
    let optional = |is_shown, height| if is_shown { height } else { px(0.) };
    LINE_HEIGHT
        + optional(fact.level.is_some(), LEVEL_HEIGHT)
        + cores_height(&fact.cores)
        + optional(fact.detail.is_some(), DETAIL_HEIGHT)
}

/// Returns the readings that fit into `height`.
///
/// If the space is not sufficient, the readings first lose their details. Then
/// the least important readings disappear.
fn fitting(mut facts: Vec<Fact>, height: Pixels) -> Vec<Fact> {
    let count = |facts: &[Fact]| {
        let mut used = -GAP;
        facts
            .iter()
            .take_while(|fact| {
                used += GAP + fact_height(fact);
                used <= height
            })
            .count()
    };
    if count(&facts) < facts.len() {
        for fact in &mut facts {
            fact.detail = None;
        }
        facts.truncate(count(&facts));
    }
    facts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fact(label: &str) -> Fact {
        Fact {
            label: label.to_owned(),
            detail: Some("Detail".to_owned()),
            ..Fact::default()
        }
    }

    fn labels(facts: &[Fact]) -> Vec<&str> {
        facts.iter().map(|fact| fact.label.as_str()).collect()
    }

    #[test]
    fn a_large_panel_shows_all_details() {
        let height = (LINE_HEIGHT + DETAIL_HEIGHT) * 2. + GAP;
        let facts = fitting(vec![fact("a"), fact("b")], height);
        assert!(facts.iter().all(|fact| fact.detail.is_some()));
        assert_eq!(labels(&facts), ["a", "b"]);
    }

    #[test]
    fn details_disappear_before_readings() {
        let height = LINE_HEIGHT * 2. + GAP;
        let facts = fitting(vec![fact("a"), fact("b"), fact("c")], height);
        assert!(facts.iter().all(|fact| fact.detail.is_none()));
        assert_eq!(labels(&facts), ["a", "b"]);
    }

    #[test]
    fn the_leader_stays_below_the_readings() {
        let leader = Some(Leader {
            name: "worker".to_owned(),
            value: "20%".to_owned(),
        });
        let height = (LINE_HEIGHT + GAP) * 2. + LINE_HEIGHT;
        let list = FactList::new(vec![fact("a"), fact("b"), fact("c")], leader, height);
        assert_eq!(labels(&list.facts), ["a", "b"]);
        assert_eq!(list.height(), height);
    }

    #[test]
    fn a_tiny_panel_shows_no_readings() {
        assert!(fitting(vec![fact("a")], px(0.)).is_empty());
    }
}
