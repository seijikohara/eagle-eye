//! The chart and the readings of one resource.

use eagle_eye_metrics::Snapshot;
use gpui::{
    AnyElement, Context, Entity, FontWeight, IntoElement, Pixels, Render, Role, SharedString,
    Subscription, Window, div, prelude::*, px, relative,
};

use crate::{
    actions,
    alerts::Severity,
    assets::Icon,
    facts::{Fact, facts},
    format,
    monitor::Monitor,
    process_list::Column,
    resource::Resource,
    theme::{ActiveTheme as _, tabular_digits},
    ui::{
        components::{LevelBar, PANEL_PADDING, Reading, Tooltip, control, icon},
        crosshair::Crosshair,
        layout::Layout,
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

const FACT_LINE_HEIGHT: Pixels = px(17.);
const FACT_DETAIL_HEIGHT: Pixels = px(15.);
const FACT_BAR_HEIGHT: Pixels = px(7.);
const FACT_GAP: Pixels = px(8.);

const CORE_BAR_HEIGHT: Pixels = px(18.);
const CORE_LABEL_HEIGHT: Pixels = px(13.);
/// More cores leave no space for a number below each bar.
const MAX_LABELED_CORES: usize = 8;

/// Shows one resource.
pub struct Panel {
    resource: Resource,
    monitor: Entity<Monitor>,
    pub(super) timeline: Entity<Timeline>,
    _observation: Subscription,
}

impl Panel {
    pub fn new(
        resource: Resource,
        monitor: Entity<Monitor>,
        crosshair: Entity<Crosshair>,
        scroller: Entity<Scroller>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observation = cx.observe(&monitor, |_, _, cx| cx.notify());
        Self {
            resource,
            timeline: cx
                .new(|cx| Timeline::new(resource, monitor.clone(), crosshair, scroller, cx)),
            monitor,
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
        let Some((column, action)) = Column::for_resource(self.resource)
            .and_then(|column| Some((column, actions::sort_by(column)?)))
        else {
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

    /// Shows the value and the color of each part of the chart.
    fn render_legend(&self, snapshot: &Snapshot, cx: &Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        let resource = self.resource;
        let parts = resource.parts();
        (parts.len() > 1).then(|| {
            div()
                .flex()
                .flex_wrap()
                .gap_x_2p5()
                .font_features(tabular_digits())
                .text_size(px(11.5))
                .children(parts.iter().map(|&part| {
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .whitespace_nowrap()
                        .child(
                            div()
                                .size(px(7.))
                                .rounded(px(2.))
                                .bg(theme.series(part.series)),
                        )
                        .child(div().text_color(theme.text_muted).child(part.label))
                        .child(resource.part_value(part, snapshot))
                }))
                .into_any_element()
        })
    }

    /// Shows the process that uses the resource most.
    fn render_leader(&self, snapshot: &Snapshot, cx: &Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        let (name, value) = leader(self.resource, snapshot)?;
        Some(
            div()
                .flex()
                .flex_none()
                .gap_1p5()
                .h(FACT_LINE_HEIGHT)
                .line_height(FACT_LINE_HEIGHT)
                .font_features(tabular_digits())
                .child(div().flex_none().text_color(theme.text_faint).child("Top"))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_color(theme.text_muted)
                        .child(name),
                )
                .child(div().flex_none().child(value))
                .into_any_element(),
        )
    }

    fn render_facts(
        &self,
        facts: Vec<Fact>,
        leader: Option<AnyElement>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(FACT_GAP)
            .children(facts.into_iter().map(|fact| self.render_fact(fact, cx)))
            .children(leader)
    }

    fn render_fact(&self, fact: Fact, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let color = theme.resource(self.resource);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap_2()
                    .h(FACT_LINE_HEIGHT)
                    .line_height(FACT_LINE_HEIGHT)
                    .child(
                        div()
                            .truncate()
                            .text_color(theme.text_muted)
                            .child(fact.label),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_features(tabular_digits())
                            .child(fact.value),
                    ),
            )
            .when_some(fact.level, |this, level| {
                this.child(
                    div()
                        .flex()
                        .items_end()
                        .h(FACT_BAR_HEIGHT)
                        .child(LevelBar { level, color }),
                )
            })
            .when(!fact.cores.is_empty(), |this| {
                this.child(self.render_cores(&fact.cores, cx))
            })
            .when_some(fact.detail, |this, detail| {
                this.child(
                    div()
                        .h(FACT_DETAIL_HEIGHT)
                        .line_height(FACT_DETAIL_HEIGHT)
                        .truncate()
                        .text_size(px(11.))
                        .text_color(theme.text_faint)
                        .child(detail),
                )
            })
    }

    /// Shows one bar for each processor core.
    fn render_cores(&self, cores: &[f32], cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let color = theme.resource(self.resource);
        let has_labels = cores.len() <= MAX_LABELED_CORES;
        div()
            .flex()
            .gap(px(3.))
            .pt(px(3.))
            .children(cores.iter().map(|&load| {
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .h(CORE_BAR_HEIGHT)
                            .rounded(px(2.))
                            .overflow_hidden()
                            .bg(color.opacity(0.12))
                            .child(div().w_full().h(relative(load.clamp(0., 1.))).bg(color)),
                    )
                    .when(has_labels, |this| {
                        this.child(
                            div()
                                .h(CORE_LABEL_HEIGHT)
                                .line_height(CORE_LABEL_HEIGHT)
                                .text_center()
                                .text_size(px(10.))
                                .text_color(theme.text_faint)
                                .font_features(tabular_digits())
                                .child(format!("{:.0}", load * 100.)),
                        )
                    })
            }))
    }
}

/// Returns the height of a reading.
fn fact_height(fact: &Fact) -> Pixels {
    let optional = |is_shown, height| if is_shown { height } else { px(0.) };
    let cores = px(3.)
        + CORE_BAR_HEIGHT
        + optional(fact.cores.len() <= MAX_LABELED_CORES, CORE_LABEL_HEIGHT);
    FACT_LINE_HEIGHT
        + optional(fact.level.is_some(), FACT_BAR_HEIGHT)
        + optional(!fact.cores.is_empty(), cores)
        + optional(fact.detail.is_some(), FACT_DETAIL_HEIGHT)
}

/// Returns the readings that fit into `height`.
///
/// If the space is not sufficient, the readings first lose their details. Then
/// the least important readings disappear.
fn fitting(mut facts: Vec<Fact>, height: Pixels) -> Vec<Fact> {
    let count = |facts: &[Fact]| {
        let mut used = -FACT_GAP;
        facts
            .iter()
            .take_while(|fact| {
                used += FACT_GAP + fact_height(fact);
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

impl Render for Panel {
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
            .and_then(|snapshot| self.render_legend(snapshot, cx));
        let leader = monitor
            .snapshot()
            .and_then(|snapshot| self.render_leader(snapshot, cx));
        let mut facts_height = if has_columns {
            body_height
        } else {
            body_height * FACTS_SHARE
        };
        if leader.is_some() {
            facts_height -= FACT_LINE_HEIGHT + FACT_GAP;
        }
        let facts = self.render_facts(fitting(facts, facts_height), leader, cx);
        let chart = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.timeline.clone());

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
            panel
                .child(
                    header
                        .child(reading)
                        .children(legend.map(|legend| div().flex_none().child(legend))),
                )
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .gap(FACTS_GAP)
                        .child(chart)
                        .child(div().flex_none().w(FACTS_WIDTH).child(facts)),
                )
        } else {
            let panel = panel
                .child(header.child(div().flex_1()).child(reading))
                .children(legend)
                .child(chart);
            if size.height >= MIN_HEIGHT_FOR_FACTS {
                panel.child(facts)
            } else {
                panel.gap(HEADER_GAP / 2.)
            }
        }
    }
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
        let height = (FACT_LINE_HEIGHT + FACT_DETAIL_HEIGHT) * 2. + FACT_GAP;
        let facts = fitting(vec![fact("a"), fact("b")], height);
        assert!(facts.iter().all(|fact| fact.detail.is_some()));
        assert_eq!(labels(&facts), ["a", "b"]);
    }

    #[test]
    fn details_disappear_before_readings() {
        let height = FACT_LINE_HEIGHT * 2. + FACT_GAP;
        let facts = fitting(vec![fact("a"), fact("b"), fact("c")], height);
        assert!(facts.iter().all(|fact| fact.detail.is_none()));
        assert_eq!(labels(&facts), ["a", "b"]);
    }

    #[test]
    fn a_tiny_panel_shows_no_readings() {
        assert!(fitting(vec![fact("a")], px(0.)).is_empty());
    }
}
