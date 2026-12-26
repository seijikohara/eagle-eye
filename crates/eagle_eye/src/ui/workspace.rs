//! The window layout and the commands of the window.

use eagle_eye_metrics::Termination;
use gpui::{
    App, ClickEvent, Context, CursorStyle, DragMoveEvent, Edges, EmptyView, Entity, FocusHandle,
    Focusable, IntoElement, Pixels, PromptButton, PromptLevel, Render, StyleRefinement,
    Subscription, Window, div, prelude::*, px, relative,
};

use crate::{
    actions::*,
    monitor::Monitor,
    process_list::Column,
    resource::Resource,
    settings::Settings,
    theme::{ActiveTheme as _, Theme},
    ui::{
        crosshair::Crosshair,
        layout::{Arrangement, COLUMN, Divider, Layout, TITLE_BAR_HEIGHT},
        panel::Panel,
        process_table::ProcessTable,
        scroller::Scroller,
        title_bar::{Popover, TitleBar},
    },
    window_frame::WindowFrame,
};

/// The version of the app. `script/bundle` passes the version of a published
/// build to the compiler.
pub(super) const VERSION: &str = match option_env!("EAGLE_EYE_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// Identifies the build. `script/bundle` passes the value to the compiler.
const BUILD: Option<&str> = option_env!("EAGLE_EYE_BUILD");

/// The distance from a border at which the pointer can grab it.
const DIVIDER_MARGIN: Pixels = px(4.);

/// The root view of the window.
#[derive(Debug)]
pub struct Workspace {
    pub(super) monitor: Entity<Monitor>,
    pub(super) title_bar: Entity<TitleBar>,
    /// One panel for each resource, in the order of [`Resource::ALL`].
    pub(super) panels: [Entity<Panel>; Resource::ALL.len()],
    pub(super) process_table: Entity<ProcessTable>,
    /// The charts only observe the scroller, so the window owns it.
    _scroller: Entity<Scroller>,
    is_fullscreen: bool,
    menu_state: Option<MenuState>,
    _subscriptions: [Subscription; 4],
}

impl Focusable for Workspace {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.process_table.focus_handle(cx)
    }
}

impl Workspace {
    pub fn new(monitor: Entity<Monitor>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let process_table = cx.new(|cx| ProcessTable::new(monitor.clone(), cx));
        let crosshair = cx.new(|_| Crosshair::default());
        let scroller = cx.new(|cx| Scroller::new(monitor.clone(), window, cx));
        let subscriptions = [
            cx.observe(&monitor, |this, _, cx| this.update_menus(cx)),
            cx.observe(&process_table, |this, _, cx| this.update_menus(cx)),
            cx.observe_window_bounds(window, |this, window, cx| {
                this.is_fullscreen = window.is_fullscreen();
                this.update_menus(cx);
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                cx.set_global(Theme::for_appearance(window.appearance()));
                // Cached views do not observe the theme.
                window.refresh();
            }),
        ];
        let mut workspace = Self {
            title_bar: cx.new(|cx| TitleBar::new(monitor.clone(), cx)),
            panels: Resource::ALL.map(|resource| {
                cx.new(|cx| {
                    Panel::new(
                        resource,
                        monitor.clone(),
                        crosshair.clone(),
                        scroller.clone(),
                        cx,
                    )
                })
            }),
            process_table,
            monitor,
            _scroller: scroller,
            is_fullscreen: window.is_fullscreen(),
            menu_state: None,
            _subscriptions: subscriptions,
        };
        workspace.update_menus(cx);
        workspace.focus_handle(cx).focus(window, cx);
        workspace
    }

    /// Rebuilds the menu bar only if a check mark changed.
    fn update_menus(&mut self, cx: &mut Context<Self>) {
        let sort = self.process_table.read(cx).sort_column();
        let state = MenuState::new(self.monitor.read(cx), sort, self.is_fullscreen);
        if self.menu_state != Some(state) {
            self.menu_state = Some(state);
            cx.set_menus(state.menus());
        }
    }

    fn sort_by(&mut self, column: Column, cx: &mut Context<Self>) {
        self.process_table
            .update(cx, |table, cx| table.sort_by(column, cx));
    }

    fn step(&mut self, offset: isize, cx: &mut Context<Self>) {
        self.monitor
            .update(cx, |monitor, cx| monitor.step(offset, cx));
    }

    fn arrange_panels(
        &mut self,
        arrange: impl FnOnce(Arrangement) -> Arrangement,
        cx: &mut Context<Self>,
    ) {
        self.monitor.update(cx, |monitor, cx| {
            let settings = monitor.settings();
            let panels = arrange(settings.panels);
            if panels != settings.panels {
                monitor.change_settings(Settings { panels, ..settings }, cx);
            }
        });
    }

    /// Covers a border with an area that the pointer can grab. The area is
    /// wider than the visible line.
    fn render_divider(
        &self,
        divider: Divider,
        layout: Layout,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let line = layout.divider(divider);
        let is_vertical = divider.is_vertical();
        let highlight = cx.theme().focus_ring;
        let (horizontal, vertical) = if is_vertical {
            (DIVIDER_MARGIN, px(0.))
        } else {
            (px(0.), DIVIDER_MARGIN)
        };
        let area = line.extend(Edges {
            top: vertical,
            right: horizontal,
            bottom: vertical,
            left: horizontal,
        });
        div()
            .id(("divider", divider as usize))
            .group("divider")
            .occlude()
            .absolute()
            .left(area.left())
            .top(area.top())
            .w(area.size.width)
            .h(area.size.height)
            .flex()
            .items_center()
            .justify_center()
            .cursor(if is_vertical {
                CursorStyle::ResizeColumn
            } else {
                CursorStyle::ResizeRow
            })
            .child(
                div()
                    .map(|this| {
                        if is_vertical {
                            this.w(px(2.)).h_full()
                        } else {
                            this.w_full().h(px(2.))
                        }
                    })
                    .group_hover("divider", move |style| style.bg(highlight)),
            )
            .on_drag(divider, |_, _, _, cx| cx.new(|_| EmptyView))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    this.arrange_panels(|panels| panels.with(divider, None), cx);
                }
            }))
    }

    fn cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        let was_handled = self
            .title_bar
            .update(cx, |title_bar, cx| title_bar.hide_popover(cx))
            || self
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

/// Moves the window after the current update, because AppKit reports the change
/// to GPUI immediately.
fn reset_window(window: &Window, cx: &App) {
    if let Some(frame) = WindowFrame::new(window) {
        cx.foreground_executor()
            .spawn(async move { frame.reset() })
            .detach();
    }
}

fn show_version(window: &mut Window, cx: &mut App) {
    let title = format!("Eagle Eye {VERSION}");
    let answers = [PromptButton::ok("OK")];
    // The dialog has a single button, so the answer carries no information.
    drop(window.prompt(PromptLevel::Info, &title, BUILD, &answers, cx));
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.monitor.read(cx).settings();
        let layout = Layout::new(window.viewport_size(), settings.panels);
        let theme = cx.theme();
        let border = theme.border;
        let cached = StyleRefinement::default().size_full();
        let panel = |resource: Resource| {
            let size = layout.panel(resource);
            div()
                .flex_none()
                .w(size.width)
                .h(size.height)
                .border_color(border)
                .child(self.panels[resource as usize].clone())
        };
        let has_details = self.process_table.read(cx).has_details();
        let dividers = Divider::ALL
            .into_iter()
            .filter(|&divider| divider != Divider::Details || has_details)
            .map(|divider| self.render_divider(divider, layout, cx))
            .collect::<Vec<_>>();
        div()
            .key_context(WINDOW_CONTEXT)
            .on_action(cx.listener(|this, _: &SortByCpu, _, cx| this.sort_by(Column::Cpu, cx)))
            .on_action(
                cx.listener(|this, _: &SortByMemory, _, cx| this.sort_by(Column::Memory, cx)),
            )
            .on_action(cx.listener(|this, _: &SortByGpu, _, cx| this.sort_by(Column::Gpu, cx)))
            .on_action(
                cx.listener(|this, _: &SortByNetwork, _, cx| this.sort_by(Column::Network, cx)),
            )
            .on_action(cx.listener(|this, _: &SortByDisk, _, cx| this.sort_by(Column::Disk, cx)))
            .on_action(cx.listener(|this, _: &SortByPower, _, cx| this.sort_by(Column::Power, cx)))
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
            .on_action(cx.listener(|this, _: &ToggleSettings, _, cx| {
                this.title_bar
                    .update(cx, |title_bar, cx| title_bar.toggle(Popover::Settings, cx));
            }))
            .on_action(cx.listener(|this, _: &ResetPanels, _, cx| {
                this.arrange_panels(|_| Arrangement::default(), cx);
            }))
            .on_action(cx.listener(|this, _: &RestoreDefaults, _, cx| {
                this.monitor.update(cx, |monitor, cx| {
                    monitor.change_settings(Settings::default(), cx);
                });
            }))
            .on_drag_move(
                cx.listener(|this, drag: &DragMoveEvent<Divider>, window, cx| {
                    let divider = *drag.drag(cx);
                    let window_size = window.viewport_size();
                    this.arrange_panels(
                        |panels| {
                            Layout::new(window_size, panels).drag(
                                panels,
                                divider,
                                drag.event.position,
                            )
                        },
                        cx,
                    );
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleAlerts, _, cx| {
                this.title_bar
                    .update(cx, |title_bar, cx| title_bar.toggle(Popover::Alerts, cx));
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
            .on_action(|_: &ResetWindow, window, cx| reset_window(window, cx))
            .on_action(|_: &FocusNextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPreviousControl, window, cx| window.focus_prev(cx))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.panel)
            .text_color(theme.text)
            .text_size(px(12.5))
            .line_height(relative(1.35))
            .child(
                div()
                    .flex_none()
                    .h(TITLE_BAR_HEIGHT)
                    .child(self.title_bar.clone().cached(cached.clone())),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h(layout.top_height())
                    .border_b_1()
                    .border_color(border)
                    .child(panel(Resource::Cpu).border_r_1())
                    .child(panel(Resource::Gpu).border_r_1())
                    .child(panel(Resource::Energy)),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(div().flex().flex_col().flex_none().children(
                        COLUMN.into_iter().enumerate().map(|(index, resource)| {
                            panel(resource)
                                .border_r_1()
                                .when(index > 0, |this| this.border_t_1())
                        }),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.process_table.clone().cached(cached)),
                    ),
            )
            .children(dividers)
    }
}
