use unicode_normalization::UnicodeNormalization;

use crate::TextWrap;

use super::styled::{StyledChar, StyledLine, StyledText, expand_tabs};
use super::width::grapheme_width;

/// How a row of wrapped text begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowStart {
    /// The first row of a source line.
    Line,
    /// A row a wrap broke off the row above. `space` is true when the break
    /// fell at whitespace between words, false when it split a word.
    Wrap { space: bool },
}

/// Wrapped rows, each beside how it begins.
#[derive(Debug, Default)]
pub(crate) struct Wrapped {
    pub(crate) rows: StyledText,
    pub(crate) starts: Vec<RowStart>,
}

impl Wrapped {
    fn line() -> Self {
        Self {
            rows: vec![Vec::new()],
            starts: vec![RowStart::Line],
        }
    }

    fn unbroken(rows: StyledText) -> Self {
        Self {
            starts: vec![RowStart::Line; rows.len()],
            rows,
        }
    }

    fn open(&mut self, space: bool) {
        self.rows.push(Vec::new());
        self.starts.push(RowStart::Wrap { space });
    }

    fn last(&mut self) -> &mut StyledLine {
        self.rows.last_mut().unwrap()
    }

    /// Joins the last row onto the one before, undoing the break between them.
    fn merge_last(&mut self) {
        let last = self.rows.pop().unwrap();
        self.starts.pop();
        self.last().extend(last);
    }

    fn append(&mut self, other: Self) {
        self.rows.extend(other.rows);
        self.starts.extend(other.starts);
    }
}

/// Wraps or truncates each line to `max_width` columns; cells keep their
/// style across the breaks this inserts.
pub(crate) fn wrap_text(lines: &[StyledLine], max_width: usize, wrap: TextWrap) -> StyledText {
    wrap_rows(lines, max_width, wrap).rows
}

/// [`wrap_text`], with how each row begins.
pub(crate) fn wrap_rows(lines: &[StyledLine], max_width: usize, wrap: TextWrap) -> Wrapped {
    if !matches!(wrap, TextWrap::Wrap | TextWrap::Hard) {
        return Wrapped::unbroken(
            lines
                .iter()
                .map(|line| truncate(line, max_width, wrap))
                .collect(),
        );
    }
    if max_width == 0 {
        return Wrapped::unbroken(lines.to_vec());
    }
    let mut wrapped = Wrapped::default();
    for line in lines {
        wrapped.append(wrap_line(
            &expand_tabs(&normalize_line(line)),
            max_width,
            wrap == TextWrap::Hard,
        ));
    }
    wrapped
}

fn normalize_line(line: &[StyledChar]) -> StyledLine {
    let mut line = line.to_vec();
    // wrap-ansi NFC-normalizes text before expanding tabs and wrapping.
    for cell in &mut line {
        cell.grapheme = cell.grapheme.nfc().collect();
        cell.width = grapheme_width(&cell.grapheme);
    }
    line
}

fn line_width(line: &[StyledChar]) -> usize {
    line.iter().map(|cell| cell.width).sum()
}

fn wrap_word(
    rows: &mut Wrapped,
    word: &[StyledChar],
    columns: usize,
    row_width: &mut usize,
    hard: bool,
) {
    for (index, cell) in word.iter().enumerate() {
        if cell.width > 0 && *row_width > 0 && cell.width > columns.saturating_sub(*row_width) {
            // Before the first cell the break falls between words.
            rows.open(!hard && index == 0);
            *row_width = 0;
        }
        rows.last().push(cell.clone());
        *row_width += cell.width;
        if *row_width == columns && index + 1 < word.len() {
            rows.open(false);
            *row_width = 0;
        }
    }
    // wrap-ansi keeps a trailing zero-width fragment on the preceding row.
    if *row_width == 0 && rows.rows.len() > 1 && !rows.rows.last().unwrap().is_empty() {
        rows.merge_last();
        *row_width = line_width(rows.last());
    }
}

fn wrap_line(line: &[StyledChar], columns: usize, hard: bool) -> Wrapped {
    let mut rows = Wrapped::line();
    let mut row_width = 0;
    let mut start = 0;
    // wrap-ansi splits on ASCII spaces, including empty words, with trim:false.
    // Keep the separator cell so its style and hyperlink survive the split.
    loop {
        let end = line[start..]
            .iter()
            .position(|cell| cell.grapheme.starts_with(' '))
            .map_or(line.len(), |i| start + i);
        let word = &line[start..end];
        let width = line_width(word);
        if !hard && width > columns {
            let remaining = columns.saturating_sub(row_width);
            let this_breaks = 1 + (width - remaining - 1) / columns;
            let next_breaks = (width - 1) / columns;
            if next_breaks < this_breaks {
                rows.open(true);
                row_width = 0;
            }
            wrap_word(&mut rows, word, columns, &mut row_width, hard);
        } else if hard {
            wrap_word(&mut rows, word, columns, &mut row_width, hard);
        } else {
            if width > 0 && row_width > 0 && width > columns.saturating_sub(row_width) {
                rows.open(true);
                row_width = 0;
            }
            rows.last().extend_from_slice(word);
            row_width += width;
        }
        if end == line.len() {
            break;
        }
        start = end + 1;
        if row_width >= columns {
            // wrap-ansi opens the next row with this space. ink-rs lets the
            // break consume it: the next word with width opens the row, so
            // the continuation starts with the word. Hard wraps characters,
            // where a space is one more character to place.
            if !hard {
                continue;
            }
            rows.open(false);
            row_width = 0;
        }
        rows.last().push(line[end].clone());
        row_width += line[end].width;
    }
    rows
}

fn prefix(line: &[StyledChar], budget: usize) -> &[StyledChar] {
    let mut width = 0;
    let end = line
        .iter()
        .position(|cell| {
            width += cell.width;
            width > budget
        })
        .unwrap_or(line.len());
    &line[..end]
}

fn suffix(line: &[StyledChar], budget: usize) -> &[StyledChar] {
    let mut width = 0;
    let mut start = line.len();
    for cell in line.iter().rev() {
        if cell.width > budget.saturating_sub(width) {
            break;
        }
        start -= 1;
        width += cell.width;
    }
    &line[start..]
}

fn truncate(line: &[StyledChar], columns: usize, mode: TextWrap) -> StyledLine {
    if columns == 0 {
        return Vec::new();
    }
    if line_width(line) <= columns {
        return line.to_vec();
    }
    let (left, right) = match mode {
        TextWrap::TruncateStart => (&[][..], suffix(line, columns - 1)),
        TextWrap::TruncateMiddle => {
            let half = columns / 2;
            (prefix(line, half), suffix(line, columns - half - 1))
        }
        _ => (prefix(line, columns - 1), &[][..]),
    };
    // cli-truncate puts the ellipsis inside the SGR span of the kept side at
    // the start and end, outside any hyperlink; a middle cut concatenates, and
    // one column returns the bare ellipsis.
    let adjacent = match mode {
        _ if columns == 1 => None,
        TextWrap::TruncateStart => right.first(),
        TextWrap::TruncateMiddle => None,
        _ => left.last(),
    };
    let mut style = adjacent.map(|cell| cell.style.clone()).unwrap_or_default();
    style.link = None;
    let mut result = left.to_vec();
    result.push(StyledChar {
        grapheme: "\u{2026}".to_owned(),
        width: 1,
        style,
    });
    result.extend_from_slice(right);
    result
}

#[cfg(test)]
mod tests;
