//! The moment below the pointer.

use gpui_kit::Context;

use crate::resource::Resource;

/// A moment that the pointer marks in one of the charts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    /// The chart below the pointer.
    pub source: Resource,
    /// The horizontal position in the chart, from 0 to 1. All charts show the
    /// same time range, so the position means the same moment in each of them.
    pub position: f32,
}

/// Connects the charts, so that all of them mark the same moment.
///
/// The state is separate from the monitor. A pointer movement therefore redraws
/// the marks and nothing else.
#[derive(Debug, Default)]
pub struct Crosshair {
    mark: Option<Mark>,
}

impl Crosshair {
    pub fn mark(&self) -> Option<Mark> {
        self.mark
    }

    /// Marks a moment in the chart of `source`.
    pub fn place(&mut self, source: Resource, position: f32, cx: &mut Context<Self>) {
        self.set(Some(Mark { source, position }), cx);
    }

    /// Removes the mark if the pointer was in the chart of `source`.
    ///
    /// Another chart can already have placed a new mark.
    pub fn leave(&mut self, source: Resource, cx: &mut Context<Self>) {
        if self.mark.is_some_and(|mark| mark.source == source) {
            self.set(None, cx);
        }
    }

    fn set(&mut self, mark: Option<Mark>, cx: &mut Context<Self>) {
        if self.mark != mark {
            self.mark = mark;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, TestAppContext};

    #[gpui_kit::test]
    fn a_chart_removes_only_its_own_mark(cx: &mut TestAppContext) {
        let crosshair = cx.new(|_| Crosshair::default());
        crosshair.update(cx, |crosshair, cx| {
            crosshair.place(Resource::Cpu, 0.25, cx);
            crosshair.place(Resource::Memory, 0.5, cx);
            crosshair.leave(Resource::Cpu, cx);
            assert_eq!(crosshair.mark().map(|mark| mark.position), Some(0.5));
            crosshair.leave(Resource::Memory, cx);
            assert_eq!(crosshair.mark(), None);
        });
    }
}
