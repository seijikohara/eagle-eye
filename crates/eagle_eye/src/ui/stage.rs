//! The focused resource in full detail.

use gpui::{
    AnyElement, Context, Entity, FontWeight, IntoElement, MouseButton, Pixels, Render, Role,
    Subscription, Toggled, Window, deferred, div, prelude::*, px,
};

use crate::{
    actions::{self, ReturnToLive, ToggleAlerts, TogglePause},
    alerts::Alert,
    assets::Icon,
    facts::{Fact, facts},
    format,
    history::system_time,
    monitor::Monitor,
    resource::{Resource, TimeRange},
    theme::{ActiveTheme as _, tabular_digits},
    ui::{
        components::{
            Button, CONTROL_HEIGHT, LevelBar, Reading, STAGE_PADDING, control, floating, icon,
        },
        timeline::Timeline,
    },
};

/// The height of the area that replaces the title bar.
pub const TITLE_BAR_HEIGHT: Pixels = px(44.);
const FACTS_WIDTH: Pixels = px(216.);
/// The number of alerts that the list shows.
const LISTED_ALERTS: usize = 8;

/// Shows the chart and the readings of the focused resource.
pub struct Stage {
    monitor: Entity<Monitor>,
    timeline: Entity<Timeline>,
    shows_alerts: bool,
    _observation: Subscription,
}

impl Stage {
    pub fn new(monitor: Entity<Monitor>, cx: &mut Context<Self>) -> Self {
        let observation = cx.observe(&monitor, |_, _, cx| cx.notify());
        Self {
            timeline: cx.new(|cx| Timeline::new(monitor.clone(), cx)),
            monitor,
            shows_alerts: false,
            _observation: observation,
        }
    }

    pub fn toggle_alerts(&mut self, cx: &mut Context<Self>) {
        self.shows_alerts = !self.shows_alerts;
        cx.notify();
    }

    fn hide_alerts(&mut self, cx: &mut Context<Self>) {
        if self.shows_alerts {
            self.shows_alerts = false;
            cx.notify();
        }
    }

    fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let monitor = self.monitor.read(cx);
        let theme = cx.theme();
        let pinned = monitor.pinned_time();
        let active_alerts = monitor
            .alerts()
            .iter()
            .filter(|alert| alert.ended_at.is_none());
        let severity = active_alerts.map(|alert| alert.severity).max();
        let alert_button = match severity {
            Some(severity) => {
                Button::icon_only("alerts", "Show alerts, some are active", Icon::Warning)
                    .icon_color(theme.severity(severity))
            }
            None => Button::icon_only("alerts", "Show alerts", Icon::Bell),
        };
        div()
            .id("title-bar")
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(TITLE_BAR_HEIGHT)
            .px(STAGE_PADDING)
            // GPUI moves the window because the app draws its own title bar.
            .on_mouse_down(MouseButton::Left, |event, window, _| {
                if event.click_count == 2 {
                    window.titlebar_double_click();
                } else {
                    window.start_window_move();
                }
            })
            .child(
                div()
                    .flex_1()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(monitor.focus().label()),
            )
            .when_some(pinned, |this, time| {
                this.child(
                    div()
                        .text_color(theme.text_muted)
                        .font_features(tabular_digits())
                        .child(format!("Paused at {}", format::clock(system_time(time)))),
                )
                .child(
                    Button::new("return-to-live", "Return to live")
                        .icon(Icon::Play)
                        .on_click(actions::dispatch(ReturnToLive)),
                )
            })
            .when(pinned.is_none(), |this| {
                this.child(
                    Button::icon_only("pause", "Pause", Icon::Pause)
                        .on_click(actions::dispatch(TogglePause)),
                )
            })
            .child(self.render_ranges(cx))
            .child(
                div()
                    .relative()
                    .child(
                        alert_button
                            .toggled(self.shows_alerts)
                            .on_click(actions::dispatch(ToggleAlerts)),
                    )
                    .when(self.shows_alerts, |this| {
                        this.child(deferred(self.render_alerts(cx)).with_priority(1))
                    }),
            )
    }

    fn render_ranges(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let selected = self.monitor.read(cx).range();
        let (raised, hover) = (theme.raised, theme.hover);
        div()
            .id("time-range")
            .role(Role::RadioGroup)
            .aria_label("Time range")
            .flex()
            .gap_0p5()
            .children(TimeRange::ALL.map(|range| {
                let is_selected = range == selected;
                control(range.label(), Role::RadioButton, range.label(), theme)
                    .aria_toggled(Toggled::from(is_selected))
                    .flex()
                    .items_center()
                    .h(CONTROL_HEIGHT)
                    .px_2()
                    .rounded(px(6.))
                    .text_color(if is_selected {
                        theme.text
                    } else {
                        theme.text_muted
                    })
                    .map(|this| {
                        if is_selected {
                            this.bg(raised)
                        } else {
                            this.hover(move |style| style.bg(hover))
                        }
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.monitor
                            .update(cx, |monitor, cx| monitor.set_range(range, cx));
                    }))
                    .child(range.label())
            }))
    }

    fn render_alerts(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let alerts: Vec<_> = self
            .monitor
            .read(cx)
            .alerts()
            .iter()
            .take(LISTED_ALERTS)
            .cloned()
            .collect();
        floating(theme)
            .id("alert-list")
            .role(Role::List)
            .aria_label("Alerts")
            .occlude()
            .absolute()
            .top(CONTROL_HEIGHT + px(8.))
            .right_0()
            .w(px(320.))
            .p_1p5()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.hide_alerts(cx)))
            .when(alerts.is_empty(), |this| {
                this.child(
                    div()
                        .p_2()
                        .text_color(theme.text_muted)
                        .child("No alerts since Eagle Eye started."),
                )
            })
            .children(
                alerts
                    .into_iter()
                    .enumerate()
                    .map(|(index, alert)| self.render_alert(index, alert, cx)),
            )
    }

    fn render_alert(&self, index: usize, alert: Alert, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let resource = alert.condition.resource();
        let hover = theme.hover;
        let (mark, period) = match alert.ended_at {
            None => (
                icon(Icon::Warning, theme.severity(alert.severity)),
                format!("Since {}", format::clock(system_time(alert.started_at))),
            ),
            Some(ended_at) => (
                icon(Icon::Check, theme.text_faint),
                format!(
                    "{} to {}",
                    format::clock(system_time(alert.started_at)),
                    format::clock(system_time(ended_at))
                ),
            ),
        };
        let label = format!("{}, {period}", alert.message);
        control(("alert", index), Role::ListItem, label, theme)
            .flex()
            .gap_2()
            .p_2()
            .rounded(px(5.))
            .hover(move |style| style.bg(hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.hide_alerts(cx);
                this.monitor.update(cx, |monitor, cx| {
                    monitor.set_focus(resource, cx);
                    monitor.pin(alert.started_at, cx);
                });
            }))
            .child(div().pt(px(2.)).child(mark))
            .child(
                div().flex_1().child(alert.message).child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme.text_muted)
                        .font_features(tabular_digits())
                        .child(period),
                ),
            )
    }

    /// Shows the most important reading next to the legend of the chart.
    fn render_summary(&self, resource: Resource, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        let snapshot = self.monitor.read(cx).snapshot()?;
        let legend = resource.parts().iter().map(|&part| {
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .size(px(8.))
                        .rounded(px(2.))
                        .bg(theme.series(part.series)),
                )
                .child(div().text_color(theme.text_muted).child(part.label))
                .child(resource.part_value(part, snapshot))
        });
        Some(
            div()
                .flex()
                .items_end()
                .gap_5()
                .child(Reading {
                    text: resource.headline(snapshot),
                    size: px(52.),
                    color: theme.text,
                })
                .when(resource.parts().len() > 1, |this| {
                    this.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_x_4()
                            .gap_y_1()
                            .pb_1()
                            .font_features(tabular_digits())
                            .children(legend),
                    )
                })
                .into_any_element(),
        )
    }

    fn render_facts(&self, resource: Resource, cx: &mut Context<Self>) -> impl IntoElement {
        let monitor = self.monitor.read(cx);
        let facts = match (monitor.snapshot(), monitor.host()) {
            (Some(snapshot), Some(host)) => facts(resource, snapshot, host),
            _ => Vec::new(),
        };
        let color = cx.theme().resource(resource);
        div()
            .id("facts")
            .flex()
            .flex_col()
            .flex_none()
            .gap_3()
            .w(FACTS_WIDTH)
            .h_full()
            .overflow_y_scroll()
            .children(
                facts
                    .into_iter()
                    .map(|fact| self.render_fact(fact, color, cx)),
            )
    }

    fn render_fact(
        &self,
        fact: Fact,
        color: gpui::Hsla,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap_2()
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
                this.child(LevelBar { level, color })
            })
            .when_some(fact.detail, |this, detail| {
                this.child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme.text_faint)
                        .child(detail),
                )
            })
    }
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let resource = self.monitor.read(cx).focus();
        let is_waiting = self.monitor.read(cx).snapshot().is_none();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.render_title_bar(cx))
            .when(is_waiting, |this| {
                this.child(
                    div()
                        .flex_1()
                        .px(STAGE_PADDING)
                        .text_color(cx.theme().text_muted)
                        .child("Taking the first measurement…"),
                )
            })
            .when(!is_waiting, |this| {
                this.child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .gap_4()
                        .px(STAGE_PADDING)
                        .pb_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap_4()
                                .children(self.render_summary(resource, cx))
                                .child(div().flex_1().min_h_0().child(self.timeline.clone())),
                        )
                        .child(self.render_facts(resource, cx)),
                )
            })
    }
}
