//! The window layout and the commands of the window.

use eagle_eye_metrics::Termination;
use gpui::{
    App, Context, Entity, FocusHandle, Focusable, IntoElement, PromptButton, PromptLevel, Render,
    StyleRefinement, Subscription, Window, div, prelude::*, px, relative,
};

use crate::{
    actions::*,
    monitor::{Monitor, UpdateInterval},
    resource::Resource,
    theme::{ActiveTheme as _, Theme},
    ui::{
        process_table::ProcessTable,
        sidebar::{SIDEBAR_WIDTH, Sidebar},
        stage::Stage,
    },
};

/// The share of the height that the focused resource takes.
const STAGE_SHARE: f32 = 0.54;
/// Identifies the build. `script/bundle` passes the value to the compiler.
const BUILD: Option<&str> = option_env!("EAGLE_EYE_BUILD");

/// The root view of the window.
pub struct Workspace {
    pub(super) monitor: Entity<Monitor>,
    sidebar: Entity<Sidebar>,
    stage: Entity<Stage>,
    pub(super) process_table: Entity<ProcessTable>,
    menu_state: Option<MenuState>,
    _subscriptions: [Subscription; 2],
}

impl Focusable for Workspace {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.process_table.focus_handle(cx)
    }
}

impl Workspace {
    pub fn new(monitor: Entity<Monitor>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscriptions = [
            cx.observe(&monitor, |this, _, cx| this.update_menus(cx)),
            cx.observe_window_appearance(window, |_, window, cx| {
                cx.set_global(Theme::for_appearance(window.appearance()));
                // Cached views do not observe the theme.
                window.refresh();
            }),
        ];
        let mut workspace = Self {
            sidebar: cx.new(|cx| Sidebar::new(monitor.clone(), cx)),
            stage: cx.new(|cx| Stage::new(monitor.clone(), cx)),
            process_table: cx.new(|cx| ProcessTable::new(monitor.clone(), cx)),
            monitor,
            menu_state: None,
            _subscriptions: subscriptions,
        };
        workspace.update_menus(cx);
        workspace.focus_handle(cx).focus(window, cx);
        workspace
    }

    /// Rebuilds the menu bar only if a check mark changed.
    fn update_menus(&mut self, cx: &mut Context<Self>) {
        let state = MenuState::new(self.monitor.read(cx));
        if self.menu_state != Some(state) {
            self.menu_state = Some(state);
            cx.set_menus(state.menus());
        }
    }

    fn focus_resource(&mut self, resource: Resource, cx: &mut Context<Self>) {
        self.monitor
            .update(cx, |monitor, cx| monitor.set_focus(resource, cx));
    }

    fn step(&mut self, offset: isize, cx: &mut Context<Self>) {
        self.monitor
            .update(cx, |monitor, cx| monitor.step(offset, cx));
    }

    fn set_interval(&mut self, interval: UpdateInterval, cx: &mut Context<Self>) {
        self.monitor
            .update(cx, |monitor, cx| monitor.set_interval(interval, cx));
    }

    fn cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        let was_handled = self
            .process_table
            .update(cx, |table, cx| table.cancel(window, cx));
        if !was_handled {
            self.monitor.update(cx, |monitor, cx| monitor.resume(cx));
        }
    }

    fn end_process(
        &mut self,
        termination: Termination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.process_table
            .update(cx, |table, cx| table.end_selected(termination, window, cx));
    }
}

fn show_version(window: &mut Window, cx: &mut App) {
    let title = concat!("Eagle Eye ", env!("CARGO_PKG_VERSION"));
    let answers = [PromptButton::ok("OK")];
    // The dialog has a single button, so the answer carries no information.
    drop(window.prompt(PromptLevel::Info, title, BUILD, &answers, cx));
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let cached = StyleRefinement::default().size_full();
        div()
            .key_context(WINDOW_CONTEXT)
            .on_action(cx.listener(|this, _: &FocusCpu, _, cx| {
                this.focus_resource(Resource::Cpu, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusMemory, _, cx| {
                this.focus_resource(Resource::Memory, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusGpu, _, cx| {
                this.focus_resource(Resource::Gpu, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusNetwork, _, cx| {
                this.focus_resource(Resource::Network, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusDisk, _, cx| {
                this.focus_resource(Resource::Disk, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusEnergy, _, cx| {
                this.focus_resource(Resource::Energy, cx);
            }))
            .on_action(cx.listener(|this, _: &TogglePause, _, cx| {
                this.monitor
                    .update(cx, |monitor, cx| monitor.toggle_pause(cx));
            }))
            .on_action(cx.listener(|this, _: &ReturnToLive, _, cx| {
                this.monitor.update(cx, |monitor, cx| monitor.resume(cx));
            }))
            .on_action(cx.listener(|this, _: &StepBack, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &StepForward, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &LongerRange, _, cx| {
                this.monitor.update(cx, |monitor, cx| {
                    monitor.set_range(monitor.range().longer(), cx);
                });
            }))
            .on_action(cx.listener(|this, _: &ShorterRange, _, cx| {
                this.monitor.update(cx, |monitor, cx| {
                    monitor.set_range(monitor.range().shorter(), cx);
                });
            }))
            .on_action(cx.listener(|this, _: &UpdateEverySecond, _, cx| {
                this.set_interval(UpdateInterval::OneSecond, cx);
            }))
            .on_action(cx.listener(|this, _: &UpdateEveryTwoSeconds, _, cx| {
                this.set_interval(UpdateInterval::TwoSeconds, cx);
            }))
            .on_action(cx.listener(|this, _: &UpdateEveryFiveSeconds, _, cx| {
                this.set_interval(UpdateInterval::FiveSeconds, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleAlerts, _, cx| {
                this.stage.update(cx, |stage, cx| stage.toggle_alerts(cx));
            }))
            .on_action(cx.listener(|this, _: &FindProcess, window, cx| {
                this.process_table
                    .update(cx, |table, cx| table.focus_filter(window, cx));
            }))
            .on_action(cx.listener(|this, _: &ToggleTree, _, cx| {
                this.process_table
                    .update(cx, |table, cx| table.toggle_tree(cx));
            }))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| {
                this.process_table
                    .update(cx, |table, cx| table.move_selection(1, cx));
            }))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| {
                this.process_table
                    .update(cx, |table, cx| table.move_selection(-1, cx));
            }))
            .on_action(cx.listener(|this, _: &ExpandProcess, _, cx| {
                this.process_table
                    .update(cx, |table, cx| table.set_selection_expanded(true, cx));
            }))
            .on_action(cx.listener(|this, _: &CollapseProcess, _, cx| {
                this.process_table
                    .update(cx, |table, cx| table.set_selection_expanded(false, cx));
            }))
            .on_action(cx.listener(|this, _: &QuitProcess, window, cx| {
                this.end_process(Termination::Quit, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ForceQuitProcess, window, cx| {
                this.end_process(Termination::Force, window, cx);
            }))
            .on_action(cx.listener(Self::cancel))
            .on_action(|_: &About, window, cx| show_version(window, cx))
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
            .on_action(|_: &FocusNextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPreviousControl, window, cx| window.focus_prev(cx))
            .size_full()
            .flex()
            .bg(theme.stage)
            .text_color(theme.text)
            .text_size(px(12.5))
            .line_height(relative(1.35))
            .child(
                div()
                    .flex_none()
                    .w(SIDEBAR_WIDTH)
                    .h_full()
                    .child(self.sidebar.clone().cached(cached.clone())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(relative(STAGE_SHARE))
                            .flex_none()
                            .child(self.stage.clone().cached(cached.clone())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .child(self.process_table.clone().cached(cached)),
                    ),
            )
    }
}
