//! The title bar with the commands for the whole window.

use eagle_eye_metrics::HostInfo;
use gpui::{
    Context, Entity, FontWeight, IntoElement, MouseButton, MouseDownEvent, Pixels, Render, Role,
    Subscription, Window, deferred, div, prelude::*, px,
};

use crate::{
    actions::{self, RestoreDefaults, ReturnToLive, ToggleAlerts, TogglePause, ToggleSettings},
    alerts::Alert,
    assets::Icon,
    format,
    history::system_time,
    monitor::Monitor,
    process_list::Column,
    resource::TimeRange,
    settings::{Choice, Settings},
    theme::{ActiveTheme as _, tabular_digits},
    ui::{
        components::{Button, CONTROL_HEIGHT, PANEL_PADDING, control, floating, icon, radio_group},
        layout::TITLE_BAR_HEIGHT,
    },
};

/// The space for the buttons that macOS draws.
const WINDOW_BUTTONS_WIDTH: Pixels = px(86.);
/// A narrower window shows only the name of the chip.
const MIN_WIDTH_FOR_HOST_DETAILS: Pixels = px(1_080.);
/// The number of alerts that the list shows.
const LISTED_ALERTS: usize = 8;

/// A surface that a button in the title bar shows and hides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Popover {
    Alerts,
    Settings,
}

/// Describes the Mac and holds the controls that affect every panel.
pub struct TitleBar {
    monitor: Entity<Monitor>,
    pub(super) popover: Option<Popover>,
    _observation: Subscription,
}

impl TitleBar {
    pub fn new(monitor: Entity<Monitor>, cx: &mut Context<Self>) -> Self {
        let observation = cx.observe(&monitor, |_, _, cx| cx.notify());
        Self {
            monitor,
            popover: None,
            _observation: observation,
        }
    }

    /// Shows `popover` instead of the current one, or hides it.
    pub fn toggle(&mut self, popover: Popover, cx: &mut Context<Self>) {
        self.popover = (self.popover != Some(popover)).then_some(popover);
        cx.notify();
    }

    /// Returns whether a popover was visible.
    pub fn hide_popover(&mut self, cx: &mut Context<Self>) -> bool {
        let was_visible = self.popover.take().is_some();
        if was_visible {
            cx.notify();
        }
        was_visible
    }

    /// Draws a button and its popover.
    fn render_popover(
        &self,
        popover: Popover,
        button: Button,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let is_visible = self.popover == Some(popover);
        let content = is_visible.then(|| match popover {
            Popover::Alerts => self.render_alerts(cx).into_any_element(),
            Popover::Settings => self.render_settings(cx).into_any_element(),
        });
        div()
            .relative()
            .child(button.toggled(is_visible))
            .children(content.map(|content| {
                let surface = div()
                    .id("popover")
                    .occlude()
                    .absolute()
                    .top(CONTROL_HEIGHT + px(8.))
                    .right_0()
                    .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        // The buttons in the title bar change the popover
                        // themselves.
                        if event.position.y > TITLE_BAR_HEIGHT {
                            this.hide_popover(cx);
                        }
                    }))
                    .child(content);
                deferred(surface).with_priority(1)
            }))
    }

    fn render_host(host: &HostInfo, has_details: bool, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let cores = match host.gpu_cores {
            Some(gpu_cores) => format!("{} CPU and {gpu_cores} GPU cores", host.core_count()),
            None => format!("{} CPU cores", host.core_count()),
        };
        let details = format!(
            "{cores}, {} memory, macOS {}",
            format::memory(host.memory),
            host.os_version
        );
        div()
            .flex()
            .items_baseline()
            .gap_2p5()
            .min_w_0()
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(host.chip.clone()),
            )
            .when(has_details, |this| {
                this.child(
                    div()
                        .truncate()
                        .text_size(px(11.5))
                        .text_color(theme.text_muted)
                        .child(details),
                )
            })
    }

    fn render_ranges(&self, cx: &Context<Self>) -> impl IntoElement {
        let monitor = self.monitor.clone();
        radio_group(
            "Time range",
            &TimeRange::ALL,
            self.monitor.read(cx).range(),
            TimeRange::label,
            cx.theme(),
            move |range, cx| monitor.update(cx, |monitor, cx| monitor.set_range(range, cx)),
        )
    }

    fn render_settings(&self, cx: &Context<Self>) -> impl IntoElement {
        let settings = self.monitor.read(cx).settings();
        floating(cx.theme())
            .id("settings")
            .role(Role::Group)
            .aria_label("Settings")
            .w(px(296.))
            .p_3()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.render_setting(
                "Update interval",
                "A short interval shows changes sooner.",
                settings.interval,
                |interval, settings| settings.interval = interval,
                cx,
            ))
            .child(self.render_setting(
                "Chart motion",
                "The charts can move continuously between two samples. They then show each \
                 sample one interval later.",
                settings.motion,
                |motion, settings| settings.motion = motion,
                cx,
            ))
            .child(self.render_setting(
                "Chart lines",
                "Curves look softer. They pass through the same samples.",
                settings.lines,
                |lines, settings| settings.lines = lines,
                cx,
            ))
            .child(
                div()
                    .pt_3()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .text_size(px(11.))
                    .text_color(cx.theme().text_muted)
                    .child("More frames, shorter intervals, and curves use more energy."),
            )
            .child(
                div().flex().child(
                    Button::new("restore-defaults", "Restore defaults")
                        .on_click(actions::dispatch(RestoreDefaults)),
                ),
            )
    }

    fn render_setting<T: Choice>(
        &self,
        name: &'static str,
        explanation: &'static str,
        selected: T,
        change: fn(T, &mut Settings),
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let monitor = self.monitor.clone();
        let options = radio_group(
            name,
            T::ALL,
            selected,
            T::label,
            theme,
            move |choice, cx| {
                monitor.update(cx, |monitor, cx| {
                    let mut settings = monitor.settings();
                    change(choice, &mut settings);
                    monitor.change_settings(settings, cx);
                });
            },
        );
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
            .child(options.ml(px(-8.)))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(theme.text_muted)
                    .child(explanation),
            )
    }

    fn render_alerts(&self, cx: &Context<Self>) -> impl IntoElement {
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
            .id("alerts")
            .role(Role::List)
            .aria_label("Alerts")
            .w(px(320.))
            .p_1p5()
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
        let sort = Column::for_resource(alert.condition.resource()).and_then(actions::sort_by);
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
            .on_click(cx.listener(move |this, _, window, cx| {
                this.hide_popover(cx);
                this.monitor
                    .update(cx, |monitor, cx| monitor.pin(alert.started_at, cx));
                // The table then shows which process caused the alert.
                if let Some(action) = &sort {
                    window.dispatch_action(action.boxed_clone(), cx);
                }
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
}

impl Render for TitleBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let has_details = window.viewport_size().width >= MIN_WIDTH_FOR_HOST_DETAILS;
        let host = monitor
            .host()
            .map(|host| Self::render_host(host, has_details, cx));
        div()
            .id("title-bar")
            .flex()
            .items_center()
            .gap_2()
            .size_full()
            .pl(WINDOW_BUTTONS_WIDTH)
            .pr(PANEL_PADDING)
            .bg(theme.title_bar)
            .border_b_1()
            .border_color(theme.border)
            // GPUI moves the window because the app draws its own title bar.
            .on_mouse_down(MouseButton::Left, |event, window, _| {
                if event.click_count == 2 {
                    window.titlebar_double_click();
                } else {
                    window.start_window_move();
                }
            })
            .child(div().flex_1().min_w_0().children(host))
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
            .child(self.render_popover(
                Popover::Alerts,
                alert_button.on_click(actions::dispatch(ToggleAlerts)),
                cx,
            ))
            .child(
                self.render_popover(
                    Popover::Settings,
                    Button::icon_only("settings", "Settings", Icon::Settings)
                        .on_click(actions::dispatch(ToggleSettings)),
                    cx,
                ),
            )
    }
}
