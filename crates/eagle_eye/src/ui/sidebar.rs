//! All resources at a glance.

use eagle_eye_metrics::HostInfo;
use gpui::{
    Context, Entity, FontWeight, IntoElement, MouseButton, Pixels, Render, Role, Subscription,
    Window, canvas, div, fill, point, prelude::*, px, size,
};

use crate::{
    alerts::Severity,
    assets::Icon,
    format,
    monitor::Monitor,
    resource::Resource,
    theme::ActiveTheme as _,
    ui::{
        components::{Reading, control, icon},
        plot::paint_sparkline,
        stage::TITLE_BAR_HEIGHT,
    },
};

pub const SIDEBAR_WIDTH: Pixels = px(224.);
/// The height of one resource. The list fills the height of the window.
const MIN_ITEM_HEIGHT: Pixels = px(66.);
const MAX_ITEM_HEIGHT: Pixels = px(116.);
const SPARKLINE_POINTS: usize = 100;

/// The list of resources. The resource in focus has color. The others are
/// neutral until they need attention.
pub struct Sidebar {
    monitor: Entity<Monitor>,
    _observation: Subscription,
}

impl Sidebar {
    pub fn new(monitor: Entity<Monitor>, cx: &mut Context<Self>) -> Self {
        let observation = cx.observe(&monitor, |_, _, cx| cx.notify());
        Self {
            monitor,
            _observation: observation,
        }
    }

    fn render_resource(&self, resource: Resource, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let monitor = self.monitor.read(cx);
        let is_focused = monitor.focus() == resource;
        let severity = monitor.severity(resource);
        let headline = monitor.snapshot().map_or_else(
            || format::UNAVAILABLE.to_owned(),
            |snapshot| resource.headline(snapshot),
        );
        let (stage, hover) = (theme.stage, theme.hover);
        let announcement = match severity {
            Some(Severity::Critical) => format!("{}, critical", resource.label()),
            Some(Severity::Warning) => format!("{}, warning", resource.label()),
            None => resource.label().to_owned(),
        };
        control(resource.label(), Role::Tab, announcement, theme)
            .aria_selected(is_focused)
            .aria_value(headline.clone())
            .flex()
            .flex_col()
            .flex_1()
            .min_h(MIN_ITEM_HEIGHT)
            .max_h(MAX_ITEM_HEIGHT)
            .gap_1p5()
            .px_2p5()
            .pt_2()
            .pb_2()
            .rounded(px(8.))
            .map(|this| {
                if is_focused {
                    this.bg(stage)
                } else {
                    this.hover(move |style| style.bg(hover))
                }
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.monitor
                    .update(cx, |monitor, cx| monitor.set_focus(resource, cx));
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .flex_none()
                    .h(px(20.))
                    .child(
                        div()
                            .flex_1()
                            .text_color(if is_focused {
                                theme.text
                            } else {
                                theme.text_muted
                            })
                            .when(is_focused, |this| this.font_weight(FontWeight::SEMIBOLD))
                            .child(resource.label()),
                    )
                    .when_some(severity, |this, severity| {
                        this.child(icon(Icon::Warning, theme.severity(severity)))
                    })
                    .child(Reading {
                        text: headline,
                        size: px(18.),
                        color: theme.text,
                    }),
            )
            .child(self.render_sparkline(resource, is_focused, severity, cx))
    }

    fn render_sparkline(
        &self,
        resource: Resource,
        is_focused: bool,
        severity: Option<Severity>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let color = match severity {
            Some(severity) => theme.severity(severity),
            None if is_focused => theme.resource(resource),
            None => theme.neutral,
        };
        let pin_color = theme.text_muted;
        let monitor = self.monitor.read(cx);
        let time_window = monitor.window();
        let pinned = monitor.pinned_time();
        let segments = monitor.history().points(
            resource.parts().iter().map(|part| part.series),
            time_window,
            SPARKLINE_POINTS,
        );
        let peak = segments
            .iter()
            .flatten()
            .map(|point| point.total())
            .fold(0., f32::max);
        let upper_bound = resource.scale().upper_bound(peak);
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                paint_sparkline(&segments, time_window, upper_bound, color, bounds, window);
                if let Some(time) = pinned {
                    let x = bounds.left() + bounds.size.width * time_window.position(time);
                    let line = gpui::Bounds::new(
                        point(x - px(0.5), bounds.top()),
                        size(px(1.), bounds.size.height),
                    );
                    window.paint_quad(fill(line, pin_color));
                }
            },
        )
        .w_full()
        .flex_1()
    }

    fn render_host(host: &HostInfo, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let cores = match host.gpu_cores {
            Some(gpu_cores) => format!("{} CPU and {gpu_cores} GPU cores", host.core_count()),
            None => format!("{} CPU cores", host.core_count()),
        };
        div()
            .px_4()
            .pb_4()
            .pt_2()
            .text_size(px(11.))
            .text_color(theme.text_faint)
            .child(div().text_color(theme.text_muted).child(host.chip.clone()))
            .child(cores)
            .child(format!(
                "{} memory, macOS {}",
                format::memory(host.memory),
                host.os_version
            ))
    }
}

impl Render for Sidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let host = self
            .monitor
            .read(cx)
            .host()
            .map(|host| Self::render_host(host, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().periphery)
            .child(
                div()
                    .id("sidebar-title-bar")
                    .h(TITLE_BAR_HEIGHT)
                    .flex_none()
                    .on_mouse_down(MouseButton::Left, |event, window, _| {
                        if event.click_count == 2 {
                            window.titlebar_double_click();
                        } else {
                            window.start_window_move();
                        }
                    }),
            )
            .child(
                div()
                    .id("resources")
                    .role(Role::TabList)
                    .aria_label("Resources")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_1()
                    .px_2()
                    .children(Resource::ALL.map(|resource| self.render_resource(resource, cx))),
            )
            .children(host)
    }
}
