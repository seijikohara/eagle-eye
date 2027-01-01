//! The readings beside or below a chart, drawn by one element.

use gpui_kit::{
    App, Bounds, Corners, Div, Hsla, IntoElement, Pixels, Window, canvas,
    component::ActiveTheme as _, div, fill, point, prelude::*, px, size,
};

use super::{components::drawn_text, text::TextFormat};
use crate::{
    facts::{Fact, Leader},
    theme::DrawingColors as _,
};

const LINE_HEIGHT: Pixels = px(17.);
const GAP: Pixels = px(7.);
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

/// The space between the parts of the line about a process.
const LEADER_GAP: Pixels = px(6.);
/// The distance between two processes in the list of the busiest processes.
const LEADER_PITCH: Pixels = px(20.);
/// The largest number of processes in the list. The process table shows more.
pub const MAX_LEADERS: usize = 10;
/// With space for fewer processes, a heading would take more space than it
/// explains. One line then names the busiest process.
const MIN_LISTED_LEADERS: usize = 2;
/// The space between the readings and the processes beside them.
const COLUMN_GAP: Pixels = px(20.);
/// The smallest height of the two columns, if the space is sufficient. It is
/// enough for the usual readings, so the charts above the columns of two panels
/// have the same height. A Mac without a battery has fewer readings.
const COLUMNS_HEIGHT: Pixels = px(144.);

/// The title of the line that names the busiest process.
const LINE_TITLE: &str = "Top";
/// The heading of the list of the busiest processes.
const LIST_HEADING: &str = "Top processes";

/// The place of the busiest processes in relation to the readings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaderPlace {
    Below,
    Beside,
}

/// The form of the busiest processes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LeaderForm {
    /// One line that names the busiest process.
    Line,
    /// A heading and up to this number of processes.
    List(usize),
}

impl LeaderForm {
    /// Selects the form for the given height.
    fn fitting(height: Pixels) -> Self {
        let count = ((height - LINE_HEIGHT) / LEADER_PITCH).max(0.) as usize;
        if count < MIN_LISTED_LEADERS {
            Self::Line
        } else {
            Self::List(count.min(MAX_LEADERS))
        }
    }

    fn count(self) -> usize {
        match self {
            Self::Line => 1,
            Self::List(count) => count,
        }
    }

    fn height(self) -> Pixels {
        match self {
            Self::Line => LINE_HEIGHT,
            Self::List(count) => LINE_HEIGHT + LEADER_PITCH * count as f32,
        }
    }
}

/// The readings of a resource and the processes that use it most.
///
/// The height does not depend on the number of processes. The number changes
/// often, and a chart above the list must not change its height with it.
///
/// The description list of GPUI Kit has no bars. It also creates several elements for
/// each fact, and every sample changes most of the facts.
pub struct FactList {
    facts: Vec<Fact>,
    leaders: Vec<Leader>,
    place: LeaderPlace,
    form: LeaderForm,
    height: Pixels,
}

impl FactList {
    /// Selects the readings and the processes that fit into `height`. There is
    /// always space for one process.
    pub fn new(
        facts: Vec<Fact>,
        mut leaders: Vec<Leader>,
        place: LeaderPlace,
        height: Pixels,
    ) -> Self {
        let (facts, form, height) = match place {
            LeaderPlace::Below => {
                let facts = fitting(facts, height - GAP - LINE_HEIGHT);
                let used = match facts.as_slice() {
                    [] => px(0.),
                    facts => facts_height(facts) + GAP,
                };
                let form = LeaderForm::fitting(height - used);
                (facts, form, used + form.height())
            }
            LeaderPlace::Beside => {
                let facts = fitting(facts, height);
                let used = facts_height(&facts).max(COLUMNS_HEIGHT).min(height);
                let form = LeaderForm::fitting(used);
                (facts, form, used.max(form.height()))
            }
        };
        leaders.truncate(form.count());
        Self {
            facts,
            leaders,
            place,
            form,
            height,
        }
    }

    /// Shows only the busiest process, in one line.
    pub fn single_line(leader: Option<Leader>) -> Self {
        Self {
            facts: Vec::new(),
            leaders: leader.into_iter().collect(),
            place: LeaderPlace::Below,
            form: LeaderForm::Line,
            height: LeaderForm::Line.height(),
        }
    }

    /// Shows the readings below each other. The bars have the given `color`.
    pub fn render(self, color: Hsla, window: &Window) -> impl IntoElement + use<> {
        let height = self.height;
        let names = window.is_a11y_active().then(|| self.render_names());
        let drawing = canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| self.paint(bounds, color, window, cx),
        );
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(height)
            .child(drawing.size_full())
            .children(names)
    }

    /// Creates an element with the name for VoiceOver above each line.
    fn render_names(&self) -> Div {
        let facts = self.facts.iter().enumerate().map(|(index, fact)| {
            let loads: Vec<_> = core_labels(&fact.cores).collect();
            drawn_text(("fact", index), fact.to_string())
                .when(!loads.is_empty(), |this| {
                    this.aria_description(loads.join(", "))
                })
                .flex_none()
                .h(fact_height(fact))
        });
        let facts = div().flex().flex_col().gap(GAP).children(facts);
        let leaders = self.leaders.iter().enumerate().map(|(index, leader)| {
            let (text, height) = match self.form {
                LeaderForm::Line => (format!("{LINE_TITLE}, {leader}"), LINE_HEIGHT),
                LeaderForm::List(_) => (leader.to_string(), LEADER_PITCH),
            };
            drawn_text(("leader", index), text).flex_none().h(height)
        });
        let has_heading = matches!(self.form, LeaderForm::List(_)) && !self.leaders.is_empty();
        let heading = has_heading.then(|| {
            drawn_text("leaders", LIST_HEADING)
                .flex_none()
                .h(LINE_HEIGHT)
        });
        let leaders = div().flex().flex_col().children(heading).children(leaders);
        let names = div().absolute().inset_0().flex();
        match self.place {
            LeaderPlace::Below => names
                .flex_col()
                .gap(GAP)
                .when(!self.facts.is_empty(), |this| this.child(facts))
                .child(leaders),
            LeaderPlace::Beside => names
                .gap(COLUMN_GAP)
                .child(facts.flex_1().min_w_0())
                .child(leaders.flex_1().min_w_0()),
        }
    }

    fn paint(self, bounds: Bounds<Pixels>, color: Hsla, window: &mut Window, cx: &mut App) {
        let text = TextFormat::new(window);
        let theme = cx.theme();
        let painter = Painter {
            values: text.clone().tabular(),
            text,
            text_color: theme.foreground,
            muted_color: theme.muted_foreground,
            faint_color: theme.faint(),
            grid_color: theme.chart_grid,
            color,
        };
        let mut area = bounds;
        if self.place == LeaderPlace::Beside {
            area.size.width = (bounds.size.width - COLUMN_GAP) / 2.;
        }
        // Only the bars overlap, and GPUI draws the shapes of one kind in their
        // order. The readings can therefore share one layer.
        window.paint_layer(|window| {
            for fact in self.facts {
                area.size.height = fact_height(&fact);
                painter.paint_fact(fact, area, window);
                area.origin.y += area.size.height + GAP;
            }
            if self.place == LeaderPlace::Beside {
                area.origin = point(bounds.right() - area.size.width, bounds.top());
            }
            match self.form {
                LeaderForm::Line => painter.paint_leader_line(self.leaders, area, window),
                LeaderForm::List(_) => painter.paint_leader_list(self.leaders, area, window),
            }
        });
    }
}

struct Painter {
    text: TextFormat,
    values: TextFormat,
    text_color: Hsla,
    muted_color: Hsla,
    faint_color: Hsla,
    grid_color: Hsla,
    color: Hsla,
}

impl Painter {
    fn paint_fact(&self, fact: Fact, area: Bounds<Pixels>, window: &mut Window) {
        let (left, right) = (area.left(), area.right());
        let mut top = area.top();

        let center = top + LINE_HEIGHT / 2.;
        let value = self.values.shape(fact.value, window);
        let value_left = right - value.width();
        value.paint_in_layer(value_left, center, self.text_color, window);
        let width = value_left - VALUE_GAP - left;
        let label = self.text.shape_within(width, fact.label, window);
        label.paint_in_layer(left, center, self.muted_color, window);
        top += LINE_HEIGHT;

        if let Some(level) = fact.level {
            top += LEVEL_HEIGHT;
            let bar = |share: f32, color: Hsla| {
                let size = size(area.size.width * share, LEVEL_THICKNESS);
                let bounds = Bounds::new(point(left, top - LEVEL_THICKNESS), size);
                let radii = Corners::all(LEVEL_THICKNESS / 2.).clamp_radii_for_quad_size(size);
                fill(bounds, color).corner_radii(radii)
            };
            window.paint_quad(bar(1., self.grid_color));
            window.paint_quad(bar(level.clamp(0., 1.), self.color));
        }
        if !fact.cores.is_empty() {
            self.paint_cores(&fact.cores, area, top + CORE_GAP, window);
            top += cores_height(&fact.cores);
        }
        if let Some(detail) = fact.detail {
            let format = self.text.clone().size(DETAIL_SIZE);
            let detail = format.shape_within(area.size.width, detail, window);
            detail.paint_in_layer(left, top + DETAIL_HEIGHT / 2., self.faint_color, window);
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
        }
        for (index, label) in core_labels(cores).enumerate() {
            let label = labels.shape(label, window);
            let left = area.left() + (width + CORE_GAP) * index as f32;
            let left = left + (width - label.width()) / 2.;
            let center = bottom + CORE_LABEL_HEIGHT / 2.;
            label.paint_in_layer(left, center, self.faint_color, window);
        }
    }

    /// Shows a short title and the first process in one line.
    fn paint_leader_line(&self, leaders: Vec<Leader>, area: Bounds<Pixels>, window: &mut Window) {
        let Some(leader) = leaders.into_iter().next() else {
            return;
        };
        let center = area.top() + LINE_HEIGHT / 2.;
        let title = self.values.shape(LINE_TITLE, window);
        title.paint_in_layer(area.left(), center, self.faint_color, window);
        let left = area.left() + title.width() + LEADER_GAP;
        self.paint_leader(leader, left, area.right(), center, window);
    }

    /// Shows a heading and one line for each process.
    fn paint_leader_list(&self, leaders: Vec<Leader>, area: Bounds<Pixels>, window: &mut Window) {
        if leaders.is_empty() {
            return;
        }
        let format = self.text.clone().size(DETAIL_SIZE);
        let heading = format.shape(LIST_HEADING, window);
        let center = area.top() + LINE_HEIGHT / 2.;
        heading.paint_in_layer(area.left(), center, self.faint_color, window);
        let mut center = area.top() + LINE_HEIGHT + LEADER_PITCH / 2.;
        for leader in leaders {
            self.paint_leader(leader, area.left(), area.right(), center, window);
            center += LEADER_PITCH;
        }
    }

    fn paint_leader(
        &self,
        leader: Leader,
        left: Pixels,
        right: Pixels,
        center: Pixels,
        window: &mut Window,
    ) {
        let value = self.values.shape(leader.value, window);
        let value_left = right - value.width();
        value.paint_in_layer(value_left, center, self.text_color, window);
        let width = value_left - LEADER_GAP - left;
        let name = self.values.shape_within(width, leader.name, window);
        name.paint_in_layer(left, center, self.muted_color, window);
    }
}

/// Returns the number below each core bar. Many bars have no numbers.
fn core_labels(cores: &[f32]) -> impl Iterator<Item = String> {
    let count = if cores.len() <= MAX_LABELED_CORES {
        cores.len()
    } else {
        0
    };
    let cores = cores[..count].iter();
    cores.map(|load| format!("{:.0}", load * 100.))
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

/// Returns the height of all readings with the gaps between them.
fn facts_height(facts: &[Fact]) -> Pixels {
    let heights = facts.iter().map(fact_height);
    let height = heights.fold(px(0.), |sum, height| sum + height + GAP);
    (height - GAP).max(px(0.))
}

/// Returns the readings that fit into `height`.
///
/// If the space is not sufficient, the least important readings first lose
/// their details, one at a time. Then readings disappear.
fn fitting(mut facts: Vec<Fact>, height: Pixels) -> Vec<Fact> {
    for index in (0..facts.len()).rev() {
        if facts_height(&facts) <= height {
            break;
        }
        facts[index].detail = None;
    }
    while !facts.is_empty() && facts_height(&facts) > height {
        facts.pop();
    }
    facts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{facts, fixtures, resource::Resource};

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
    fn the_least_important_detail_disappears_first() {
        let height = (LINE_HEIGHT + DETAIL_HEIGHT) * 2. + GAP * 2. + LINE_HEIGHT;
        let facts = fitting(vec![fact("a"), fact("b"), fact("c")], height);
        let has_detail: Vec<_> = facts.iter().map(|fact| fact.detail.is_some()).collect();
        assert_eq!(has_detail, [true, true, false]);
    }

    fn leaders(count: usize) -> Vec<Leader> {
        let leader = Leader {
            name: "worker".to_owned(),
            value: "20%".to_owned(),
        };
        vec![leader; count]
    }

    /// Returns the height of a reading with a detail and a list of `count`
    /// processes below it.
    fn list_height(count: usize) -> Pixels {
        fact_height(&fact("a")) + GAP + LINE_HEIGHT + LEADER_PITCH * count as f32
    }

    #[test]
    fn the_processes_fill_the_space_below_the_readings() {
        let shown = |height| {
            let list = FactList::new(
                vec![fact("a")],
                leaders(MAX_LEADERS + 1),
                LeaderPlace::Below,
                height,
            );
            assert!(list.height <= height);
            (list.form, list.leaders.len())
        };
        assert_eq!(shown(list_height(1)), (LeaderForm::Line, 1));
        assert_eq!(shown(list_height(2)), (LeaderForm::List(2), 2));
        assert_eq!(
            shown(list_height(MAX_LEADERS + 5)),
            (LeaderForm::List(MAX_LEADERS), MAX_LEADERS)
        );
    }

    #[test]
    fn two_columns_have_the_same_height_in_each_panel() {
        let columns = |count, height| {
            let facts = vec![fact("a"); count];
            let list = FactList::new(facts, leaders(MAX_LEADERS), LeaderPlace::Beside, height);
            (list.height, list.form)
        };
        for count in 0..4 {
            let expected = (COLUMNS_HEIGHT, LeaderForm::List(6));
            assert_eq!(columns(count, px(300.)), expected);
        }
        assert_eq!(columns(6, px(300.)).0, facts_height(&vec![fact("a"); 6]));
        assert_eq!(columns(1, px(100.)), (px(100.), LeaderForm::List(4)));
    }

    #[test]
    fn the_height_does_not_depend_on_the_number_of_processes() {
        for place in [LeaderPlace::Below, LeaderPlace::Beside] {
            for height in [list_height(1), list_height(4)] {
                let heights = [0, 1, 4].map(|count| {
                    FactList::new(vec![fact("a")], leaders(count), place, height).height
                });
                assert_eq!(heights, [heights[0]; 3]);
            }
        }
    }

    #[test]
    fn the_leader_stays_below_the_readings() {
        let height = (LINE_HEIGHT + GAP) * 2. + LINE_HEIGHT;
        let facts = vec![fact("a"), fact("b"), fact("c")];
        let list = FactList::new(facts, leaders(1), LeaderPlace::Below, height);
        assert_eq!(labels(&list.facts), ["a", "b"]);
        assert_eq!(list.height, height);
    }

    #[test]
    fn the_smallest_window_shows_the_load_average() {
        /// The height for the readings in the CPU panel of this window.
        const HEIGHT: Pixels = px(158.);
        let facts = facts::facts(Resource::Cpu, &fixtures::snapshot(0), &fixtures::host());
        let list = FactList::new(facts, leaders(1), LeaderPlace::Below, HEIGHT);
        assert_eq!(list.facts.last().unwrap().label, "Load average");
    }

    #[test]
    fn a_tiny_panel_shows_no_readings() {
        assert!(fitting(vec![fact("a")], px(0.)).is_empty());
    }
}
