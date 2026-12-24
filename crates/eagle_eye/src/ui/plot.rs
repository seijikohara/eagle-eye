//! Drawing of time-based charts.

use std::ops::Range;

use gpui::{
    App, Bounds, Context, Entity, Font, Hsla, PathBuilder, Pixels, Point, SharedString,
    Subscription, TextAlign, TextRun, Window, canvas, fill, point, prelude::*, px, size,
};

use crate::{
    format,
    history::{ChartPoint, Millis, Segment, TimeWindow, system_time},
    monitor::Monitor,
    resource::{ChartStyle, Resource, Scale, TimeRange},
    theme::{ActiveTheme as _, Theme, tabular_digits},
};

const LINE_WIDTH: Pixels = px(1.5);
const LABEL_SIZE: Pixels = px(10.5);
const LABEL_LINE_HEIGHT: Pixels = px(14.);

/// The space for value labels on the right side of a chart.
const VALUE_AXIS_WIDTH: Pixels = px(74.);
/// The space for time labels below a chart.
const TIME_AXIS_HEIGHT: Pixels = px(20.);

/// The number of core lanes that keep their full height.
const MAX_LANES_HEIGHT: Pixels = px(132.);
const LANE_HEIGHT: Pixels = px(9.);
const LANE_GAP: Pixels = px(1.);
/// The space between two groups of cores and above the first group.
const CLUSTER_GAP: Pixels = px(7.);
/// The number of colors in a core lane. Neighbors with the same color become
/// one rectangle, which keeps the number of drawn shapes small.
const LANE_STEPS: f32 = 24.;

const MAX_POINTS: usize = 420;
const MAX_LANE_POINTS: usize = 240;

/// The parts of a plot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlotAreas {
    pub chart: Bounds<Pixels>,
    /// The lanes of the processor cores. The height is zero for other charts.
    pub lanes: Bounds<Pixels>,
}

impl PlotAreas {
    /// Divides `bounds`. `clusters` contains the core ranges to show as lanes.
    pub fn new(bounds: Bounds<Pixels>, clusters: &[Range<usize>]) -> Self {
        let width = (bounds.size.width - VALUE_AXIS_WIDTH).max(px(1.));
        let height = (bounds.size.height - TIME_AXIS_HEIGHT).max(px(1.));
        let lanes_height = lanes_height(clusters).min(height / 2.);
        let chart = Bounds::new(bounds.origin, size(width, height - lanes_height));
        let lanes = Bounds::new(chart.bottom_left(), size(width, lanes_height));
        Self { chart, lanes }
    }

    /// Returns the vertical extent of the chart and the lanes.
    pub fn content(&self) -> Bounds<Pixels> {
        Bounds::from_corners(self.chart.origin, self.lanes.bottom_right())
    }

    pub fn x(&self, window: TimeWindow, time: Millis) -> Pixels {
        self.chart.left() + self.chart.size.width * window.position(time)
    }
}

fn lanes_height(clusters: &[Range<usize>]) -> Pixels {
    let cores: usize = clusters.iter().map(ExactSizeIterator::len).sum();
    ((LANE_HEIGHT + LANE_GAP) * cores as f32 + CLUSTER_GAP * clusters.len() as f32)
        .min(MAX_LANES_HEIGHT)
}

/// Returns the groups of cores that the plot of `resource` shows as lanes.
pub fn lane_clusters(monitor: &Monitor) -> Vec<Range<usize>> {
    match (monitor.focus(), monitor.host()) {
        (Resource::Cpu, Some(host)) => host
            .clusters
            .iter()
            .map(|cluster| cluster.cores.clone())
            .collect(),
        _ => Vec::new(),
    }
}

/// The chart of the focused resource.
///
/// The view is separate from the crosshair. GPUI therefore reuses the drawn
/// chart while the pointer moves.
pub struct Plot {
    monitor: Entity<Monitor>,
    _observation: Subscription,
}

impl Plot {
    pub fn new(monitor: Entity<Monitor>, cx: &mut Context<Self>) -> Self {
        let observation = cx.observe(&monitor, |_, _, cx| cx.notify());
        Self {
            monitor,
            _observation: observation,
        }
    }
}

impl Render for Plot {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawing = Drawing::new(self.monitor.read(cx), cx.theme());
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| drawing.paint(bounds, window, cx),
        )
        .size_full()
    }
}

/// A group of core lanes.
struct LaneGroup {
    label: SharedString,
    lanes: Vec<Vec<Segment>>,
}

/// Everything that a chart shows, detached from the model.
struct Drawing {
    window: TimeWindow,
    range: TimeRange,
    style: ChartStyle,
    scale: Scale,
    upper_bound: f32,
    segments: Vec<Segment>,
    colors: Vec<Hsla>,
    lane_groups: Vec<LaneGroup>,
    lane_color: Hsla,
    theme: Theme,
}

impl Drawing {
    fn new(monitor: &Monitor, theme: &Theme) -> Self {
        let resource = monitor.focus();
        let window = monitor.window();
        let parts = resource.parts();
        let style = resource.chart_style();
        let history = monitor.history();
        let segments = history.points(parts.iter().map(|part| part.series), window, MAX_POINTS);
        let peak = segments
            .iter()
            .flatten()
            .map(|point| match style {
                ChartStyle::Stacked => point.total(),
                ChartStyle::Mirrored => point.values.into_iter().fold(0., f32::max),
            })
            .fold(0., f32::max);
        let clusters = monitor
            .host()
            .filter(|_| resource == Resource::Cpu)
            .map_or(&[][..], |host| &host.clusters);
        let lane_groups = clusters
            .iter()
            .map(|cluster| LaneGroup {
                label: cluster.name.clone().into(),
                lanes: cluster
                    .cores
                    .clone()
                    .map(|core| history.core_points(core, window, MAX_LANE_POINTS))
                    .collect(),
            })
            .collect();
        Self {
            window,
            range: monitor.range(),
            style,
            scale: resource.scale(),
            upper_bound: resource.scale().upper_bound(peak),
            segments,
            colors: parts.iter().map(|part| theme.series(part.series)).collect(),
            lane_groups,
            lane_color: theme.resource(resource),
            theme: theme.clone(),
        }
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let clusters: Vec<_> = self
            .lane_groups
            .iter()
            .map(|group| 0..group.lanes.len())
            .collect();
        let areas = PlotAreas::new(bounds, &clusters);
        self.paint_grid(&areas, window, cx);

        // The mask hides the part of the line that starts left of the chart.
        let mask = Bounds::from_corners(
            areas.chart.origin - point(px(0.), LINE_WIDTH),
            areas.chart.bottom_right() + point(LINE_WIDTH, LINE_WIDTH),
        );
        window.with_content_mask(Some(gpui::ContentMask { bounds: mask }), |window| {
            for segment in &self.segments {
                match self.style {
                    ChartStyle::Stacked => self.paint_stack(segment, &areas, window),
                    ChartStyle::Mirrored => self.paint_mirrored(segment, &areas, window),
                }
            }
        });
        self.paint_lanes(&areas, window, cx);
        self.paint_time_axis(&areas, window, cx);
    }

    fn paint_grid(&self, areas: &PlotAreas, window: &mut Window, cx: &mut App) {
        let chart = areas.chart;
        let labels = match self.style {
            ChartStyle::Stacked => [self.upper_bound, self.upper_bound / 2., 0.],
            ChartStyle::Mirrored => [self.upper_bound, 0., self.upper_bound],
        };
        for (index, value) in labels.into_iter().enumerate() {
            let y = chart.top() + chart.size.height * (index as f32 / 2.);
            let line = Bounds::new(point(chart.left(), y), size(chart.size.width, px(1.)));
            window.paint_quad(fill(line, self.theme.grid));
            // The outer labels stay inside the chart to avoid the neighbors.
            let label_y = match index {
                0 => y,
                1 => y - LABEL_LINE_HEIGHT / 2.,
                _ => y - LABEL_LINE_HEIGHT,
            };
            self.paint_label(
                self.scale.label(value).into(),
                point(chart.right() + px(8.), label_y),
                TextAlign::Left,
                window,
                cx,
            );
        }
    }

    fn paint_stack(&self, segment: &Segment, areas: &PlotAreas, window: &mut Window) {
        let chart = areas.chart;
        let y = |value: f32| {
            chart.bottom() - chart.size.height * (value / self.upper_bound).clamp(0., 1.)
        };
        let boundary = |parts: usize| -> Vec<Point<Pixels>> {
            segment
                .iter()
                .map(|sample| {
                    let sum: f32 = sample.values[..parts].iter().sum();
                    point(areas.x(self.window, sample.time), y(sum))
                })
                .collect()
        };
        let mut lower = boundary(0);
        for (index, &color) in self.colors.iter().enumerate() {
            let upper = boundary(index + 1);
            paint_area(&lower, &upper, color, window);
            lower = upper;
        }
    }

    fn paint_mirrored(&self, segment: &Segment, areas: &PlotAreas, window: &mut Window) {
        let chart = areas.chart;
        let baseline = chart.center().y;
        let half = chart.size.height / 2.;
        let line = |offset: &dyn Fn(&ChartPoint) -> f32| -> Vec<Point<Pixels>> {
            segment
                .iter()
                .map(|sample| {
                    let share = (offset(sample) / self.upper_bound).clamp(-1., 1.);
                    point(areas.x(self.window, sample.time), baseline - half * share)
                })
                .collect()
        };
        let middle = line(&|_| 0.);
        for (index, &color) in self.colors.iter().enumerate() {
            let direction = if index == 0 { 1. } else { -1. };
            let edge = line(&|sample| sample.values[index] * direction);
            paint_area(&middle, &edge, color, window);
        }
    }

    fn paint_lanes(&self, areas: &PlotAreas, window: &mut Window, cx: &mut App) {
        let lanes = areas.lanes;
        let lane_count: usize = self.lane_groups.iter().map(|group| group.lanes.len()).sum();
        if lane_count == 0 {
            return;
        }
        let gaps = CLUSTER_GAP * self.lane_groups.len() as f32;
        let pitch = (lanes.size.height - gaps) / lane_count as f32;
        let mut y = lanes.top();
        for group in &self.lane_groups {
            y += CLUSTER_GAP;
            let group_height = pitch * group.lanes.len() as f32;
            self.paint_label(
                group.label.clone(),
                point(
                    lanes.right() + px(8.),
                    y + (group_height - LABEL_LINE_HEIGHT) / 2.,
                ),
                TextAlign::Left,
                window,
                cx,
            );
            for lane in &group.lanes {
                let row = Bounds::new(
                    point(lanes.left(), y),
                    size(lanes.size.width, pitch - LANE_GAP),
                );
                window.paint_quad(fill(row, self.lane_color.opacity(0.07)));
                for segment in lane {
                    self.paint_lane(segment, row, areas, window);
                }
                y += pitch;
            }
        }
    }

    fn paint_lane(
        &self,
        segment: &Segment,
        row: Bounds<Pixels>,
        areas: &PlotAreas,
        window: &mut Window,
    ) {
        for (times, step) in runs(segment) {
            if step == 0 {
                continue;
            }
            let left = areas.x(self.window, times.start).max(row.left());
            let right = areas.x(self.window, times.end).min(row.right());
            if right > left {
                let run = Bounds::from_corners(point(left, row.top()), point(right, row.bottom()));
                let color = self.lane_color.opacity(f32::from(step) / LANE_STEPS);
                window.paint_quad(fill(run, color));
            }
        }
    }

    fn paint_time_axis(&self, areas: &PlotAreas, window: &mut Window, cx: &mut App) {
        let content = areas.content();
        let tick = self.range.tick().as_millis() as Millis;
        let label: fn(std::time::SystemTime) -> String = match self.range {
            TimeRange::OneMinute => format::clock,
            _ => format::short_clock,
        };
        let first = self.window.start.div_euclid(tick) + 1;
        for time in (first..).map(|index| index * tick) {
            if time > self.window.end {
                break;
            }
            let x = areas.x(self.window, time);
            // A label near the edge would leave the chart.
            if x < content.left() + px(20.) || x > content.right() - px(16.) {
                continue;
            }
            let mark = Bounds::new(point(x, content.bottom()), size(px(1.), px(4.)));
            window.paint_quad(fill(mark, self.theme.grid));
            self.paint_label(
                label(system_time(time)).into(),
                point(x, content.bottom() + px(5.)),
                TextAlign::Center,
                window,
                cx,
            );
        }
    }

    fn paint_label(
        &self,
        text: SharedString,
        origin: Point<Pixels>,
        align: TextAlign,
        window: &mut Window,
        cx: &mut App,
    ) {
        let run = TextRun {
            len: text.len(),
            font: Font {
                features: tabular_digits(),
                ..window.text_style().font()
            },
            color: self.theme.text_faint,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(text, LABEL_SIZE, &[run], None);
        let origin = match align {
            TextAlign::Center => origin - point(line.width() / 2., px(0.)),
            TextAlign::Right => origin - point(line.width(), px(0.)),
            TextAlign::Left => origin,
        };
        if let Err(error) = line.paint(origin, LABEL_LINE_HEIGHT, TextAlign::Left, None, window, cx)
        {
            log::error!("Failed to draw an axis label: {error:#}");
        }
    }
}

/// Fills the space between two lines and draws the second line.
fn paint_area(from: &[Point<Pixels>], to: &[Point<Pixels>], color: Hsla, window: &mut Window) {
    if to.len() < 2 {
        return;
    }
    let mut outline = to.to_vec();
    outline.extend(from.iter().rev());
    let mut area = PathBuilder::fill();
    area.add_polygon(&outline, true);
    if let Ok(path) = area.build() {
        window.paint_path(path, color.opacity(0.28));
    }
    paint_line(to, color, window);
}

fn paint_line(points: &[Point<Pixels>], color: Hsla, window: &mut Window) {
    let mut line = PathBuilder::stroke(LINE_WIDTH);
    line.add_polygon(points, false);
    if let Ok(path) = line.build() {
        window.paint_path(path, color);
    }
}

/// Groups neighboring samples with the same color.
fn runs(segment: &Segment) -> Vec<(Range<Millis>, u8)> {
    let step = |point: &ChartPoint| (point.values[0].clamp(0., 1.) * LANE_STEPS).round() as u8;
    let mut runs: Vec<(Range<Millis>, u8)> = Vec::new();
    for pair in segment.windows(2) {
        // A load value describes the time before its sample.
        let step = step(&pair[1]);
        match runs.last_mut() {
            Some((times, last_step)) if *last_step == step => times.end = pair[1].time,
            _ => runs.push((pair[0].time..pair[1].time, step)),
        }
    }
    runs
}

/// Draws a small chart without axes.
pub fn paint_sparkline(
    segments: &[Segment],
    window_range: TimeWindow,
    upper_bound: f32,
    color: Hsla,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
        // Half of the line would otherwise disappear at the top and bottom.
        let inset = LINE_WIDTH / 2.;
        let height = bounds.size.height - inset * 2.;
        for segment in segments {
            let position = |sample: &ChartPoint, value: f32| {
                point(
                    bounds.left() + bounds.size.width * window_range.position(sample.time),
                    bounds.bottom()
                        - inset
                        - height * (value / upper_bound.max(f32::EPSILON)).clamp(0., 1.),
                )
            };
            let base: Vec<_> = segment.iter().map(|sample| position(sample, 0.)).collect();
            let line: Vec<_> = segment
                .iter()
                .map(|sample| position(sample, sample.total()))
                .collect();
            paint_area(&base, &line, color, window);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(time: Millis, load: f32) -> ChartPoint {
        ChartPoint {
            time,
            values: [load, 0., 0.],
        }
    }

    #[test]
    fn merges_samples_with_the_same_color() {
        let segment = vec![
            sample(0, 0.),
            sample(1, 0.5),
            sample(2, 0.501),
            sample(3, 1.),
        ];
        assert_eq!(runs(&segment), [(0..2, 12), (2..3, 24)]);
    }

    #[test]
    fn reserves_space_for_core_lanes() {
        let bounds = Bounds::new(point(px(10.), px(20.)), size(px(600.), px(300.)));
        let without = PlotAreas::new(bounds, &[]);
        assert_eq!(without.lanes.size.height, px(0.));

        let with = PlotAreas::new(bounds, &[0..6, 6..10]);
        assert_eq!(with.lanes.size.height, px(10. * 10. + 2. * 7.));
        assert_eq!(with.content(), without.content());
    }

    #[test]
    fn many_cores_leave_half_of_the_height_to_the_chart() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(600.), px(200.)));
        let areas = PlotAreas::new(bounds, &[0..24, 24..32]);
        assert!(areas.lanes.size.height <= areas.chart.size.height);
    }

    #[test]
    fn places_times_inside_the_chart() {
        let bounds = Bounds::new(point(px(100.), px(0.)), size(px(1_074.), px(200.)));
        let areas = PlotAreas::new(bounds, &[]);
        let window = TimeWindow {
            start: 0,
            end: 10_000,
        };
        assert_eq!(areas.x(window, 5_000), px(600.));
    }
}
