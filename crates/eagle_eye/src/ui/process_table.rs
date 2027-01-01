//! The list of processes.

use std::{cell::RefCell, ops::Range, rc::Rc};

use eagle_eye_metrics::{ProcessId, ProcessSample, Termination};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    IntoElement, Pixels, Render, Role, ScrollStrategy, Stateful, Subscription,
    UniformListScrollHandle, Window, canvas,
    component::{
        ActiveTheme as _, Icon, Selectable as _, Sizable as _, Theme,
        button::{Button, ButtonVariants as _},
        empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle},
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement as _,
    },
    div,
    prelude::{FluentBuilder, *},
    px, text, uniform_list,
};

use crate::{
    actions::{self, ToggleTree},
    assets::IconName,
    monitor::Monitor,
    process_list::{Column, Direction, Options, Row, Sort, arrange},
    theme::{CAPTION, DrawingColors as _, tabular_digits},
    trends::Trend,
    ui::{
        app_icons::{AppIcons, ProcessIcon},
        components::{PANEL_PADDING, control, controls},
        inspector::{Closed, Inspector},
        layout::Layout,
        process_row::{
            Cell, Placement, ROW_HEIGHT, RowContent, VALUE_PADDING, is_right_aligned, place,
            total_width,
        },
        termination::confirm_termination,
        text::RecentTexts,
    },
};

/// The space that each level of the tree adds.
const INDENT: Pixels = px(14.);
const TOGGLE_WIDTH: Pixels = px(14.);
/// The space between a toggle and the icon of the process.
const TOGGLE_GAP: Pixels = px(6.);
/// The charts of the other columns are weaker than the charts of the sorted
/// column.
const UNSORTED_CHART_OPACITY: f32 = 0.6;
const FILTER_WIDTH: Pixels = px(200.);
/// A narrower table needs the space of the process count for the filter.
const MIN_WIDTH_FOR_COUNT: Pixels = px(430.);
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
///
/// The table of GPUI Kit takes the left and right arrow keys, which move the marked
/// time. It also creates an element for each cell, which takes much longer than the
/// single element that draws a whole row.
pub struct ProcessTable {
    monitor: Entity<Monitor>,
    options: Options,
    pub(super) rows: Vec<Row>,
    /// The number of processes before filtering.
    total: usize,
    pub(super) selected: Option<ProcessId>,
    pub(super) inspector: Entity<Inspector>,
    /// The visible columns.
    pub(super) columns: Rc<[Placement]>,
    pub(super) shows_charts: bool,
    recent_values: Rc<RefCell<RecentTexts>>,
    icons: Entity<AppIcons>,
    pub(super) filter: Entity<InputState>,
    focus_handle: FocusHandle,
    scroll: UniformListScrollHandle,
    _subscriptions: [Subscription; 4],
}

impl Focusable for ProcessTable {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ProcessTable {
    pub fn new(monitor: Entity<Monitor>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Name, user, PID"));
        let icons = cx.new(|_| AppIcons::default());
        let inspector = cx.new(|cx| Inspector::new(icons.clone(), cx));
        let subscriptions = [
            cx.observe(&monitor, |this, _, cx| this.refresh(cx)),
            cx.observe(&icons, |_, _, cx| cx.notify()),
            cx.subscribe(&filter, |this, filter, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.options.filter = filter.read(cx).value().to_string();
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    this.refresh(cx);
                }
            }),
            cx.subscribe_in(&inspector, window, |this, _, _: &Closed, window, cx| {
                this.focus_handle.focus(window, cx);
                this.select(None, cx);
            }),
        ];
        let mut table = Self {
            monitor,
            options: Options::default(),
            rows: Vec::new(),
            total: 0,
            selected: None,
            inspector,
            columns: Rc::new([]),
            shows_charts: true,
            recent_values: Rc::default(),
            icons,
            filter,
            focus_handle: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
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
        let recent_use = self.selected.map_or_else(Vec::new, |id| {
            let trends = monitor.trends();
            Column::MEASUREMENTS
                .into_iter()
                .filter_map(|column| Some((column, trends.recent_use(id, column)?)))
                .collect()
        });
        self.inspector.update(cx, |inspector, cx| {
            inspector.show(self.selected, processes, recent_use, cx);
        });
        cx.notify();
    }

    fn select(&mut self, id: Option<ProcessId>, cx: &mut Context<Self>) {
        if self.selected != id {
            self.selected = id;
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
            filter.focus(window, cx);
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
                .update(cx, |filter, cx| filter.clean(window, cx));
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
        if let Some(process) = self.inspector.read(cx).process().cloned() {
            confirm_termination(&process, termination, window, cx);
        }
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

    /// Describes how many processes the list shows.
    pub(super) fn count(&self, cx: &App) -> String {
        if !self.options.filter.is_empty() {
            format!("{} of {}", self.rows.len(), self.total)
        } else if self.monitor.read(cx).shows_every_process() {
            self.total.to_string()
        } else {
            format!("{} busiest", self.total)
        }
    }

    /// Returns the width of the table without the details.
    fn width(&self, window: &Window, cx: &App) -> Pixels {
        let panels = self.monitor.read(cx).settings().panels;
        let layout = Layout::new(window.viewport_size(), panels);
        match self.selected {
            Some(_) => layout.process_table_width() - layout.details_width(),
            None => layout.process_table_width(),
        }
    }

    fn render_no_match(&self) -> impl IntoElement + use<> {
        let title = format!("No process matches “{}”", self.options.filter);
        Empty::new().header(
            EmptyHeader::new()
                .title(EmptyTitle::new().child(text!(title)))
                .description(
                    EmptyDescription::new().child(text!("Press Escape to clear the filter.")),
                ),
        )
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let sort = self.options.sort;
        div()
            .id("process-header")
            .role(Role::Row)
            .flex()
            .flex_none()
            .h(ROW_HEIGHT)
            .px(PANEL_PADDING)
            .text_size(CAPTION)
            .border_b_1()
            .border_color(theme.border)
            .children(self.columns.iter().map(|&placement| {
                let column = placement.column;
                let is_sorted = sort.column == column;
                let direction = match sort.direction {
                    Direction::Ascending => IconName::ArrowUp,
                    Direction::Descending => IconName::ArrowDown,
                };
                let label = match (is_sorted, sort.direction) {
                    (false, _) => format!("Sort by {}", column.label()),
                    (true, Direction::Ascending) => format!("{}, ascending", column.label()),
                    (true, Direction::Descending) => format!("{}, descending", column.label()),
                };
                control(column.label(), Role::ColumnHeader, label, theme)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_0p5()
                    .w(placement.width)
                    .pl(placement.padding)
                    .when(is_right_aligned(column), |this| {
                        this.justify_end().pr(VALUE_PADDING - px(1.))
                    })
                    // The focus ring stays outside the text.
                    .when(column == Column::Name, |this| {
                        this.ml(px(-1.)).w(placement.width + px(1.))
                    })
                    .text_color(if is_sorted {
                        theme.foreground
                    } else {
                        theme.muted_foreground
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.options.sort = this.options.sort.toggled(column);
                        this.refresh(cx);
                    }))
                    .when(is_sorted, |this| {
                        this.child(
                            Icon::new(direction)
                                .small()
                                .text_color(theme.muted_foreground),
                        )
                    })
                    .child(column.label())
            }))
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        range
            .filter_map(|index| Some((index, self.rows.get(index)?)))
            .map(|(index, row)| {
                let icon = self.process_icon(&row.process, cx);
                let element = self.render_row(index, row, icon, cx);
                element
                    .when(window.is_a11y_active(), |this| {
                        this.aria_description(self.describe(&row.process))
                    })
                    .into_any_element()
            })
            .collect()
    }

    /// Returns the values in a row for VoiceOver, in the order of the columns.
    fn describe(&self, process: &ProcessSample) -> String {
        let columns = self.columns.iter().map(|placement| placement.column);
        let cells = columns
            // The row has the name of the process as its own name.
            .filter(|&column| column != Column::Name)
            .map(|column| (column.name(), column.text_with_unit(process)))
            .filter(|(_, text)| !text.is_empty())
            .map(|(name, text)| format!("{name} {text}"));
        cells.collect::<Vec<_>>().join(", ")
    }

    /// Returns the view next to the table, or `None` if no process is selected.
    pub fn details(&self) -> Option<Entity<Inspector>> {
        self.selected.map(|_| self.inspector.clone())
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
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let id = row.process.identity.id;
        let is_selected = self.selected == Some(id);
        let (raised, hover) = (theme.list_active, theme.list_hover);
        let indent = if self.options.is_tree {
            INDENT * row.depth as f32
        } else {
            px(0.)
        };
        let toggle = row
            .is_expanded
            .filter(|_| self.options.is_tree)
            .map(|is_expanded| self.render_toggle(index, id, is_expanded, cx).ml(indent));
        let content = RowContent {
            icon,
            icon_color: self.quiet_color(row, theme),
            // In a tree, the toggle has its space in each row.
            indent: if self.options.is_tree {
                indent + TOGGLE_WIDTH + TOGGLE_GAP
            } else {
                indent
            },
            cells: self
                .columns
                .iter()
                .map(|placement| self.cell(placement.column, row, cx))
                .collect(),
        };
        let (columns, recent_values) = (self.columns.clone(), self.recent_values.clone());
        div()
            .id(("process", index))
            .role(Role::Row)
            .aria_label(row.process.identity.name.clone())
            .aria_selected(is_selected)
            .aria_row_index(index)
            .aria_level(row.depth + 1)
            .relative()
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
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        let recent_values = &mut recent_values.borrow_mut();
                        content.paint(&columns, recent_values, bounds, window, cx);
                    },
                )
                .absolute()
                .top_0()
                .bottom_0()
                .left(PANEL_PADDING)
                .right(PANEL_PADDING),
            )
            .children(toggle)
    }

    /// Shows a button that hides or shows the children of a process.
    ///
    /// A button of GPUI Kit is higher than the text of a row. The keyboard has its
    /// own commands for the children, so the button needs no keyboard focus.
    fn render_toggle(
        &self,
        index: usize,
        id: ProcessId,
        is_expanded: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (name, label) = if is_expanded {
            (IconName::ChevronDown, "Hide child processes")
        } else {
            (IconName::ChevronRight, "Show child processes")
        };
        div()
            .id(("expand", index))
            .role(Role::Button)
            .aria_label(label)
            .aria_expanded(is_expanded)
            .w(TOGGLE_WIDTH)
            .child(
                Icon::new(name)
                    .small()
                    .text_color(cx.theme().muted_foreground),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.set_expanded(id, !is_expanded, cx);
            }))
    }

    /// Returns the color of zeros, unavailable values, and generic icons. The
    /// faint color has too little contrast on the background of the selected row.
    fn quiet_color(&self, row: &Row, theme: &Theme) -> Hsla {
        if self.selected == Some(row.process.identity.id) {
            theme.muted_foreground
        } else {
            theme.faint()
        }
    }

    pub(super) fn cell(&self, column: Column, row: &Row, cx: &App) -> Cell {
        let theme = cx.theme();
        let is_sorted = self.options.sort.column == column;
        let color = match column.value(&row.process) {
            _ if column == Column::Name => theme.foreground,
            None if column.is_measurement() => self.quiet_color(row, theme),
            Some(value) if value < column.smallest_shown_value() => self.quiet_color(row, theme),
            Some(_) if is_sorted => theme.foreground,
            _ => theme.muted_foreground,
        };
        Cell {
            text: column.text(&row.process).into(),
            color,
            chart: self.chart(column, row, cx),
        }
    }

    /// Returns the latest use of a process as a chart. The chart has the color
    /// of the panel that shows the same resource.
    fn chart(&self, column: Column, row: &Row, cx: &App) -> Option<(Trend, Hsla)> {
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
        Some((trend, color))
    }
}

impl Render for ProcessTable {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = self.width(window, cx) - PANEL_PADDING * 2.;
        let columns = self.visible_columns(width);
        self.shows_charts = total_width(&columns, true) <= width;
        self.columns = place(&columns, width, self.shows_charts).into();
        div()
            .id("processes")
            .role(Role::Table)
            .aria_label("Processes")
            .aria_row_count(self.rows.len())
            .aria_column_count(columns.len())
            .flex()
            .flex_col()
            .size_full()
            .child(self.render_header(cx))
            .map(|this| {
                if self.rows.is_empty() && !self.options.filter.is_empty() {
                    return this.child(self.render_no_match());
                }
                let rows = uniform_list(
                    "process-rows",
                    self.rows.len(),
                    cx.processor(|this, range, window, cx| this.render_rows(range, window, cx)),
                )
                .debug_selector(|| "process-rows".to_owned())
                .size_full()
                .track_scroll(&self.scroll);
                this.child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(rows)
                        .vertical_scrollbar(&self.scroll),
                )
            })
    }
}

/// The title of the list with the controls above it.
///
/// The list changes when the pointer enters another row. The controls are a view
/// next to the list, so they need no new frame then.
pub struct Toolbar {
    table: Entity<ProcessTable>,
    filter: Entity<InputState>,
    /// The number of processes, as the view shows it.
    count: String,
    is_tree: bool,
    _subscription: Subscription,
}

impl Toolbar {
    pub fn new(table: Entity<ProcessTable>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&table, |this, table, cx| {
            let table = table.read(cx);
            let (count, is_tree) = (table.count(cx), table.options.is_tree);
            if this.count != count || this.is_tree != is_tree {
                this.count = count;
                this.is_tree = is_tree;
                cx.notify();
            }
        });
        let content = table.read(cx);
        Self {
            filter: content.filter.clone(),
            count: content.count(cx),
            is_tree: content.options.is_tree,
            table,
            _subscription: subscription,
        }
    }
}

impl Render for Toolbar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let width = self.table.read(cx).width(window, cx);
        div()
            .flex()
            .size_full()
            .items_center()
            .gap_2()
            .px(PANEL_PADDING)
            .child(
                div()
                    .debug_selector(|| "process-table-title".to_owned())
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!("Processes")),
            )
            .when(width >= MIN_WIDTH_FOR_COUNT, |this| {
                this.child(
                    div()
                        .flex_none()
                        .text_color(theme.muted_foreground)
                        .font_features(tabular_digits())
                        .child(text!(self.count.clone())),
                )
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .min_w_0()
                    .ml_auto()
                    .child(
                        controls().child(
                            Button::new("tree")
                                .ghost()
                                .small()
                                .icon(IconName::ListTree)
                                .tooltip("Show child processes below their parent")
                                .selected(self.is_tree)
                                .toggled(self.is_tree)
                                .on_click(actions::dispatch(ToggleTree)),
                        ),
                    )
                    .child(
                        div()
                            .debug_selector(|| "process-filter".to_owned())
                            .min_w_0()
                            .w(FILTER_WIDTH)
                            .child(
                                Input::new(&self.filter)
                                    .small()
                                    .aria_label("Filter processes")
                                    .prefix(
                                        Icon::new(IconName::Search)
                                            .small()
                                            .text_color(theme.muted_foreground),
                                    )
                                    .cleanable(true),
                            ),
                    ),
            )
    }
}
