//! The interactive chart of one resource.

use std::{mem, sync::Arc};

use eagle_eye_metrics::Snapshot;
use gpui::{
    App, Bounds, Context, CursorStyle, DispatchPhase, Entity, Hitbox, HitboxBehavior, IntoElement,
    MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    Render, Role, StyleRefinement, Subscription, Window, anchored, canvas, deferred, div, fill,
    point, prelude::*, px, size,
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
        crosshair::{Crosshair, Mark},
        plot::{
            LABEL_LINE_HEIGHT, Plot, PlotAreas, lane_clusters, paint_shaped_label, shape_label,
        },
        scroller::Scroller,
    },
};

const READOUT_WIDTH: Pixels = px(208.);
/// The distance between the pointer and the readout.
const READOUT_DISTANCE: Pixels = px(12.);
const TAG_PADDING: Pixels = px(5.);
/// The distance between the marked moment and its tag.
const TAG_DISTANCE: Pixels = px(5.);

/// A chart with a crosshair. A click pins the moment below the pointer.
pub struct Timeline {
    resource: Resource,
    monitor: Entity<Monitor>,
    pub(super) crosshair: Entity<Crosshair>,
    plot: Entity<Plot>,
    /// The upper left corner of the readout in the window.
    readout_origin: Point<Pixels>,
    is_scrubbing: bool,
    _observations: [Subscription; 3],
}

impl Timeline {
    pub fn new(
        resource: Resource,
        monitor: Entity<Monitor>,
        crosshair: Entity<Crosshair>,
        scroller: Entity<Scroller>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observations = [
            cx.observe(&monitor, |_, _, cx| cx.notify()),
            cx.observe(&crosshair, |_, _, cx| cx.notify()),
            cx.observe(&scroller, |this, _, cx| {
                // Without a mark, only the plot moves.
                if this.crosshair.read(cx).mark().is_some() {
                    cx.notify();
                }
            }),
        ];
        Self {
            resource,
            plot: cx.new(|cx| Plot::new(resource, monitor.clone(), &scroller, cx)),
            monitor,
            crosshair,
            readout_origin: Point::default(),
            is_scrubbing: false,
            _observations: observations,
        }
    }

    fn pin(&mut self, position: f32, cx: &mut Context<Self>) {
        self.monitor.update(cx, |monitor, cx| {
            let time = monitor.window().time_at(position);
            monitor.pin(time, cx);
        });
    }

    /// Removes the mark if the pointer placed it above this chart.
    fn remove_mark(&mut self, cx: &mut Context<Self>) {
        let resource = self.resource;
        self.crosshair
            .update(cx, |crosshair, cx| crosshair.leave(resource, cx));
    }

    /// Returns the sample that the crosshair marks.
    fn marked_sample(&self, cx: &App) -> Option<(Mark, Millis, Arc<Snapshot>)> {
        let mark = self.crosshair.read(cx).mark()?;
        let monitor = self.monitor.read(cx);
        let time = monitor.window().time_at(mark.position);
        // Before the first sample, the chart is empty.
        if time < monitor.history().oldest_time()? {
            return None;
        }
        let (time, snapshot) = monitor.history().nearest(time)?;
        Some((mark, time, snapshot.clone()))
    }

    fn render_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let monitor = self.monitor.read(cx);
        let clusters = lane_clusters(self.resource, monitor);
        let time_window = monitor.window();
        let pinned = monitor.pinned_time();
        let marked = self.marked_sample(cx);
        let marked_time = marked.as_ref().map(|&(_, time, _)| time);
        // The chart below the pointer shows the readout instead.
        let tag = marked
            .filter(|(mark, ..)| mark.source != self.resource)
            .map(|(_, time, snapshot)| (time, self.resource.headline(&snapshot)));
        let theme = cx.theme();
        let (pin_color, mark_color) = (theme.text, theme.text_faint);
        let (tag_color, tag_background) = (theme.text, theme.raised);
        let timeline = cx.entity();
        canvas(
            move |bounds, window, _| {
                let areas = PlotAreas::new(bounds, &clusters);
                let hitbox = window.insert_hitbox(areas.content(), HitboxBehavior::Normal);
                (areas, hitbox)
            },
            move |_, (areas, hitbox), window, cx| {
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
                if let Some(time) = marked_time {
                    paint_moment(time, mark_color, false);
                }
                if let Some(time) = pinned {
                    paint_moment(time, pin_color, true);
                }
                if let Some((time, text)) = tag {
                    let label = shape_label(text.into(), tag_color, window);
                    let tag = size(label.width() + TAG_PADDING * 2., LABEL_LINE_HEIGHT + px(4.));
                    let x = areas.x(time_window, time);
                    let right = x + TAG_DISTANCE;
                    // On the right edge, the tag moves to the other side.
                    let left = if right + tag.width > content.right() {
                        x - TAG_DISTANCE - tag.width
                    } else {
                        right
                    };
                    let bounds = Bounds::new(point(left, content.top()), tag);
                    window.paint_quad(fill(bounds, tag_background).corner_radii(px(4.)));
                    let origin = bounds.origin + point(TAG_PADDING, px(2.));
                    paint_shaped_label(&label, origin, window, cx);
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
        let resource = self.resource;
        let (_, time, snapshot) = self
            .marked_sample(cx)
            .filter(|(mark, ..)| mark.source == resource)?;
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
        let readout = floating(theme)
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
            });
        // A panel can be narrower than the readout. The readout therefore
        // covers the neighbors, but it never leaves the window.
        Some(
            deferred(
                anchored()
                    .position(self.readout_origin)
                    .snap_to_window_with_margin(px(8.))
                    .child(readout),
            )
            .with_priority(1),
        )
    }
}

/// Returns the process with the highest use of `resource` and its use.
pub fn leader(resource: Resource, snapshot: &Snapshot) -> Option<(String, String)> {
    let column = Column::for_resource(resource);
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
    let position_at = move |x: Pixels| {
        let chart = areas.chart;
        ((x - chart.left()) / chart.size.width).clamp(0., 1.)
    };
    // The pointer often moves several times above the same sample. The mark
    // stays on the sample, so these movements need no new frame.
    let sample_at = move |this: &Timeline, x: Pixels, cx: &App| {
        let monitor = this.monitor.read(cx);
        let window = monitor.window();
        let time = window.time_at(position_at(x));
        let history = monitor.history();
        let is_recorded = history.oldest_time().is_some_and(|oldest| time >= oldest);
        history
            .nearest(time)
            .filter(|_| is_recorded)
            .map_or(x, |(time, _)| areas.x(window, time))
    };
    // Beyond the middle of the chart, the readout moves to the left side of
    // the pointer. The latest samples are on the right and stay visible.
    let readout_origin = move |x: Pixels| {
        let content = areas.content();
        let left = if x > content.center().x {
            x - READOUT_DISTANCE - READOUT_WIDTH
        } else {
            x + READOUT_DISTANCE
        };
        point(left, content.top() + px(8.))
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
                    this.pin(position_at(event.position.x), cx);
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
            let is_hovered = hitbox.is_hovered(window);
            timeline.update(cx, |this, cx| {
                let is_scrubbing = this.is_scrubbing && event.dragging();
                let resource = this.resource;
                let x = sample_at(this, event.position.x, cx);
                let position = position_at(x);
                if is_hovered || is_scrubbing {
                    this.readout_origin = readout_origin(x);
                    this.crosshair.update(cx, |crosshair, cx| {
                        crosshair.place(resource, position, cx);
                    });
                } else {
                    this.remove_mark(cx);
                }
                if is_scrubbing {
                    this.pin(position, cx);
                }
            });
        }
    });
    window.on_mouse_event({
        let (timeline, hitbox) = (timeline.clone(), hitbox.clone());
        move |_: &MouseUpEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let is_hovered = hitbox.is_hovered(window);
            timeline.update(cx, |this, cx| {
                if mem::take(&mut this.is_scrubbing) && !is_hovered {
                    this.remove_mark(cx);
                }
            });
        }
    });
    // The pointer can leave the window without a movement outside the chart.
    window.on_mouse_event({
        let timeline = timeline.clone();
        move |_: &MouseExitEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble {
                timeline.update(cx, |this, cx| {
                    if !this.is_scrubbing {
                        this.remove_mark(cx);
                    }
                });
            }
        }
    });
}

impl Render for Timeline {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let resource = self.resource;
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
