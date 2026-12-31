//! The layout and the commands of the main window.

use eagle_eye_metrics::Termination;
use gpui_kit::{
    AnyWindowHandle, App, Axis, ClickEvent, Context, DragMoveEvent, EmptyView, Entity, FocusHandle,
    Focusable, Global, IntoElement, Pixels, PromptButton, PromptLevel, Render, StyleRefinement,
    Subscription, WeakEntity, Window,
    base::cached_unless_a11y,
    component::{ActiveTheme as _, resizable::resize_handle},
    div,
    prelude::*,
    px,
};

use crate::{
    actions::*,
    export::Subject,
    monitor::Monitor,
    resource::Resource,
    settings::Settings,
    theme::follow_appearance,
    ui::{
        components::{TITLE_BAND_HEIGHT, window_root},
        crosshair::Crosshair,
        export_dialog::export,
        layout::{Arrangement, COLUMN, Divider, Layout, TITLE_BAR_HEIGHT},
        panel::Panel,
        process_table::{ProcessTable, Toolbar},
        scroller::Scroller,
        title_bar::{Popover, SettingsSection, TitleBar},
    },
    window_frame::WindowFrame,
};

/// The thickness of the line that GPUI Kit draws between two panels.
const DIVIDER_WIDTH: Pixels = px(1.);

/// The content of the main window.
#[derive(Debug)]
pub struct Workspace {
    pub(super) monitor: Entity<Monitor>,
    pub(super) title_bar: Entity<TitleBar>,
    /// One panel for each resource, in the order of [`Resource::ALL`].
    pub(super) panels: [Entity<Panel>; Resource::ALL.len()],
    pub(super) process_table: Entity<ProcessTable>,
    pub(super) toolbar: Entity<Toolbar>,
    /// The charts only observe the scroller, so the window owns it.
    _scroller: Entity<Scroller>,
    pub(super) menu_state: Option<MenuState>,
    /// Whether a dialog asks for a file, or the app writes one.
    is_exporting: bool,
    _subscriptions: [Subscription; 5],
}

impl Focusable for Workspace {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.process_table.focus_handle(cx)
    }
}

impl Workspace {
    pub fn new(monitor: Entity<Monitor>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let process_table = cx.new(|cx| ProcessTable::new(monitor.clone(), window, cx));
        let crosshair = cx.new(|_| Crosshair::default());
        let scroller = cx.new(|cx| Scroller::new(monitor.clone(), window, cx));
        let subscriptions = [
            cx.observe(&monitor, |this, _, cx| this.update_menus(cx)),
            cx.observe(&process_table, |this, _, cx| this.update_menus(cx)),
            follow_appearance(window, cx),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.title_bar
                        .update(cx, |title_bar, cx| title_bar.update_login_status(cx));
                }
            }),
            cx.on_focus_lost(window, Self::keep_focus),
        ];
        cx.set_global(MainWindow {
            window: window.window_handle(),
            workspace: cx.weak_entity(),
        });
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
            toolbar: cx.new(|cx| Toolbar::new(process_table.clone(), cx)),
            process_table,
            monitor,
            _scroller: scroller,
            menu_state: None,
            is_exporting: false,
            _subscriptions: subscriptions,
        };
        workspace.update_menus(cx);
        workspace.focus_handle(cx).focus(window, cx);
        workspace
    }

    /// Moves the keyboard focus to the list after the element with the focus disappeared.
    /// The keys of the window work only while an element of the window has the focus.
    ///
    /// The dialogs of the app belong to macOS and keep their own keyboard focus.
    fn keep_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle(cx).focus(window, cx);
        // GPUI draws no frame for the new focus.
        window.defer(cx, |window, _| window.refresh());
    }

    /// Rebuilds the menu bar only if a check mark changed.
    fn update_menus(&mut self, cx: &mut Context<Self>) {
        let sort = self.process_table.read(cx).sort_column();
        let state = MenuState::new(self.monitor.read(cx), sort);
        if self.menu_state != Some(state) {
            self.menu_state = Some(state);
            cx.set_menus(state.menus());
        }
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

    /// Restores the settings of the visible section. The borders belong to the
    /// general settings.
    fn restore_defaults(&mut self, cx: &mut Context<Self>) {
        let section = self.title_bar.read(cx).section;
        self.monitor.update(cx, |monitor, cx| {
            let settings = monitor.settings();
            let defaults = Settings::default();
            let restored = match section {
                SettingsSection::General => Settings {
                    alerts: settings.alerts,
                    ..defaults
                },
                SettingsSection::Alerts => Settings {
                    alerts: defaults.alerts,
                    ..settings
                },
            };
            monitor.change_settings(restored, cx);
        });
        if section == SettingsSection::General {
            self.title_bar
                .update(cx, |title_bar, cx| title_bar.change_login_item(false, cx));
        }
    }

    /// Draws the line between two panels, which the user can drag.
    ///
    /// The panel groups of GPUI Kit keep sizes in pixels, and have no
    /// proportional position to save. [`Layout`] therefore places the panels.
    fn render_divider(
        &self,
        divider: Divider,
        layout: Layout,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let line = layout.divider(divider);
        let place = div().absolute();
        let (place, axis) = if divider.is_vertical() {
            let place = place
                .left(line.left() - DIVIDER_WIDTH)
                .top(line.top())
                .w(DIVIDER_WIDTH)
                .h(line.size.height);
            (place, Axis::Horizontal)
        } else {
            let place = place
                .left(line.left())
                .top(line.top() - DIVIDER_WIDTH)
                .w(line.size.width)
                .h(DIVIDER_WIDTH);
            (place, Axis::Vertical)
        };
        place.child(
            resize_handle(("divider", divider as usize), axis)
                .on_drag(divider, |_, _, _, cx| cx.new(|_| EmptyView))
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    if event.click_count() == 2 {
                        this.arrange_panels(|panels| panels.with(divider, None), cx);
                    }
                })),
        )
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

    /// Saves the history of `subject` in a file that the user selects.
    fn export(&mut self, subject: Subject, window: &Window, cx: &mut Context<Self>) {
        let snapshots = self.monitor.read(cx).history().snapshots();
        let export = export(subject, snapshots.cloned().collect(), cx);
        self.is_exporting = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = export.await;
            this.update_in(cx, |this, window, cx| {
                this.is_exporting = false;
                cx.notify();
                if let Err(error) = result {
                    show_export_error(&error, window, cx);
                }
            })
            .ok();
        })
        .detach();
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

fn show_export_error(error: &str, window: &mut Window, cx: &mut App) {
    let title = "Eagle Eye did not save the history";
    let detail = format!("{error}. Export the history again, and select another folder.");
    let answers = [PromptButton::ok("OK")];
    // The dialog has a single button, so the answer carries no information.
    drop(window.prompt(PromptLevel::Critical, title, Some(&detail), &answers, cx));
}

/// The main window and its view.
///
/// The root view of a window belongs to GPUI Kit, so the type of the root view
/// does not identify the window. The handle to the view is weak, because the
/// measurement stops when the window closes.
struct MainWindow {
    window: AnyWindowHandle,
    workspace: WeakEntity<Workspace>,
}

impl Global for MainWindow {}

impl MainWindow {
    fn find(cx: &App) -> Option<&Self> {
        cx.try_global::<Self>()
            .filter(|main| cx.windows().contains(&main.window))
    }
}

/// Returns whether the main window is open.
pub fn has_main_window(cx: &App) -> bool {
    MainWindow::find(cx).is_some()
}

/// Moves the main window to the front and shows its settings.
pub fn show_settings(cx: &mut App) {
    let Some(main) = MainWindow::find(cx) else {
        return;
    };
    let (window, workspace) = (main.window, main.workspace.clone());
    // GPUI cannot update a window before the command that it handles ends.
    cx.defer(move |cx| {
        window
            .update(cx, |_, window, cx| {
                window.activate_window();
                workspace.update(cx, |workspace, cx| {
                    workspace
                        .title_bar
                        .update(cx, |title_bar, cx| title_bar.show(Popover::Settings, cx));
                })
            })
            .flatten()
            .ok();
    });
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

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let monitor = self.monitor.read(cx);
        let layout = Layout::new(window.viewport_size(), monitor.settings().panels);
        let is_paused = monitor.pinned_time().is_some();
        let range = monitor.range();
        let can_export = !self.is_exporting && !monitor.history().is_empty();
        let selected = self.process_table.read(cx).selected;
        let theme = cx.theme();
        // GPUI does not repeat the accessibility nodes of a cached view. While VoiceOver
        // runs, the window therefore draws each part again.
        let full = StyleRefinement::default().size_full();
        let panel = |resource: Resource| {
            let size = layout.panel(resource);
            div()
                .flex_none()
                .w(size.width)
                .h(size.height)
                .child(self.panels[resource as usize].clone())
        };
        let details = self.process_table.read(cx).details();
        let dividers = Divider::ALL
            .into_iter()
            .filter(|&divider| divider != Divider::Details || details.is_some())
            .map(|divider| self.render_divider(divider, layout, cx))
            .collect::<Vec<_>>();
        window_root(theme)
            .on_action(cx.listener(|this, &SortBy(column): &SortBy, _, cx| {
                this.process_table
                    .update(cx, |table, cx| table.sort_by(column, cx));
            }))
            .on_action(cx.listener(|this, _: &TogglePause, _, cx| {
                this.monitor
                    .update(cx, |monitor, cx| monitor.toggle_pause(cx));
            }))
            // macOS dims a menu item if its command has no handler. These
            // commands have a handler only while they can change something.
            .when(is_paused, |this| {
                this.on_action(cx.listener(|this, _: &ReturnToLive, _, cx| {
                    this.monitor.update(cx, |monitor, cx| monitor.resume(cx));
                }))
            })
            .when(range.longer() != range, |this| {
                this.on_action(cx.listener(|this, _: &LongerRange, _, cx| {
                    this.monitor.update(cx, |monitor, cx| {
                        monitor.set_range(monitor.range().longer(), cx);
                    });
                }))
            })
            .when(range.shorter() != range, |this| {
                this.on_action(cx.listener(|this, _: &ShorterRange, _, cx| {
                    this.monitor.update(cx, |monitor, cx| {
                        monitor.set_range(monitor.range().shorter(), cx);
                    });
                }))
            })
            .when(can_export, |this| {
                this.on_action(cx.listener(|this, _: &ExportHistory, window, cx| {
                    this.export(Subject::System, window, cx);
                }))
                .when_some(selected, |this, id| {
                    this.on_action(cx.listener(
                        move |this, _: &ExportProcessHistory, window, cx| {
                            this.export(Subject::Process(id), window, cx);
                        },
                    ))
                })
            })
            .when(!window.is_fullscreen(), |this| {
                this.on_action(|_: &ResetWindow, window, cx| reset_window(window, cx))
            })
            // The arrow keys always have a handler, although a live window has
            // no next sample. macOS plays the alert sound if a key belongs to
            // a dimmed menu item.
            .on_action(cx.listener(|this, _: &StepBack, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &StepForward, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &ToggleSettings, _, cx| {
                this.title_bar
                    .update(cx, |title_bar, cx| title_bar.toggle(Popover::Settings, cx));
            }))
            .on_action(cx.listener(|this, _: &ResetPanels, _, cx| {
                this.arrange_panels(|_| Arrangement::default(), cx);
            }))
            .on_action(cx.listener(|this, _: &RestoreDefaults, _, cx| this.restore_defaults(cx)))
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
            .relative()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .h(TITLE_BAR_HEIGHT)
                    .child(cached_unless_a11y(
                        self.title_bar.clone().into(),
                        full.clone(),
                        window,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h(layout.top_height())
                    .child(panel(Resource::Cpu))
                    .child(panel(Resource::Gpu))
                    .child(panel(Resource::Energy)),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .children(COLUMN.into_iter().map(panel)),
                    )
                    .child(
                        div()
                            .id("process-table")
                            .track_focus(&self.focus_handle(cx))
                            .flex()
                            .flex_1()
                            .min_w_0()
                            // GPUI also draws the cached views inside a view
                            // that it draws again. The controls and the details
                            // are therefore next to the list, which changes when
                            // the pointer enters another row.
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().flex_none().h(TITLE_BAND_HEIGHT).child(
                                        cached_unless_a11y(
                                            self.toolbar.clone().into(),
                                            full.clone(),
                                            window,
                                        ),
                                    ))
                                    .child(div().flex_1().min_h_0().child(cached_unless_a11y(
                                        self.process_table.clone().into(),
                                        full,
                                        window,
                                    ))),
                            )
                            .children(details.map(|details| {
                                let width = layout.details_width();
                                let style = StyleRefinement::default().flex_none();
                                cached_unless_a11y(details.into(), style.w(width).h_full(), window)
                            })),
                    ),
            )
            .children(dividers)
    }
}
