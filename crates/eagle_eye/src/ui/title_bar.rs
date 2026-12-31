//! The title bar with the commands for the whole window.

use std::rc::Rc;

use eagle_eye_metrics::HostInfo;
use gpui_kit::{
    App, Context, Div, Entity, FontWeight, Hsla, IntoElement, MouseButton, MouseDownEvent, Pixels,
    Render, Role, SharedString, Stateful, Subscription, Window,
    component::{ActiveTheme as _, ThemeStyled as _},
    deferred, div,
    prelude::*,
    px,
};

use crate::{
    actions::{
        self, RestoreDefaults, ReturnToLive, SortBy, ToggleAlerts, TogglePause, ToggleSettings,
    },
    alerts::{Alert, Condition},
    assets::Icon,
    facts::host_summary,
    format,
    history::system_time,
    login_item::{self, LoginItem, MainApp, Status},
    monitor::Monitor,
    process_list::Column,
    resource::TimeRange,
    settings::{Choice, Settings, switch_label},
    theme::{CAPTION, DrawingColors as _, tabular_digits},
    ui::{
        components::{Button, CONTROL_HEIGHT, PANEL_PADDING, control, icon, radio_group},
        layout::TITLE_BAR_HEIGHT,
    },
};

/// The space for the buttons that macOS draws.
const WINDOW_BUTTONS_WIDTH: Pixels = px(86.);
/// The number of alerts that the list shows.
const LISTED_ALERTS: usize = 8;

/// The name of the setting that starts the app at login.
pub(super) const LOGIN_ITEM_NAME: &str = "Start at login";

/// The name of the control that selects a part of the settings.
pub(super) const SECTIONS_NAME: &str = "Section";

/// A surface that a button in the title bar shows and hides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Popover {
    Alerts,
    Settings,
}

/// A part of the settings. All settings together are too high for a small window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsSection {
    #[default]
    General,
    Alerts,
}

impl SettingsSection {
    fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Alerts => "Alerts",
        }
    }
}

/// Describes the Mac and holds the controls that affect every panel.
pub struct TitleBar {
    monitor: Entity<Monitor>,
    pub(super) popover: Option<Popover>,
    pub(super) section: SettingsSection,
    pub(super) login_item: Rc<dyn LoginItem>,
    /// The status of the login item when the settings last read it.
    pub(super) login_status: Status,
    /// The reason why the last change of the login item failed.
    pub(super) login_error: Option<SharedString>,
    _observation: Subscription,
}

impl TitleBar {
    pub fn new(monitor: Entity<Monitor>, cx: &mut Context<Self>) -> Self {
        let observation = cx.observe(&monitor, |_, _, cx| cx.notify());
        Self {
            monitor,
            popover: None,
            section: SettingsSection::default(),
            login_item: Rc::new(MainApp),
            login_status: Status::default(),
            login_error: None,
            _observation: observation,
        }
    }

    /// Shows `popover` instead of the current one, or hides it.
    pub fn toggle(&mut self, popover: Popover, cx: &mut Context<Self>) {
        if self.popover == Some(popover) {
            self.hide_popover(cx);
        } else {
            self.show(popover, cx);
        }
    }

    pub fn show(&mut self, popover: Popover, cx: &mut Context<Self>) {
        self.popover = Some(popover);
        self.login_error = None;
        self.update_login_status(cx);
        cx.notify();
    }

    /// Reads the status of the login item again if the settings are visible.
    /// The user can change the status in the System Settings.
    pub fn update_login_status(&mut self, cx: &mut Context<Self>) {
        if self.popover == Some(Popover::Settings) {
            self.login_status = self.login_item.status();
            cx.notify();
        }
    }

    /// Changes whether macOS starts the app when the user logs in.
    pub fn change_login_item(&mut self, is_enabled: bool, cx: &mut Context<Self>) {
        self.login_error = login_item::change(&*self.login_item, is_enabled)
            .inspect_err(|error| log::warn!("Cannot change the login item: {error}"))
            .err()
            .map(SharedString::from);
        self.login_status = self.login_item.status();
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

    fn render_host(host: &HostInfo, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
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
            .child(
                div()
                    .truncate()
                    .text_size(CAPTION)
                    .text_color(theme.muted_foreground)
                    .child(host_summary(host)),
            )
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
        let title_bar = cx.weak_entity();
        let sections = radio_group(
            SECTIONS_NAME,
            &[SettingsSection::General, SettingsSection::Alerts],
            self.section,
            SettingsSection::label,
            cx.theme(),
            move |section, cx| {
                title_bar
                    .update(cx, |this, cx| {
                        this.section = section;
                        cx.notify();
                    })
                    .ok();
            },
        );
        let settings = div()
            .popover_style(cx)
            .id("settings")
            .debug_selector(|| "settings".to_owned())
            .role(Role::Group)
            .aria_label("Settings")
            .w(px(296.))
            .p_3()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                sections
                    .debug_selector(|| SECTIONS_NAME.to_owned())
                    .ml(px(-8.)),
            );
        match self.section {
            SettingsSection::General => self.render_general_settings(settings, cx),
            SettingsSection::Alerts => self.render_alert_settings(settings, cx),
        }
        .child(
            div().flex().child(
                Button::new("restore-defaults", "Restore defaults")
                    .on_click(actions::dispatch(RestoreDefaults)),
            ),
        )
    }

    fn render_general_settings(&self, surface: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        let settings = self.monitor.read(cx).settings();
        surface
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
                    .text_size(CAPTION)
                    .text_color(cx.theme().muted_foreground)
                    .child("More frames, shorter intervals, and curves use more energy."),
            )
            .child(self.render_login_item(cx))
    }

    fn render_alert_settings(&self, surface: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        let settings = self.monitor.read(cx).settings().alerts;
        let muted = cx.theme().muted_foreground;
        surface
            .child(
                self.render_alert_switch(Condition::CpuLoad, cx)
                    .child(limit_row(
                        "CPU threshold",
                        self.setting_options(
                            "CPU threshold",
                            settings.cpu,
                            |cpu, settings| settings.alerts.cpu = cpu,
                            cx,
                        ),
                        muted,
                    )),
            )
            .child(
                self.render_alert_switch(Condition::GpuLoad, cx)
                    .child(limit_row(
                        "GPU threshold",
                        self.setting_options(
                            "GPU threshold",
                            settings.gpu,
                            |gpu, settings| settings.alerts.gpu = gpu,
                            cx,
                        ),
                        muted,
                    )),
            )
            .child(self.render_setting(
                "Busy time",
                "A high CPU or GPU load must last for the busy time before an alert starts.",
                settings.busy_time,
                |busy_time, settings| settings.alerts.busy_time = busy_time,
                cx,
            ))
            .child(self.render_alert_switch(Condition::MemoryPressure, cx))
            .child(
                self.render_alert_switch(Condition::VolumeSpace, cx)
                    .child(limit_row(
                        "Available space",
                        self.setting_options(
                            "Available space",
                            settings.volume,
                            |volume, settings| settings.alerts.volume = volume,
                            cx,
                        ),
                        muted,
                    )),
            )
            .child(self.render_alert_switch(Condition::Heat, cx))
            .child(
                self.render_alert_switch(Condition::BatteryCharge, cx)
                    .child(limit_row(
                        "Remaining charge",
                        self.setting_options(
                            "Remaining charge",
                            settings.battery,
                            |battery, settings| settings.alerts.battery = battery,
                            cx,
                        ),
                        muted,
                    )),
            )
    }

    /// Creates the switch of an alert. The limit of the alert can follow below.
    fn render_alert_switch(&self, condition: Condition, cx: &Context<Self>) -> Div {
        let name = condition.label();
        let monitor = self.monitor.clone();
        let options = radio_group(
            name,
            &[false, true],
            self.monitor.read(cx).settings().alerts.is_on(condition),
            switch_label,
            cx.theme(),
            move |is_on, cx| {
                change_settings(&monitor, cx, |settings| {
                    settings.alerts.switch(condition, is_on);
                });
            },
        )
        .debug_selector(|| name.to_owned());
        div().flex().flex_col().child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                .child(options),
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
        let options = self.setting_options(name, selected, change, cx);
        labeled_options(name, options, explanation, cx.theme().muted_foreground)
    }

    fn setting_options<T: Choice>(
        &self,
        name: &'static str,
        selected: T,
        change: fn(T, &mut Settings),
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let monitor = self.monitor.clone();
        radio_group(
            name,
            T::ALL,
            selected,
            T::label,
            cx.theme(),
            move |choice, cx| {
                change_settings(&monitor, cx, |settings| change(choice, settings));
            },
        )
        .debug_selector(|| name.to_owned())
    }

    fn render_login_item(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let title_bar = cx.weak_entity();
        let options = radio_group(
            LOGIN_ITEM_NAME,
            &[false, true],
            self.login_status == Status::On,
            switch_label,
            theme,
            move |is_enabled, cx| {
                title_bar
                    .update(cx, |this, cx| this.change_login_item(is_enabled, cx))
                    .ok();
            },
        )
        .debug_selector(|| LOGIN_ITEM_NAME.to_owned());
        let (explanation, color) = match (&self.login_error, self.login_status) {
            (Some(error), _) => (error.clone(), theme.danger),
            (None, Status::Blocked) => (
                "The System Settings block the start. Select On to open them, and allow \
                 Eagle Eye there."
                    .into(),
                theme.muted_foreground,
            ),
            (None, Status::Off | Status::On) => (
                "macOS starts Eagle Eye when you log in.".into(),
                theme.muted_foreground,
            ),
        };
        labeled_options(LOGIN_ITEM_NAME, options, explanation, color)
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
        div()
            .popover_style(cx)
            .id("alerts")
            .role(Role::List)
            .aria_label("Alerts")
            .w(px(320.))
            .p_1p5()
            .when(alerts.is_empty(), |this| {
                this.child(
                    div()
                        .p_2()
                        .text_color(theme.muted_foreground)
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
        let sort = SortBy(Column::for_resource(alert.condition.resource()));
        let hover = theme.list_hover;
        let (mark, period) = match alert.ended_at {
            None => (
                icon(Icon::Warning, theme.severity(alert.severity)),
                format!("Since {}", format::clock(system_time(alert.started_at))),
            ),
            Some(ended_at) => (
                icon(Icon::Check, theme.faint()),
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
                window.dispatch_action(Box::new(sort), cx);
            }))
            .child(div().pt(px(2.)).child(mark))
            .child(
                div().flex_1().child(alert.message).child(
                    div()
                        .text_size(CAPTION)
                        .text_color(theme.muted_foreground)
                        .font_features(tabular_digits())
                        .child(period),
                ),
            )
    }
}

fn change_settings(monitor: &Entity<Monitor>, cx: &mut App, change: impl FnOnce(&mut Settings)) {
    monitor.update(cx, |monitor, cx| {
        let mut settings = monitor.settings();
        change(&mut settings);
        monitor.change_settings(settings, cx);
    });
}

/// Creates a line with the options for the limit of an alert.
fn limit_row(name: &'static str, options: Stateful<Div>, text_color: Hsla) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(div().text_size(CAPTION).text_color(text_color).child(name))
        .child(options)
}

/// Creates a setting: its name, its options, and a small text below them.
fn labeled_options(
    name: &'static str,
    options: Stateful<Div>,
    text: impl Into<SharedString>,
    text_color: Hsla,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
        .child(options.ml(px(-8.)))
        .child(
            div()
                .text_size(CAPTION)
                .text_color(text_color)
                .child(text.into()),
        )
}

impl Render for TitleBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let host = monitor.host().map(|host| Self::render_host(host, cx));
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
                        .text_color(theme.muted_foreground)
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
