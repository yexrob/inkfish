//! Rendering to plain rows with soft-wrap marks.

use std::time::Instant;

use super::RenderOptions;
use crate::paint::{self, Frame, Marks};
use crate::{Element, runtime::Runtime};

/// One screen row of [`render_to_rows`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    /// The row's graphemes without escape sequences. Trailing unstyled
    /// blanks are trimmed as [`render_to_string`](crate::render_to_string)
    /// trims them, and a wide glyph appears once.
    pub text: String,
    /// One mark for each text box whose text continues from the row above,
    /// ordered by column.
    pub soft: Vec<Soft>,
}

/// On its row, the text of a box that starts at cell `column` and is `width`
/// cells wide continues that box's text from the row above, because the
/// `Text` wrapped there.
///
/// Columns count cells as painted: after normalization, tab expansion and
/// clipping. A row that starts a source line has no mark, and neither do
/// truncated text and text under a function [`Transform`](crate::Transform).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Soft {
    /// The first cell of the continued text on this row.
    pub column: usize,
    /// The cells the continued text paints on this row, a separator space
    /// left at the row's end included.
    pub width: usize,
    /// True when the break fell at whitespace: a reader joining the two rows
    /// puts one space between them. False when the break split a word or a
    /// run without whitespace, or came from [`TextWrap::Hard`](crate::TextWrap::Hard):
    /// the rows join with nothing between.
    pub space: bool,
}

/// Renders an element tree as [`render_to_string`](crate::render_to_string)
/// does, and returns each row as plain text with the marks of the rows that
/// continue wrapped text. [`Static`](crate::Static) rows come first.
pub fn render_to_rows(element: impl Into<Element>, options: RenderOptions) -> Vec<Row> {
    let mut runtime = Runtime::new(element.into(), options);
    runtime.collect_marks();
    let mut frame = None;
    runtime.render_if_due(Instant::now(), |painted| frame = Some(painted));
    let marks = runtime.take_marks().unwrap_or_default();
    frame.map_or_else(Vec::new, |frame| rows(&frame, marks))
}

fn rows(frame: &Frame, marks: Marks) -> Vec<Row> {
    let mut rows: Vec<Row> = frame
        .static_lines
        .iter()
        .chain(&frame.live)
        .map(|row| Row {
            text: paint::row_text(row),
            soft: Vec::new(),
        })
        .collect();
    let live = frame.static_lines.len();
    let marks = marks
        .static_lines
        .into_iter()
        .chain(marks.live.into_iter().map(|(y, soft)| (live + y, soft)));
    for (y, soft) in marks {
        rows[y].soft.push(soft);
    }
    for row in &mut rows {
        row.soft.sort_by_key(|soft| soft.column);
    }
    rows
}
