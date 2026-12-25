//! The list of processes and the details of the selected process.

use std::{ops::Range, sync::Arc};

use eagle_eye_metrics::{
    ProcessDetails, ProcessId, ProcessSample, ProcessState, Termination, process_details, terminate,
};
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    IntoElement, Pixels, PromptButton, PromptLevel, Render, RenderImage, Role, ScrollStrategy,
    SharedString, Subscription, Task, UniformListScrollHandle, Window, canvas, div, fill, img,
    point,
    prelude::{FluentBuilder, *},
    px, size, uniform_list,
};

use crate::{
    actions::{self, ForceQuitProcess, QuitProcess, ToggleTree},
    assets::Icon,
    format,
    monitor::Monitor,
    process_list::{Column, Direction, Options, Row, Sort, arrange},
    theme::{ActiveTheme as _, Theme, tabular_digits},
    trends::{self, Trend},
    ui::{
        app_icons::{AppIcons, ProcessIcon},
        components::{Button, PANEL_PADDING, Tooltip, control, icon},
        layout::Layout,
        text_input::{TextChanged, TextInput},
    },
};

const ROW_HEIGHT: Pixels = px(24.);
const INDENT: Pixels = px(14.);
const ROW_ICON_SIZE: Pixels = px(16.);
const INSPECTOR_ICON_SIZE: Pixels = px(32.);
const NAME_MIN_WIDTH: Pixels = px(176.);
const PATH_MIN_WIDTH: Pixels = px(260.);
/// The path takes the rest of a wide window. The name then stays close to the
/// values, so a row is easy to follow.
const NAME_MAX_WIDTH: Pixels = px(320.);
/// The distance between the left edges of two bars in a chart.
const BAR_PITCH: Pixels = px(2.);
/// The gap between two bars is one pixel on a Retina display.
const BAR_WIDTH: Pixels = px(1.5);
const CHART_HEIGHT: Pixels = px(14.);
/// The space between the value of a column and the chart of the next column. It
/// is wider than the space between a chart and its value.
const COLUMN_GAP: Pixels = px(12.);
/// The charts of the other columns are weaker than the charts of the sorted
/// column.
const UNSORTED_CHART_OPACITY: f32 = 0.6;
/// Aligns the header with the values, which leave space on their right side.
const VALUE_PADDING: Pixels = px(4.);

/// Columns that disappear first if the window is narrow.
const OPTIONAL_COLUMNS: [Column; 9] = [
    Column::Path,
    Column::User,
    Column::Pid,
    Column::Power,
    Column::Disk,
    Column::Network,
    Column::Gpu,
    Column::Memory,
    Column::Cpu,
];

/// Shows the processes of the displayed sample.
pub struct ProcessTable {
    monitor: Entity<Monitor>,
    options: Options,
    pub(super) rows: Vec<Row>,
    /// The number of processes before filtering.
    total: usize,
    pub(super) selected: Option<ProcessId>,
    /// The selected process in the displayed sample. `None` if the sample does
    /// not contain it.
    selected_process: Option<ProcessSample>,
    details: Option<ProcessDetails>,
    /// Whether the window is wide enough for the path column.
    shows_path: bool,
    pub(super) shows_charts: bool,
    icons: Entity<AppIcons>,
    filter: Entity<TextInput>,
    focus_handle: FocusHandle,
    scroll: UniformListScrollHandle,
    details_task: Task<()>,
    _subscriptions: [Subscription; 3],
}

impl Focusable for ProcessTable {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ProcessTable {
    pub fn new(monitor: Entity<Monitor>, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| TextInput::new("Filter processes", "Name, user, or PID", cx));
        let icons = cx.new(|_| AppIcons::default());
        let subscriptions = [
            cx.observe(&monitor, |this, _, cx| this.refresh(cx)),
            cx.observe(&icons, |_, _, cx| cx.notify()),
            cx.subscribe(&filter, |this, filter, _: &TextChanged, cx| {
                this.options.filter = filter.read(cx).text().to_owned();
                this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                this.refresh(cx);
            }),
        ];
        let mut table = Self {
            monitor,
            options: Options::default(),
            rows: Vec::new(),
            total: 0,
            selected: None,
            selected_process: None,
            details: None,
            shows_path: false,
            shows_charts: true,
            icons,
            filter,
            focus_handle: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            details_task: Task::ready(()),
            _subscriptions: subscriptions,
        };
        table.refresh(cx);
        table
    }

    /// Rebuilds the rows from the displayed sample.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let monitor = self.monitor.read(cx);
        let snapshot = monitor.snapshot().cloned();
        let processes = snapshot
            .as_ref()
            .map_or(&[][..], |snapshot| &snapshot.processes);
        self.rows = arrange(processes, &self.options);
        self.total = processes.len();
        if let Some(selected) = self.selected {
            self.selected_process = processes
                .iter()
                .find(|process| process.identity.id == selected)
                .cloned();
            self.load_details(selected, cx);
        }
        cx.notify();
    }

    fn load_details(&mut self, id: ProcessId, cx: &mut Context<Self>) {
        let load = cx.background_spawn(async move { process_details(id) });
        self.details_task = cx.spawn(async move |this, cx| {
            let details = load.await;
            this.update(cx, |this, cx| {
                if this.selected == Some(id) && this.details != details {
                    this.details = details;
                    cx.notify();
                }
            })
            .ok();
        });
    }

    fn select(&mut self, id: Option<ProcessId>, cx: &mut Context<Self>) {
        if self.selected != id {
            self.selected = id;
            self.selected_process = None;
            self.details = None;
            self.details_task = Task::ready(());
            self.refresh(cx);
        }
    }

    fn selected_index(&self) -> Option<usize> {
        let selected = self.selected?;
        self.rows
            .iter()
            .position(|row| row.process.identity.id == selected)
    }

    /// Moves the selection by `offset` rows.
    pub fn move_selection(&mut self, offset: isize, cx: &mut Context<Self>) {
        let Some(last) = self.rows.len().checked_sub(1) else {
            return;
        };
        let index = match self.selected_index() {
            Some(index) => index.saturating_add_signed(offset).min(last),
            None if offset > 0 => 0,
            None => last,
        };
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        self.select(Some(self.rows[index].process.identity.id), cx);
    }

    /// Returns the column that determines the order.
    pub fn sort_column(&self) -> Column {
        self.options.sort.column
    }

    /// Shows the processes with the highest value of `column` first.
    pub fn sort_by(&mut self, column: Column, cx: &mut Context<Self>) {
        self.options.sort = Sort::by(column);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.refresh(cx);
    }

    pub fn toggle_tree(&mut self, cx: &mut Context<Self>) {
        self.options.is_tree = !self.options.is_tree;
        self.refresh(cx);
    }

    /// Shows or hides the children of the selected process.
    pub fn set_selection_expanded(&mut self, is_expanded: bool, cx: &mut Context<Self>) {
        if let Some(id) = self.selected {
            self.set_expanded(id, is_expanded, cx);
        }
    }

    fn set_expanded(&mut self, id: ProcessId, is_expanded: bool, cx: &mut Context<Self>) {
        let has_changed = if is_expanded {
            self.options.collapsed.remove(&id)
        } else {
            self.options.collapsed.insert(id)
        };
        if has_changed {
            self.refresh(cx);
        }
    }

    /// Moves the keyboard focus to the filter.
    pub fn focus_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter.update(cx, |filter, cx| {
            filter.focus_handle(cx).focus(window, cx);
            filter.select_all(window, cx);
        });
    }

    /// Clears the filter or the selection. Returns whether anything changed.
    pub fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_filter_focused = self.filter.focus_handle(cx).is_focused(window);
        if is_filter_focused {
            self.focus_handle.focus(window, cx);
        }
        if !self.options.filter.is_empty() {
            self.filter
                .update(cx, |filter, cx| filter.clear(window, cx));
            return true;
        }
        if self.selected.is_some() {
            self.select(None, cx);
            return true;
        }
        is_filter_focused
    }

    /// Ends the selected process after a confirmation.
    pub fn end_selected(
        &mut self,
        termination: Termination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(process) = self.selected_process.clone() else {
            return;
        };
        let id = process.identity.id;
        if id.is_kernel() {
            return;
        }
        let name = &process.identity.name;
        let (title, detail, answer) = match termination {
            Termination::Quit => (
                format!("Quit “{name}”?"),
                "The process can save its state before it quits.",
                "Quit",
            ),
            Termination::Force => (
                format!("Force quit “{name}”?"),
                "The process stops immediately. You lose unsaved changes.",
                "Force Quit",
            ),
        };
        let answers = [PromptButton::ok(answer), PromptButton::cancel("Cancel")];
        let confirmation = window.prompt(PromptLevel::Warning, &title, Some(detail), &answers, cx);
        let failure_title = format!("“{name}” did not quit");
        cx.spawn_in(window, async move |_, cx| {
            if confirmation.await != Ok(0) {
                return;
            }
            let Err(error) = terminate(id, termination) else {
                return;
            };
            let reason = match error.kind() {
                std::io::ErrorKind::PermissionDenied => {
                    "The process belongs to another user. Only an administrator can end it."
                        .to_owned()
                }
                _ => error.to_string(),
            };
            let answers = [PromptButton::ok("OK")];
            let message = cx.update(|window, cx| {
                window.prompt(
                    PromptLevel::Critical,
                    &failure_title,
                    Some(&reason),
                    &answers,
                    cx,
                )
            });
            if let Ok(message) = message {
                message.await.ok();
            }
        })
        .detach();
    }

    /// Returns the columns that fit into `width` together with their charts. The
    /// name and the column that determines the order are always visible.
    pub(super) fn visible_columns(&self, width: Pixels) -> Vec<Column> {
        let mut columns = Column::ALL.to_vec();
        for optional in OPTIONAL_COLUMNS {
            if total_width(&columns, true) <= width {
                break;
            }
            if optional != self.options.sort.column {
                columns.retain(|&column| column != optional);
            }
        }
        columns
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let monitor = self.monitor.read(cx);
        let is_filtered = !self.options.filter.is_empty();
        let count = if is_filtered {
            format!("{} of {}", self.rows.len(), self.total)
        } else if monitor.shows_every_process() {
            self.total.to_string()
        } else {
            format!("{} busiest", self.total)
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(40.))
            .px(PANEL_PADDING)
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Processes"))
            .child(
                div()
                    .text_color(theme.text_muted)
                    .font_features(tabular_digits())
                    .child(count),
            )
            .child(div().flex_1())
            .child(
                Button::icon_only(
                    "tree",
                    "Show child processes below their parent",
                    Icon::Tree,
                )
                .toggled(self.options.is_tree)
                .on_click(actions::dispatch(ToggleTree)),
            )
            .child(div().flex_none().w(px(200.)).child(self.filter.clone()))
    }

    fn render_no_match(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        div()
            .p(PANEL_PADDING)
            .text_color(cx.theme().text_muted)
            .child(format!(
                "No process matches “{}”. Press Escape to clear the filter.",
                self.options.filter
            ))
    }

    fn render_header(&self, columns: &[Column], cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let sort = self.options.sort;
        div()
            .id("process-header")
            .role(Role::Row)
            .flex()
            .flex_none()
            .h(ROW_HEIGHT)
            .px(PANEL_PADDING)
            .text_size(px(11.))
            .border_b_1()
            .border_color(theme.border)
            .children(columns.iter().map(|&column| {
                let is_sorted = sort.column == column;
                let direction = match sort.direction {
                    Direction::Ascending => Icon::ArrowUp,
                    Direction::Descending => Icon::ArrowDown,
                };
                let label = match (is_sorted, sort.direction) {
                    (false, _) => format!("Sort by {}", column.label()),
                    (true, Direction::Ascending) => format!("{}, ascending", column.label()),
                    (true, Direction::Descending) => format!("{}, descending", column.label()),
                };
                control(column.label(), Role::ColumnHeader, label, theme)
                    .map(|this| self.size_column(this, column))
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .when(is_right_aligned(column), |this| {
                        this.justify_end().pr(VALUE_PADDING - px(1.))
                    })
                    .when(column == Column::Name, |this| this.ml(px(-1.)))
                    .text_color(if is_sorted {
                        theme.text
                    } else {
                        theme.text_muted
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.options.sort = this.options.sort.toggled(column);
                        this.refresh(cx);
                    }))
                    .when(is_sorted, |this| {
                        this.child(icon(direction, theme.text_muted))
                    })
                    .child(column.label())
            }))
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        columns: &[Column],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        range
            .filter_map(|index| Some((index, self.rows.get(index)?)))
            .map(|(index, row)| {
                let icon = self.process_icon(&row.process, cx);
                self.render_row(index, row, icon, columns, cx)
                    .into_any_element()
            })
            .collect()
    }

    /// Returns whether the details of a process are visible.
    pub fn has_details(&self) -> bool {
        self.selected.is_some()
    }

    fn process_icon(&self, process: &ProcessSample, cx: &mut Context<Self>) -> ProcessIcon {
        let executable = process.identity.path.as_deref();
        self.icons
            .update(cx, |icons, cx| icons.icon(executable, cx))
    }

    fn render_row(
        &self,
        index: usize,
        row: &Row,
        icon: ProcessIcon,
        columns: &[Column],
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let id = row.process.identity.id;
        let is_selected = self.selected == Some(id);
        let (raised, hover) = (theme.raised, theme.hover);
        let cells: Vec<_> = columns
            .iter()
            .map(|&column| match column {
                Column::Name => self.render_name(index, row, &icon, cx),
                _ => self.render_value(index, column, row, cx),
            })
            .collect();
        div()
            .id(("process", index))
            .role(Role::Row)
            .aria_label(row.process.identity.name.clone())
            .aria_selected(is_selected)
            .aria_row_index(index)
            .aria_level(row.depth + 1)
            .flex()
            .items_center()
            .w_full()
            .h(ROW_HEIGHT)
            .px(PANEL_PADDING)
            .map(|this| {
                if is_selected {
                    this.bg(raised)
                } else {
                    this.hover(move |style| style.bg(hover))
                }
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.focus_handle.focus(window, cx);
                // A second click on the row removes the selection. A double
                // click keeps it.
                let is_repeated = this.selected == Some(id) && event.click_count() == 1;
                this.select((!is_repeated).then_some(id), cx);
            }))
            .children(cells)
    }

    fn render_name(
        &self,
        index: usize,
        row: &Row,
        process_icon: &ProcessIcon,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let id = row.process.identity.id;
        let toggle = row.is_expanded.map(|is_expanded| {
            let (name, label) = if is_expanded {
                (Icon::ChevronDown, "Hide child processes")
            } else {
                (Icon::ChevronRight, "Show child processes")
            };
            div()
                .id(("expand", index))
                .role(Role::Button)
                .aria_label(label)
                .aria_expanded(is_expanded)
                .child(icon(name, theme.text_muted))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.set_expanded(id, !is_expanded, cx);
                }))
        });
        div()
            .map(|this| self.size_column(this, Column::Name))
            .flex()
            .items_center()
            .gap_1p5()
            .when(self.options.is_tree, |this| {
                this.pl(INDENT * row.depth as f32)
                    .child(div().flex_none().w(px(14.)).children(toggle))
            })
            .child(render_icon(process_icon, ROW_ICON_SIZE, theme))
            .child(
                div()
                    .debug_selector(|| format!("name-{index}"))
                    .truncate()
                    .child(row.process.identity.name.clone()),
            )
            .into_any_element()
    }

    fn render_value(
        &self,
        index: usize,
        column: Column,
        row: &Row,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let color = match column.value(&row.process) {
            None if column.is_measurement() => theme.text_faint,
            Some(0.) => theme.text_faint,
            Some(_) if self.options.sort.column == column => theme.text,
            _ => theme.text_muted,
        };
        div()
            .map(|this| self.size_column(this, column))
            .flex()
            .items_center()
            .font_features(tabular_digits())
            .text_color(color)
            .children(self.render_chart(column, row, cx).map(|chart| {
                div()
                    .debug_selector(|| format!("chart-{}-{index}", column.label()))
                    .flex_none()
                    .child(chart)
            }))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .when(is_right_aligned(column), |this| {
                        this.text_right().pr(VALUE_PADDING)
                    })
                    .child(column.text(&row.process)),
            )
            .into_any_element()
    }

    /// Returns the latest use of a process as a chart. The chart has the color
    /// of the panel that shows the same resource.
    fn render_chart(
        &self,
        column: Column,
        row: &Row,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if !self.shows_charts {
            return None;
        }
        let color = cx.theme().resource(column.resource()?);
        let color = if self.options.sort.column == column {
            color
        } else {
            color.opacity(UNSORTED_CHART_OPACITY)
        };
        let processes = std::iter::once(row.process.identity.id).chain(row.hidden.iter().copied());
        let trend = self.monitor.read(cx).trends().trend(processes, column)?;
        Some(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| paint_trend(&trend, bounds, color, window),
            )
            .w(chart_width())
            .h(CHART_HEIGHT),
        )
    }

    fn size_column<E: Styled + FluentBuilder>(&self, element: E, column: Column) -> E {
        let element = match column {
            // The previous column can be right-aligned, so the texts would touch.
            Column::User | Column::Path => element.pl(px(16.)),
            _ if column.is_measurement() => element.pl(COLUMN_GAP),
            _ => element,
        };
        match column_width(column, self.shows_charts) {
            Some(width) => element.flex_none().w(width),
            None => {
                let has_limit = column == Column::Name && self.shows_path;
                element
                    .flex_1()
                    .min_w_0()
                    .when(has_limit, |this| this.max_w(NAME_MAX_WIDTH))
            }
        }
    }

    fn render_inspector(&self, width: Pixels, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        self.selected?;
        let process_icon = self
            .selected_process
            .as_ref()
            .map(|process| self.process_icon(process, cx));
        let theme = cx.theme();
        let close = Button::icon_only("close-details", "Close the details", Icon::Close).on_click(
            cx.listener(|this, _, window, cx| {
                this.focus_handle.focus(window, cx);
                this.select(None, cx);
            }),
        );
        let panel = div()
            .id("inspector")
            .role(Role::Complementary)
            .aria_label("Selected process")
            .flex()
            .flex_col()
            .flex_none()
            .gap_3()
            .w(width)
            .h_full()
            .p_4()
            .border_l_1()
            .border_color(theme.border)
            .overflow_y_scroll();
        let Some(process) = &self.selected_process else {
            let message = "This sample does not contain the selected process. The process \
                           ended, or it was not among the busiest.";
            return Some(
                panel.child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(theme.text_muted)
                                .child(message),
                        )
                        .child(close),
                ),
            );
        };

        let identity = &process.identity;
        let facts = self
            .process_facts(process, cx)
            .into_iter()
            .map(|(label, value)| {
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_none()
                            .w(px(84.))
                            .text_color(theme.text_muted)
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .font_features(tabular_digits())
                            .child(value),
                    )
            });
        let arguments = self
            .details
            .as_ref()
            .map(|details| details.arguments.join(" "))
            .filter(|arguments| !arguments.is_empty())
            .or_else(|| identity.path.clone());
        Some(
            panel
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .children(
                            process_icon.map(|icon| render_icon(&icon, INSPECTOR_ICON_SIZE, theme)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(identity.name.clone()),
                        )
                        .child(close),
                )
                .when(!identity.id.is_kernel(), |this| {
                    this.child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new("quit-process", "Quit…")
                                    .on_click(actions::dispatch(QuitProcess)),
                            )
                            .child(
                                Button::new("force-quit-process", "Force quit…")
                                    .destructive()
                                    .on_click(actions::dispatch(ForceQuitProcess)),
                            ),
                    )
                })
                .child(div().flex().flex_col().gap_1().children(facts))
                .when(process.usage.is_none(), |this| {
                    this.child(div().text_size(px(11.)).text_color(theme.text_faint).child(
                        "macOS shows the resource use of this process only to \
                                 administrators.",
                    ))
                })
                .when_some(arguments, |this, arguments| {
                    let full: SharedString = arguments.into();
                    this.child(
                        div()
                            .id("command")
                            .text_size(px(11.))
                            .text_color(theme.text_muted)
                            .line_clamp(6)
                            .text_ellipsis()
                            .child(full.clone())
                            .tooltip(move |_, cx| {
                                let label = full.clone();
                                cx.new(|_| Tooltip(label)).into()
                            }),
                    )
                }),
        )
    }

    fn process_facts(&self, process: &ProcessSample, cx: &App) -> Vec<(&'static str, String)> {
        let identity = &process.identity;
        let snapshot = self.monitor.read(cx).snapshot();
        let parent = snapshot
            .and_then(|snapshot| {
                snapshot
                    .processes
                    .iter()
                    .find(|candidate| candidate.identity.id.pid == process.parent_pid)
            })
            .map_or_else(
                || process.parent_pid.to_string(),
                |parent| format!("{} ({})", parent.identity.name, process.parent_pid),
            );
        let mut facts = vec![
            ("PID", identity.id.pid.to_string()),
            ("Parent", parent),
            ("User", identity.user.to_string()),
            ("Started", format::date_time(identity.started_at)),
        ];
        match process.state {
            ProcessState::Active => {}
            ProcessState::Stopped => facts.push(("State", "Stopped".to_owned())),
            ProcessState::Zombie => facts.push(("State", "Zombie".to_owned())),
        }
        if let Some(details) = &self.details {
            if let Some(threads) = details.threads {
                facts.push(("Threads", threads.to_string()));
            }
            if let Some(cpu_time) = details.cpu_time {
                facts.push(("CPU time", format::duration(cpu_time)));
            }
        }
        if let Some(traffic) = process.network {
            facts.push(("Received", format::rate(traffic.receive_rate)));
            facts.push(("Sent", format::rate(traffic.send_rate)));
        }
        if let Some(usage) = process.usage {
            facts.push(("Disk read", format::rate(usage.disk_read_rate)));
            facts.push(("Disk written", format::rate(usage.disk_write_rate)));
        }
        facts
    }
}

/// Draws the icon of a process in a square. The square stays empty until the
/// icon is loaded, so the names do not move.
fn render_icon(process_icon: &ProcessIcon, size: Pixels, theme: &Theme) -> AnyElement {
    let square = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(size);
    let image = |image: &Arc<RenderImage>| img(image.clone()).size(size);
    match process_icon {
        ProcessIcon::App(app) if size > ROW_ICON_SIZE => square.child(image(&app.large)),
        ProcessIcon::App(app) => square.child(image(&app.small)),
        ProcessIcon::Loading => square,
        ProcessIcon::Generic => square.child(icon(Icon::Command, theme.text_faint)),
    }
    .into_any_element()
}

/// Returns the width of a column, or `None` for a column that grows with the
/// window.
fn column_width(column: Column, shows_charts: bool) -> Option<Pixels> {
    // The width of a long value, such as "12.3 MB/s".
    let value = match column {
        Column::Name | Column::Path => return None,
        Column::Pid => return Some(px(68.)),
        Column::User => return Some(px(116.)),
        Column::Cpu => px(47.),
        Column::Memory => px(52.),
        Column::Gpu => px(39.),
        Column::Network | Column::Disk => px(64.),
        Column::Power => px(51.),
    };
    let chart = if shows_charts { chart_width() } else { px(0.) };
    Some(COLUMN_GAP + chart + value + VALUE_PADDING)
}

fn chart_width() -> Pixels {
    BAR_PITCH * trends::BARS as f32
}

/// Draws the bars of a chart. A process that uses a resource has a bar of at
/// least one pixel, so a low value differs from zero.
fn paint_trend(trend: &Trend, bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let pixel = px(1. / window.scale_factor());
    for (index, &share) in trend.iter().enumerate() {
        if share <= 0. {
            continue;
        }
        let height = (bounds.size.height * share).max(pixel);
        let origin = point(
            bounds.left() + BAR_PITCH * index as f32,
            bounds.bottom() - height,
        );
        window.paint_quad(fill(Bounds::new(origin, size(BAR_WIDTH, height)), color));
    }
}

/// Returns the smallest width that `columns` need.
fn total_width(columns: &[Column], shows_charts: bool) -> Pixels {
    columns
        .iter()
        .map(|&column| column_width(column, shows_charts).unwrap_or_else(|| min_width(column)))
        .fold(px(0.), |sum, width| sum + width)
}

/// Returns the smallest width of a column that grows with the window.
fn min_width(column: Column) -> Pixels {
    match column {
        Column::Path => PATH_MIN_WIDTH,
        _ => NAME_MIN_WIDTH,
    }
}

fn is_right_aligned(column: Column) -> bool {
    !matches!(column, Column::Name | Column::User | Column::Path)
}

impl Render for ProcessTable {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panels = self.monitor.read(cx).settings().panels;
        let layout = Layout::new(window.viewport_size(), panels);
        let inspector_width = match self.selected {
            Some(_) => layout.details_width(),
            None => px(0.),
        };
        let width = layout.process_table_width() - inspector_width - PANEL_PADDING * 2.;
        let columns = self.visible_columns(width);
        self.shows_path = columns.contains(&Column::Path);
        self.shows_charts = total_width(&columns, true) <= width;
        div()
            .id("process-table")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.render_toolbar(cx))
                    .child(
                        div()
                            .id("processes")
                            .role(Role::Table)
                            .aria_label("Processes")
                            .aria_row_count(self.rows.len())
                            .aria_column_count(columns.len())
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .child(self.render_header(&columns, cx))
                            .map(|this| {
                                if self.rows.is_empty() && !self.options.filter.is_empty() {
                                    this.child(self.render_no_match(cx))
                                } else {
                                    this.child(
                                        uniform_list(
                                            "process-rows",
                                            self.rows.len(),
                                            cx.processor(move |this, range, _, cx| {
                                                this.render_rows(range, &columns, cx)
                                            }),
                                        )
                                        .flex_1()
                                        .track_scroll(&self.scroll),
                                    )
                                }
                            }),
                    ),
            )
            .children(self.render_inspector(inspector_width, cx))
    }
}
