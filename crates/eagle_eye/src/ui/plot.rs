//! Drawing of time-based charts.

use std::{ops::Range, rc::Rc, time::SystemTime};

use eagle_eye_metrics::CoreCluster;
use gpui_kit::{
    App, Bounds, Context, Entity, FillOptions, FillRule, Hsla, PathBuilder, PathStyle, Pixels,
    Point, SharedString, Size, Subscription, TextAlign, Window, canvas,
    component::{ActiveTheme as _, Theme},
    fill, point,
    prelude::*,
    px, size,
};

use crate::{
    format,
    history::{ChartPoint, Millis, Segment, TimeWindow, system_time},
    monitor::Monitor,
    resource::{ChartStyle, Resource, Scale, TimeRange},
    settings::LineShape,
    theme::DrawingColors as _,
    ui::{scroller::Scroller, text::TextFormat},
};

const LINE_WIDTH: Pixels = px(1.5);
const LABEL_SIZE: Pixels = px(10.5);
pub const LABEL_LINE_HEIGHT: Pixels = px(14.);

/// A smaller plot has no value labels, because the chart needs the space.
const MIN_WIDTH_WITH_VALUES: Pixels = px(220.);
const MIN_HEIGHT_WITH_VALUES: Pixels = px(44.);
/// The space for time labels below a chart.
pub const TIME_AXIS_HEIGHT: Pixels = px(20.);
/// A lower plot has no time labels, because the chart needs the space.
const MIN_HEIGHT_WITH_TIMES: Pixels = px(100.);
/// The smallest distance between two time labels.
const MIN_TIME_LABEL_DISTANCE: Pixels = px(48.);
/// The same distance for labels that contain seconds.
const MIN_LONG_TIME_LABEL_DISTANCE: Pixels = px(64.);

/// The share of the height that the core lanes take, if their height stays
/// within the limits.
const LANES_SHARE: f32 = 0.4;
const MIN_LANE_PITCH: Pixels = px(10.);
const MAX_LANE_PITCH: Pixels = px(16.);
const LANE_GAP: Pixels = px(1.);
/// Nobody can read a lower lane. The chart then takes the space of all lanes.
const MIN_READABLE_LANE_PITCH: Pixels = px(3.);
/// The space between two groups of cores and above the first group.
const CLUSTER_GAP: Pixels = px(7.);
/// The number of colors in a core lane. Neighbors with the same color become
/// one rectangle, which keeps the number of drawn shapes small.
const LANE_STEPS: f32 = 24.;

/// The smallest distance between two points of a line. Closer points would
/// share their pixels, which costs time and hides the shape of the line.
const MIN_POINT_DISTANCE: Pixels = px(2.);
const MAX_POINTS: usize = 420;
const MAX_LANE_POINTS: usize = 240;
/// The positions of the points are multiples of this distance. A line whose
/// changes are too small to see is therefore level.
const POSITION_STEP: Pixels = px(0.125);

/// The smallest distance between two labeled lines, which is 1.5 times the
/// height of a label. The outer labels lie inside the chart, so two labels are
/// closer to each other than their lines.
const MIN_VALUE_LABEL_DISTANCE: Pixels = px(21.);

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
    /// Divides `bounds` into the chart of `resource` and the given lanes below
    /// it.
    pub fn new(bounds: Bounds<Pixels>, resource: Resource, lanes: LaneCount) -> Self {
        let has_values = bounds.size.width >= MIN_WIDTH_WITH_VALUES
            && bounds.size.height >= MIN_HEIGHT_WITH_VALUES;
        let has_times = bounds.size.height >= MIN_HEIGHT_WITH_TIMES;
        let space = |is_needed, space| if is_needed { space } else { px(0.) };
        let width = (bounds.size.width - space(has_values, value_axis_width(resource))).max(px(1.));
        let height = (bounds.size.height - space(has_times, TIME_AXIS_HEIGHT)).max(px(1.));
        let lanes_height = lanes.height(height);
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

/// The core lanes that need space in a plot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LaneCount {
    groups: usize,
    cores: usize,
}

impl LaneCount {
    /// Counts the lanes in the plot of `resource`.
    pub fn new(resource: Resource, monitor: &Monitor) -> Self {
        let clusters = lane_clusters(resource, monitor);
        Self {
            groups: clusters.len(),
            cores: clusters.iter().map(|cluster| cluster.cores.len()).sum(),
        }
    }

    /// Returns the height of all lanes in a plot with the given height. It is
    /// zero if the plot is too low for them.
    fn height(self, plot_height: Pixels) -> Pixels {
        if self.cores == 0 {
            return px(0.);
        }
        let gaps = CLUSTER_GAP * self.groups as f32;
        let cores = self.cores as f32;
        let pitch = (plot_height * LANES_SHARE - gaps) / cores;
        let height = pitch.clamp(MIN_LANE_PITCH, MAX_LANE_PITCH) * cores + gaps;
        let height = height.min(plot_height / 2.);
        if (height - gaps) / cores < MIN_READABLE_LANE_PITCH {
            return px(0.);
        }
        height
    }
}

/// Returns the space for the value labels on the right side of a chart.
///
/// Charts below each other have the same width. The crosshair then marks a
/// moment at the same place in each of them.
pub fn value_axis_width(resource: Resource) -> Pixels {
    match resource {
        // The names of the core types are longer than the values.
        Resource::Cpu => px(72.),
        Resource::Gpu | Resource::Energy => px(48.),
        Resource::Memory | Resource::Network | Resource::Disk => px(60.),
    }
}

/// Returns the share of the height above the time labels that the chart takes.
/// Core lanes take the rest.
pub fn chart_share(resource: Resource) -> f32 {
    match resource {
        Resource::Cpu => 1. - LANES_SHARE,
        _ => 1.,
    }
}

/// Returns the groups of cores that the plot of `resource` shows as lanes.
fn lane_clusters(resource: Resource, monitor: &Monitor) -> &[CoreCluster] {
    match (resource, monitor.host()) {
        (Resource::Cpu, Some(host)) => &host.clusters,
        _ => &[],
    }
}

/// The chart of one resource.
///
/// The view is separate from the crosshair. GPUI therefore reuses the drawn
/// chart while the pointer moves.
///
/// The charts of GPUI Kit have no time axis, no areas on both sides of a baseline,
/// and no line that several charts share.
pub struct Plot {
    resource: Resource,
    monitor: Entity<Monitor>,
    /// The content since the latest sample. A frame between two samples only
    /// moves it.
    drawing: Option<Rc<Drawing>>,
    /// The width of the chart that `drawing` is for.
    width: Pixels,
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
            width: px(0.),
            _subscriptions: subscriptions,
        }
    }

    fn redraw(&mut self, cx: &mut Context<Self>) {
        self.drawing = None;
        cx.notify();
    }

    /// Describes the texts that the chart draws: the length of the time axis, the ends of
    /// the value axis, and the types of the cores. It is `None` if a chart with the given
    /// `size` draws no texts.
    pub(super) fn axis_description(&mut self, size: Size<Pixels>, cx: &App) -> Option<String> {
        let (areas, drawing) = self.prepare(Bounds::new(Point::default(), size), cx);
        let (values, scale) = (drawing.values, drawing.scale);
        let ends = match drawing.style {
            ChartStyle::Stacked => format!("Up to {}", scale.axis_label(values.top)),
            ChartStyle::Mirrored => {
                let parts = self.resource.parts().iter();
                let ends = parts.zip([values.top, values.bottom]).map(|(part, value)| {
                    format!("{} up to {}", part.label, scale.axis_label(value))
                });
                ends.collect::<Vec<_>>().join(", ")
            }
        };
        let range = format!("Time range: {}", drawing.range.label());
        let has_cores = areas.has_values && areas.lanes.size.height > px(0.);
        let cores = drawing.lane_groups.iter().map(|group| group.label.as_ref());
        let cores = format!("Cores: {}", cores.collect::<Vec<_>>().join(", "));
        let texts = [
            (areas.has_times, range),
            (areas.has_values, ends),
            (has_cores, cores),
        ];
        let texts = texts
            .into_iter()
            .filter_map(|(is_drawn, text)| is_drawn.then_some(text));
        let texts: Vec<String> = texts.collect();
        (!texts.is_empty()).then(|| texts.join(". "))
    }

    fn prepare(&mut self, bounds: Bounds<Pixels>, cx: &App) -> (PlotAreas, Rc<Drawing>) {
        let monitor = self.monitor.read(cx);
        let areas = PlotAreas::new(
            bounds,
            self.resource,
            LaneCount::new(self.resource, monitor),
        );
        let width = areas.chart.size.width;
        if self.width != width {
            self.width = width;
            self.drawing = None;
        }
        let drawing = self.drawing.get_or_insert_with(|| {
            Rc::new(Drawing::new(self.resource, width, monitor, cx.theme()))
        });
        (areas, drawing.clone())
    }
}

impl Render for Plot {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let time = self.monitor.read(cx).window();
        let plot = cx.entity();
        canvas(
            move |bounds, _, cx| plot.update(cx, |plot, cx| plot.prepare(bounds, cx)),
            move |_, (areas, drawing), window, _| drawing.paint(&areas, time, window),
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

/// The values between the lower edge and the upper edge of a chart.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ValueRange {
    top: f32,
    bottom: f32,
}

impl ValueRange {
    /// Returns the range that contains all values of `segments`.
    fn new(style: ChartStyle, scale: Scale, segments: &[Segment]) -> Self {
        let points = segments.iter().flatten();
        match style {
            ChartStyle::Stacked => {
                let peak = points.map(ChartPoint::total).fold(0., f32::max);
                Self {
                    top: scale.upper_bound(peak),
                    bottom: 0.,
                }
            }
            ChartStyle::Mirrored => {
                let peaks = points.fold([0_f32; 2], |[above, below], point| {
                    [above.max(point.values[0]), below.max(point.values[1])]
                });
                let [above, below] = scale.mirrored_bounds(peaks);
                Self {
                    top: above,
                    bottom: -below,
                }
            }
        }
    }

    /// Returns the value between the outer labels.
    fn middle(self, style: ChartStyle) -> f32 {
        match style {
            ChartStyle::Stacked => (self.top + self.bottom) / 2.,
            ChartStyle::Mirrored => 0.,
        }
    }

    /// Returns the place of `value` in `chart`. Equal differences have the same
    /// length above and below zero.
    fn y(self, value: f32, chart: Bounds<Pixels>) -> Pixels {
        let share = (self.top - value) / (self.top - self.bottom);
        chart.top() + chart.size.height * share.clamp(0., 1.)
    }
}

/// Everything that a chart shows, detached from the model.
struct Drawing {
    range: TimeRange,
    style: ChartStyle,
    line_shape: LineShape,
    scale: Scale,
    values: ValueRange,
    segments: Vec<Segment>,
    colors: Vec<Hsla>,
    lane_groups: Vec<LaneGroup>,
    lane_color: Hsla,
    grid_color: Hsla,
    label_color: Hsla,
}

impl Drawing {
    /// Prepares a chart with the given `width`.
    fn new(resource: Resource, width: Pixels, monitor: &Monitor, theme: &Theme) -> Self {
        let window = monitor.window_until_next_sample();
        let distinct_points = (width / MIN_POINT_DISTANCE).max(1.) as usize;
        let bucket = |max_points: usize| monitor.window().bucket(max_points.min(distinct_points));
        let parts = resource.parts();
        let style = resource.chart_style();
        let history = monitor.history();
        let segments = history.points(
            parts.iter().map(|part| part.series),
            window,
            bucket(MAX_POINTS),
        );
        let lane_groups = lane_clusters(resource, monitor)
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
            values: ValueRange::new(style, resource.scale(), &segments),
            segments,
            colors: parts.iter().map(|part| theme.series(part.series)).collect(),
            lane_groups,
            lane_color: theme.resource(resource),
            grid_color: theme.chart_grid,
            label_color: theme.faint(),
        }
    }

    /// Draws the part of the content inside `time`.
    fn paint(&self, areas: &PlotAreas, time: TimeWindow, window: &mut Window) {
        self.paint_grid(areas, window);

        // The mask hides the part of the line that starts left of the chart.
        let mask = Bounds::from_corners(
            areas.chart.origin - point(px(0.), LINE_WIDTH),
            areas.chart.bottom_right() + point(LINE_WIDTH, LINE_WIDTH),
        );
        window.with_content_mask(Some(gpui_kit::ContentMask { bounds: mask }), |window| {
            for segment in &self.segments {
                match self.style {
                    ChartStyle::Stacked => self.paint_stack(segment, areas, time, window),
                    ChartStyle::Mirrored => self.paint_mirrored(segment, areas, time, window),
                }
            }
        });
        self.paint_lanes(areas, time, window);
        self.paint_time_axis(areas, time, window);
    }

    fn paint_grid(&self, areas: &PlotAreas, window: &mut Window) {
        let chart = areas.chart;
        let middle = self.values.middle(self.style);
        let middle_y = self.values.y(middle, chart);
        let middle_distance = (middle_y - chart.top()).min(chart.bottom() - middle_y);
        let has_middle_label = middle_distance >= MIN_VALUE_LABEL_DISTANCE;
        for (index, value) in [self.values.top, middle, self.values.bottom]
            .into_iter()
            .enumerate()
        {
            let y = self.values.y(value, chart);
            let line = Bounds::new(point(chart.left(), y), size(chart.size.width, px(1.)));
            window.paint_quad(fill(line, self.grid_color));
            if !areas.has_values || (index == 1 && !has_middle_label) {
                continue;
            }
            // The outer labels stay inside the chart to avoid the neighbors.
            let label_y = match index {
                0 => y,
                1 => y - LABEL_LINE_HEIGHT / 2.,
                _ => y - LABEL_LINE_HEIGHT,
            };
            self.paint_label(
                self.scale.axis_label(value).into(),
                point(chart.right() + px(8.), label_y),
                TextAlign::Left,
                window,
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
        let boundary = |parts: usize| {
            outline(segment.iter().map(|sample| {
                let sum: f32 = sample.values[..parts].iter().sum();
                point(areas.x(time, sample.time), self.values.y(sum, chart))
            }))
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
        let line = |value: &dyn Fn(&ChartPoint) -> f32| {
            outline(segment.iter().map(|sample| {
                let y = self.values.y(value(sample), chart);
                point(areas.x(time, sample.time), y)
            }))
        };
        let middle = line(&|_| 0.);
        for (index, &color) in self.colors.iter().enumerate() {
            let direction = if index == 0 { 1. } else { -1. };
            let edge = line(&|sample| sample.values[index] * direction);
            paint_area(&middle, &edge, self.line_shape, color, window);
        }
    }

    fn paint_lanes(&self, areas: &PlotAreas, time: TimeWindow, window: &mut Window) {
        let lanes = areas.lanes;
        let lane_count: usize = self.lane_groups.iter().map(|group| group.lanes.len()).sum();
        if lane_count == 0 || lanes.size.height == px(0.) {
            return;
        }
        let gaps = CLUSTER_GAP * self.lane_groups.len() as f32;
        let pitch = (lanes.size.height - gaps) / lane_count as f32;
        let mut y = lanes.top();
        let mut rows = Vec::with_capacity(lane_count);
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
                );
            }
            for lane in &group.lanes {
                let row = Bounds::new(
                    point(lanes.left(), y),
                    size(lanes.size.width, pitch - LANE_GAP),
                );
                rows.push((row, lane));
                y += pitch;
            }
        }
        // The rectangles of a layer do not overlap. GPUI therefore looks for
        // the shapes below them only once.
        window.paint_layer(|window| {
            let background = self.lane_color.opacity(0.07);
            for &(row, _) in &rows {
                window.paint_quad(fill(row, background));
            }
        });
        window.paint_layer(|window| {
            for (row, lane) in rows {
                self.paint_lane(lane, row, areas, time, window);
            }
        });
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

    fn paint_time_axis(&self, areas: &PlotAreas, visible: TimeWindow, window: &mut Window) {
        if !areas.has_times {
            return;
        }
        let content = areas.content();
        let tick = self.range.tick().as_millis() as Millis;
        let distance =
            content.size.width * (tick as f32 / self.range.duration().as_millis() as f32);
        let (label, min_distance): (fn(SystemTime) -> String, _) = match self.range {
            TimeRange::OneMinute => (format::clock, MIN_LONG_TIME_LABEL_DISTANCE),
            _ => (format::short_clock, MIN_TIME_LABEL_DISTANCE),
        };
        let tick = tick * (min_distance / distance).ceil().max(1.) as Millis;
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
            window.paint_quad(fill(mark, self.grid_color));
            self.paint_label(
                label(system_time(time)).into(),
                point(x, content.bottom() + px(5.)),
                TextAlign::Center,
                window,
            );
        }
    }

    fn paint_label(
        &self,
        text: SharedString,
        origin: Point<Pixels>,
        align: TextAlign,
        window: &mut Window,
    ) {
        let line = label_format(window).shape(text, window);
        let left = match align {
            TextAlign::Center => origin.x - line.width() / 2.,
            TextAlign::Right => origin.x - line.width(),
            TextAlign::Left => origin.x,
        };
        let center = origin.y + LABEL_LINE_HEIGHT / 2.;
        line.paint(left, center, self.label_color, window);
    }
}

/// Returns the format of the small texts in a chart.
pub fn label_format(window: &Window) -> TextFormat {
    TextFormat::new(window).tabular().size(LABEL_SIZE)
}

/// Returns the points that a line needs. A level part needs only its ends.
fn outline(points: impl Iterator<Item = Point<Pixels>>) -> Vec<Point<Pixels>> {
    let mut outline: Vec<Point<Pixels>> = Vec::with_capacity(points.size_hint().0);
    for mut point in points {
        point.y = POSITION_STEP * (point.y / POSITION_STEP).round();
        match outline.as_mut_slice() {
            [.., before, last] if before.y == point.y && last.y == point.y => last.x = point.x,
            _ => outline.push(point),
        }
    }
    outline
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

    let line = match shape {
        LineShape::Straight => {
            let mut line = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
                fill_rule: FillRule::NonZero,
            }));
            line.add_polygon(&line_outline(to), true);
            line
        }
        LineShape::Curved => {
            let mut line = PathBuilder::stroke(LINE_WIDTH);
            line.move_to(start);
            connect(&mut line, to, shape);
            line
        }
    };
    if let Ok(path) = line.build() {
        window.paint_path(path, color);
    }
}

/// Returns the outline of a line through `points` with the width
/// [`LINE_WIDTH`].
///
/// The stroke function of GPUI is for any path. It needs more than twice as
/// many edges, and the edges determine the time to draw a chart.
fn line_outline(points: &[Point<Pixels>]) -> Vec<Point<Pixels>> {
    /// The cosine of the largest change of direction with a pointed corner. A
    /// sharper corner is flat. Otherwise it would extend beyond the value of a
    /// short peak.
    const POINTED_CORNER: f32 = 0.5;

    let half = LINE_WIDTH / 2.;
    // The vectors at a right angle to each part of the line.
    let normals: Vec<Point<f32>> = points
        .windows(2)
        .map(|ends| {
            let (x, y) = (ends[1].x - ends[0].x, ends[1].y - ends[0].y);
            let length = x.as_f32().hypot(y.as_f32()).max(f32::EPSILON);
            point(-y.as_f32() / length, x.as_f32() / length)
        })
        .collect();
    let (Some(&first), Some(&last)) = (normals.first(), normals.last()) else {
        return Vec::new();
    };
    let before = std::iter::once(&first).chain(&normals);
    let after = normals.iter().chain(std::iter::once(&last));

    let mut upper = Vec::with_capacity(points.len() * 3);
    let mut lower = Vec::with_capacity(points.len());
    for ((&center, &before), &after) in points.iter().zip(before).zip(after) {
        let mut add = |x: f32, y: f32| {
            let offset = point(half * x, half * y);
            upper.push(center - offset);
            lower.push(center + offset);
        };
        let cosine = before.x * after.x + before.y * after.y;
        if cosine > POINTED_CORNER {
            let sum = 1. + cosine;
            add((before.x + after.x) / sum, (before.y + after.y) / sum);
        } else {
            add(before.x, before.y);
            add(after.x, after.y);
        }
    }
    upper.extend(lower.into_iter().rev());
    upper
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
    fn a_unit_has_the_same_length_in_both_directions() {
        let mut peak = sample(0, 9e6);
        peak.values[1] = 2e6;
        let values = ValueRange::new(ChartStyle::Mirrored, Scale::Rate, &[vec![peak]]);
        let chart = Bounds::new(point(px(0.), px(50.)), size(px(100.), px(125.)));
        let baseline = values.y(0., chart);
        assert_eq!(baseline, px(150.));
        assert_eq!(baseline - values.y(1e6, chart), px(10.));
        assert_eq!(values.y(-1e6, chart) - baseline, px(10.));
        assert_eq!(values.y(20e6, chart), chart.top());
        assert_eq!(values.y(-20e6, chart), chart.bottom());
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
        let without = PlotAreas::new(bounds, Resource::Cpu, LaneCount::default());
        assert_eq!(without.lanes.size.height, px(0.));

        let lanes = LaneCount {
            groups: 2,
            cores: 10,
        };
        let with = PlotAreas::new(bounds, Resource::Cpu, lanes);
        assert_eq!(with.lanes.size.height, px(10. * 10. + 2. * 7.));
        assert_eq!(with.content(), without.content());
    }

    #[test]
    fn many_cores_leave_half_of_the_height_to_the_chart() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(600.), px(200.)));
        let lanes = LaneCount {
            groups: 2,
            cores: 24,
        };
        let areas = PlotAreas::new(bounds, Resource::Cpu, lanes);
        assert_eq!(areas.lanes.size.height, areas.chart.size.height);
    }

    #[test]
    fn a_low_plot_has_no_unreadable_lanes() {
        let lanes = LaneCount {
            groups: 2,
            cores: 10,
        };
        // The lanes take half of the height: 10 lanes of 3 points and the gaps.
        let lowest = px(2. * (10. * 3. + 2. * 7.));
        assert_eq!(lanes.height(lowest), lowest / 2.);
        assert_eq!(lanes.height(lowest - px(1.)), px(0.));
    }

    #[test]
    fn a_small_chart_uses_the_space_of_the_labels() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(150.), px(80.)));
        let areas = PlotAreas::new(bounds, Resource::Cpu, LaneCount::default());
        assert_eq!(areas.content(), bounds);
    }

    #[test]
    fn places_times_inside_the_chart() {
        let bounds = Bounds::new(point(px(100.), px(0.)), size(px(1_072.), px(200.)));
        let areas = PlotAreas::new(bounds, Resource::Cpu, LaneCount::default());
        let window = TimeWindow {
            start: 0,
            end: 10_000,
        };
        assert_eq!(areas.x(window, 5_000), px(600.));
    }
}
