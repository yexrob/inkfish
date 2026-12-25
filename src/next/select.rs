//! What is selected, in terms of the items' own text.

use std::ops::Range;

use super::text::floor_offset;

/// How much one step of the pointer selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unit {
    Cell,
    Word,
    Line,
}

/// The piece of text under the pointer. It is empty past the end of a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Point {
    pub(super) item: i64,
    /// Which of the item's selectable texts.
    pub(super) text: u32,
    /// Bytes of that text.
    pub(super) range: Range<usize>,
}

impl Point {
    fn start(&self) -> (i64, u32, usize) {
        (self.item, self.text, self.range.start)
    }

    fn end(&self) -> (i64, u32, usize) {
        (self.item, self.text, self.range.end)
    }
}

/// Everything from one point to another, both included, in either order.
/// Neither scrolling nor resizing nor new items change it.
#[derive(Clone, Debug)]
pub(super) struct Selection {
    pub(super) unit: Unit,
    pub(super) anchor: Point,
    pub(super) head: Point,
}

impl Selection {
    fn bounds(&self) -> ((i64, u32, usize), (i64, u32, usize)) {
        (
            self.anchor.start().min(self.head.start()),
            self.anchor.end().max(self.head.end()),
        )
    }

    pub(super) fn is_empty(&self) -> bool {
        let (start, end) = self.bounds();
        start >= end
    }

    /// The ids of the first and last item it touches.
    pub(super) fn items(&self) -> (i64, i64) {
        let (start, end) = self.bounds();
        (start.0, end.0)
    }

    /// The selected bytes of one text.
    pub(super) fn slice(&self, item: i64, text: u32, content: &str) -> Option<Range<usize>> {
        let (start, end) = self.bounds();
        let here = (item, text);
        if here < (start.0, start.1) || here > (end.0, end.1) {
            return None;
        }
        let from = if here == (start.0, start.1) {
            floor_offset(content, start.2)
        } else {
            0
        };
        let to = if here == (end.0, end.1) {
            floor_offset(content, end.2)
        } else {
            content.len()
        };
        (from < to).then_some(from..to)
    }
}
