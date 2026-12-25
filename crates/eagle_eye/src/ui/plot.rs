//! Drawing of time-based charts.

use std::{ops::Range, rc::Rc};

use gpui::{
    App, Bounds, Context, Entity, Font, Hsla, LineJoin, PathBuilder, PathStyle, Pixels, Point,
    ShapedLine, SharedString, StrokeOptions, Subscription, TextAlign, TextRun, Window, canvas,
    fill, point, prelude::*, px, size,
};

use crate::{
    format,
    history::{ChartPoint, Millis, Segment, TimeWindow, system_time},
    monitor::Monitor,
    resource::{ChartStyle, Resource, Scale, TimeRange},
    settings::LineShape,
    theme::{ActiveTheme as _, Theme, tabular_digits},
    ui::scroller::Scroller,
};

const LINE_WIDTH: Pixels = px(1.5);
const LABEL_SIZE: Pixels = px(10.5);
pub const LABEL_LINE_HEIGHT: Pixels = px(14.);

/// The space for value labels on the right side of a chart.
const VALUE_AXIS_WIDTH: Pixels = px(68.);
/// A smaller plot has no value labels, because the chart needs the space.
const MIN_WIDTH_WITH_VALUES: Pixels = px(220.);
const MIN_HEIGHT_WITH_VALUES: Pixels = px(44.);
/// The space for time labels below a chart.
const TIME_AXIS_HEIGHT: Pixels = px(20.);
/// A lower plot has no time labels, because the chart needs the space.
const MIN_HEIGHT_WITH_TIMES: Pixels = px(100.);
/// The smallest distance between two time labels.
const MIN_TIME_LABEL_DISTANCE: Pixels = px(48.);

/// The share of the height that the core lanes take, if their height stays
/// within the limits.
const LANES_SHARE: f32 = 0.4;
const MIN_LANE_PITCH: Pixels = px(10.);
const MAX_LANE_PITCH: Pixels = px(16.);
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
    has_values: bool,
    has_times: bool,
}

impl PlotAreas {
    /// Divides `bounds`. `clusters` contains the core ranges to show as lanes.
    pub fn new(bounds: Bounds<Pixels>, clusters: &[Range<usize>]) -> Self {
        let has_values = bounds.size.width >= MIN_WIDTH_WITH_VALUES
            && bounds.size.height >= MIN_HEIGHT_WITH_VALUES;
        let has_times = bounds.size.height >= MIN_HEIGHT_WITH_TIMES;
        let space = |is_needed, space| if is_needed { space } else { px(0.) };
        let width = (bounds.size.width - space(has_values, VALUE_AXIS_WIDTH)).max(px(1.));
        let height = (bounds.size.height - space(has_times, TIME_AXIS_HEIGHT)).max(px(1.));
        let lanes_height = lanes_height(clusters, height);
        let chart = Bounds::new(bounds.origin, size(width, height - lanes_height));
        let lanes = Bounds::new(chart.bottom_left(), size(width, lanes_height));
        Self {
            chart,
            lanes,
            has_values,
            has_times,
        }
    }

    /// Returns the vertical extent of the chart and the lanes.
    pub fn content(&self) -> Bounds<Pixels> {
        Bounds::from_corners(self.chart.origin, self.lanes.bottom_right())
    }

    pub fn x(&self, window: TimeWindow, time: Millis) -> Pixels {
        self.chart.left() + self.chart.size.width * window.position(time)
    }
}

/// Returns the height of all lanes in a plot with the given height.
fn lanes_height(clusters: &[Range<usize>], height: Pixels) -> Pixels {
    let cores: usize = clusters.iter().map(ExactSizeIterator::len).sum();
    if cores == 0 {
        return px(0.);
    }
    let gaps = CLUSTER_GAP * clusters.len() as f32;
    let pitch = (height * LANES_SHARE - gaps) / cores as f32;
    (pitch.clamp(MIN_LANE_PITCH, MAX_LANE_PITCH) * cores as f32 + gaps).min(height / 2.)
}

/// Returns the groups of cores that the plot of `resource` shows as lanes.
pub fn lane_clusters(resource: Resource, monitor: &Monitor) -> Vec<Range<usize>> {
    match (resource, monitor.host()) {
        (Resource::Cpu, Some(host)) => host
            .clusters
            .iter()
            .map(|cluster| cluster.cores.clone())
            .collect(),
        _ => Vec::new(),
    }
}

/// The chart of one resource.
///
/// The view is separate from the crosshair. GPUI therefore reuses the drawn
/// chart while the pointer moves.
pub struct Plot {
    resource: Resource,
    monitor: Entity<Monitor>,
    /// The content since the latest sample. A frame between two samples only
    /// moves it.
    drawing: Option<Rc<Drawing>>,
    _subscriptions: [Subscription; 3],
}

impl Plot {
    pub fn new(
        resource: Resource,
        monitor: Entity<Monitor>,
        scroller: &Entity<Scroller>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = [
            cx.observe(&monitor, |this, _, cx| this.redraw(cx)),
            cx.observe_global::<Theme>(Self::redraw),
            cx.observe(scroller, |_, _, cx| cx.notify()),
        ];
        Self {
            resource,
            monitor,
            drawing: None,
            _subscriptions: subscriptions,
        }
    }

    fn redraw(&mut self, cx: &mut Context<Self>) {
        self.drawing = None;
        cx.notify();
    }
}

impl Render for Plot {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let monitor = self.monitor.read(cx);
        let drawing = self
            .drawing
            .get_or_insert_with(|| Rc::new(Drawing::new(self.resource, monitor, cx.theme())))
            .clone();
        let time = monitor.window();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| drawing.paint(bounds, time, window, cx),
        )
        .size_full()
    }
}

/// A group of core lanes.
struct LaneGroup {
    label: SharedString,
    /// The colors of each core over time.
    lanes: Vec<Vec<(Range<Millis>, u8)>>,
}

/// Everything that a chart shows, detached from the model.
struct Drawing {
    range: TimeRange,
    style: ChartStyle,
    line_shape: LineShape,
    scale: Scale,
    upper_bound: f32,
    segments: Vec<Segment>,
    colors: Vec<Hsla>,
    lane_groups: Vec<LaneGroup>,
    lane_color: Hsla,
    theme: Theme,
}

impl Drawing {
    fn new(resource: Resource, monitor: &Monitor, theme: &Theme) -> Self {
        let window = monitor.window_until_next_sample();
        let bucket = |max_points| monitor.window().bucket(max_points);
        let parts = resource.parts();
        let style = resource.chart_style();
        let history = monitor.history();
        let segments = history.points(
            parts.iter().map(|part| part.series),
            window,
            bucket(MAX_POINTS),
        );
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
                    .map(|core| {
                        let segments = history.core_points(core, window, bucket(MAX_LANE_POINTS));
                        segments.iter().flat_map(runs).collect()
                    })
                    .collect(),
            })
            .collect();
        Self {
            range: monitor.range(),
            style,
            line_shape: monitor.settings().lines,
            scale: resource.scale(),
            upper_bound: resource.scale().upper_bound(peak),
            segments,
            colors: parts.iter().map(|part| theme.series(part.series)).collect(),
            lane_groups,
            lane_color: theme.resource(resource),
            theme: theme.clone(),
        }
    }

    /// Draws the part of the content inside `time`.
    fn paint(&self, bounds: Bounds<Pixels>, time: TimeWindow, window: &mut Window, cx: &mut App) {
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
                    ChartStyle::Stacked => self.paint_stack(segment, &areas, time, window),
                    ChartStyle::Mirrored => self.paint_mirrored(segment, &areas, time, window),
                }
            }
        });
        self.paint_lanes(&areas, time, window, cx);
        self.paint_time_axis(&areas, time, window, cx);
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
            if !areas.has_values {
                continue;
            }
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

    fn paint_stack(
        &self,
        segment: &Segment,
        areas: &PlotAreas,
        time: TimeWindow,
        window: &mut Window,
    ) {
        let chart = areas.chart;
        let y = |value: f32| {
            chart.bottom() - chart.size.height * (value / self.upper_bound).clamp(0., 1.)
        };
        let boundary = |parts: usize| -> Vec<Point<Pixels>> {
            segment
                .iter()
                .map(|sample| {
                    let sum: f32 = sample.values[..parts].iter().sum();
                    point(areas.x(time, sample.time), y(sum))
                })
                .collect()
        };
        // The lower parts come last. An upper part without a value lies on the
        // line below it, and must not hide that line.
        let mut upper = boundary(self.colors.len());
        for (index, &color) in self.colors.iter().enumerate().rev() {
            let lower = boundary(index);
            paint_area(&lower, &upper, self.line_shape, color, window);
            upper = lower;
        }
    }

    fn paint_mirrored(
        &self,
        segment: &Segment,
        areas: &PlotAreas,
        time: TimeWindow,
        window: &mut Window,
    ) {
        let chart = areas.chart;
        let baseline = chart.center().y;
        let half = chart.size.height / 2.;
        let line = |offset: &dyn Fn(&ChartPoint) -> f32| -> Vec<Point<Pixels>> {
            segment
                .iter()
                .map(|sample| {
                    let share = (offset(sample) / self.upper_bound).clamp(-1., 1.);
                    point(areas.x(time, sample.time), baseline - half * share)
                })
                .collect()
        };
        let middle = line(&|_| 0.);
        for (index, &color) in self.colors.iter().enumerate() {
            let direction = if index == 0 { 1. } else { -1. };
            let edge = line(&|sample| sample.values[index] * direction);
            paint_area(&middle, &edge, self.line_shape, color, window);
        }
    }

    fn paint_lanes(&self, areas: &PlotAreas, time: TimeWindow, window: &mut Window, cx: &mut App) {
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
            if areas.has_values {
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
            }
            for lane in &group.lanes {
                let row = Bounds::new(
                    point(lanes.left(), y),
                    size(lanes.size.width, pitch - LANE_GAP),
                );
                window.paint_quad(fill(row, self.lane_color.opacity(0.07)));
                self.paint_lane(lane, row, areas, time, window);
                y += pitch;
            }
        }
    }

    fn paint_lane(
        &self,
        lane: &[(Range<Millis>, u8)],
        row: Bounds<Pixels>,
        areas: &PlotAreas,
        time: TimeWindow,
        window: &mut Window,
    ) {
        for &(ref times, step) in lane {
            if step == 0 {
                continue;
            }
            let left = areas.x(time, times.start).max(row.left());
            let right = areas.x(time, times.end).min(row.right());
            if right > left {
                let run = Bounds::from_corners(point(left, row.top()), point(right, row.bottom()));
                let color = self.lane_color.opacity(f32::from(step) / LANE_STEPS);
                window.paint_quad(fill(run, color));
            }
        }
    }

    fn paint_time_axis(
        &self,
        areas: &PlotAreas,
        visible: TimeWindow,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !areas.has_times {
            return;
        }
        let content = areas.content();
        let tick = self.range.tick().as_millis() as Millis;
        let distance =
            content.size.width * (tick as f32 / self.range.duration().as_millis() as f32);
        let tick = tick * (MIN_TIME_LABEL_DISTANCE / distance).ceil().max(1.) as Millis;
        let label: fn(std::time::SystemTime) -> String = match self.range {
            TimeRange::OneMinute => format::clock,
            _ => format::short_clock,
        };
        let first = visible.start.div_euclid(tick) + 1;
        for time in (first..).map(|index| index * tick) {
            if time > visible.end {
                break;
            }
            let x = areas.x(visible, time);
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
        let line = shape_label(text, self.theme.text_faint, window);
        let origin = match align {
            TextAlign::Center => origin - point(line.width() / 2., px(0.)),
            TextAlign::Right => origin - point(line.width(), px(0.)),
            TextAlign::Left => origin,
        };
        paint_shaped_label(&line, origin, window, cx);
    }
}

/// Prepares a small text for a chart.
pub fn shape_label(text: SharedString, color: Hsla, window: &Window) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: Font {
            features: tabular_digits(),
            ..window.text_style().font()
        },
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(text, LABEL_SIZE, &[run], None)
}

pub fn paint_shaped_label(
    line: &ShapedLine,
    origin: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Err(error) = line.paint(origin, LABEL_LINE_HEIGHT, TextAlign::Left, None, window, cx) {
        log::error!("Failed to draw a chart label: {error:#}");
    }
}

/// Fills the space between two lines and draws the second line.
fn paint_area(
    from: &[Point<Pixels>],
    to: &[Point<Pixels>],
    shape: LineShape,
    color: Hsla,
    window: &mut Window,
) {
    let (Some(&start), Some(&end)) = (to.first(), from.last()) else {
        return;
    };
    if to.len() < 2 {
        return;
    }
    let mut area = PathBuilder::fill();
    area.move_to(start);
    connect(&mut area, to, shape);
    area.line_to(end);
    let reversed: Vec<_> = from.iter().rev().copied().collect();
    connect(&mut area, &reversed, shape);
    area.close();
    if let Ok(path) = area.build() {
        window.paint_path(path, color.opacity(0.28));
    }

    // A pointed corner would extend beyond the value of a short peak. A round
    // corner looks the same at this width, but takes longer to draw.
    let mut line = PathBuilder::stroke(LINE_WIDTH).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: LINE_WIDTH.as_f32(),
        line_join: LineJoin::Bevel,
        ..StrokeOptions::default()
    }));
    line.move_to(start);
    connect(&mut line, to, shape);
    if let Ok(path) = line.build() {
        window.paint_path(path, color);
    }
}

/// Continues `path` from the first point to the last point.
fn connect(path: &mut PathBuilder, points: &[Point<Pixels>], shape: LineShape) {
    match shape {
        LineShape::Straight => {
            for &point in points.iter().skip(1) {
                path.line_to(point);
            }
        }
        LineShape::Curved => {
            let slopes = slopes(points);
            for (ends, slopes) in points.windows(2).zip(slopes.windows(2)) {
                let third = (ends[1].x - ends[0].x) / 3.;
                path.cubic_bezier_to(
                    ends[1],
                    ends[0] + point(third, third * slopes[0]),
                    ends[1] - point(third, third * slopes[1]),
                );
            }
        }
    }
}

/// Returns the slope of a curve at each point.
///
/// The curve between two points never leaves the range of their values, so it
/// shows no peak that nobody measured. The method is from M. Steffen, "A
/// simple method for monotonic interpolation in one dimension", 1990.
fn slopes(points: &[Point<Pixels>]) -> Vec<f32> {
    let steps: Vec<(Pixels, f32)> = points
        .windows(2)
        .map(|ends| {
            let width = ends[1].x - ends[0].x;
            (width, (ends[1].y - ends[0].y) / width)
        })
        .collect();
    let (Some(first), Some(last)) = (steps.first(), steps.last()) else {
        return vec![0.; points.len()];
    };
    let inner = steps.windows(2).map(|steps| {
        let [(width_before, before), (width_after, after)] = [steps[0], steps[1]];
        if before * after <= 0. {
            return 0.;
        }
        let mean = (width_after * before + width_before * after) / (width_before + width_after);
        let limit = before.abs().min(after.abs()).min(mean.abs() / 2.);
        2. * limit.copysign(before)
    });
    std::iter::once(first.1)
        .chain(inner)
        .chain(std::iter::once(last.1))
        .collect()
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
    fn a_curve_stays_between_the_values_of_its_ends() {
        let points = [(0., 0.), (1., 10.), (2., 10.), (3., 0.), (5., 1.), (6., 9.)]
            .map(|(x, y)| point(px(x), px(y)));
        let slopes = slopes(&points);
        for (ends, slopes) in points.windows(2).zip(slopes.windows(2)) {
            let steepest = 3. * ((ends[1].y - ends[0].y) / (ends[1].x - ends[0].x)).abs();
            assert!(slopes.iter().all(|slope| slope.abs() <= steepest));
        }
        // The curve is flat at the highest and the lowest points.
        assert_eq!(slopes[1..4], [0., 0., 0.]);
        assert!(slopes[4] > 0.);
    }

    #[test]
    fn a_line_with_one_point_has_no_slope() {
        assert_eq!(slopes(&[point(px(1.), px(1.))]), [0.]);
    }

    #[test]
    fn reserves_space_for_core_lanes() {
        let bounds = Bounds::new(point(px(10.), px(20.)), size(px(600.), px(270.)));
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
    fn a_small_chart_uses_the_space_of_the_labels() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(150.), px(80.)));
        assert_eq!(PlotAreas::new(bounds, &[]).content(), bounds);
    }

    #[test]
    fn places_times_inside_the_chart() {
        let bounds = Bounds::new(point(px(100.), px(0.)), size(px(1_068.), px(200.)));
        let areas = PlotAreas::new(bounds, &[]);
        let window = TimeWindow {
            start: 0,
            end: 10_000,
        };
        assert_eq!(areas.x(window, 5_000), px(600.));
    }
}
