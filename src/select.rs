//! What is selected, in terms of the items' own text.

use std::ops::Range;

use crate::cell::Rect;
use crate::text::floor_offset;

/// Items and bytes a copy collects in one step of the app.
const ITEMS_PER_STEP: usize = 64;
const BYTES_PER_STEP: usize = 64 * 1024;

/// How much one step of the pointer selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    Cell,
    Word,
    Line,
}

/// The piece of text under the pointer. It is empty past the end of a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Point {
    pub(crate) item: i64,
    /// Which of the item's selectable texts.
    pub(crate) text: u32,
    /// Bytes of that text.
    pub(crate) range: Range<usize>,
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
pub(crate) struct Selection {
    pub(crate) unit: Unit,
    pub(crate) anchor: Point,
    pub(crate) head: Point,
}

impl Selection {
    fn bounds(&self) -> ((i64, u32, usize), (i64, u32, usize)) {
        (
            self.anchor.start().min(self.head.start()),
            self.anchor.end().max(self.head.end()),
        )
    }

    pub(crate) fn is_empty(&self) -> bool {
        let (start, end) = self.bounds();
        start >= end
    }

    /// The ids of the first and last item it touches.
    pub(crate) fn items(&self) -> (i64, i64) {
        let (start, end) = self.bounds();
        (start.0, end.0)
    }

    /// The selected bytes of one text.
    pub(crate) fn slice(&self, item: i64, text: u32, content: &str) -> Option<Range<usize>> {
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

/// Where collected text goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyTo {
    Handler,
    Clipboard,
}

/// Collects the selected text as it was written: wrapped lines are whole, and
/// texts below each other stand on lines of their own, with one blank line
/// where there were any.
///
/// Items out of view have to be laid out for it, so a long selection takes
/// many steps.
pub(crate) struct Copying {
    pub(crate) selection: Selection,
    pub(crate) to: CopyTo,
    /// The item to go on with.
    pub(crate) next: i64,
    /// The first row of that item, counted from the first one selected.
    top: i32,
    previous: Option<Rect>,
    output: String,
    items: usize,
    bytes: usize,
}

impl Copying {
    pub(crate) fn new(selection: Selection, to: CopyTo) -> Self {
        Self {
            next: selection.items().0,
            selection,
            to,
            top: 0,
            previous: None,
            output: String::new(),
            items: 0,
            bytes: BYTES_PER_STEP,
        }
    }

    /// Adds a text of the item. `decor` are rows of the item with text that
    /// is not selectable.
    pub(crate) fn push(&mut self, rect: Rect, decor: &[Range<i32>], text: &str) {
        let rect = Rect {
            y0: rect.y0 + self.top,
            y1: rect.y1 + self.top,
            ..rect
        };
        if let Some(previous) = self.previous {
            self.output.push_str(if rect.y0 >= previous.y1 {
                let is_decor = |y| decor.iter().any(|rows| rows.contains(&(y - self.top)));
                if (previous.y1..rect.y0).all(is_decor) {
                    "\n"
                } else {
                    "\n\n"
                }
            } else if rect.x0 >= previous.x1 + 2 {
                // Columns of a table.
                "\t"
            } else if rect.x0 < previous.x1 {
                "\n"
            } else if self.output.ends_with(' ') {
                ""
            } else {
                " "
            });
        }
        self.output.push_str(text);
        self.previous = Some(rect);
    }

    /// Ends an item that takes up `extent` rows. Returns whether the step has
    /// done enough.
    pub(crate) fn end_item(&mut self, id: i64, extent: i32) -> bool {
        self.top += extent;
        self.next = id + 1;
        self.items += 1;
        let enough = self.items >= ITEMS_PER_STEP || self.output.len() >= self.bytes;
        if enough {
            self.items = 0;
            self.bytes = self.output.len() + BYTES_PER_STEP;
        }
        enough
    }

    pub(crate) fn finish(self) -> String {
        self.output
    }
}
