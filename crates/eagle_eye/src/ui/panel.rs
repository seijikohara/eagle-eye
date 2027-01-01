//! The chart and the readings of one resource.

use gpui_kit::{
    App, Bounds, Context, Div, Entity, FontWeight, IntoElement, Pixels, Render, Role, SharedString,
    Size, StyleRefinement, Subscription, Window,
    base::cached_unless_a11y,
    canvas,
    component::{ActiveTheme as _, Icon, Sizable as _},
    div,
    prelude::*,
    px,
};

use crate::{
    actions::{self, SortBy},
    alerts::Severity,
    assets::IconName,
    facts::{facts, leader, leaders},
    format,
    monitor::Monitor,
    process_list::Column,
    resource::Resource,
    theme::DrawingColors as _,
    ui::{
        components::{PANEL_PADDING, Reading, control, tooltip},
        crosshair::Crosshair,
        fact_list::{FactList, LeaderPlace, MAX_LEADERS},
        layout::Layout,
        legend::{self, Legend},
        plot::{TIME_AXIS_HEIGHT, chart_share, value_axis_width},
        scroller::Scroller,
        timeline::Timeline,
    },
};

const VERTICAL_PADDING: Pixels = px(10.);
const HEADER_HEIGHT: Pixels = px(28.);
const HEADER_GAP: Pixels = px(8.);
/// The space between two parts of the header.
const HEADER_PART_GAP: Pixels = px(12.);
/// The smallest widths of the name and the current value. They are wide enough
/// for the usual texts, so the values and the legends of all panels start at
/// the same distance from the left edge.
const NAME_WIDTH: Pixels = px(58.);
const HEADLINE_WIDTH: Pixels = px(70.);
/// The space that the mark of an alert adds to the name.
const ALERT_MARK_WIDTH: Pixels = px(20.);

/// A narrower panel shows its legend below the header.
const MIN_WIDTH_FOR_HEADER_LEGEND: Pixels = px(512.);
/// A lower chart is only a thick line. It needs the space more than the legend
/// below the header.
const MIN_CHART_HEIGHT: Pixels = px(16.);
/// A narrower panel shows its readings below the chart.
const MIN_WIDTH_FOR_COLUMNS: Pixels = px(480.);
/// The smallest ratio of the width to the height of a chart beside the
/// readings. A narrower chart hides the changes over time.
const MIN_CHART_RATIO: f32 = 1.25;
/// The longest usual line about a process fits into this width.
const FACTS_WIDTH: Pixels = px(208.);
const FACTS_GAP: Pixels = px(20.);
/// The smallest width inside a panel for two columns below the chart.
const MIN_WIDTH_FOR_LEADERS_BESIDE: Pixels = px(340.);
/// A lower panel shows no readings below the chart.
const MIN_HEIGHT_FOR_FACTS: Pixels = px(170.);
/// The smallest space in the header for the busiest process. A shorter line
/// would show only the start of the name.
const MIN_WIDTH_FOR_HEADER_LEADER: Pixels = px(140.);
/// The share of the height that the readings below a chart can take.
const FACTS_SHARE: f32 = 0.52;

/// The place of the readings and of the busiest processes in a panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadingsPlace {
    BesideChart,
    /// The busiest processes are below the readings or beside them.
    BelowChart(LeaderPlace),
    /// The header names the busiest process. There are no other readings.
    Header,
    /// The panel is too small for the busiest process.
    Hidden,
}

/// The places of the parts of a panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PanelArrangement {
    has_header_legend: bool,
    readings: ReadingsPlace,
}

impl PanelArrangement {
    /// Selects the arrangement for the panel of `resource`.
    fn new(size: Size<Pixels>, resource: Resource) -> Self {
        let inner_width = size.width - PANEL_PADDING * 2.;
        let readings = if fits_readings_beside_chart(size, resource) {
            ReadingsPlace::BesideChart
        } else if size.height >= MIN_HEIGHT_FOR_FACTS {
            ReadingsPlace::BelowChart(if inner_width >= MIN_WIDTH_FOR_LEADERS_BESIDE {
                LeaderPlace::Beside
            } else {
                LeaderPlace::Below
            })
        } else if inner_width - header_start_width() >= MIN_WIDTH_FOR_HEADER_LEADER {
            ReadingsPlace::Header
        } else {
            ReadingsPlace::Hidden
        };
        Self {
            has_header_legend: size.width >= MIN_WIDTH_FOR_HEADER_LEGEND,
            readings,
        }
    }

    /// Returns the space for the legend in a panel with the given width.
    fn legend_width(self, panel_width: Pixels, severity: Option<Severity>) -> Pixels {
        let inner_width = panel_width - PANEL_PADDING * 2.;
        if !self.has_header_legend {
            return inner_width;
        }
        let mark_width = severity.map_or(px(0.), |_| ALERT_MARK_WIDTH);
        inner_width - header_start_width() - mark_width
    }
}

/// Returns whether the chart keeps a wide shape next to the readings.
fn fits_readings_beside_chart(size: Size<Pixels>, resource: Resource) -> bool {
    let chart_width =
        size.width - PANEL_PADDING * 2. - FACTS_WIDTH - FACTS_GAP - value_axis_width(resource);
    let chart_height = (body_height(size) - TIME_AXIS_HEIGHT) * chart_share(resource);
    size.width >= MIN_WIDTH_FOR_COLUMNS && chart_width >= chart_height * MIN_CHART_RATIO
}

/// Returns the height below the header of a panel.
fn body_height(size: Size<Pixels>) -> Pixels {
    size.height - VERTICAL_PADDING * 2. - HEADER_HEIGHT - HEADER_GAP
}

/// Returns the height for the chart below a legend row, or `None` if the row
/// would take too much of `body_height`.
fn chart_height_below_legend(body_height: Pixels, legend_height: Pixels) -> Option<Pixels> {
    let height = body_height - legend_height - HEADER_GAP;
    (height >= MIN_CHART_HEIGHT).then_some(height)
}

/// Returns the width of the name and the current value in the header, with the
/// gap after each of them.
fn header_start_width() -> Pixels {
    NAME_WIDTH + HEADLINE_WIDTH + HEADER_PART_GAP * 2.
}

/// Shows one resource.
///
/// A movement of the pointer or of the charts changes only the timeline. GPUI
/// draws a view again together with all views inside it. The timeline and the
/// readings are therefore separate views in this view, which is not cached.
pub struct Panel {
    pub(super) readings: Entity<Readings>,
    pub(super) timeline: Entity<Timeline>,
}

impl Panel {
    pub fn new(
        resource: Resource,
        monitor: Entity<Monitor>,
        crosshair: Entity<Crosshair>,
        scroller: Entity<Scroller>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            readings: cx.new(|cx| Readings::new(resource, monitor.clone(), cx)),
            timeline: cx.new(|cx| Timeline::new(resource, monitor, crosshair, scroller, cx)),
        }
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (readings, timeline) = (self.readings.clone(), self.timeline.clone());
        let chart = canvas(
            move |_, window, cx| {
                // The readings come first, so the space for the chart is known.
                let space = readings.read(cx).chart_space;
                timeline.update(cx, |timeline, _| timeline.size = space.size);
                let mut chart = timeline.into_any_element();
                chart.prepaint_as_root(space.origin, space.size.into(), window, cx);
                chart
            },
            |_, mut chart, window, cx| chart.paint(window, cx),
        );
        let covering = StyleRefinement::default().absolute().size_full();
        div()
            .relative()
            .size_full()
            // The view has accessibility nodes, which GPUI does not repeat from its cache.
            .child(cached_unless_a11y(
                self.readings.clone().into(),
                covering,
                window,
            ))
            .child(chart.absolute().size_full())
    }
}

/// The name, the legend, and the readings of a resource. They leave a space for
/// the chart.
pub(super) struct Readings {
    resource: Resource,
    monitor: Entity<Monitor>,
    pub(super) chart_space: Bounds<Pixels>,
    _observation: Subscription,
}

impl Readings {
    fn new(resource: Resource, monitor: Entity<Monitor>, cx: &mut Context<Self>) -> Self {
        let observation = cx.observe(&monitor, |_, _, cx| cx.notify());
        Self {
            resource,
            monitor,
            chart_space: Bounds::default(),
            _observation: observation,
        }
    }

    /// Shows the name of the resource. A click sorts the processes by their
    /// use of the resource.
    fn render_name(&self, severity: Option<Severity>, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let name = self.resource.label();
        let mark = severity.map(|severity| {
            Icon::new(IconName::TriangleAlert)
                .small()
                .text_color(theme.severity(severity))
        });
        let column = Column::for_resource(self.resource);
        let hint: SharedString = format!("Sort the processes by {}", column.label()).into();
        let hover = theme.list_hover;
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .min_w(NAME_WIDTH)
            .debug_selector(|| format!("{name}-title"))
            .font_weight(FontWeight::SEMIBOLD)
            .child(
                control(name, Role::Button, hint.clone(), theme)
                    .ml(px(-5.))
                    .px_1()
                    .rounded(px(5.))
                    .hover(move |style| style.bg(hover))
                    .tooltip(tooltip(hint))
                    .on_click(actions::dispatch(SortBy(column)))
                    .child(name),
            )
            .children(mark)
    }

    /// Returns the name of the panel for screen readers.
    fn announcement(&self, severity: Option<Severity>, cx: &App) -> String {
        let reading = format!("{}: {}", self.resource.label(), self.headline(cx));
        match severity {
            Some(Severity::Critical) => format!("{reading}, critical"),
            Some(Severity::Warning) => format!("{reading}, warning"),
            None => reading,
        }
    }

    /// Returns the current value of the resource.
    fn headline(&self, cx: &App) -> String {
        self.monitor.read(cx).snapshot().map_or_else(
            || format::UNAVAILABLE.to_owned(),
            |snapshot| self.resource.headline(snapshot),
        )
    }

    /// Returns the value and the color of each part of the chart. A chart with
    /// one part needs no legend.
    fn legend(&self, width: Pixels, window: &Window, cx: &App) -> Option<Legend> {
        let (theme, resource) = (cx.theme(), self.resource);
        let snapshot = self.monitor.read(cx).snapshot()?;
        let parts = resource.parts();
        let entries = parts.iter().map(|&part| legend::Part {
            color: theme.series(part.series),
            label: part.label,
            value: resource.part_value(part, snapshot),
        });
        let widest = resource.widest_part_value();
        (parts.len() > 1).then(|| Legend::new(entries, &widest, width, window))
    }

    /// Selects the readings and the busiest processes that fit into `height`.
    fn fact_list(&self, place: LeaderPlace, height: Pixels, cx: &App) -> FactList {
        let (monitor, resource) = (self.monitor.read(cx), self.resource);
        let snapshot = monitor.snapshot();
        let leaders = snapshot
            .map(|snapshot| leaders(resource, snapshot, MAX_LEADERS))
            .unwrap_or_default();
        let facts = snapshot
            .zip(monitor.host())
            .map(|(snapshot, host)| facts(resource, snapshot, host))
            .unwrap_or_default();
        FactList::new(facts, leaders, place, height)
    }

    /// Shows the name and the current value.
    fn render_header(&self, severity: Option<Severity>, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let reading = Reading {
            text: self.headline(cx),
            size: if self.resource == Resource::Cpu {
                px(32.)
            } else {
                px(24.)
            },
            color: severity.map_or(theme.foreground, |severity| theme.severity(severity)),
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(HEADER_PART_GAP)
            .h(HEADER_HEIGHT)
            .child(self.render_name(severity, cx))
            .child(div().flex_none().min_w(HEADLINE_WIDTH).child(reading))
    }

    /// Shows the busiest process on the right side of the header.
    fn render_header_leader(&self, window: &Window, cx: &App) -> impl IntoElement {
        let snapshot = self.monitor.read(cx).snapshot();
        let leader = snapshot.and_then(|snapshot| leader(self.resource, snapshot));
        let color = cx.theme().resource(self.resource);
        let line = FactList::single_line(leader).render(color, window);
        div()
            .flex_1()
            .min_w_0()
            .max_w(FACTS_WIDTH)
            .ml_auto()
            .child(line)
    }

    /// Leaves the rest of the panel to the chart and stores its place.
    fn render_chart_space(cx: &Context<Self>) -> impl IntoElement {
        let readings = cx.entity();
        canvas(
            move |bounds, _, cx| readings.update(cx, |this, _| this.chart_space = bounds),
            |_, (), _, _| (),
        )
        .flex_1()
        .min_w_0()
        .min_h_0()
    }
}

impl Render for Readings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let resource = self.resource;
        let monitor = self.monitor.read(cx);
        let size = Layout::new(window.viewport_size(), monitor.settings().panels).panel(resource);
        let arrangement = PanelArrangement::new(size, resource);
        let severity = monitor.severity(resource);
        let theme = cx.theme();
        let color = theme.resource(resource);
        let legend_width = arrangement.legend_width(size.width, severity);
        let mut header = self.render_header(severity, cx);
        let body_height = body_height(size);
        let mut chart_height = body_height;
        let mut legend_row = None;
        if let Some(legend) = self.legend(legend_width, window, cx) {
            if arrangement.has_header_legend {
                header = header.child(legend.render(theme, window));
            } else if let Some(height) = chart_height_below_legend(body_height, legend.height()) {
                chart_height = height;
                legend_row = Some(legend.render(theme, window));
            }
        }
        if arrangement.readings == ReadingsPlace::Header {
            header = header.child(self.render_header_leader(window, cx));
        }
        let panel = div()
            .id("panel")
            .role(Role::Group)
            .aria_label(self.announcement(severity, cx))
            .size_full()
            .flex()
            .flex_col()
            .gap(HEADER_GAP)
            .px(PANEL_PADDING)
            .py(VERTICAL_PADDING)
            .overflow_hidden()
            .child(header)
            .children(legend_row);
        let chart_space = Self::render_chart_space(cx);
        match arrangement.readings {
            ReadingsPlace::BesideChart => {
                let list = self.fact_list(LeaderPlace::Below, chart_height, cx);
                panel.child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .gap(FACTS_GAP)
                        .child(chart_space)
                        .child(
                            div()
                                .flex_none()
                                .w(FACTS_WIDTH)
                                .child(list.render(color, window)),
                        ),
                )
            }
            ReadingsPlace::BelowChart(place) => {
                let list = self.fact_list(place, body_height * FACTS_SHARE, cx);
                panel.child(chart_space).child(list.render(color, window))
            }
            ReadingsPlace::Header | ReadingsPlace::Hidden => {
                panel.gap(HEADER_GAP / 2.).child(chart_space)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::size;

    use super::*;
    use crate::ui::layout::Arrangement;

    fn arrangement(window: (f32, f32), resource: Resource) -> PanelArrangement {
        let window = size(px(window.0), px(window.1));
        let layout = Layout::new(window, Arrangement::default());
        PanelArrangement::new(layout.panel(resource), resource)
    }

    #[test]
    fn a_chart_never_becomes_a_tower() {
        let below = ReadingsPlace::BelowChart;
        for (window, narrow, column) in [
            (
                (960., 640.),
                below(LeaderPlace::Below),
                ReadingsPlace::Header,
            ),
            (
                (1_440., 900.),
                below(LeaderPlace::Below),
                ReadingsPlace::BesideChart,
            ),
            (
                (1_920., 1_050.),
                below(LeaderPlace::Beside),
                ReadingsPlace::BesideChart,
            ),
            (
                (2_560., 1_410.),
                below(LeaderPlace::Beside),
                ReadingsPlace::BesideChart,
            ),
            (
                (3_840., 2_130.),
                below(LeaderPlace::Beside),
                ReadingsPlace::BesideChart,
            ),
        ] {
            let readings = |resource| arrangement(window, resource).readings;
            assert_eq!(readings(Resource::Cpu), ReadingsPlace::BesideChart);
            for resource in [Resource::Gpu, Resource::Energy] {
                assert_eq!(readings(resource), narrow, "{window:?}");
            }
            for resource in [Resource::Memory, Resource::Network, Resource::Disk] {
                assert_eq!(readings(resource), column, "{window:?}");
            }
        }
    }

    #[test]
    fn a_wide_and_low_panel_has_its_readings_beside_the_chart() {
        for height in [90., 300.] {
            let arrangement = PanelArrangement::new(size(px(768.), px(height)), Resource::Gpu);
            assert_eq!(arrangement.readings, ReadingsPlace::BesideChart);
        }
    }

    #[test]
    fn the_smallest_window_names_the_busiest_process_of_each_resource() {
        for resource in Resource::ALL {
            let arrangement = arrangement((960., 640.), resource);
            assert_ne!(arrangement.readings, ReadingsPlace::Hidden, "{resource:?}");
        }
    }

    #[test]
    fn the_core_lanes_do_not_count_as_a_high_chart() {
        let panel = size(px(660.), px(380.));
        let readings = |resource| PanelArrangement::new(panel, resource).readings;
        assert_eq!(readings(Resource::Cpu), ReadingsPlace::BesideChart);
        assert_eq!(
            readings(Resource::Gpu),
            ReadingsPlace::BelowChart(LeaderPlace::Beside)
        );
    }

    #[test]
    fn a_tiny_panel_shows_only_the_chart() {
        let arrangement = PanelArrangement::new(size(px(170.), px(150.)), Resource::Energy);
        assert_eq!(arrangement.readings, ReadingsPlace::Hidden);
    }

    #[test]
    fn a_low_panel_prefers_the_chart_to_the_legend() {
        assert_eq!(
            chart_height_below_legend(px(55.), px(31.)),
            Some(MIN_CHART_HEIGHT)
        );
        assert_eq!(chart_height_below_legend(px(54.), px(31.)), None);
    }

    #[test]
    fn the_place_of_the_legend_depends_only_on_the_width() {
        for resource in Resource::ALL {
            for height in [90., 300., 1_000.] {
                let has_header_legend = |width| {
                    PanelArrangement::new(size(px(width), px(height)), resource).has_header_legend
                };
                assert!(!has_header_legend(511.));
                assert!(has_header_legend(512.));
            }
        }
    }
}
