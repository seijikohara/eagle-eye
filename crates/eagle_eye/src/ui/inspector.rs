//! The details of the selected process.

use eagle_eye_metrics::{ProcessDetails, ProcessId, ProcessSample, ProcessState, process_details};
use gpui::{
    Context, Div, Entity, EventEmitter, FontWeight, IntoElement, Pixels, Render, Role,
    SharedString, Subscription, Task, Window, div, img, prelude::*, px,
};

use crate::{
    actions::{self, ForceQuitProcess, QuitProcess},
    assets::Icon,
    format,
    theme::{ActiveTheme as _, Theme},
    ui::{
        app_icons::{AppIcons, ProcessIcon},
        components::{Button, PANEL_PADDING, TITLE_BAND_HEIGHT, fact_row, icon, tooltip},
    },
};

const ICON_SIZE: Pixels = px(32.);
const LABEL_WIDTH: Pixels = px(88.);

/// Announces that the user closed the details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Closed;

/// Shows one process of the displayed sample.
pub struct Inspector {
    id: Option<ProcessId>,
    /// `None` if the sample does not contain the process.
    process: Option<ProcessSample>,
    /// The name and the PID of the parent process.
    parent: String,
    details: Option<ProcessDetails>,
    details_task: Task<()>,
    icons: Entity<AppIcons>,
    _subscription: Subscription,
}

impl EventEmitter<Closed> for Inspector {}

impl Inspector {
    pub fn new(icons: Entity<AppIcons>, cx: &mut Context<Self>) -> Self {
        Self {
            id: None,
            process: None,
            parent: String::new(),
            details: None,
            details_task: Task::ready(()),
            _subscription: cx.observe(&icons, |_, _, cx| cx.notify()),
            icons,
        }
    }

    /// Shows the process with the given ID. `processes` belong to the displayed
    /// sample.
    pub fn show(
        &mut self,
        id: Option<ProcessId>,
        processes: &[ProcessSample],
        cx: &mut Context<Self>,
    ) {
        if self.id != id {
            self.id = id;
            self.details = None;
            self.details_task = Task::ready(());
        }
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

    fn facts(&self, process: &ProcessSample) -> Vec<(&'static str, String)> {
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
        ProcessIcon::Generic => place.child(icon(Icon::Command, theme.text_faint)),
    }
}

/// Shows the name on the title line of the panels.
fn render_title(
    name: String,
    process_icon: Option<ProcessIcon>,
    close: Button,
    theme: &Theme,
) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .min_h(TITLE_BAND_HEIGHT)
        .children(process_icon.map(|icon| render_icon(&icon, theme)))
        .child(
            div()
                .debug_selector(|| "process-details-title".to_owned())
                .flex_1()
                .min_w_0()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(name),
        )
        .child(close)
}

/// Explains why the sample has no readings for the selected process.
fn render_missing_process(close: Button, theme: &Theme) -> Div {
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
                .text_color(theme.text_muted)
                .child(message),
        )
        .child(close)
}

fn render_buttons() -> Div {
    div()
        .flex()
        .gap_2()
        .child(Button::new("quit-process", "Quit…").on_click(actions::dispatch(QuitProcess)))
        .child(
            Button::new("force-quit-process", "Force quit…")
                .destructive()
                .on_click(actions::dispatch(ForceQuitProcess)),
        )
}

fn render_command(command: SharedString, theme: &Theme) -> impl IntoElement {
    div()
        .id("command")
        .text_size(px(11.))
        .text_color(theme.text_muted)
        .line_clamp(6)
        .text_ellipsis()
        .child(command.clone())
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
        let close = Button::icon_only("close-details", "Close the details", Icon::Close)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed)));
        let panel = div()
            .id("inspector")
            .role(Role::Complementary)
            .aria_label("Selected process")
            .flex()
            .flex_col()
            .size_full()
            .px(PANEL_PADDING)
            .border_l_1()
            .border_color(theme.border)
            .overflow_y_scroll();
        let Some(process) = &self.process else {
            return panel.child(render_missing_process(close, theme));
        };

        let identity = &process.identity;
        let facts = self
            .facts(process)
            .into_iter()
            .map(|(label, value)| fact_row(label, value, LABEL_WIDTH, theme));
        let title = render_title(identity.name.clone(), process_icon, close, theme);
        let content =
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap_3()
                .pb_4()
                .when(!identity.id.is_kernel(), |this| {
                    this.child(render_buttons())
                })
                .child(div().flex().flex_col().gap_1().children(facts))
                .when(process.usage.is_none(), |this| {
                    this.child(div().text_size(px(11.)).text_color(theme.text_faint).child(
                        "macOS shows the resource use of this process only to administrators.",
                    ))
                })
                .when_some(self.command(process), |this, command| {
                    this.child(render_command(command.into(), theme))
                });
        panel.child(title).child(content)
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::fixtures;

    #[gpui::test]
    fn only_a_process_that_uses_the_neural_engine_has_its_memory(cx: &mut TestAppContext) {
        let icons = cx.new(|_| AppIcons::default());
        let inspector = cx.new(|cx| Inspector::new(icons, cx));
        let memory = |name: &str| {
            let processes = fixtures::snapshot(0).processes;
            let process = processes
                .iter()
                .find(|process| process.identity.name == name)
                .unwrap();
            let facts = inspector.read_with(cx, |inspector, _| inspector.facts(process));
            facts
                .into_iter()
                .find(|(label, _)| *label == "Neural Engine memory")
                .map(|(_, value)| value)
        };
        assert_eq!(memory("photoanalysisd").as_deref(), Some("148 MB"));
        assert_eq!(memory("Photos"), None);
    }

    #[test]
    fn the_parent_has_a_name_only_if_the_sample_contains_it() {
        let shell = fixtures::process(7, 1, "zsh", Some(0.0));
        let child = fixtures::process(8, 7, "cargo", Some(1.0));
        assert_eq!(parent(&child, &[child.clone(), shell]), "zsh (7)");
        assert_eq!(parent(&child, std::slice::from_ref(&child)), "7");
    }
}
