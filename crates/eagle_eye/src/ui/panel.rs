//! The chart and the readings of one resource.

use eagle_eye_metrics::Snapshot;
use gpui::{
    AnyElement, App, Bounds, Context, Entity, FontWeight, IntoElement, Pixels, Render, Role,
    SharedString, StyleRefinement, Subscription, Window, canvas, div, prelude::*, px,
};

use crate::{
    actions,
    alerts::Severity,
    assets::Icon,
    facts::facts,
    format,
    monitor::Monitor,
    process_list::Column,
    resource::Resource,
    theme::ActiveTheme as _,
    ui::{
        components::{PANEL_PADDING, Reading, Tooltip, control, icon},
        crosshair::Crosshair,
        fact_list::FactList,
        layout::Layout,
        legend::{self, Legend},
        scroller::Scroller,
        timeline::{Timeline, leader},
    },
};

const VERTICAL_PADDING: Pixels = px(10.);
const HEADER_HEIGHT: Pixels = px(28.);
const HEADER_GAP: Pixels = px(8.);

/// A panel with at least this width shows its readings beside the chart. A
/// narrower panel shows them below the chart.
const MIN_WIDTH_FOR_COLUMNS: Pixels = px(480.);
const FACTS_WIDTH: Pixels = px(196.);
const FACTS_GAP: Pixels = px(20.);
/// A lower panel shows only the chart and its legend.
const MIN_HEIGHT_FOR_FACTS: Pixels = px(170.);
/// The share of the height that the readings below a chart can take.
const FACTS_SHARE: f32 = 0.52;

/// Shows one resource.
///
/// A movement of the pointer or of the charts changes only the timeline. GPUI
/// draws a view again together with all views inside it. The timeline and the
/// readings are therefore separate views in this view, which is not cached.
pub struct Panel {
    readings: Entity<Readings>,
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
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (readings, timeline) = (self.readings.clone(), self.timeline.clone());
        let chart = canvas(
            move |_, window, cx| {
                // The readings come first, so the space for the chart is known.
                let space = readings.read(cx).chart_space;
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
            .child(self.readings.clone().cached(covering))
            .child(chart.absolute().size_full())
    }
}

/// The name, the legend, and the readings of a resource. They leave a space for
/// the chart.
struct Readings {
    resource: Resource,
    monitor: Entity<Monitor>,
    chart_space: Bounds<Pixels>,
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
    fn render_name(&self, severity: Option<Severity>, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let name = self.resource.label();
        let mark = severity.map(|severity| icon(Icon::Warning, theme.severity(severity)));
        let base = |element: gpui::Div| {
            element
                .flex()
                .flex_none()
                .items_center()
                .gap_1p5()
                .font_weight(FontWeight::SEMIBOLD)
        };
        let column = Column::for_resource(self.resource);
        let Some(action) = actions::sort_by(column) else {
            return base(div()).child(name).children(mark).into_any_element();
        };
        let hint: SharedString = format!("Sort the processes by {}", column.label()).into();
        let hover = theme.hover;
        base(div())
            .child(
                control(name, Role::Button, hint.clone(), theme)
                    .ml(px(-5.))
                    .px_1()
                    .rounded(px(5.))
                    .hover(move |style| style.bg(hover))
                    .tooltip(move |_, cx| {
                        let hint = hint.clone();
                        cx.new(|_| Tooltip(hint)).into()
                    })
                    .on_click(move |_, window, cx| {
                        window.dispatch_action(action.boxed_clone(), cx);
                    })
                    .child(name),
            )
            .children(mark)
            .into_any_element()
    }

    /// Returns the value and the color of each part of the chart.
    fn legend(
        &self,
        snapshot: &Snapshot,
        width: Pixels,
        window: &Window,
        cx: &App,
    ) -> Option<Legend> {
        let (theme, resource) = (cx.theme(), self.resource);
        let parts = resource.parts();
        let entries = parts.iter().map(|&part| legend::Part {
            color: theme.series(part.series),
            label: part.label,
            value: resource.part_value(part, snapshot),
        });
        (parts.len() > 1).then(|| Legend::new(entries, width, window))
    }
}

impl Render for Readings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let resource = self.resource;
        let monitor = self.monitor.read(cx);
        let size = Layout::new(window.viewport_size(), monitor.settings().panels).panel(resource);
        let has_columns = size.width >= MIN_WIDTH_FOR_COLUMNS;
        let severity = monitor.severity(resource);
        let theme = cx.theme();
        let headline = monitor.snapshot().map_or_else(
            || format::UNAVAILABLE.to_owned(),
            |snapshot| resource.headline(snapshot),
        );
        let announcement = match severity {
            Some(Severity::Critical) => format!("{}, critical", resource.label()),
            Some(Severity::Warning) => format!("{}, warning", resource.label()),
            None => resource.label().to_owned(),
        };
        let reading = Reading {
            text: headline.clone(),
            size: if resource == Resource::Cpu {
                px(32.)
            } else {
                px(24.)
            },
            color: severity.map_or(theme.text, |severity| theme.severity(severity)),
        };

        let body_height = size.height - VERTICAL_PADDING * 2. - HEADER_HEIGHT - HEADER_GAP;
        let facts = match (monitor.snapshot(), monitor.host()) {
            (Some(snapshot), Some(host)) => facts(resource, snapshot, host),
            _ => Vec::new(),
        };
        let legend = monitor
            .snapshot()
            .and_then(|snapshot| self.legend(snapshot, size.width - PANEL_PADDING * 2., window, cx))
            .map(|legend| legend.render(theme));
        let leader = monitor
            .snapshot()
            .and_then(|snapshot| leader(resource, snapshot));
        let facts_height = if has_columns {
            body_height
        } else {
            body_height * FACTS_SHARE
        };
        let facts = FactList::new(facts, leader, facts_height).render(theme.resource(resource));
        let readings = cx.entity();
        let chart_space = canvas(
            move |bounds, _, cx| readings.update(cx, |this, _| this.chart_space = bounds),
            |_, (), _, _| (),
        )
        .flex_1()
        .min_w_0()
        .min_h_0();

        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .h(HEADER_HEIGHT)
            .child(self.render_name(severity, cx));
        let panel = div()
            .id("panel")
            .role(Role::Group)
            .aria_label(announcement)
            .aria_value(headline)
            .size_full()
            .flex()
            .flex_col()
            .gap(HEADER_GAP)
            .px(PANEL_PADDING)
            .py(VERTICAL_PADDING)
            .overflow_hidden();
        if has_columns {
            panel.child(header.child(reading).children(legend)).child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(FACTS_GAP)
                    .child(chart_space)
                    .child(div().flex_none().w(FACTS_WIDTH).child(facts)),
            )
        } else {
            let panel = panel
                .child(header.child(div().flex_1()).child(reading))
                .children(legend)
                .child(chart_space);
            if size.height >= MIN_HEIGHT_FOR_FACTS {
                panel.child(facts)
            } else {
                panel.gap(HEADER_GAP / 2.)
            }
        }
    }
}
