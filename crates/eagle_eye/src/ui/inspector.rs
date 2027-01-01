//! The details of the selected process.

use eagle_eye_metrics::{ProcessDetails, ProcessId, ProcessSample, ProcessState, process_details};
use gpui_kit::{
    Bounds, Context, Div, ElementId, Entity, EventEmitter, FontWeight, Hsla, IntoElement, Pixels,
    Render, Role, ScrollHandle, SharedString, Stateful, Subscription, Task, Window, canvas,
    component::{
        ActiveTheme as _, Icon, Sizable as _, Theme,
        button::{Button, ButtonVariants as _},
        description_list::DescriptionList,
        scroll::ScrollableElement as _,
    },
    div, fill, img, point,
    prelude::*,
    px, text,
};

use crate::{
    actions::{self, ForceQuitProcess, QuitProcess},
    assets::IconName,
    format,
    process_list::Column,
    resource::Resource,
    theme::{CAPTION, DrawingColors as _, TITLE, tabular_digits},
    trends::RecentUse,
    ui::{
        app_icons::{AppIcons, ProcessIcon},
        components::{self, PANEL_PADDING, TITLE_BAND_HEIGHT, controls, tooltip},
    },
};

const ICON_SIZE: Pixels = px(32.);
const LABEL_WIDTH: Pixels = px(88.);
const CHART_LABEL_HEIGHT: Pixels = px(17.);
/// The height of a chart with its baseline.
const CHART_HEIGHT: Pixels = px(24.);
const LINE_THICKNESS: Pixels = px(1.);
const AREA_OPACITY: f32 = 0.28;

/// Announces that the user closed the details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Closed;

/// Shows one process of the displayed sample.
pub struct Inspector {
    id: Option<ProcessId>,
    /// `None` if the sample does not contain the process.
    process: Option<ProcessSample>,
    /// The use of each resource up to the displayed sample.
    pub(super) recent_use: Vec<(Column, RecentUse)>,
    /// The name and the PID of the parent process.
    parent: String,
    details: Option<ProcessDetails>,
    details_task: Task<()>,
    icons: Entity<AppIcons>,
    scroll: ScrollHandle,
    _subscription: Subscription,
}

impl EventEmitter<Closed> for Inspector {}

impl Inspector {
    pub fn new(icons: Entity<AppIcons>, cx: &mut Context<Self>) -> Self {
        Self {
            id: None,
            process: None,
            recent_use: Vec::new(),
            parent: String::new(),
            details: None,
            details_task: Task::ready(()),
            _subscription: cx.observe(&icons, |_, _, cx| cx.notify()),
            icons,
            scroll: ScrollHandle::new(),
        }
    }

    /// Shows the process with the given ID. `processes` belong to the displayed
    /// sample, and `recent_use` ends with it.
    pub fn show(
        &mut self,
        id: Option<ProcessId>,
        processes: &[ProcessSample],
        recent_use: Vec<(Column, RecentUse)>,
        cx: &mut Context<Self>,
    ) {
        if self.id != id {
            self.id = id;
            self.details = None;
            self.details_task = Task::ready(());
        }
        self.recent_use = recent_use;
        let Some(id) = id else {
            self.process = None;
            return;
        };
        self.process = processes
            .iter()
            .find(|process| process.identity.id == id)
            .cloned();
        if let Some(process) = &self.process {
            self.parent = parent(process, processes);
        }
        self.load_details(id, cx);
        cx.notify();
    }

    /// Returns the process, or `None` if the displayed sample does not contain
    /// it.
    pub fn process(&self) -> Option<&ProcessSample> {
        self.process.as_ref()
    }

    fn load_details(&mut self, id: ProcessId, cx: &mut Context<Self>) {
        let load = cx.background_spawn(async move { process_details(id) });
        self.details_task = cx.spawn(async move |this, cx| {
            let details = load.await;
            this.update(cx, |this, cx| {
                if this.details != details {
                    this.details = details;
                    cx.notify();
                }
            })
            .ok();
        });
    }

    /// Returns the command line, or the path of the executable if the arguments
    /// are not available.
    fn command(&self, process: &ProcessSample) -> Option<String> {
        self.details
            .as_ref()
            .map(|details| details.arguments.join(" "))
            .filter(|arguments| !arguments.is_empty())
            .or_else(|| process.identity.path.clone())
    }

    /// Returns the facts that identify the process.
    fn identity_facts(&self, process: &ProcessSample) -> Vec<(&'static str, String)> {
        let identity = &process.identity;
        let mut facts = vec![
            ("PID", identity.id.pid().to_string()),
            ("Parent", self.parent.clone()),
            ("User", identity.user.to_string()),
            ("Started", format::date_time(identity.id.started_at())),
        ];
        match process.state {
            ProcessState::Active => {}
            ProcessState::Stopped => facts.push(("State", "Stopped".to_owned())),
            ProcessState::Zombie => facts.push(("State", "Zombie".to_owned())),
        }
        facts
    }

    /// Returns the facts about the resource use that the charts do not show.
    fn use_facts(&self, process: &ProcessSample) -> Vec<(&'static str, String)> {
        let mut facts = Vec::new();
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
            // Few processes use the Neural Engine.
            if usage.neural_engine_memory > 0 {
                let memory = format::memory(usage.neural_engine_memory);
                facts.push(("Neural Engine memory", memory));
            }
        }
        facts
    }
}

/// Returns the charts of the measurements that macOS reports for `process`.
fn charts(process: &ProcessSample, recent_use: &[(Column, RecentUse)]) -> Vec<Chart> {
    recent_use
        .iter()
        .filter_map(|&(column, shares)| {
            Some(Chart {
                resource: column.resource()?,
                label: column.name(),
                value: column.text_with_unit(process),
                is_zero: column.value(process)? < column.smallest_shown_value(),
                shares,
            })
        })
        .collect()
}

/// The recent use of one resource with its current value.
struct Chart {
    resource: Resource,
    label: &'static str,
    value: String,
    /// Whether the value looks like zero.
    is_zero: bool,
    shares: RecentUse,
}

impl Chart {
    fn render(self, theme: &Theme) -> Stateful<Div> {
        let Self { shares, .. } = self;
        let (color, grid) = (theme.resource(self.resource), theme.chart_grid);
        let value_color = if self.is_zero {
            theme.faint()
        } else {
            theme.foreground
        };
        div()
            .id((ElementId::from(self.label), "chart"))
            .role(Role::Figure)
            .aria_label(self.label)
            .aria_value(self.value.clone())
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .h(CHART_LABEL_HEIGHT)
                    .child(div().text_color(theme.muted_foreground).child(self.label))
                    .child(
                        div()
                            .text_color(value_color)
                            .font_features(tabular_digits())
                            .child(self.value),
                    ),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| paint_chart(&shares, bounds, color, grid, window),
                )
                .h(CHART_HEIGHT),
            )
    }
}

/// A level part of the line in a chart.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Level {
    left: Pixels,
    right: Pixels,
    /// The height above the baseline. It is zero only without any use.
    height: Pixels,
}

/// Returns the level parts of the line in `area`. A missing sample leaves a gap
/// between two parts.
///
/// `pixel` is the size of a device pixel. All positions are multiples of it, so
/// the edges of the shapes are sharp.
fn levels(shares: &RecentUse, area: Bounds<Pixels>, pixel: Pixels) -> Vec<Level> {
    let pitch = area.size.width / shares.len() as f32;
    let round = |length: Pixels| pixel * (length / pixel).round();
    let height = |share: f32| {
        if share > 0. {
            round(area.size.height * share).max(LINE_THICKNESS)
        } else {
            px(0.)
        }
    };
    let mut levels: Vec<Level> = Vec::new();
    for (index, share) in shares.iter().enumerate() {
        let &Some(share) = share else {
            continue;
        };
        let edge = |index: usize| round(area.left() + pitch * index as f32);
        let level = Level {
            left: edge(index),
            right: edge(index + 1),
            height: height(share),
        };
        match levels.last_mut() {
            Some(last) if last.right == level.left && last.height == level.height => {
                last.right = level.right;
            }
            _ => levels.push(level),
        }
    }
    levels
}

/// Returns the vertical line between two neighbors. It is above the area of the
/// higher one.
///
/// It is `None` if a sample is missing between them, or if their lines touch
/// each other without it.
fn step(before: Level, after: Level, baseline: Pixels) -> Option<Bounds<Pixels>> {
    let edge = after.left;
    if before.right != edge || (before.height - after.height).abs() < LINE_THICKNESS {
        return None;
    }
    let left = if before.height > after.height {
        edge - LINE_THICKNESS
    } else {
        edge
    };
    let top = baseline - before.height.max(after.height);
    // The step ends at the lower edge of the other line. A neighbor without any
    // use has only the baseline.
    let bottom = (baseline - before.height.min(after.height) + LINE_THICKNESS).min(baseline);
    let bottom_right = point(left + LINE_THICKNESS, bottom);
    Some(Bounds::from_corners(point(left, top), bottom_right))
}

/// Draws a line above a translucent area, as the charts of the panels do. A
/// constant value then does not become a heavy block.
///
/// Neither the line nor the baseline covers a missing sample.
fn paint_chart(
    shares: &RecentUse,
    bounds: Bounds<Pixels>,
    color: Hsla,
    grid: Hsla,
    window: &mut Window,
) {
    let baseline = bounds.bottom() - LINE_THICKNESS;
    let area = Bounds::from_corners(bounds.origin, point(bounds.right(), baseline));
    let levels = levels(shares, area, px(1. / window.scale_factor()));
    let level_line = |left, right, top| {
        Bounds::from_corners(point(left, top), point(right, top + LINE_THICKNESS))
    };
    window.paint_layer(|window| {
        for part in levels.chunk_by(|before, after| before.right == after.left) {
            let (left, right) = (part[0].left, part[part.len() - 1].right);
            window.paint_quad(fill(level_line(left, right, baseline), grid));
        }
        for level in levels.iter().filter(|level| level.height > px(0.)) {
            let top_left = point(level.left, baseline - level.height);
            let below_line = Bounds::from_corners(top_left, point(level.right, baseline));
            window.paint_quad(fill(below_line, color.opacity(AREA_OPACITY)));
        }
    });
    // The line covers the upper edge of the area, so it needs its own layer.
    window.paint_layer(|window| {
        for level in levels.iter().filter(|level| level.height > px(0.)) {
            let line = level_line(level.left, level.right, baseline - level.height);
            window.paint_quad(fill(line, color));
        }
        for pair in levels.windows(2) {
            if let Some(step) = step(pair[0], pair[1], baseline) {
                window.paint_quad(fill(step, color));
            }
        }
    });
}

/// Shows facts with different labels. A long value ends with an ellipsis.
///
/// VoiceOver reads the label together with the complete value.
fn render_facts(facts: Vec<(&'static str, String)>) -> DescriptionList {
    let facts = facts.into_iter().map(|(label, value)| {
        let value = div()
            .id((ElementId::from(label), "fact"))
            .role(Role::Label)
            .aria_value(format!("{label}: {value}"))
            .truncate()
            .font_features(tabular_digits())
            .child(value);
        (label.into(), value)
    });
    components::facts(LABEL_WIDTH, facts)
}

/// Describes the parent of `process`. The sample can lack the parent.
fn parent(process: &ProcessSample, processes: &[ProcessSample]) -> String {
    let pid = process.parent_pid;
    match processes
        .iter()
        .find(|other| other.identity.id.pid() == pid)
    {
        Some(parent) => format!("{} ({pid})", parent.identity.name),
        None => pid.to_string(),
    }
}

/// Shows the icon of a process. The space stays empty until the icon is loaded,
/// so the name does not move.
fn render_icon(process_icon: &ProcessIcon, theme: &Theme) -> Div {
    let place = div().flex_none();
    match process_icon {
        ProcessIcon::App(app) => place.child(img(app.large.clone()).size(ICON_SIZE)),
        ProcessIcon::Loading => place.size(ICON_SIZE),
        ProcessIcon::Generic => place.child(
            Icon::new(IconName::SquareTerminal)
                .small()
                .text_color(theme.faint()),
        ),
    }
}

/// Shows the name on the title line of the panels.
fn render_title(name: String, process_icon: Option<ProcessIcon>, close: Div, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .min_h(TITLE_BAND_HEIGHT)
        .children(process_icon.map(|icon| render_icon(&icon, theme)))
        .child(
            div()
                .id("title")
                .debug_selector(|| "process-details-title".to_owned())
                .role(Role::Heading)
                .aria_label(name.clone())
                .flex_1()
                .min_w_0()
                .text_size(TITLE)
                .font_weight(FontWeight::SEMIBOLD)
                .child(name),
        )
        .child(close)
}

/// Explains why the sample has no readings for the selected process.
fn render_missing_process(close: Div, theme: &Theme) -> Div {
    let message = "This sample does not contain the selected process. The process ended, or it \
                   was not among the busiest.";
    div()
        .flex()
        .items_start()
        .gap_2()
        // The button and the first line of the message are on the title line.
        .pt_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pt_1()
                .text_color(theme.muted_foreground)
                .child(text!(message)),
        )
        .child(close)
}

fn render_buttons() -> Div {
    controls()
        .child(
            Button::new("quit-process")
                .outline()
                .small()
                .label("Quit…")
                .on_click(actions::dispatch(QuitProcess)),
        )
        .child(
            Button::new("force-quit-process")
                .danger()
                .small()
                .label("Force quit…")
                .on_click(actions::dispatch(ForceQuitProcess)),
        )
}

fn render_command(command: SharedString, theme: &Theme) -> impl IntoElement {
    div()
        .id("command")
        .text_size(CAPTION)
        .text_color(theme.muted_foreground)
        .line_clamp(6)
        .text_ellipsis()
        .child(text!(command.clone()))
        .tooltip(tooltip(command))
}

impl Render for Inspector {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let process_icon = self.process.as_ref().map(|process| {
            let executable = process.identity.path.as_deref();
            self.icons
                .update(cx, |icons, cx| icons.icon(executable, cx))
        });
        let theme = cx.theme();
        let close = controls().child(
            Button::new("close-details")
                .ghost()
                .small()
                .icon(IconName::X)
                .tooltip("Close the details")
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed))),
        );
        let panel = div()
            .id("inspector")
            .role(Role::Complementary)
            .aria_label("Selected process")
            .flex()
            .flex_col()
            .size_full()
            .px(PANEL_PADDING)
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        let scroll = &self.scroll;
        // The scrollbar covers the panel, so it does not scroll with the content.
        let with_scrollbar = |panel: Stateful<Div>| {
            div()
                .relative()
                .size_full()
                .child(panel)
                .vertical_scrollbar(scroll)
        };
        let Some(process) = &self.process else {
            return with_scrollbar(panel.child(render_missing_process(close, theme)));
        };

        let identity = &process.identity;
        let charts = charts(process, &self.recent_use).into_iter();
        let use_facts = self.use_facts(process);
        let restriction = "macOS shows the other readings of this process only to administrators.";
        let title = render_title(identity.name.clone(), process_icon, close, theme);
        let content = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_3()
            .pb_4()
            .when(!identity.id.is_kernel(), |this| {
                this.child(render_buttons())
            })
            .child(render_facts(self.identity_facts(process)))
            .children(charts.map(|chart| chart.render(theme)))
            .when(!use_facts.is_empty(), |this| {
                this.child(render_facts(use_facts))
            })
            .when(process.usage.is_none(), |this| {
                this.child(
                    div()
                        .text_size(CAPTION)
                        .text_color(theme.faint())
                        .child(text!(restriction)),
                )
            })
            .when_some(self.command(process), |this, command| {
                this.child(render_command(command.into(), theme))
            });
        with_scrollbar(panel.child(title).child(content))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_kit::{TestAppContext, size};

    use super::*;
    use crate::{
        fixtures,
        trends::{SAMPLES, Trends},
    };

    #[gpui_kit::test]
    fn another_process_replaces_all_facts(cx: &mut TestAppContext) {
        let icons = cx.new(|_| AppIcons::default());
        let inspector = cx.new(|cx| Inspector::new(icons, cx));
        // This test runs in the first process. The second one does not exist.
        let running = ProcessId::of_running(std::process::id() as i32).unwrap();
        let mut first = fixtures::process(running.pid(), 7, "first", Some(1.0));
        Arc::make_mut(&mut first.identity).id = running;
        let second = fixtures::process(i32::MAX, 0, "second", Some(1.0));
        let shell = fixtures::process(7, 1, "zsh", Some(0.0));
        let processes = [shell, first, second];
        let mut show = |index: usize, recent_use| {
            let id = processes[index].identity.id;
            inspector.update(cx, |inspector, cx| {
                inspector.show(Some(id), &processes, recent_use, cx);
                assert_eq!(inspector.process().unwrap().identity.id, id);
                // The arguments can contain private data, so they must never
                // appear below the name of another process.
                assert_eq!(inspector.details, None);
            });
            cx.run_until_parked();
            inspector.read_with(cx, |inspector, _| {
                let has_details = inspector.details.is_some();
                (
                    inspector.parent.clone(),
                    inspector.recent_use.len(),
                    has_details,
                )
            })
        };
        let recent_use = vec![(Column::Cpu, [Some(1.); SAMPLES])];
        assert_eq!(show(1, recent_use), ("zsh (7)".to_owned(), 1, true));
        assert_eq!(show(2, Vec::new()), ("0".to_owned(), 0, false));
    }

    #[gpui_kit::test]
    fn only_a_process_that_uses_the_neural_engine_has_its_memory(cx: &mut TestAppContext) {
        let icons = cx.new(|_| AppIcons::default());
        let inspector = cx.new(|cx| Inspector::new(icons, cx));
        let memory = |name: &str| {
            let processes = fixtures::snapshot(0).processes;
            let process = processes
                .iter()
                .find(|process| process.identity.name == name)
                .unwrap();
            let facts = inspector.read_with(cx, |inspector, _| inspector.use_facts(process));
            facts
                .into_iter()
                .find(|(label, _)| *label == "Neural Engine memory")
                .map(|(_, value)| value)
        };
        assert_eq!(memory("photoanalysisd").as_deref(), Some("148 MB"));
        assert_eq!(memory("Photos"), None);
    }

    /// Returns the labels and the values of the charts for the process `name`.
    fn labels(name: &str) -> Vec<(&'static str, String)> {
        let snapshot = fixtures::snapshot(0);
        let trends = Trends::from_samples([&snapshot]);
        let process = snapshot
            .processes
            .iter()
            .find(|process| process.identity.name == name)
            .unwrap();
        let recent_use = Column::MEASUREMENTS.map(|column| {
            let shares = trends.recent_use(process.identity.id, column).unwrap();
            (column, shares)
        });
        charts(process, &recent_use)
            .into_iter()
            .map(|chart| (chart.label, chart.value))
            .collect()
    }

    /// Returns the levels of a chart that ends with `newest`. Each sample is 4
    /// points wide, and the chart starts at 100 points and is 20 points high.
    fn newest_levels(newest: &[Option<f32>], pixel: f32) -> Vec<[f32; 3]> {
        let mut shares = [None; SAMPLES];
        shares[SAMPLES - newest.len()..].copy_from_slice(newest);
        let area = Bounds::new(
            point(px(100.), px(50.)),
            size(px(4.) * SAMPLES as f32, px(20.)),
        );
        levels(&shares, area, px(pixel))
            .into_iter()
            .map(|level| [level.left, level.right, level.height].map(Pixels::as_f32))
            .collect()
    }

    #[test]
    fn a_missing_sample_leaves_a_gap_in_the_line() {
        let shares = [Some(0.5), Some(0.5), None, Some(0.5), Some(0.)];
        assert_eq!(
            newest_levels(&shares, 1.),
            [[320., 328., 10.], [332., 336., 10.], [336., 340., 0.]]
        );
    }

    #[test]
    fn a_very_low_use_has_a_line() {
        assert_eq!(newest_levels(&[Some(0.001)], 0.5), [[336., 340., 1.]]);
    }

    #[test]
    fn the_line_is_aligned_with_the_pixels() {
        let mut shares = [Some(0.511); SAMPLES];
        shares[31] = Some(1.);
        // The width of a sample is not a whole number of pixels.
        let area = Bounds::new(point(px(7.), px(0.)), size(px(232.), px(23.)));
        for pixel in [px(1.), px(0.5)] {
            let levels = levels(&shares, area, pixel);
            assert_eq!(levels.len(), 3);
            assert_eq!(levels[0].right, levels[1].left);
            assert_eq!(levels[1].right, levels[2].left);
            for level in levels {
                for length in [level.left, level.right, level.height] {
                    assert_eq!((length / pixel).fract(), 0.);
                }
            }
        }
    }

    #[test]
    fn a_step_connects_two_levels() {
        let level = |left: f32, height: f32| Level {
            left: px(left),
            right: px(left + 4.),
            height: px(height),
        };
        let bounds = |left: f32, top: f32, bottom: f32| {
            Bounds::from_corners(
                point(px(left), px(top)),
                point(px(left) + LINE_THICKNESS, px(bottom)),
            )
        };
        let (low, high) = (3., 12.);
        let baseline = px(100.);
        assert_eq!(
            step(level(0., low), level(4., high), baseline),
            Some(bounds(4., 88., 98.))
        );
        assert_eq!(
            step(level(0., high), level(4., low), baseline),
            Some(bounds(3., 88., 98.))
        );
        assert_eq!(
            step(level(0., high), level(4., 0.), baseline),
            Some(bounds(3., 88., 100.))
        );
        // The lines of these levels already touch each other.
        assert_eq!(step(level(0., low), level(4., low + 0.5), baseline), None);
        // A sample is missing between these levels.
        assert_eq!(step(level(0., low), level(8., high), baseline), None);
    }

    #[test]
    fn a_process_has_a_chart_for_each_measurement() {
        let labels = labels("Photos").into_iter().map(|(label, _)| label);
        assert!(labels.eq(["CPU", "Memory", "GPU", "Network", "Disk", "Power"]));
    }

    #[test]
    fn a_process_of_another_user_has_only_charts_with_readings() {
        assert_eq!(labels("logd"), [("GPU", "0.0%".to_owned())]);
    }

    #[test]
    fn the_parent_has_a_name_only_if_the_sample_contains_it() {
        let shell = fixtures::process(7, 1, "zsh", Some(0.0));
        let child = fixtures::process(8, 7, "cargo", Some(1.0));
        assert_eq!(parent(&child, &[child.clone(), shell]), "zsh (7)");
        assert_eq!(parent(&child, std::slice::from_ref(&child)), "7");
    }
}
