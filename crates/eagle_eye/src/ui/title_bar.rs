//! The title bar with the commands for the whole window.

use std::rc::Rc;

use eagle_eye_metrics::HostInfo;
use gpui_kit::{
    Anchor, App, Context, Div, ElementId, Entity, FontWeight, Hsla, IntoElement, KeyDownEvent,
    Pixels, Render, Role, SharedString, Stateful, Subscription, TestSupportExt as _, Text, Window,
    base::actions::Confirm,
    component::{
        ActiveTheme as _, Icon, Sizable as _, TitleBar as KitTitleBar,
        button::{Button, ButtonVariants as _},
        empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle},
        popover::Popover as KitPopover,
        radio::{Radio, RadioGroup},
        separator::Separator,
        switch::Switch,
        tab::TabBar,
    },
    div,
    prelude::*,
    px, text,
};

use crate::{
    actions::{self, POPOVER_BUTTON_CONTEXT, RestoreDefaults, ReturnToLive, SortBy, TogglePause},
    alerts::{Alert, Condition, Severity},
    assets::IconName,
    facts::host_summary,
    format,
    history::{Millis, system_time},
    login_item::{self, LoginItem, MainApp, Status},
    monitor::Monitor,
    process_list::Column,
    resource::TimeRange,
    settings::{Choice, Settings},
    theme::{BODY, CAPTION, DrawingColors as _, tabular_digits},
    ui::{
        components::{CHOICES_CONTEXT, PANEL_PADDING, control, controls},
        layout::TITLE_BAR_HEIGHT,
    },
};

/// The space for the buttons that macOS draws.
const WINDOW_BUTTONS_WIDTH: Pixels = px(86.);
/// The number of alerts that the list shows.
const LISTED_ALERTS: usize = 8;

/// The name of the setting that starts the app at login.
pub(super) const LOGIN_ITEM_NAME: &str = "Start at login";

const SETTINGS_WIDTH: Pixels = px(460.);
const ALERTS_WIDTH: Pixels = px(320.);

/// A surface that a button in the title bar shows and hides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Popover {
    Alerts,
    Settings,
}

impl Popover {
    fn name(self) -> &'static str {
        match self {
            Self::Alerts => "alerts-popover",
            Self::Settings => "settings-popover",
        }
    }
}

/// A part of the settings. All settings together are too high for a small window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsSection {
    #[default]
    General,
    Alerts,
}

impl SettingsSection {
    const ALL: [Self; 2] = [Self::General, Self::Alerts];

    fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Alerts => "Alerts",
        }
    }
}

/// The parts of the monitor that the title bar shows. Most samples change none of
/// them, so the title bar needs no new frame.
#[derive(Clone, Debug, Default, PartialEq)]
struct Shown {
    has_host: bool,
    pinned: Option<Millis>,
    range: TimeRange,
    settings: Settings,
    /// The highest severity of the active alerts.
    severity: Option<Severity>,
    /// The latest alerts.
    alerts: Vec<Alert>,
}

impl Shown {
    fn new(monitor: &Monitor) -> Self {
        let alerts = monitor.alerts();
        let active = alerts.iter().filter(|alert| alert.ended_at.is_none());
        Self {
            has_host: monitor.host().is_some(),
            pinned: monitor.pinned_time(),
            range: monitor.range(),
            settings: monitor.settings(),
            severity: active.map(|alert| alert.severity).max(),
            alerts: alerts.iter().take(LISTED_ALERTS).cloned().collect(),
        }
    }
}

/// Describes the Mac and holds the controls that affect every panel.
pub struct TitleBar {
    monitor: Entity<Monitor>,
    shown: Shown,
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
        let observation = cx.observe(&monitor, |this, monitor, cx| {
            let shown = Shown::new(monitor.read(cx));
            if this.shown != shown {
                this.shown = shown;
                cx.notify();
            }
        });
        Self {
            shown: Shown::new(monitor.read(cx)),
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

    /// Creates a button with its popover.
    fn render_popover(
        &self,
        popover: Popover,
        button: Button,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let is_visible = self.popover == Some(popover);
        let (title_bar, content) = (cx.weak_entity(), cx.entity());
        let popover = KitPopover::new(popover.name())
            .anchor(Anchor::TopRight)
            .open(is_visible)
            .on_open_change(move |&is_open, _, cx| {
                title_bar
                    .update(cx, |this, cx| {
                        if is_open {
                            this.show(popover, cx);
                        } else if this.popover == Some(popover) {
                            this.hide_popover(cx);
                        }
                    })
                    .ok();
            })
            // The keys of the window, such as Space for the pause, work while a
            // popover is visible. The keyboard focus therefore stays in its place.
            .when_some(window.focused(cx), |this, focus| this.track_focus(&focus))
            .trigger(button.ghost().small().toggled(is_visible))
            .content(move |_, _, cx| {
                content.update(cx, |this, cx| match popover {
                    Popover::Alerts => this.render_alerts(cx).into_any_element(),
                    Popover::Settings => this.render_settings(cx).into_any_element(),
                })
            });
        div()
            .flex_none()
            .on_key_down(press_popover_button)
            .child(popover)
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
                    .child(text!(host.chip.clone())),
            )
            .child(
                div()
                    .truncate()
                    .text_size(CAPTION)
                    .text_color(theme.muted_foreground)
                    .child(text!(host_summary(host))),
            )
    }

    fn render_ranges(&self) -> impl IntoElement {
        let monitor = self.monitor.clone();
        choices("Time range").child(
            TabBar::new("time-ranges")
                .segmented()
                .small()
                .selected_index(index_of(&TimeRange::ALL, self.shown.range))
                .on_click(move |&index, _, cx| {
                    monitor.update(cx, |monitor, cx| {
                        monitor.set_range(TimeRange::ALL[index], cx);
                    });
                })
                .children(TimeRange::ALL.map(TimeRange::label)),
        )
    }

    fn render_settings(&self, cx: &Context<Self>) -> impl IntoElement {
        let sections = choices("Section").flex().child(
            TabBar::new("sections")
                .segmented()
                .small()
                .selected_index(index_of(&SettingsSection::ALL, self.section))
                .on_click(cx.listener(|this, &index: &usize, _, cx| {
                    this.section = SettingsSection::ALL[index];
                    cx.notify();
                }))
                .children(SettingsSection::ALL.map(SettingsSection::label)),
        );
        let settings = div()
            .id("settings")
            .role(Role::Group)
            .aria_label("Settings")
            .w(SETTINGS_WIDTH)
            .flex()
            .flex_col()
            .gap_3()
            .text_size(BODY)
            .child(sections);
        match self.section {
            SettingsSection::General => self.render_general_settings(settings, cx),
            SettingsSection::Alerts => self.render_alert_settings(settings, cx),
        }
        .child(
            div().flex().child(
                Button::new("restore-defaults")
                    .outline()
                    .small()
                    .label("Restore defaults")
                    .on_click(actions::dispatch(RestoreDefaults)),
            ),
        )
        .test_support()
    }

    fn render_general_settings(&self, surface: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        let settings = self.shown.settings;
        let muted = cx.theme().muted_foreground;
        surface
            .child(setting(
                "Update interval",
                Some(("A short interval shows changes sooner.".into(), muted)),
                self.setting_options(
                    "Update interval",
                    settings.interval,
                    |interval, settings| settings.interval = interval,
                ),
            ))
            .child(setting(
                "Chart motion",
                Some((
                    "The charts can move continuously between two samples. They then show each \
                     sample one interval later."
                        .into(),
                    muted,
                )),
                self.setting_options("Chart motion", settings.motion, |motion, settings| {
                    settings.motion = motion;
                }),
            ))
            .child(setting(
                "Chart lines",
                Some((
                    "Curves look softer. They pass through the same samples.".into(),
                    muted,
                )),
                self.setting_options("Chart lines", settings.lines, |lines, settings| {
                    settings.lines = lines;
                }),
            ))
            .child(div().text_size(CAPTION).text_color(muted).child(text!(
                "More frames, shorter intervals, and curves use more energy."
            )))
            .child(Separator::horizontal())
            .child(self.render_login_item(cx))
    }

    fn render_alert_settings(&self, surface: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        let settings = self.shown.settings.alerts;
        let muted = cx.theme().muted_foreground;
        let limit = |name, options| limit_row(name, options, muted);
        surface
            .child(self.render_alert_switch(Condition::CpuLoad).child(limit(
                "CPU threshold",
                self.setting_options("CPU threshold", settings.cpu, |cpu, settings| {
                    settings.alerts.cpu = cpu;
                }),
            )))
            .child(self.render_alert_switch(Condition::GpuLoad).child(limit(
                "GPU threshold",
                self.setting_options("GPU threshold", settings.gpu, |gpu, settings| {
                    settings.alerts.gpu = gpu;
                }),
            )))
            .child(setting(
                "Busy time",
                Some((
                    "A high CPU or GPU load must last for the busy time before an alert starts."
                        .into(),
                    muted,
                )),
                self.setting_options("Busy time", settings.busy_time, |busy_time, settings| {
                    settings.alerts.busy_time = busy_time;
                }),
            ))
            .child(self.render_alert_switch(Condition::MemoryPressure))
            .child(
                self.render_alert_switch(Condition::VolumeSpace)
                    .child(limit(
                        "Available space",
                        self.setting_options(
                            "Available space",
                            settings.volume,
                            |volume, settings| settings.alerts.volume = volume,
                        ),
                    )),
            )
            .child(self.render_alert_switch(Condition::Heat))
            .child(
                self.render_alert_switch(Condition::BatteryCharge)
                    .child(limit(
                        "Remaining charge",
                        self.setting_options(
                            "Remaining charge",
                            settings.battery,
                            |battery, settings| settings.alerts.battery = battery,
                        ),
                    )),
            )
    }

    /// Creates the switch of an alert. The limit of the alert can follow below.
    fn render_alert_switch(&self, condition: Condition) -> Div {
        let name = condition.label();
        let monitor = self.monitor.clone();
        let switch = Switch::new(name)
            .small()
            .accessibility_label(name)
            .checked(self.shown.settings.alerts.is_on(condition))
            .on_click(move |&is_on, _, cx| {
                change_settings(&monitor, cx, |settings| {
                    settings.alerts.switch(condition, is_on);
                });
            });
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(setting(name, None, switch))
    }

    /// Creates the options of a setting. Exactly one option is selected.
    fn setting_options<T: Choice>(
        &self,
        name: &'static str,
        selected: T,
        change: fn(T, &mut Settings),
    ) -> Stateful<Div> {
        let monitor = self.monitor.clone();
        choices(name).child(
            RadioGroup::horizontal("options")
                .selected_index(Some(index_of(T::ALL, selected)))
                .on_click(move |&index, _, cx| {
                    change_settings(&monitor, cx, |settings| change(T::ALL[index], settings));
                })
                .children(T::ALL.iter().map(|choice| {
                    let label = choice.label();
                    Radio::new(label).small().label(label)
                })),
        )
    }

    fn render_login_item(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let switch = Switch::new(LOGIN_ITEM_NAME)
            .small()
            .accessibility_label(LOGIN_ITEM_NAME)
            .checked(self.login_status == Status::On)
            .on_click(cx.listener(|this, &is_enabled: &bool, _, cx| {
                this.change_login_item(is_enabled, cx);
            }));
        let explanation = match (&self.login_error, self.login_status) {
            (Some(error), _) => (error.clone(), theme.danger),
            (None, Status::Blocked) => (
                "The System Settings block the start. Turn on the switch to open them, and \
                 allow Eagle Eye there."
                    .into(),
                theme.muted_foreground,
            ),
            (None, Status::Off | Status::On) => (
                "macOS starts Eagle Eye when you log in.".into(),
                theme.muted_foreground,
            ),
        };
        setting(LOGIN_ITEM_NAME, Some(explanation), switch)
    }

    fn render_alerts(&self, cx: &Context<Self>) -> impl IntoElement {
        let alerts = self.shown.alerts.clone();
        div()
            .id("alert-list")
            .role(Role::List)
            .aria_label("Alerts")
            .w(ALERTS_WIDTH)
            .text_size(BODY)
            .when(alerts.is_empty(), |this| {
                this.child(
                    Empty::new().header(
                        EmptyHeader::new()
                            .title(EmptyTitle::new().child(text!("No alerts")))
                            .description(EmptyDescription::new().child(text!(
                                "Eagle Eye found no unusual condition since its start."
                            ))),
                    ),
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
                Icon::new(IconName::TriangleAlert)
                    .small()
                    .text_color(theme.severity(alert.severity)),
                format!("Since {}", format::clock(system_time(alert.started_at))),
            ),
            Some(ended_at) => (
                Icon::new(IconName::Check).small().text_color(theme.faint()),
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

/// Creates the area for a group of options that uses the arrow keys itself.
/// Screen readers announce `name`.
///
/// The options take the keyboard focus on a click. The area returns the focus, so
/// the arrow keys continue to move the marked time.
fn choices(name: &'static str) -> Stateful<Div> {
    div()
        .id(name)
        .role(Role::Group)
        .aria_label(name)
        .key_context(CHOICES_CONTEXT)
        .capture_any_mouse_down(|_, window, cx| {
            let focus = window.focused(cx);
            window.defer(cx, move |window, cx| match focus {
                Some(focus) => window.focus(&focus, cx),
                None => window.blur(cx),
            });
        })
}

/// Opens or closes the popover of the button with the keyboard focus. The repetitions
/// of a key that the user holds have no effect.
fn press_popover_button(event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
    let keystroke = &event.keystroke;
    let is_click = matches!(keystroke.key.as_str(), "enter" | "space");
    // The content of the popover is also inside the area, and uses the keys itself.
    let contexts = window.context_stack();
    let is_button_focused =
        (contexts.last()).is_some_and(|context| context.contains(POPOVER_BUTTON_CONTEXT));
    if is_click && is_button_focused && !event.is_held && !keystroke.modifiers.modified() {
        window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
    }
}

fn index_of<T: PartialEq>(options: &[T], selected: T) -> usize {
    let index = options.iter().position(|option| *option == selected);
    index.expect("the options contain every value")
}

/// Creates a line with the options for the limit of an alert.
///
/// VoiceOver reads `name` as the name of the options, so the text has no node of its
/// own.
fn limit_row(name: &'static str, options: Stateful<Div>, text_color: Hsla) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(div().text_size(CAPTION).text_color(text_color).child(name))
        .child(options)
}

/// Creates a setting. Its name and a text with a color are on the left side, and
/// `control` is on the right side.
fn setting(
    name: &'static str,
    explanation: Option<(SharedString, Hsla)>,
    control: impl IntoElement,
) -> Stateful<Div> {
    // The control has the same name. An explanation before the control needs the name
    // for its context.
    let title = match explanation {
        Some(_) => text!(name),
        None => Text::new_inaccessible(name.into()),
    };
    div()
        .id((ElementId::from(name), "setting"))
        .flex()
        .items_start()
        .justify_between()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .children(explanation.map(|(text, color)| {
                    div()
                        .text_size(CAPTION)
                        .text_color(color)
                        .child(text!(text))
                })),
        )
        .child(div().flex_none().child(control))
}

impl Render for TitleBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let monitor = self.monitor.read(cx);
        let theme = cx.theme();
        let alerts = Button::new("alerts");
        let alerts = match self.shown.severity {
            Some(severity) => alerts
                .icon(Icon::new(IconName::TriangleAlert).text_color(theme.severity(severity)))
                .tooltip("Show alerts, some are active"),
            None => alerts.icon(IconName::Bell).tooltip("Show alerts"),
        };
        let settings = Button::new("settings-button")
            .icon(IconName::SlidersHorizontal)
            .tooltip("Settings");
        let host = monitor.host().map(|host| Self::render_host(host, cx));
        let controls = controls()
            .map(|this| match self.shown.pinned {
                Some(_) => this.child(
                    Button::new("return-to-live")
                        .outline()
                        .small()
                        .icon(IconName::Play)
                        .label("Return to live")
                        .on_click(actions::dispatch(ReturnToLive)),
                ),
                None => this.child(
                    Button::new("pause")
                        .ghost()
                        .small()
                        .icon(IconName::Pause)
                        .tooltip("Pause")
                        .on_click(actions::dispatch(TogglePause)),
                ),
            })
            .child(self.render_ranges())
            .child(self.render_popover(Popover::Alerts, alerts, window, cx))
            .child(self.render_popover(Popover::Settings, settings, window, cx));
        KitTitleBar::new()
            .h(TITLE_BAR_HEIGHT)
            .pl(WINDOW_BUTTONS_WIDTH)
            .pr(PANEL_PADDING)
            .gap_2()
            .text_size(BODY)
            .child(div().flex_1().min_w_0().children(host))
            .when_some(self.shown.pinned, |this, time| {
                this.child(
                    div()
                        .flex_none()
                        .text_color(theme.muted_foreground)
                        .font_features(tabular_digits())
                        .child(text!(format!(
                            "Paused at {}",
                            format::clock(system_time(time))
                        ))),
                )
            })
            .child(controls)
    }
}
