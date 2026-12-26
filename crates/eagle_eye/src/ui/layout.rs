//! The size of each area of the window.

use gpui::{Bounds, Pixels, Point, Size, point, px, size};

use crate::resource::Resource;

/// The height of the area that replaces the title bar.
pub const TITLE_BAR_HEIGHT: Pixels = px(44.);

/// The default share of the height below the title bar that the top row takes.
const TOP_SHARE: f32 = 0.36;
/// Above this height, a chart gains less than the process table.
const TOP_DEFAULT_LIMIT: Pixels = px(520.);
const TOP_MIN_HEIGHT: Pixels = px(150.);

/// The default shares of the width in the top row. The energy panel takes the
/// rest.
const CPU_SHARE: f32 = 0.6;
const GPU_SHARE: f32 = 0.2;

/// The default share of the width that the panels next to the process table
/// take.
const COLUMN_SHARE: f32 = 0.44;
const COLUMN_DEFAULT_LIMIT: Pixels = px(1_100.);
const COLUMN_MIN_WIDTH: Pixels = px(300.);
/// The resources next to the process table, from top to bottom.
pub const COLUMN: [Resource; 3] = [Resource::Memory, Resource::Network, Resource::Disk];

/// The smallest panel that shows a chart and its current value.
const PANEL_MIN_SIZE: Size<Pixels> = size(px(170.), px(90.));

const DETAILS_WIDTH: Pixels = px(264.);
const DETAILS_MIN_WIDTH: Pixels = px(200.);
/// The smallest width of the process list next to the details.
const LIST_MIN_WIDTH: Pixels = px(270.);
/// The smallest width of the process list with the details, which is the sum of
/// their smallest widths.
const TABLE_MIN_WIDTH: Pixels = px(470.);

/// A border between two areas. The user can move it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Divider {
    /// The border below the top row.
    TopRow,
    CpuAndGpu,
    GpuAndEnergy,
    MemoryAndNetwork,
    NetworkAndDisk,
    /// The border on the left side of the process table.
    ProcessTable,
    /// The border on the left side of the process details.
    Details,
}

impl Divider {
    pub const ALL: [Self; 7] = [
        Self::TopRow,
        Self::CpuAndGpu,
        Self::GpuAndEnergy,
        Self::MemoryAndNetwork,
        Self::NetworkAndDisk,
        Self::ProcessTable,
        Self::Details,
    ];

    /// Returns whether the areas are side by side.
    pub fn is_vertical(self) -> bool {
        !matches!(
            self,
            Self::TopRow | Self::MemoryAndNetwork | Self::NetworkAndDisk
        )
    }
}

/// The dividers that the user moved. The others have their default positions.
///
/// A position is a share of the width or the height that the divider can move
/// in. The panels therefore keep their proportions if the window changes its
/// size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Arrangement([Option<f32>; Divider::ALL.len()]);

impl Arrangement {
    pub fn position(self, divider: Divider) -> Option<f32> {
        self.0[divider as usize]
    }

    /// Moves `divider`. `None` is the default position.
    pub fn with(mut self, divider: Divider, position: Option<f32>) -> Self {
        self.0[divider as usize] = position;
        self
    }
}

/// Divides the window into one panel for each resource and the process table.
///
/// Every window size has the same arrangement, so each reading keeps its place.
/// A small window only shows fewer details in each panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    window: Size<Pixels>,
    top_height: Pixels,
    /// The right edges of the first two panels in the top row.
    top_edges: [Pixels; 2],
    column_width: Pixels,
    /// The lower edges of the first two panels in the column, below the top row.
    column_edges: [Pixels; 2],
    details_width: Pixels,
}

impl Layout {
    pub fn new(window: Size<Pixels>, arrangement: Arrangement) -> Self {
        let Size { width, height } = window;
        let content_height = (height - TITLE_BAR_HEIGHT).max(px(0.));
        let moved = |divider, length: Pixels| {
            arrangement
                .position(divider)
                .map(|position| length * position)
        };
        let top_height = limit(
            moved(Divider::TopRow, content_height)
                .unwrap_or((content_height * TOP_SHARE).min(TOP_DEFAULT_LIMIT)),
            TOP_MIN_HEIGHT,
            content_height - PANEL_MIN_SIZE.height * COLUMN.len() as f32,
        );
        let top_edges = edges(
            [
                moved(Divider::CpuAndGpu, width).unwrap_or(width * CPU_SHARE),
                moved(Divider::GpuAndEnergy, width).unwrap_or(width * (CPU_SHARE + GPU_SHARE)),
            ],
            PANEL_MIN_SIZE.width,
            width,
        );

        let column_width = limit(
            moved(Divider::ProcessTable, width)
                .unwrap_or((width * COLUMN_SHARE).min(COLUMN_DEFAULT_LIMIT)),
            COLUMN_MIN_WIDTH,
            width - TABLE_MIN_WIDTH,
        );
        let column_height = (content_height - top_height).max(px(0.));
        let column_edges = edges(
            [
                moved(Divider::MemoryAndNetwork, column_height).unwrap_or(column_height / 3.),
                moved(Divider::NetworkAndDisk, column_height).unwrap_or(column_height * (2. / 3.)),
            ],
            PANEL_MIN_SIZE.height,
            column_height,
        );
        let details_width = limit(
            moved(Divider::Details, width).map_or(DETAILS_WIDTH, |left| width - left),
            DETAILS_MIN_WIDTH,
            width - column_width - LIST_MIN_WIDTH,
        );
        Self {
            window,
            top_height,
            top_edges,
            column_width,
            column_edges,
            details_width,
        }
    }

    fn content_height(self) -> Pixels {
        (self.window.height - TITLE_BAR_HEIGHT).max(px(0.))
    }

    fn column_height(self) -> Pixels {
        (self.content_height() - self.top_height).max(px(0.))
    }

    pub fn top_height(self) -> Pixels {
        self.top_height
    }

    #[cfg(test)]
    pub fn column_width(self) -> Pixels {
        self.column_width
    }

    /// Returns the size of the panel that shows `resource`.
    pub fn panel(self, resource: Resource) -> Size<Pixels> {
        let [cpu, gpu] = self.top_edges;
        let [memory, network] = self.column_edges;
        let top = |width| size(width, self.top_height);
        let column = |height| size(self.column_width, height);
        match resource {
            Resource::Cpu => top(cpu),
            Resource::Gpu => top(gpu - cpu),
            Resource::Energy => top(self.window.width - gpu),
            Resource::Memory => column(memory),
            Resource::Network => column(network - memory),
            Resource::Disk => column(self.column_height() - network),
        }
    }

    pub fn process_table_width(self) -> Pixels {
        self.window.width - self.column_width
    }

    pub fn details_width(self) -> Pixels {
        self.details_width
    }

    /// Returns the line of `divider` in the window. The line has no thickness.
    pub fn divider(self, divider: Divider) -> Bounds<Pixels> {
        let width = self.window.width;
        let below_top = TITLE_BAR_HEIGHT + self.top_height;
        let horizontal = |y, length| Bounds::new(point(px(0.), y), size(length, px(0.)));
        let vertical = |x, top, length| Bounds::new(point(x, top), size(px(0.), length));
        match divider {
            Divider::TopRow => horizontal(below_top, width),
            Divider::CpuAndGpu => vertical(self.top_edges[0], TITLE_BAR_HEIGHT, self.top_height),
            Divider::GpuAndEnergy => vertical(self.top_edges[1], TITLE_BAR_HEIGHT, self.top_height),
            Divider::MemoryAndNetwork => {
                horizontal(below_top + self.column_edges[0], self.column_width)
            }
            Divider::NetworkAndDisk => {
                horizontal(below_top + self.column_edges[1], self.column_width)
            }
            Divider::ProcessTable => vertical(self.column_width, below_top, self.column_height()),
            Divider::Details => {
                vertical(width - self.details_width, below_top, self.column_height())
            }
        }
    }

    /// Returns the position of `divider` if the user drags it to `pointer`.
    /// The areas on both sides keep their smallest size.
    pub fn drag(
        self,
        arrangement: Arrangement,
        divider: Divider,
        pointer: Point<Pixels>,
    ) -> Arrangement {
        let position = self.position_at(divider, pointer);
        let limited = Self::new(self.window, arrangement.with(divider, Some(position)));
        let position = limited.position_at(divider, limited.divider(divider).origin);
        arrangement.with(divider, Some(position))
    }

    /// Converts a place in the window into a position of `divider`.
    fn position_at(self, divider: Divider, place: Point<Pixels>) -> f32 {
        let (offset, length) = match divider {
            Divider::TopRow => (place.y - TITLE_BAR_HEIGHT, self.content_height()),
            Divider::MemoryAndNetwork | Divider::NetworkAndDisk => (
                place.y - TITLE_BAR_HEIGHT - self.top_height,
                self.column_height(),
            ),
            Divider::CpuAndGpu
            | Divider::GpuAndEnergy
            | Divider::ProcessTable
            | Divider::Details => (place.x, self.window.width),
        };
        offset / length.max(px(1.))
    }
}

/// Keeps `length` inside the limits. In a very small window, the lower limit
/// is more important.
fn limit(length: Pixels, min: Pixels, max: Pixels) -> Pixels {
    length.min(max).max(min)
}

/// Keeps a distance of at least `min` between two edges, and between the edges
/// and both ends of `length`. The first edge can push the second edge.
fn edges([first, second]: [Pixels; 2], min: Pixels, length: Pixels) -> [Pixels; 2] {
    let first = limit(first, min, length - min * 2.);
    [first, limit(second, first + min, length - min)]
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: [Size<Pixels>; 3] = [
        size(px(960.), px(640.)),
        size(px(1_440.), px(900.)),
        size(px(3_840.), px(2_130.)),
    ];

    fn assert_close(a: Pixels, b: Pixels) {
        assert!((a - b).abs() < px(0.1), "{a} is not {b}");
    }

    fn assert_fills_the_window(layout: Layout) {
        let top = [Resource::Cpu, Resource::Gpu, Resource::Energy];
        let width = top
            .map(|resource| layout.panel(resource).width)
            .into_iter()
            .fold(px(0.), |sum, width| sum + width);
        assert_close(width, layout.window.width);

        let column = COLUMN
            .map(|resource| layout.panel(resource).height)
            .into_iter()
            .fold(px(0.), |sum, height| sum + height);
        assert_close(
            TITLE_BAR_HEIGHT + layout.top_height() + column,
            layout.window.height,
        );
        assert_close(
            layout.column_width() + layout.process_table_width(),
            layout.window.width,
        );
    }

    fn assert_no_panel_is_too_small(layout: Layout) {
        for resource in Resource::ALL {
            let panel = layout.panel(resource);
            assert!(panel.width >= PANEL_MIN_SIZE.width - px(0.1));
            assert!(panel.height >= PANEL_MIN_SIZE.height - px(0.1));
        }
        assert!(layout.process_table_width() >= TABLE_MIN_WIDTH - px(0.1));
        assert!(layout.details_width() >= DETAILS_MIN_WIDTH - px(0.1));
        let list_width = layout.process_table_width() - layout.details_width();
        assert!(list_width >= LIST_MIN_WIDTH - px(0.1));
    }

    #[test]
    fn the_panels_fill_the_window() {
        for window in WINDOWS {
            let layout = Layout::new(window, Arrangement::default());
            assert_fills_the_window(layout);
            assert_no_panel_is_too_small(layout);
        }
    }

    #[test]
    fn a_large_window_gives_the_space_to_the_processes() {
        let layout = Layout::new(size(px(3_840.), px(2_130.)), Arrangement::default());
        assert_eq!(layout.top_height(), TOP_DEFAULT_LIMIT);
        assert_eq!(layout.column_width(), COLUMN_DEFAULT_LIMIT);
    }

    #[test]
    fn a_divider_follows_the_pointer() {
        let window = size(px(1_440.), px(900.));
        for divider in Divider::ALL {
            let layout = Layout::new(window, Arrangement::default());
            let target = layout.divider(divider).origin + point(px(-20.), px(-20.));
            let arrangement = layout.drag(Arrangement::default(), divider, target);
            let moved = Layout::new(window, arrangement);
            let line = moved.divider(divider).origin;
            if divider.is_vertical() {
                assert_close(line.x, target.x);
            } else {
                assert_close(line.y, target.y);
            }
            assert_fills_the_window(moved);
        }
    }

    #[test]
    fn no_divider_hides_a_panel() {
        for window in WINDOWS {
            for divider in Divider::ALL {
                for pointer in [point(px(0.), px(0.)), point(window.width, window.height)] {
                    let layout = Layout::new(window, Arrangement::default());
                    let arrangement = layout.drag(Arrangement::default(), divider, pointer);
                    let moved = Layout::new(window, arrangement);
                    assert_fills_the_window(moved);
                    assert_no_panel_is_too_small(moved);
                }
            }
        }
    }

    #[test]
    fn a_smaller_window_keeps_the_smallest_sizes() {
        let mut arrangement = Arrangement::default();
        for divider in Divider::ALL {
            arrangement = arrangement.with(divider, Some(0.95));
        }
        for window in WINDOWS {
            let layout = Layout::new(window, arrangement);
            assert_fills_the_window(layout);
            assert_no_panel_is_too_small(layout);
        }
    }
}
