//! The interactive chart of the focused resource.

use std::sync::Arc;

use eagle_eye_metrics::Snapshot;
use gpui::{
    App, Bounds, Context, CursorStyle, DispatchPhase, Entity, Hitbox, HitboxBehavior, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Render, Role,
    StyleRefinement, Subscription, Window, canvas, div, fill, point, prelude::*, px, size,
};

use crate::{
    format,
    history::{Millis, system_time},
    monitor::Monitor,
    process_list::Column,
    resource::Resource,
    theme::{ActiveTheme as _, tabular_digits},
    ui::{
        components::floating,
        plot::{Plot, PlotAreas, lane_clusters},
    },
};

const READOUT_WIDTH: Pixels = px(208.);

/// The pointer position inside the chart.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hover {
    /// The distance from the left edge of the chart.
    x: Pixels,
    chart_width: Pixels,
}

/// A chart with a crosshair. A click pins the moment below the pointer.
pub struct Timeline {
    monitor: Entity<Monitor>,
    plot: Entity<Plot>,
    hover: Option<Hover>,
    is_scrubbing: bool,
    _observation: Subscription,
}

impl Timeline {
    pub fn new(monitor: Entity<Monitor>, cx: &mut Context<Self>) -> Self {
        let observation = cx.observe(&monitor, |_, _, cx| cx.notify());
        Self {
            plot: cx.new(|cx| Plot::new(monitor.clone(), cx)),
            monitor,
            hover: None,
            is_scrubbing: false,
            _observation: observation,
        }
    }

    fn set_hover(&mut self, hover: Option<Hover>, cx: &mut Context<Self>) {
        if self.hover != hover {
            self.hover = hover;
            cx.notify();
        }
    }

    fn pin(&mut self, hover: Hover, cx: &mut Context<Self>) {
        self.monitor.update(cx, |monitor, cx| {
            let time = monitor.window().time_at(hover.x / hover.chart_width);
            monitor.pin(time, cx);
        });
    }

    /// Returns the sample below the pointer.
    fn hovered_sample(&self, cx: &App) -> Option<(Hover, Millis, Arc<Snapshot>)> {
        let hover = self.hover?;
        let monitor = self.monitor.read(cx);
        let time = monitor.window().time_at(hover.x / hover.chart_width);
        // Before the first sample, the chart is empty.
        if time < monitor.history().oldest_time()? {
            return None;
        }
        let (time, snapshot) = monitor.history().nearest(time)?;
        Some((hover, time, snapshot.clone()))
    }

    fn render_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let monitor = self.monitor.read(cx);
        let clusters = lane_clusters(monitor);
        let time_window = monitor.window();
        let pinned = monitor.pinned_time();
        let hovered = self.hovered_sample(cx).map(|(_, time, _)| time);
        let theme = cx.theme();
        let (pin_color, hover_color) = (theme.text, theme.text_faint);
        let timeline = cx.entity();
        canvas(
            move |bounds, window, _| {
                let areas = PlotAreas::new(bounds, &clusters);
                let hitbox = window.insert_hitbox(areas.content(), HitboxBehavior::Normal);
                (areas, hitbox)
            },
            move |_, (areas, hitbox), window, _| {
                window.set_cursor_style(CursorStyle::Crosshair, &hitbox);
                let content = areas.content();
                let mut paint_moment = |time: Millis, color, has_handle: bool| {
                    let x = areas.x(time_window, time);
                    if x < content.left() - px(1.) || x > content.right() + px(1.) {
                        return;
                    }
                    let line = Bounds::new(
                        point(x - px(0.5), content.top()),
                        size(px(1.), content.size.height),
                    );
                    window.paint_quad(fill(line, color));
                    if has_handle {
                        let handle = Bounds::new(
                            point(x - px(4.), content.top() - px(4.)),
                            size(px(8.), px(8.)),
                        );
                        window.paint_quad(fill(handle, color).corner_radii(px(4.)));
                    }
                };
                if let Some(time) = hovered {
                    paint_moment(time, hover_color, false);
                }
                if let Some(time) = pinned {
                    paint_moment(time, pin_color, true);
                }
                listen(&timeline, areas, &hitbox, window);
            },
        )
        .absolute()
        .size_full()
    }

    /// Shows the values below the pointer and the process that used the
    /// resource most.
    fn render_readout(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (hover, time, snapshot) = self.hovered_sample(cx)?;
        let resource = self.monitor.read(cx).focus();
        let theme = cx.theme();
        let row = |swatch: Option<gpui::Hsla>, label: String, value: String| {
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .when_some(swatch, |this, color| {
                    this.child(div().flex_none().size(px(7.)).rounded(px(2.)).bg(color))
                })
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_color(theme.text_muted)
                        .child(label),
                )
                .child(div().flex_none().child(value))
        };
        let parts = resource.parts().iter().map(|&part| {
            row(
                Some(theme.series(part.series)),
                part.label.to_owned(),
                resource.part_value(part, &snapshot),
            )
        });
        let is_right_half = hover.x > hover.chart_width / 2.;
        Some(
            floating(theme)
                .absolute()
                .top(px(8.))
                .map(|this| {
                    if is_right_half {
                        this.left(hover.x - READOUT_WIDTH - px(12.))
                    } else {
                        this.left(hover.x + px(12.))
                    }
                })
                .w(READOUT_WIDTH)
                .px_2p5()
                .py_2()
                .flex()
                .flex_col()
                .gap_1()
                .text_size(px(11.5))
                .font_features(tabular_digits())
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(format::clock(system_time(time))),
                )
                .children(parts)
                .when_some(leader(resource, &snapshot), |this, (name, value)| {
                    this.child(div().h(px(1.)).my_0p5().bg(theme.border))
                        .child(row(None, name, value))
                }),
        )
    }
}

/// Returns the process with the highest use of `resource`.
fn leader(resource: Resource, snapshot: &Snapshot) -> Option<(String, String)> {
    let column = Column::for_resource(resource)?;
    snapshot
        .processes
        .iter()
        .filter_map(|process| Some((process, column.value(process)?)))
        .filter(|&(_, value)| value > 0.)
        .max_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(process, _)| {
            (
                process.identity.name.clone(),
                column.text_with_unit(process),
            )
        })
}

/// Connects the pointer to the timeline.
fn listen(timeline: &Entity<Timeline>, areas: PlotAreas, hitbox: &Hitbox, window: &mut Window) {
    let hover_at = move |x: Pixels| {
        let chart = areas.chart;
        Hover {
            x: (x - chart.left()).clamp(px(0.), chart.size.width),
            chart_width: chart.size.width,
        }
    };
    window.on_mouse_event({
        let (timeline, hitbox) = (timeline.clone(), hitbox.clone());
        move |event: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble
                && event.button == MouseButton::Left
                && hitbox.is_hovered(window)
            {
                timeline.update(cx, |this, cx| {
                    this.is_scrubbing = true;
                    this.pin(hover_at(event.position.x), cx);
                });
            }
        }
    });
    window.on_mouse_event({
        let (timeline, hitbox) = (timeline.clone(), hitbox.clone());
        move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let hover = hover_at(event.position.x);
            let is_hovered = hitbox.is_hovered(window);
            timeline.update(cx, |this, cx| {
                let is_scrubbing = this.is_scrubbing && event.dragging();
                this.set_hover((is_hovered || is_scrubbing).then_some(hover), cx);
                if is_scrubbing {
                    this.pin(hover, cx);
                }
            });
        }
    });
    window.on_mouse_event({
        let timeline = timeline.clone();
        move |_: &MouseUpEvent, _, _, cx| timeline.update(cx, |this, _| this.is_scrubbing = false)
    });
}

impl Render for Timeline {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let resource = self.monitor.read(cx).focus();
        let description = self
            .monitor
            .read(cx)
            .snapshot()
            .map(|snapshot| resource.headline(snapshot))
            .unwrap_or_default();
        div()
            .id("timeline")
            .role(Role::Figure)
            .aria_label(format!("{} history", resource.label()))
            .aria_value(description)
            .relative()
            .size_full()
            .child(
                self.plot
                    .clone()
                    .cached(StyleRefinement::default().absolute().size_full()),
            )
            .child(self.render_overlay(cx))
            .children(self.render_readout(cx))
    }
}
