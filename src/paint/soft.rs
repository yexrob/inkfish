//! Soft-wrap marks: which painted rows continue a text's row above.

use taffy::Point;

use super::{Clip, painted_width, place};
use crate::render::Soft;
use crate::text::wrap::{RowStart, Wrapped};

/// The soft-wrap marks of one frame, each beside its row in its grid.
#[derive(Debug, Default)]
pub(crate) struct Marks {
    pub(crate) static_lines: Vec<(usize, Soft)>,
    pub(crate) live: Vec<(usize, Soft)>,
}

/// Marks each row of `wrapped` that a wrap broke off and that the grid
/// shows, measured on the cells it paints. A grid has `height` rows.
pub(super) fn mark(
    marks: &mut Vec<(usize, Soft)>,
    height: usize,
    origin: Point<i32>,
    wrapped: &Wrapped,
    clip: Clip,
) {
    for (index, (line, start)) in wrapped.rows.iter().zip(&wrapped.starts).enumerate() {
        let RowStart::Wrap { space } = *start else {
            continue;
        };
        let Some((y, x, line)) = place(origin, index, line, clip) else {
            continue;
        };
        let column = x.max(0);
        let end = x + painted_width(&line) as i32;
        if y < height && end > column {
            marks.push((
                y,
                Soft {
                    column: column as usize,
                    width: (end - column) as usize,
                    space,
                },
            ));
        }
    }
}
