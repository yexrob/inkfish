//! Restyling the cells a box covers without replacing them.

use taffy::Point;

use super::{Cell, Clip};
use crate::text::styled::CharStyle;
use crate::{Color, ColorLevel, Style};

/// What a box's tint does to each cell it covers.
pub(super) struct Tint {
    /// The background the cells get; `None` leaves it.
    background: Option<Option<Color>>,
    inverse: bool,
}

impl Tint {
    /// The tint a box's style asks for at `level`, if any. A color that the
    /// level cannot draw becomes an `inverse` flip, merged with the flip
    /// `tint_inverse` asks for, so the flag changes once.
    pub(super) fn of(style: &Style, level: ColorLevel) -> Option<Self> {
        let drawable = level != ColorLevel::None;
        let tint = Self {
            background: style
                .tint_color
                .filter(|_| drawable)
                .map(|color| color.at_level(level)),
            inverse: style.tint_inverse || (style.tint_color.is_some() && !drawable),
        };
        (tint.background.is_some() || tint.inverse).then_some(tint)
    }

    fn apply(&self, style: &mut CharStyle) {
        if let Some(background) = self.background {
            style.bg = background;
        }
        style.inverse ^= self.inverse;
    }

    /// Restyles the cells of the `width` by `height` box at `origin` that
    /// lie inside `clip`, each wide glyph together with its continuations.
    pub(super) fn paint(
        &self,
        output: &mut [Vec<Cell>],
        origin: Point<i32>,
        width: i32,
        height: i32,
        clip: Clip,
    ) {
        let (left, right) = span(origin.x, width, clip.x);
        let (top, bottom) = span(origin.y, height, clip.y);
        let bottom = bottom.min(output.len());
        for row in output.iter_mut().take(bottom).skip(top) {
            let (start, end) = whole_glyphs(row, left, right.min(row.len()));
            for cell in row.iter_mut().take(end).skip(start) {
                self.apply(cell.style_mut());
            }
        }
    }
}

/// The non-negative cells from `start` for `length`, inside `clip`.
fn span(start: i32, length: i32, clip: Option<(i32, i32)>) -> (usize, usize) {
    let (low, high) = clip.unwrap_or((i32::MIN, i32::MAX));
    let from = start.max(low).max(0);
    let to = (start + length).min(high).max(from);
    (from as usize, to as usize)
}

/// Widens `start..end` so it cuts no glyph from its continuations.
fn whole_glyphs(row: &[Cell], mut start: usize, mut end: usize) -> (usize, usize) {
    if start >= end {
        return (start, start);
    }
    while start > 0 && matches!(row[start], Cell::Continuation(_)) {
        start -= 1;
    }
    while end < row.len() && matches!(row[end], Cell::Continuation(_)) {
        end += 1;
    }
    (start, end)
}
