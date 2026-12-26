//! The columns of the process table and the drawing of its rows.
//!
//! A row is one element that draws all of its cells. GPUI would need several
//! times as long to lay out an element for each icon, chart, and text, and
//! every sample changes most of them.

use std::sync::Arc;

use gpui::{
    App, Bounds, Hsla, Pixels, Point, RenderImage, SharedString, TransformationMatrix, Window,
    fill, point, px, size,
};

use crate::{
    assets::Icon,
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
const NAME_MAX_WIDTH: Pixels = px(320.);
/// The distance between the left edges of two bars in a chart.
const BAR_PITCH: Pixels = px(2.);
/// The gap between two bars is one pixel on a Retina display.
const BAR_WIDTH: Pixels = px(1.5);
const CHART_HEIGHT: Pixels = px(14.);
/// The space between the value of a column and the chart of the next column. It
/// is wider than the space between a chart and its value.
const COLUMN_GAP: Pixels = px(12.);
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
}

impl Placement {
    fn right(self) -> Pixels {
        self.left + self.width
    }

    /// Returns the space on the left side of the content.
    pub fn padding(self) -> Pixels {
        match self.column {
            Column::User | Column::Path => TEXT_COLUMN_GAP,
            column if column.is_measurement() => COLUMN_GAP,
            _ => px(0.),
        }
    }
}

/// Divides the width of a row between `columns`.
pub fn place(columns: &[Column], width: Pixels, shows_charts: bool) -> Vec<Placement> {
    let fixed_width = |column| fixed_width(column, shows_charts);
    let fixed = columns
        .iter()
        .filter_map(|&column| fixed_width(column))
        .fold(px(0.), |sum, width| sum + width);
    let flexible = (width - fixed).max(px(0.));
    let name = if columns.contains(&Column::Path) {
        (flexible / 2.).min(NAME_MAX_WIDTH)
    } else {
        flexible
    };
    let mut left = px(0.);
    columns
        .iter()
        .map(|&column| {
            let width = fixed_width(column).unwrap_or(match column {
                Column::Name => name,
                _ => flexible - name,
            });
            let placement = Placement {
                column,
                left,
                width,
            };
            left += width;
            placement
        })
        .collect()
}

/// Returns the smallest width that `columns` need.
pub fn total_width(columns: &[Column], shows_charts: bool) -> Pixels {
    columns
        .iter()
        .map(|&column| match column {
            Column::Path => PATH_MIN_WIDTH,
            _ => fixed_width(column, shows_charts).unwrap_or(NAME_MIN_WIDTH),
        })
        .fold(px(0.), |sum, width| sum + width)
}

/// Returns the width of a column, or `None` for a column that grows with the
/// window.
fn fixed_width(column: Column, shows_charts: bool) -> Option<Pixels> {
    // The width of a long value, such as "12.3 MB/s".
    let value = match column {
        Column::Name | Column::Path => return None,
        Column::Pid => return Some(px(68.)),
        Column::User => return Some(px(116.)),
        Column::Cpu => px(47.),
        Column::Memory => px(52.),
        Column::Gpu => px(39.),
        Column::Network | Column::Disk => px(64.),
        Column::Power => px(51.),
    };
    let chart = if shows_charts { chart_width() } else { px(0.) };
    Some(COLUMN_GAP + chart + value + VALUE_PADDING)
}

fn chart_width() -> Pixels {
    BAR_PITCH * trends::BARS as f32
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
                let left = bounds.left() + placement.left + placement.padding();
                let right = bounds.left() + placement.right();
                if is_right_aligned(placement.column) {
                    if let Some((trend, color)) = &cell.chart {
                        let origin = point(left, center - CHART_HEIGHT / 2.);
                        paint_trend(trend, origin, *color, window);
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
            let path = Icon::Command.path();
            window.paint_svg(bounds, path, None, TransformationMatrix::unit(), color, cx)
        }
    };
    if let Err(error) = result {
        log::error!("Failed to draw a process icon: {error:#}");
    }
}

/// Draws the bars of a chart. A process that uses a resource has a bar of at
/// least one pixel, so a low value differs from zero.
fn paint_trend(trend: &Trend, origin: Point<Pixels>, color: Hsla, window: &mut Window) {
    let pixel = px(1. / window.scale_factor());
    for (index, &share) in trend.iter().enumerate() {
        if share <= 0. {
            continue;
        }
        let height = (CHART_HEIGHT * share).max(pixel);
        let offset = point(BAR_PITCH * index as f32, CHART_HEIGHT - height);
        let bar = Bounds::new(origin + offset, size(BAR_WIDTH, height));
        window.paint_quad(fill(bar, color));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(widths(fixed + px(600.)), (px(300.), px(300.)));
        assert_eq!(widths(fixed + px(1_000.)), (NAME_MAX_WIDTH, px(680.)));
    }

    #[test]
    fn a_narrow_row_has_no_negative_widths() {
        let placements = place(&COLUMNS, px(10.), false);
        assert!(placements.iter().all(|placement| placement.width >= px(0.)));
    }
}
