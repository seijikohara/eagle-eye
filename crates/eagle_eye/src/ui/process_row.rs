//! The columns of the process table and the drawing of its rows.
//!
//! A row is one element that draws all of its cells. GPUI would need several
//! times as long to lay out an element for each icon, chart, and text, and
//! every sample changes most of them.

use std::sync::Arc;

use gpui_kit::{
    App, Bounds, Hsla, Pixels, Point, RenderImage, SharedString, TransformationMatrix, Window,
    assets::IconNamed, fill, point, px, size,
};

use crate::{
    assets::IconName,
    process_list::Column,
    trends::{self, Trend},
    ui::{
        app_icons::ProcessIcon,
        text::{RecentTexts, TextFormat},
    },
};

pub const ROW_HEIGHT: Pixels = px(24.);
const ICON_SIZE: Pixels = px(16.);
const GENERIC_ICON_SIZE: Pixels = px(14.);
/// The space between the icon and the name.
const ICON_GAP: Pixels = px(6.);
const NAME_MIN_WIDTH: Pixels = px(176.);
const PATH_MIN_WIDTH: Pixels = px(260.);
/// The path takes the rest of a wide window. The name then stays close to the
/// values, so a row is easy to follow.
const NAME_MAX_WIDTH: Pixels = px(280.);
/// The space for a long path. The measurements grow only if the path has this
/// space.
const PATH_WIDTH: Pixels = px(520.);
/// The limits for the width of a bar in a chart. The width is a whole number of
/// points, so all bars are equally wide on a display without Retina resolution.
const MIN_BAR_WIDTH: Pixels = px(2.);
const MAX_BAR_WIDTH: Pixels = px(4.);
/// A lower bar is hard to see. The value next to the chart shows the low use.
const MIN_BAR_HEIGHT: Pixels = px(1.);
/// A chart without a higher bar does not appear. Only some of its bars would
/// reach the smallest height, and they would look like dust.
const MIN_PEAK_HEIGHT: Pixels = px(1.5);
const CHART_HEIGHT: Pixels = px(14.);
/// The limits for the space between the value of a column and the chart of the
/// next column. It is wider than the space between a chart and its value.
const MIN_COLUMN_GAP: Pixels = px(11.);
const MAX_COLUMN_GAP: Pixels = px(28.);
/// The space on the left side of a text column. The previous column can be
/// right-aligned, so the texts would touch.
const TEXT_COLUMN_GAP: Pixels = px(16.);
/// The space on the right side of a right-aligned value.
pub const VALUE_PADDING: Pixels = px(4.);

/// A column and its place in a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub column: Column,
    left: Pixels,
    pub width: Pixels,
    /// The space on the left side of the content.
    pub padding: Pixels,
    bar_width: Pixels,
}

impl Placement {
    fn right(self) -> Pixels {
        self.left + self.width
    }

    fn chart_width(self) -> Pixels {
        self.bar_width * trends::BARS as f32
    }
}

/// The parts of a measurement column that grow with the window.
#[derive(Clone, Copy)]
struct Spacing {
    /// The width of a bar, or 0 if the columns have no charts.
    bar_width: Pixels,
    gap: Pixels,
}

impl Spacing {
    fn smallest(shows_charts: bool) -> Self {
        Self {
            bar_width: if shows_charts { MIN_BAR_WIDTH } else { px(0.) },
            gap: MIN_COLUMN_GAP,
        }
    }

    /// Distributes the space that the name and the path of a wide row do not
    /// need. The bars grow first, because they show more than the gaps.
    fn for_width(columns: &[Column], width: Pixels, shows_charts: bool) -> Self {
        let mut spacing = Self::smallest(shows_charts);
        let measurements = columns.iter().filter(|column| column.is_measurement());
        let measurements = measurements.count().max(1) as f32;
        let path_width = if columns.contains(&Column::Path) {
            PATH_WIDTH
        } else {
            px(0.)
        };
        let surplus = |spacing: Self| {
            let used = NAME_MAX_WIDTH + path_width + spacing.fixed_width(columns);
            (width - used).max(px(0.)) / measurements
        };
        if shows_charts {
            let growth = (surplus(spacing) / trends::BARS as f32).floor();
            spacing.bar_width = (spacing.bar_width + growth).min(MAX_BAR_WIDTH);
        }
        spacing.gap = (spacing.gap + surplus(spacing).floor()).min(MAX_COLUMN_GAP);
        spacing
    }

    /// Returns the space on the left side of the content of `column`.
    fn padding(self, column: Column) -> Pixels {
        match column {
            Column::User | Column::Path => TEXT_COLUMN_GAP,
            column if column.is_measurement() => self.gap,
            _ => px(0.),
        }
    }

    /// Returns the width of `column`, or `None` for a column that takes a share
    /// of the remaining space.
    fn column_width(self, column: Column) -> Option<Pixels> {
        // The width of a long value, such as "12.3 MB/s", and the space between
        // the chart and the value.
        let value = match column {
            Column::Name | Column::Path => return None,
            Column::Pid => return Some(px(68.)),
            Column::User => return Some(px(116.)),
            Column::Cpu => px(47.),
            Column::Memory => px(54.),
            Column::Gpu => px(39.),
            Column::Network | Column::Disk => px(66.),
            Column::Power => px(51.),
        };
        let chart = self.bar_width * trends::BARS as f32;
        Some(self.gap + chart + value + VALUE_PADDING)
    }

    /// Returns the total width of the columns that do not share the remaining
    /// space.
    fn fixed_width(self, columns: &[Column]) -> Pixels {
        columns
            .iter()
            .filter_map(|&column| self.column_width(column))
            .fold(px(0.), |sum, width| sum + width)
    }
}

/// Divides the width of a row between `columns`.
pub fn place(columns: &[Column], width: Pixels, shows_charts: bool) -> Vec<Placement> {
    let spacing = Spacing::for_width(columns, width, shows_charts);
    let flexible = (width - spacing.fixed_width(columns)).max(px(0.));
    let name = if columns.contains(&Column::Path) {
        (flexible / 2.).min(NAME_MAX_WIDTH)
    } else {
        flexible
    };
    let mut left = px(0.);
    columns
        .iter()
        .map(|&column| {
            let width = spacing.column_width(column).unwrap_or(match column {
                Column::Name => name,
                _ => flexible - name,
            });
            let placement = Placement {
                column,
                left,
                width,
                padding: spacing.padding(column),
                bar_width: spacing.bar_width,
            };
            left += width;
            placement
        })
        .collect()
}

/// Returns the smallest width that `columns` need.
pub fn total_width(columns: &[Column], shows_charts: bool) -> Pixels {
    let spacing = Spacing::smallest(shows_charts);
    columns
        .iter()
        .map(|&column| match column {
            Column::Path => PATH_MIN_WIDTH,
            _ => spacing.column_width(column).unwrap_or(NAME_MIN_WIDTH),
        })
        .fold(px(0.), |sum, width| sum + width)
}

pub fn is_right_aligned(column: Column) -> bool {
    !matches!(column, Column::Name | Column::User | Column::Path)
}

/// The content of one cell.
pub struct Cell {
    pub text: SharedString,
    pub color: Hsla,
    pub chart: Option<(Trend, Hsla)>,
}

/// The content of one row.
pub struct RowContent {
    pub icon: ProcessIcon,
    /// The color of an icon that does not belong to an app.
    pub icon_color: Hsla,
    /// The space on the left side of the icon.
    pub indent: Pixels,
    /// One cell for each visible column.
    pub cells: Vec<Cell>,
}

impl RowContent {
    /// Draws the cells at the given places inside `bounds`. `recent_values`
    /// contains the recent texts of the right-aligned columns.
    pub fn paint(
        self,
        placements: &[Placement],
        recent_values: &mut RecentTexts,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let names = TextFormat::new(window);
        let values = names.clone().tabular();
        let center = bounds.center().y;
        // The cells do not overlap, so they can share one layer. GPUI then
        // looks for the shapes below them only once.
        window.paint_layer(|window| {
            for (cell, &placement) in self.cells.into_iter().zip(placements) {
                let left = bounds.left() + placement.left + placement.padding;
                let right = bounds.left() + placement.right();
                if is_right_aligned(placement.column) {
                    if let Some((trend, color)) = &cell.chart {
                        let origin = point(left, center - CHART_HEIGHT / 2.);
                        let size = size(placement.chart_width(), CHART_HEIGHT);
                        paint_trend(trend, Bounds::new(origin, size), *color, window);
                    }
                    let line = recent_values.get(cell.text, |text| values.shape(text, window));
                    let left = right - VALUE_PADDING - line.width();
                    line.paint_in_layer(left, center, cell.color, window);
                    continue;
                }
                let (format, left) = if placement.column == Column::Name {
                    let left = left + self.indent;
                    if left + ICON_SIZE <= right {
                        let icon = point(left, center - ICON_SIZE / 2.);
                        paint_icon(&self.icon, icon, self.icon_color, window, cx);
                    }
                    (&names, left + ICON_SIZE + ICON_GAP)
                } else {
                    (&values, left)
                };
                // The indentation of a deep process tree can fill the column.
                if left < right {
                    let line = format.shape_within(right - left, cell.text, window);
                    line.paint_in_layer(left, center, cell.color, window);
                }
            }
        });
    }
}

/// Draws the icon of a process in a square. The square stays empty until the
/// icon is loaded, so the names do not move.
fn paint_icon(
    icon: &ProcessIcon,
    origin: Point<Pixels>,
    color: Hsla,
    window: &mut Window,
    cx: &App,
) {
    let result = match icon {
        ProcessIcon::App(app) => {
            let bounds = Bounds::new(origin, size(ICON_SIZE, ICON_SIZE));
            let image: Arc<RenderImage> = app.small.clone();
            window.paint_image(bounds, bounds, px(0.).into(), image, 0, false)
        }
        ProcessIcon::Loading => Ok(()),
        ProcessIcon::Generic => {
            let margin = (ICON_SIZE - GENERIC_ICON_SIZE) / 2.;
            let bounds = Bounds::new(
                origin + point(margin, margin),
                size(GENERIC_ICON_SIZE, GENERIC_ICON_SIZE),
            );
            let path = IconNamed::path(IconName::SquareTerminal);
            window.paint_svg(bounds, path, None, TransformationMatrix::unit(), color, cx)
        }
    };
    if let Err(error) = result {
        log::error!("Failed to draw a process icon: {error:#}");
    }
}

/// Draws a chart as one solid shape.
fn paint_trend(trend: &Trend, area: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let pixel = px(1. / window.scale_factor());
    for bar in bars(trend, area, pixel) {
        window.paint_quad(fill(bar, color));
    }
}

/// Returns the bars of a chart in `area`. Neighbors with the same height are one
/// bar, because a flat chart then needs only one rectangle.
///
/// `pixel` is the size of a device pixel. The heights are multiples of it.
fn bars(
    shares: &[f32],
    area: Bounds<Pixels>,
    pixel: Pixels,
) -> impl Iterator<Item = Bounds<Pixels>> {
    let pitch = area.size.width / shares.len() as f32;
    let height = move |share: f32| {
        let height = area.size.height * share;
        if height < MIN_BAR_HEIGHT {
            px(0.)
        } else {
            pixel * (height / pixel).round()
        }
    };
    let peak = shares.iter().copied().fold(0., f32::max);
    let is_visible = area.size.height * peak >= MIN_PEAK_HEIGHT;
    let mut end = 0;
    shares
        .chunk_by(move |&a, &b| height(a) == height(b))
        .filter_map(move |run| {
            let start = end;
            end += run.len();
            let height = height(run[0]);
            let corner = |index: usize, y| point(area.left() + pitch * index as f32, y);
            (is_visible && height > px(0.)).then(|| {
                Bounds::from_corners(
                    corner(start, area.bottom() - height),
                    corner(end, area.bottom()),
                )
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{
        components::PANEL_PADDING,
        layout::{Arrangement, Layout},
    };

    const COLUMNS: [Column; 4] = [Column::Name, Column::Cpu, Column::Pid, Column::Path];

    #[test]
    fn the_columns_touch_and_fill_the_row() {
        for (columns, width) in [(&COLUMNS[..3], 400.), (&COLUMNS, 700.), (&COLUMNS, 2_000.)] {
            let placements = place(columns, px(width), true);
            for pair in placements.windows(2) {
                assert_eq!(pair[0].right(), pair[1].left);
            }
            assert_eq!(placements[0].left, px(0.));
            assert_eq!(placements.last().unwrap().right(), px(width));
        }
    }

    #[test]
    fn the_path_takes_the_rest_of_a_wide_window() {
        let widths = |width| {
            let placements = place(&COLUMNS, width, true);
            (placements[0].width, placements[3].width)
        };
        let fixed = total_width(&COLUMNS, true) - NAME_MIN_WIDTH - PATH_MIN_WIDTH;
        assert_eq!(widths(fixed + px(600.)), (px(280.), px(320.)));
        assert_eq!(widths(fixed + px(1_000.)), (px(280.), px(673.)));
    }

    /// Returns the bar width and the gap of the measurements in a table without
    /// the details of a process.
    fn spacing(window_width: f32, columns: &[Column]) -> (Pixels, Pixels) {
        let window = size(px(window_width), px(1_050.));
        let table = Layout::new(window, Arrangement::default()).process_table_width();
        let spacing = Spacing::for_width(columns, table - PANEL_PADDING * 2., true);
        (spacing.bar_width, spacing.gap)
    }

    #[test]
    fn the_measurements_grow_in_a_large_window() {
        assert_eq!(spacing(3_840., &Column::ALL), (px(4.), px(28.)));
        let without_path = &Column::ALL[..Column::ALL.len() - 1];
        assert_eq!(spacing(1_920., without_path), (px(2.), px(11.)));
    }

    #[test]
    fn the_measurements_leave_space_for_the_name_and_the_path() {
        for width in (400..=3_000).map(|width| px(width as f32)) {
            for columns in [&COLUMNS[..3], &COLUMNS, &Column::ALL] {
                let placements = place(columns, width, true);
                let right = placements.last().unwrap().right();
                if total_width(columns, true) <= width {
                    assert!((right - width).abs() < px(0.1), "{width}: {right}");
                }
                let measurement = placements[1];
                if measurement.bar_width == MIN_BAR_WIDTH && measurement.padding == MIN_COLUMN_GAP {
                    continue;
                }
                for placement in placements {
                    match placement.column {
                        Column::Name => assert!(placement.width >= NAME_MAX_WIDTH),
                        Column::Path => assert!(placement.width >= PATH_WIDTH),
                        _ => {}
                    }
                }
            }
        }
    }

    /// Returns the left edge, the width, and the height of each bar in a chart
    /// of 10 points for each share.
    fn sizes(shares: &[f32], pixel: f32) -> Vec<[f32; 3]> {
        let area = Bounds::new(
            point(px(100.), px(50.)),
            size(px(10.) * shares.len() as f32, CHART_HEIGHT),
        );
        bars(shares, area, px(pixel))
            .inspect(|bar| assert_eq!(bar.bottom(), area.bottom()))
            .map(|bar| [bar.left(), bar.size.width, bar.size.height].map(Pixels::as_f32))
            .collect()
    }

    #[test]
    fn neighbors_with_the_same_height_are_one_bar() {
        assert_eq!(sizes(&[1.; 6], 1.), [[100., 60., 14.]]);
        assert_eq!(
            sizes(&[0.5, 0.5, 1., 0., 0.5], 1.),
            [[100., 20., 7.], [120., 10., 14.], [140., 10., 7.]]
        );
    }

    #[test]
    fn the_height_of_a_bar_is_a_whole_number_of_pixels() {
        // 5.32 and 5.18 points
        assert_eq!(sizes(&[0.38, 0.37], 1.), [[100., 20., 5.]]);
        assert_eq!(
            sizes(&[0.38, 0.37], 0.5),
            [[100., 10., 5.5], [110., 10., 5.]]
        );
    }

    #[test]
    fn a_chart_has_no_bar_below_one_point() {
        assert_eq!(
            sizes(&[0.07, 0.08, 0.5, 0.], 0.5),
            [[110., 10., 1.], [120., 10., 7.]]
        );
    }

    #[test]
    fn a_chart_of_very_low_values_is_empty() {
        assert!(sizes(&[0.07, 0.1, 0.08], 0.5).is_empty());
        assert_eq!(sizes(&[0.08, 0.11], 0.5).len(), 2);
    }

    #[test]
    fn a_narrow_row_has_no_negative_widths() {
        let placements = place(&COLUMNS, px(10.), false);
        assert!(placements.iter().all(|placement| placement.width >= px(0.)));
    }
}
