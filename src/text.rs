//! Text that keeps its source: line breaking yields byte ranges, so any
//! column on screen maps back to an offset and any offset to a position.

use std::borrow::Cow;
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use unicode_segmentation::UnicodeSegmentation;

use crate::Color;
use crate::cell::Rect;
use crate::gutter::{Gutter, Patch, PatchError};
use crate::highlight::Code;
use crate::style::Style;
use crate::width::grapheme_width;

/// What happens to a line wider than its box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wrap {
    /// Breaks at spaces and between wide characters, and inside words that
    /// do not fit on a line.
    #[default]
    Word,
    /// Keeps one row and ends it with an ellipsis.
    Truncate,
    /// Keeps one row and cuts it at the edge.
    Clip,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Run {
    end: usize,
    style: Style,
}

/// How far a long line of code goes on beyond its indentation.
pub(crate) const CODE_HANG: u16 = 2;

/// Builds text from pieces with their own styles.
#[derive(Clone, Debug, Default)]
pub struct Spans {
    content: String,
    runs: Vec<Run>,
}

impl Spans {
    /// No text.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends `text` in `style`.
    pub fn push(&mut self, text: &str, style: Style) {
        if text.is_empty() {
            return;
        }
        self.content.push_str(text);
        let end = self.content.len();
        match self.runs.last_mut() {
            Some(run) if run.style == style => run.end = end,
            _ => self.runs.push(Run { end, style }),
        }
    }

    /// The text so far.
    pub fn as_str(&self) -> &str {
        &self.content
    }
}

/// Where an input box shows its text, once drawn.
#[derive(Debug)]
pub(crate) struct Pane {
    /// How many columns wide it is.
    pub(crate) columns: Cell<usize>,
    /// Columns of a text for one line that are out of sight on the left.
    left: Cell<usize>,
}

impl Default for Pane {
    fn default() -> Self {
        Self {
            columns: Cell::new(usize::MAX),
            left: Cell::new(0),
        }
    }
}

/// What an input box and its text tell each other.
pub(crate) struct Editing {
    pub(crate) pane: Rc<Pane>,
    /// Gets the place in the text that was clicked.
    pub(crate) on_click: Box<dyn Fn(usize)>,
}

impl std::fmt::Debug for Editing {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Editing").finish_non_exhaustive()
    }
}

/// A block of styled text.
#[derive(Clone, Debug)]
pub struct Text {
    content: Rc<str>,
    runs: Rc<[Run]>,
    base: Style,
    wrap: Wrap,
    hang: Option<u16>,
    selectable: bool,
    rigid: bool,
    cursor: Option<usize>,
    sealed: Option<usize>,
    gutter: Option<Rc<Gutter>>,
    language: Option<Rc<str>>,
    gaps: Rc<[usize]>,
    editing: Option<Rc<Editing>>,
}

impl Text {
    /// Text in one style.
    pub fn new(content: impl Into<Rc<str>>) -> Self {
        Self {
            content: content.into(),
            runs: Rc::default(),
            base: Style::new(),
            wrap: Wrap::default(),
            hang: None,
            selectable: true,
            rigid: false,
            cursor: None,
            sealed: None,
            gutter: None,
            language: None,
            gaps: Rc::default(),
            editing: None,
        }
    }

    /// The lines a patch adds, removes and keeps, with signs beside them, and
    /// numbers for those the new file has. Between two places in the file
    /// stands a `⋮`.
    ///
    /// `source` is a unified diff of one file, with or without a header,
    /// which is not shown. Color the code with `Self::highlight`. Long lines
    /// [hang](Self::hang) by two columns unless told otherwise.
    ///
    /// Copying from it gives the code alone, unless removed lines are among
    /// what is selected with others, or more than one place in the file is:
    /// then it gives a diff again.
    pub fn patch(source: &str) -> Result<Self, PatchError> {
        let Patch {
            lines,
            gutter,
            hunks,
        } = Patch::read(source)?;
        Ok(Self {
            gutter: Some(Rc::new(gutter)),
            gaps: hunks.into(),
            hang: Some(CODE_HANG),
            ..Self::from(lines)
        })
    }

    /// Lays `style` under the styles of the spans.
    pub fn style(mut self, style: Style) -> Self {
        self.base = self.base.under(&style);
        self
    }

    /// Sets the foreground color.
    pub fn fg(self, color: Color) -> Self {
        self.style(Style::new().fg(color))
    }

    /// Makes the text bold.
    pub fn bold(self) -> Self {
        self.style(Style::new().bold())
    }

    /// Makes the text dim.
    pub fn dim(self) -> Self {
        self.style(Style::new().dim())
    }

    /// Sets what happens to lines wider than the box.
    pub fn wrap(mut self, wrap: Wrap) -> Self {
        self.wrap = wrap;
        self
    }

    /// Has a line that takes several rows go on below its own indentation and
    /// `columns` further in, so that it is told from the next line. Without
    /// this it goes on at the left edge.
    pub fn hang(mut self, columns: u16) -> Self {
        self.hang = Some(columns);
        self
    }

    /// Whether selection, copy and search see this text. Turn it off for
    /// bullets, line numbers and other decoration.
    pub fn selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self
    }

    /// Keeps the text at its full width when space is short.
    pub fn rigid(mut self) -> Self {
        self.rigid = true;
        self
    }

    /// Places the terminal cursor before the character at byte `offset`.
    pub fn cursor(mut self, offset: Option<usize>) -> Self {
        self.cursor = offset;
        self
    }

    /// Declares the first `bytes` bytes final, in a list item that is still
    /// being written. See [`super::View::sealed`]; this counts by whole lines
    /// of the text.
    pub fn sealed(mut self, bytes: usize) -> Self {
        self.sealed = Some(bytes);
        self
    }

    /// Shows a number beside each line, starting with `first`. They are no
    /// part of the text: nothing selects, copies or finds them. Long lines
    /// [hang](Self::hang) by two columns unless told otherwise.
    pub fn numbered(mut self, first: usize) -> Self {
        self.gutter = Some(Rc::new(Gutter::numbers(first, &self.content)));
        self.hang.get_or_insert(CODE_HANG);
        self
    }

    /// Colors the text as source code, in the colors of the terminal's own
    /// palette. `language` is a name as after the fence of a code block, or
    /// the name of a file.
    ///
    /// The text shows without them until they are worked out in the
    /// background. Spans with a color of their own keep it, and so do the
    /// lines a [patch](Self::patch) removes.
    #[cfg(feature = "highlight")]
    pub fn highlight(mut self, language: impl Into<Rc<str>>) -> Self {
        if !self.gaps.is_empty() {
            // For the lines a patch adds, the signs tell enough.
            let plain = |run: &Run| Run {
                style: crate::gutter::beside_code(&run.style),
                ..*run
            };
            self.runs = self.runs.iter().map(plain).collect();
        }
        self.language = Some(language.into());
        self
    }

    pub(crate) fn code(&self) -> Option<Code<'_>> {
        Some(Code {
            language: self.language.as_ref()?,
            source: &self.content,
            gaps: &self.gaps,
        })
    }

    pub(crate) fn gutter(&self) -> Option<&Rc<Gutter>> {
        self.gutter.as_ref()
    }

    /// Lets an input box edit the text.
    pub(crate) fn editing(mut self, editing: Editing) -> Self {
        self.editing = Some(Rc::new(editing));
        self
    }

    pub(crate) fn edited(&self) -> Option<&Rc<Editing>> {
        self.editing.as_ref()
    }

    /// The columns kept free on either side of the lines: on the left for the
    /// gutter, on the right for a cursor after the last character.
    pub(crate) fn margins(&self) -> (usize, usize) {
        let gutter = self.gutter.as_ref().map_or(0, |gutter| gutter.width());
        let cursor = self.cursor.is_some() || self.editing.is_some();
        (gutter, usize::from(cursor))
    }

    /// Where the lines are when the text with its margins is at `rect`.
    pub(crate) fn inside(&self, rect: Rect) -> Rect {
        let (left, right) = self.margins();
        let x0 = (rect.x0 + left as i32).min(rect.x1);
        Rect {
            x0,
            x1: (rect.x1 - right as i32).max(x0),
            ..rect
        }
    }

    pub(crate) fn content(&self) -> &str {
        &self.content
    }

    /// What to copy when the bytes of `range` are selected.
    pub(crate) fn copied(&self, range: Range<usize>) -> Cow<'_, str> {
        match &self.gutter {
            Some(gutter) => gutter.copied(&self.content, range),
            None => Cow::Borrowed(&self.content[range]),
        }
    }

    pub(crate) fn is_selectable(&self) -> bool {
        self.selectable
    }

    pub(crate) fn is_rigid(&self) -> bool {
        self.rigid
    }

    pub(crate) fn cursor_offset(&self) -> Option<usize> {
        self.cursor
    }

    pub(crate) fn sealed_bytes(&self) -> Option<usize> {
        self.sealed
    }

    /// Whether both break into the same lines.
    pub(crate) fn same_shape(&self, other: &Self) -> bool {
        self.wrap == other.wrap
            && self.hang == other.hang
            && self.margins() == other.margins()
            && (Rc::ptr_eq(&self.content, &other.content) || self.content == other.content)
    }

    /// The styled pieces of `range`, in order, and whether a span gives them a
    /// color of their own.
    pub(crate) fn styles(
        &self,
        range: Range<usize>,
    ) -> impl Iterator<Item = (Range<usize>, Style, bool)> {
        let first = self.runs.partition_point(|run| run.end <= range.start);
        let mut start = range.start;
        let mut runs = self.runs[first..].iter();
        std::iter::from_fn(move || {
            if start >= range.end {
                return None;
            }
            let (end, style, is_colored) = match runs.next() {
                Some(Run { end, style }) => (
                    range.end.min(*end),
                    self.base.under(style),
                    style.fg.is_some(),
                ),
                None => (range.end, self.base.clone(), false),
            };
            let piece = start..end;
            start = end;
            Some((piece, style, is_colored))
        })
    }

    pub(crate) fn lines(&self, columns: usize) -> Lines {
        Lines::hanging(&self.content, columns, self.wrap, self.hang)
    }

    /// Columns of `lines` out of sight on the left when they show in
    /// `columns`: as many as it takes to have the cursor of an input box in
    /// sight.
    pub(crate) fn scroll(&self, lines: &Lines, columns: usize) -> i32 {
        let (Some(editing), Some(cursor)) = (&self.editing, self.cursor) else {
            return 0;
        };
        if self.wrap != Wrap::Clip {
            return 0;
        }
        let cursor = floor_offset(&self.content, cursor);
        let row = lines.row_of(cursor);
        let column = lines.column_on(&self.content, row, cursor);
        let left = editing.pane.left.get();
        let left = left.max(column.saturating_sub(columns)).min(column);
        let left = left.min((lines.rows[row].width as usize).saturating_sub(columns));
        editing.pane.left.set(left);
        left as i32
    }
}

impl From<Spans> for Text {
    fn from(spans: Spans) -> Self {
        Self {
            runs: spans.runs.into(),
            ..Self::new(spans.content)
        }
    }
}

impl From<&str> for Text {
    fn from(content: &str) -> Self {
        Self::new(content)
    }
}

impl From<String> for Text {
    fn from(content: String) -> Self {
        Self::new(content)
    }
}

/// One user-perceived character.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cluster<'a> {
    pub(crate) start: usize,
    pub(crate) text: &'a str,
    width: usize,
}

impl Cluster<'_> {
    pub(crate) fn end(&self) -> usize {
        self.start + self.text.len()
    }

    /// Columns taken when the cluster starts at `column` of its row.
    pub(crate) fn width_at(&self, column: usize) -> usize {
        if self.text == "\t" {
            8 - column % 8
        } else {
            self.width
        }
    }

    fn is_space(&self) -> bool {
        matches!(self.text, " " | "\t")
    }

    fn first(&self) -> char {
        self.text.chars().next().unwrap_or(' ')
    }
}

/// Splits `text[range]` into clusters.
pub(crate) fn clusters(text: &str, range: Range<usize>) -> Clusters<'_> {
    Clusters {
        text: &text[..range.end],
        at: range.start,
    }
}

pub(crate) struct Clusters<'a> {
    text: &'a str,
    at: usize,
}

/// Wide characters that never join their neighbors: ideographs, kana without
/// the combining voice marks, and CJK punctuation.
fn stands_alone(c: char) -> bool {
    matches!(c, '\u{4e00}'..='\u{9fff}' | '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}'
        | '\u{3000}'..='\u{3002}' | '\u{3008}'..='\u{3011}' | '\u{ff01}'..='\u{ff5e}')
}

impl<'a> Iterator for Clusters<'a> {
    type Item = Cluster<'a>;

    fn next(&mut self) -> Option<Cluster<'a>> {
        let rest = &self.text[self.at..];
        let mut chars = rest.chars();
        let first = chars.next()?;
        // Segmentation tables are slow. Skip them where the next character
        // cannot attach to this one.
        let detached = chars.next().is_none_or(|c| c.is_ascii() || stands_alone(c));
        let (length, width) = if detached && first.is_ascii() && first != '\r' {
            (1, usize::from(!first.is_ascii_control()))
        } else if detached && stands_alone(first) {
            (first.len_utf8(), 2)
        } else {
            let cluster = rest.graphemes(true).next().unwrap_or(rest);
            let control = cluster.chars().all(char::is_control);
            (
                cluster.len(),
                if control { 0 } else { grapheme_width(cluster) },
            )
        };
        let cluster = Cluster {
            start: self.at,
            text: &rest[..length],
            width,
        };
        self.at += length;
        Some(cluster)
    }
}

/// One row: the bytes shown on it and their width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    start: u32,
    end: u32,
    /// Free columns before the first byte.
    pub(crate) indent: u32,
    /// With the free columns.
    pub(crate) width: u32,
    /// An ellipsis follows the shown bytes.
    pub(crate) cut: bool,
}

impl Line {
    pub(crate) fn range(&self) -> Range<usize> {
        self.start as usize..self.end as usize
    }
}

/// The rows of a text at one width.
#[derive(Clone, Debug, Default)]
pub(crate) struct Lines {
    pub(crate) rows: Vec<Line>,
    pub(crate) width: usize,
}

fn no_line_start(c: char) -> bool {
    matches!(
        c,
        ',' | '.'
            | ';'
            | ':'
            | '!'
            | '?'
            | ')'
            | ']'
            | '}'
            | '%'
            | '\''
            | '"'
            | '，'
            | '。'
            | '、'
            | '；'
            | '：'
            | '！'
            | '？'
            | '）'
            | '】'
            | '》'
            | '」'
            | '』'
            | '〕'
            | '〉'
            | '”'
            | '’'
            | '…'
            | '—'
            | 'ー'
            | '々'
            | 'ぁ'
            | 'ぃ'
            | 'ぅ'
            | 'ぇ'
            | 'ぉ'
            | 'っ'
            | 'ゃ'
            | 'ゅ'
            | 'ょ'
            | 'ァ'
            | 'ィ'
            | 'ゥ'
            | 'ェ'
            | 'ォ'
            | 'ッ'
            | 'ャ'
            | 'ュ'
            | 'ョ'
    )
}

fn no_line_end(c: char) -> bool {
    matches!(
        c,
        '(' | '[' | '{' | '（' | '【' | '《' | '「' | '『' | '〔' | '〈' | '“' | '‘'
    )
}

/// Whether a row may end between two clusters with no space at either side.
fn breaks_between(before: &Cluster, after: &Cluster) -> bool {
    (before.width == 2 || after.width == 2)
        && after.width > 0
        && !no_line_end(before.first())
        && !no_line_start(after.first())
}

struct Break {
    end: usize,
    width: usize,
    next: usize,
}

impl Lines {
    pub(crate) fn new(text: &str, columns: usize, wrap: Wrap) -> Self {
        Self::hanging(text, columns, wrap, None)
    }

    /// Breaks lines at words so that they go on `hang` columns further in than
    /// they begin.
    fn hanging(text: &str, columns: usize, wrap: Wrap, hang: Option<u16>) -> Self {
        let mut lines = Self::default();
        let mut start = 0;
        for source in text.split('\n') {
            let end = start + source.trim_end_matches('\r').len();
            match wrap {
                Wrap::Word => {
                    let indent = hang.map_or(0, |hang| {
                        let words = text[start..end].trim_start_matches([' ', '\t']);
                        let own = width(text, start..end - words.len());
                        // Leave as much for the words.
                        (own + usize::from(hang)).min(columns / 2)
                    });
                    lines.wrap(text, start..end, columns.max(1), indent);
                }
                Wrap::Truncate => lines.truncate(text, start..end, columns),
                Wrap::Clip => lines.push(start..end, 0, width(text, start..end)),
            }
            start += source.len() + 1;
        }
        lines
    }

    fn push(&mut self, range: Range<usize>, indent: usize, width: usize) {
        self.width = self.width.max(width);
        self.rows.push(Line {
            start: range.start as u32,
            end: range.end as u32,
            indent: indent as u32,
            width: width as u32,
            cut: false,
        });
    }

    fn truncate(&mut self, text: &str, range: Range<usize>, columns: usize) {
        let full = width(text, range.clone());
        if full <= columns {
            return self.push(range, 0, full);
        }
        let mut column = 0;
        for cluster in clusters(text, range.clone()) {
            let next = column + cluster.width_at(column);
            if next + 1 > columns {
                self.push(range.start..cluster.start, 0, (column + 1).min(columns));
                self.rows.last_mut().expect("just added").cut = true;
                return;
            }
            column = next;
        }
    }

    /// Every row but the first has `indent` free columns.
    fn wrap(&mut self, text: &str, range: Range<usize>, columns: usize, indent: usize) {
        let mut start = range.start;
        let mut left = 0;
        let mut column = 0;
        let mut chance: Option<Break> = None;
        let mut previous: Option<Cluster> = None;
        let mut rest = clusters(text, range.clone());
        while let Some(cluster) = rest.next() {
            if cluster.is_space() {
                match &mut chance {
                    Some(chance)
                        if chance.next == cluster.start
                            && previous.is_some_and(|p| p.is_space()) =>
                    {
                        chance.next = cluster.end();
                    }
                    // Indentation is content; breaking after it would leave
                    // a blank row above the word.
                    _ if previous.is_some_and(|p| !p.is_space()) && cluster.start > start => {
                        chance = Some(Break {
                            end: cluster.start,
                            width: column,
                            next: cluster.end(),
                        });
                    }
                    _ => {}
                }
                column += cluster.width_at(column);
                previous = Some(cluster);
                continue;
            }
            if cluster.start > start
                && previous.is_some_and(|p| !p.is_space() && breaks_between(&p, &cluster))
            {
                chance = Some(Break {
                    end: cluster.start,
                    width: column,
                    next: cluster.start,
                });
            }
            let wide = cluster.width_at(column);
            if wide > 0 && column > left && column + wide > columns {
                start = match chance.take() {
                    Some(chance) => {
                        self.push(start..chance.end, left, chance.width);
                        chance.next
                    }
                    None => {
                        self.push(start..cluster.start, left, column.min(columns));
                        cluster.start
                    }
                };
                // What went over goes on the next row, which has fewer columns.
                rest = clusters(text, start..range.end);
                previous = None;
                left = indent;
                column = indent;
                continue;
            }
            column += wide;
            previous = Some(cluster);
        }
        self.push(start..range.end, left, column.min(columns));
    }

    /// The row holding `offset`. An offset in the spaces a break swallowed
    /// belongs to the row above it.
    pub(crate) fn row_of(&self, offset: usize) -> usize {
        self.rows
            .partition_point(|line| line.start as usize <= offset)
            .saturating_sub(1)
    }

    /// The column where `offset` starts on `row`.
    pub(crate) fn column_on(&self, text: &str, row: usize, offset: usize) -> usize {
        let line = self.rows[row];
        let range = line.range();
        let before = range.start..offset.clamp(range.start, range.end);
        clusters(text, before).fold(line.indent as usize, |column, cluster| {
            column + cluster.width_at(column)
        })
    }

    /// Where in the text a cursor at `column` of `row` stands, or as near to
    /// it as one can on that row.
    pub(crate) fn cursor_at(&self, text: &str, row: usize, column: usize) -> usize {
        let offset = self.cluster_at(text, row, column).start;
        if self.row_of(offset) <= row {
            return offset;
        }
        // The end of a full row is the start of the next one.
        let last = clusters(text, self.rows[row].range()).last();
        last.map_or(offset, |cluster| cluster.start)
    }

    /// The bytes of the cluster drawn at `column` of `row`; empty at the end
    /// of the row when the column lies past it.
    pub(crate) fn cluster_at(&self, text: &str, row: usize, column: usize) -> Range<usize> {
        let Some(line) = self.rows.get(row) else {
            return text.len()..text.len();
        };
        let mut at = line.indent as usize;
        for cluster in clusters(text, line.range()) {
            at += cluster.width_at(at);
            if at > column {
                return cluster.start..cluster.end();
            }
        }
        line.range().end..line.range().end
    }
}

/// The lines of one text at the widths layout asks about, without its margins.
#[derive(Default)]
pub(crate) struct Shape {
    natural: Option<Lines>,
    wrapped: Option<(usize, Lines)>,
    min_width: Option<usize>,
}

impl Shape {
    /// The width without wrapping.
    pub(crate) fn natural_width(&mut self, text: &Text) -> usize {
        self.natural
            .get_or_insert_with(|| text.lines(usize::MAX))
            .width
    }

    /// The width of the longest word, below which siblings give way first.
    /// Words longer than sixteen columns break instead.
    pub(crate) fn min_width(&mut self, text: &Text) -> usize {
        *self.min_width.get_or_insert_with(|| {
            if text.wrap != Wrap::Word {
                return 0;
            }
            let (mut longest, mut word) = (0, 0);
            let mut previous: Option<Cluster> = None;
            for cluster in clusters(&text.content, 0..text.content.len()) {
                let broken = cluster.is_space()
                    || cluster.text == "\n"
                    || previous.is_some_and(|p| breaks_between(&p, &cluster));
                if broken {
                    word = 0;
                }
                if !cluster.is_space() {
                    word += cluster.width;
                }
                longest = longest.max(word);
                if longest >= 16 {
                    return 16;
                }
                previous = Some(cluster);
            }
            longest
        })
    }

    pub(crate) fn at(&mut self, text: &Text, columns: usize) -> &Lines {
        if self.natural.as_ref().is_some_and(|l| l.width <= columns) {
            return self.natural.as_ref().expect("checked above");
        }
        if self.wrapped.as_ref().is_none_or(|(at, _)| *at != columns) {
            self.wrapped = Some((columns, text.lines(columns)));
        }
        &self.wrapped.as_ref().expect("filled above").1
    }
}

/// `offset` moved back to the end of the text or the start of a character.
/// Offsets kept while an item changes can point past or into one.
pub(crate) fn floor_offset(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

pub(crate) fn width(text: &str, range: Range<usize>) -> usize {
    clusters(text, range).fold(0, |column, cluster| column + cluster.width_at(column))
}

/// The word, run of spaces or single symbol around `offset`.
pub(crate) fn word_around(text: &str, offset: usize) -> Range<usize> {
    let class = |c: char| match c {
        '\n' => 0,
        c if c.is_whitespace() => 1,
        c if c.is_alphanumeric() || c == '_' => 2,
        _ => 3,
    };
    let Some(here) = text[offset..].chars().next().map(class) else {
        return offset..offset;
    };
    if here == 0 {
        return offset..offset;
    }
    if here == 3 {
        let cluster = clusters(text, offset..text.len()).next();
        return offset..cluster.map_or(offset, |cluster| cluster.end());
    }
    let start = text[..offset]
        .char_indices()
        .rev()
        .take_while(|&(_, c)| class(c) == here)
        .last()
        .map_or(offset, |(index, _)| index);
    let end = text[offset..]
        .char_indices()
        .find(|&(_, c)| class(c) != here)
        .map_or(text.len(), |(index, _)| offset + index);
    start..end
}

/// The source line around `offset`, without its line feed.
pub(crate) fn line_around(text: &str, offset: usize) -> Range<usize> {
    let start = text[..offset].rfind('\n').map_or(0, |index| index + 1);
    let end = text[offset..]
        .find('\n')
        .map_or(text.len(), |index| offset + index);
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str, columns: usize) -> Vec<&str> {
        Lines::new(text, columns, Wrap::Word)
            .rows
            .iter()
            .map(|line| &text[line.range()])
            .collect()
    }

    #[test]
    fn words_move_whole_and_the_break_takes_its_spaces() {
        assert_eq!(rows("alpha beta  gamma", 6), ["alpha", "beta", "gamma"]);
        assert_eq!(rows("alpha beta", 10), ["alpha beta"]);
        assert_eq!(rows("ab cdefgh", 5), ["ab", "cdefg", "h"]);
        assert_eq!(rows("", 5), [""]);
        assert_eq!(rows("a\r\n\nb", 5), ["a", "", "b"]);
    }

    #[test]
    fn indentation_stays_with_its_word() {
        assert_eq!(rows("    abcdef", 6), ["    ab", "cdef"]);
        assert_eq!(rows("  ab cd", 5), ["  ab", "cd"]);
    }

    #[test]
    fn a_hanging_line_goes_on_further_in() {
        let shown = |text: &str, columns| -> Vec<_> {
            let lines = Lines::hanging(text, columns, Wrap::Word, Some(2));
            let rows = lines.rows.iter();
            rows.map(|line| {
                assert!(line.width as usize <= columns);
                " ".repeat(line.indent as usize) + &text[line.range()]
            })
            .collect()
        };
        let text = "  let a = call(one, two);\nend";
        assert_eq!(
            shown(text, 14),
            ["  let a =", "    call(one,", "    two);", "end"]
        );
        // Half of the columns are for the words.
        assert_eq!(shown("        abcd ef", 10), ["        ab", "     cd ef"]);
        assert_eq!(shown("ab", 1), ["a", "b"]);
        // A word can be too long for the rows that hang only.
        assert_eq!(
            shown("    a bcdefghi", 10),
            ["    a", "     bcdef", "     ghi"]
        );
        let lines = Lines::hanging(text, 14, Wrap::Word, Some(2));
        let call = text.find("call").unwrap();
        assert_eq!(lines.column_on(text, 1, call + 1), 5);
        assert_eq!(lines.cluster_at(text, 1, 5), call + 1..call + 2);
        assert_eq!(lines.cluster_at(text, 1, 0), call..call + 1);
    }

    #[test]
    fn wide_text_breaks_anywhere_but_around_punctuation() {
        assert_eq!(rows("hello 你好世界", 10), ["hello 你好", "世界"]);
        assert_eq!(rows("你好世界。", 8), ["你好世", "界。"]);
        assert_eq!(rows("你好（世界）", 7), ["你好", "（世", "界）"]);
        assert_eq!(rows("你", 1), ["你"]);
    }

    #[test]
    fn joined_and_marked_clusters_stay_whole() {
        let family = "👨‍👩‍👧";
        assert_eq!(
            rows(&format!("a{family}b"), 3),
            [&format!("a{family}"), "b"]
        );
        assert_eq!(rows("e\u{301}e\u{301}e", 2), ["e\u{301}e\u{301}", "e"]);
    }

    #[test]
    fn truncation_reserves_a_column_for_the_ellipsis() {
        let lines = Lines::new("你好世界\nok", 6, Wrap::Truncate);
        assert_eq!(&"你好世界"[lines.rows[0].range()], "你好");
        assert_eq!((lines.rows[0].width, lines.rows[0].cut), (5, true));
        assert!(!lines.rows[1].cut);
    }

    #[test]
    fn offsets_and_positions_round_trip() {
        let text = "one 二三 four\nfive\tsix";
        for columns in 1..24 {
            let lines = Lines::new(text, columns, Wrap::Word);
            for (row, line) in lines.rows.iter().enumerate() {
                for cluster in clusters(text, line.range()) {
                    assert_eq!(lines.row_of(cluster.start), row);
                    let column = lines.column_on(text, row, cluster.start);
                    assert_eq!(
                        lines.cluster_at(text, row, column),
                        cluster.start..cluster.end(),
                        "columns {columns}"
                    );
                }
            }
        }
    }

    #[test]
    fn styles_follow_their_bytes() {
        let mut spans = Spans::new();
        spans.push("ab", Style::new().bold());
        spans.push("cd", Style::new());
        let text = Text::from(spans).dim();
        let pieces: Vec<_> = text.styles(1..4).collect();
        assert_eq!(
            pieces,
            [
                (1..2, Style::new().bold().dim(), false),
                (2..4, Style::new().dim(), false)
            ]
        );
    }

    #[test]
    fn words_and_lines_expand_around_an_offset() {
        let text = "let foo_bar = 1;\nnext";
        assert_eq!(&text[word_around(text, 6)], "foo_bar");
        assert_eq!(&text[word_around(text, 12)], "=");
        assert_eq!(&text[line_around(text, 6)], "let foo_bar = 1;");
    }
}
