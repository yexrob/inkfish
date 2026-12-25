//! Fixed-size cells, the grid they live in, and the pool behind their ids.

use std::collections::HashMap;
use std::rc::Rc;

use super::image::DIACRITICS;
use super::style::{Attrs, Style};
use crate::{Color, ColorLevel};

/// Set on glyphs that index [`Pool::graphemes`]; other glyphs are a `char`.
const POOLED: u32 = 1 << 31;
/// Set on glyphs that stand for a [`Tile`], in the bits below.
const TILE: u32 = 1 << 30;
/// The columns of a wide glyph after its first.
const CONTINUATION: u32 = 0;

/// A color in a cell: a tag in the high byte, the value below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Ink(u32);

impl Ink {
    const NAMED: u32 = 1 << 24;
    const INDEXED: u32 = 2 << 24;
    const RGB: u32 = 3 << 24;

    pub(super) fn new(color: Option<Color>) -> Self {
        Self(match color {
            None | Some(Color::Reset) => 0,
            Some(Color::Ansi256(index)) => Self::INDEXED | u32::from(index),
            Some(Color::Rgb(r, g, b)) => Self::RGB | u32::from_be_bytes([0, r, g, b]),
            Some(named) => {
                let index = (0..16).find(|&index| Color::from_ansi16(index) == named);
                Self::NAMED | u32::from(index.expect("a named color"))
            }
        })
    }

    fn color(self) -> Option<Color> {
        let [tag, r, g, b] = self.0.to_be_bytes();
        match tag {
            0 => None,
            1 => Some(Color::from_ansi16(b)),
            2 => Some(Color::Ansi256(b)),
            _ => Some(Color::Rgb(r, g, b)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Cell {
    glyph: u32,
    fg: Ink,
    bg: Ink,
    attrs: Attrs,
    link: u16,
}

impl Cell {
    pub(super) const BLANK: Self = Self {
        glyph: b' ' as u32,
        fg: Ink(0),
        bg: Ink(0),
        attrs: Attrs::NONE,
        link: 0,
    };

    pub(super) fn is_continuation(self) -> bool {
        self.glyph == CONTINUATION
    }

    fn same_style(self, other: Self) -> bool {
        (self.fg, self.bg, self.attrs, self.link) == (other.fg, other.bg, other.attrs, other.link)
    }
}

/// The part of a picture that a cell shows. The picture's number is in the
/// color of the cell, but for its highest byte, `mark`.
#[derive(Clone, Copy)]
pub(super) struct Tile {
    pub(super) column: u16,
    pub(super) row: u16,
    pub(super) mark: u8,
}

impl Tile {
    /// Nine bits number any column or row that has a mark.
    fn glyph(self) -> u32 {
        TILE | u32::from(self.mark) << 18 | u32::from(self.row) << 9 | u32::from(self.column)
    }

    /// The placeholder of the kitty graphics protocol.
    fn write(glyph: u32, output: &mut Vec<u8>) {
        let (column, row, mark) = (glyph & 0x1ff, glyph >> 9 & 0x1ff, glyph >> 18 & 0xff);
        let number = |value: u32| DIACRITICS[value as usize % DIACRITICS.len()];
        let mut push = |c: char| output.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        push('\u{10eeee}');
        push(number(row));
        push(number(column));
        if mark > 0 {
            push(number(mark));
        }
    }
}

/// A style with its colors and link reduced to cell values.
#[derive(Clone, Copy)]
pub(super) struct Brush {
    fg: Ink,
    bg: Option<Ink>,
    attrs: Attrs,
    link: u16,
}

/// Strings that cells refer to by number. Cells live for two frames, so a
/// full pool can be emptied as long as the previous frame is forgotten too.
#[derive(Default)]
pub(super) struct Pool {
    graphemes: Interner,
    links: Interner,
}

#[derive(Default)]
struct Interner {
    values: Vec<Rc<str>>,
    ids: HashMap<Rc<str>, usize>,
}

impl Interner {
    fn id(&mut self, value: &str) -> usize {
        if let Some(&id) = self.ids.get(value) {
            return id;
        }
        let value: Rc<str> = value.into();
        let id = self.values.len();
        self.values.push(value.clone());
        self.ids.insert(value, id);
        id
    }
}

impl Pool {
    const LIMIT: usize = 16_384;

    /// Empties a pool that has grown large; the caller drops all cells.
    pub(super) fn trim(&mut self) -> bool {
        let full = self.graphemes.values.len().max(self.links.values.len()) > Self::LIMIT;
        if full {
            *self = Self::default();
        }
        full
    }

    pub(super) fn brush(&mut self, style: &Style) -> Brush {
        let link = style.link.as_deref().map_or(0, |target| {
            // Numbers start at one. A single frame cannot show 65,535 links.
            u16::try_from(self.links.id(target) + 1).unwrap_or(0)
        });
        Brush {
            fg: Ink::new(style.fg),
            bg: style
                .bg
                .filter(|&color| color != Color::Reset)
                .map(|color| Ink::new(Some(color))),
            attrs: style.attrs,
            link,
        }
    }

    fn glyph(&mut self, grapheme: &str) -> u32 {
        let mut chars = grapheme.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => u32::from(c),
            _ => POOLED | self.graphemes.id(grapheme) as u32,
        }
    }

    /// Appends `row` as text and SGR, starting and ending in the default style.
    pub(super) fn serialize(&self, row: &[Cell], level: ColorLevel, output: &mut Vec<u8>) {
        let mut style = Cell::BLANK;
        for &cell in row.iter().filter(|cell| !cell.is_continuation()) {
            if !cell.same_style(style) {
                self.switch(style, cell, level, output);
                style = cell;
            }
            self.write_glyph(cell, output);
        }
        if !style.same_style(Cell::BLANK) {
            self.switch(style, Cell::BLANK, level, output);
        }
    }

    /// The characters of `row`.
    pub(super) fn text(&self, row: &[Cell]) -> String {
        let mut bytes = Vec::new();
        for &cell in row.iter().filter(|cell| !cell.is_continuation()) {
            self.write_glyph(cell, &mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn write_glyph(&self, cell: Cell, output: &mut Vec<u8>) {
        if cell.glyph & POOLED != 0 {
            let grapheme = &self.graphemes.values[(cell.glyph & !POOLED) as usize];
            output.extend_from_slice(grapheme.as_bytes());
        } else if cell.glyph & TILE != 0 {
            Tile::write(cell.glyph, output);
        } else {
            let c = char::from_u32(cell.glyph).unwrap_or(' ');
            output.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
    }

    fn switch(&self, from: Cell, to: Cell, level: ColorLevel, output: &mut Vec<u8>) {
        if from.link != to.link {
            output.extend_from_slice(b"\x1b]8;;");
            if to.link != 0 {
                let target = &self.links.values[usize::from(to.link) - 1];
                output.extend(target.bytes().filter(|byte| !byte.is_ascii_control()));
            }
            output.extend_from_slice(b"\x1b\\");
        }
        // Without color, attributes still tell what is selected or found.
        let has_colors = level != ColorLevel::None;
        let recolors = has_colors && (from.fg, from.bg) != (to.fg, to.bg);
        if from.attrs == to.attrs && !recolors {
            return;
        }
        output.extend_from_slice(b"\x1b[0");
        for code in to.attrs.sgr() {
            output.push(b';');
            output.extend_from_slice(code.as_bytes());
        }
        for (ink, background) in [(to.fg, false), (to.bg, true)] {
            if let Some(color) = ink.color().and_then(|color| color.at_level(level)) {
                output.push(b';');
                output.extend_from_slice(color.sgr(background).as_bytes());
            }
        }
        output.push(b'm');
    }

    /// The characters of `row`, without trailing blanks.
    #[cfg(test)]
    pub(super) fn plain(&self, row: &[Cell]) -> String {
        self.text(row).trim_end().to_owned()
    }
}

/// A half-open rectangle of cells; empty when an end is not past its start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Rect {
    pub(super) x0: i32,
    pub(super) y0: i32,
    pub(super) x1: i32,
    pub(super) y1: i32,
}

impl Rect {
    pub(super) fn sized(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x0: x,
            y0: y,
            x1: x + width,
            y1: y + height,
        }
    }

    pub(super) fn intersect(self, other: Self) -> Self {
        Self {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        }
    }

    pub(super) fn is_empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    pub(super) fn contains(self, x: i32, y: i32) -> bool {
        (self.x0..self.x1).contains(&x) && (self.y0..self.y1).contains(&y)
    }

    pub(super) fn width(self) -> i32 {
        self.x1 - self.x0
    }

    pub(super) fn height(self) -> i32 {
        self.y1 - self.y0
    }
}

/// A grid of cells. Every glyph in it is whole.
#[derive(Default)]
pub(super) struct Buffer {
    width: usize,
    cells: Vec<Cell>,
}

impl Buffer {
    pub(super) fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            cells: vec![Cell::BLANK; width * height],
        }
    }

    pub(super) fn bounds(&self) -> Rect {
        Rect::sized(0, 0, self.width as i32, self.height() as i32)
    }

    pub(super) fn height(&self) -> usize {
        self.cells.len().checked_div(self.width).unwrap_or(0)
    }

    pub(super) fn row(&self, y: usize) -> Option<&[Cell]> {
        self.cells.chunks(self.width.max(1)).nth(y)
    }

    pub(super) fn rows(&self) -> impl DoubleEndedIterator<Item = &[Cell]> {
        self.cells.chunks(self.width.max(1))
    }

    /// Colors the background of `area`, which must lie inside the grid.
    pub(super) fn fill(&mut self, area: Rect, color: Color) {
        let bg = Ink::new(Some(color));
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let index = y as usize * self.width + x as usize;
                self.cells[index].bg = bg;
            }
        }
    }

    /// Blanks `area`, which must lie inside the grid, and the glyphs it cuts.
    pub(super) fn clear(&mut self, area: Rect) {
        for y in area.y0..area.y1 {
            let row = y as usize * self.width;
            let (start, end) = (row + area.x0 as usize, row + area.x1 as usize);
            self.split(start, y);
            self.split(end, y);
            self.cells[start..end].fill(Cell::BLANK);
        }
    }

    /// Highlights the cells of `area`, which must lie inside the grid, with the
    /// values set in `brush`. An inverse highlight looks the same over text of
    /// any color.
    pub(super) fn highlight(&mut self, area: Rect, brush: Brush) {
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let cell = &mut self.cells[y as usize * self.width + x as usize];
                if brush.fg != Ink::default() || brush.attrs.contains(Attrs::INVERSE) {
                    cell.fg = brush.fg;
                }
                cell.bg = brush.bg.unwrap_or(cell.bg);
                cell.attrs = cell.attrs.without(Attrs::INVERSE | Attrs::DIM) | brush.attrs;
            }
        }
    }

    /// Writes a glyph `width` columns wide whose columns all lie inside the
    /// grid. Glyphs it covers in part lose their other half.
    pub(super) fn put(
        &mut self,
        (x, y): (i32, i32),
        width: usize,
        grapheme: &str,
        brush: Brush,
        pool: &mut Pool,
    ) {
        self.write((x, y), width, pool.glyph(grapheme), brush);
    }

    /// Shows a part of a picture in the cell at a place inside the grid.
    pub(super) fn put_tile(&mut self, at: (i32, i32), tile: Tile, brush: Brush) {
        self.write(at, 1, tile.glyph(), brush);
    }

    fn write(&mut self, (x, y): (i32, i32), width: usize, glyph: u32, brush: Brush) {
        let start = y as usize * self.width + x as usize;
        self.split(start, y);
        self.split(start + width, y);
        let covered = &mut self.cells[start..start + width];
        for (index, cell) in covered.iter_mut().enumerate() {
            *cell = Cell {
                glyph: if index == 0 { glyph } else { CONTINUATION },
                fg: brush.fg,
                bg: brush.bg.unwrap_or(cell.bg),
                attrs: brush.attrs,
                link: brush.link,
            };
        }
    }

    /// Blanks the glyph that has a column on each side of `index`.
    fn split(&mut self, index: usize, y: i32) {
        let row = y as usize * self.width..(y as usize + 1) * self.width;
        if !row.contains(&index) || !self.cells[index].is_continuation() {
            return;
        }
        let first = self.cells[row.start..index]
            .iter()
            .rposition(|cell| !cell.is_continuation())
            .map_or(row.start, |offset| row.start + offset);
        let end = self.cells[index..row.end]
            .iter()
            .position(|cell| !cell.is_continuation())
            .map_or(row.end, |offset| index + offset);
        for cell in &mut self.cells[first..end] {
            cell.glyph = u32::from(b' ');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(buffer: &mut Buffer, pool: &mut Pool, x: i32, width: usize, text: &str, style: &Style) {
        let brush = pool.brush(style);
        buffer.put((x, 0), width, text, brush, pool);
    }

    #[test]
    fn covering_half_of_a_wide_glyph_blanks_the_other_half() {
        let (mut buffer, mut pool) = (Buffer::new(6, 1), Pool::default());
        let plain = Style::new();
        put(&mut buffer, &mut pool, 0, 2, "你", &plain);
        put(&mut buffer, &mut pool, 2, 2, "好", &plain);
        put(&mut buffer, &mut pool, 1, 2, "中", &plain);
        assert_eq!(pool.plain(buffer.rows().next().unwrap()), " 中");
    }

    #[test]
    fn text_without_a_background_keeps_the_one_below() {
        let (mut buffer, mut pool) = (Buffer::new(2, 1), Pool::default());
        buffer.fill(Rect::sized(0, 0, 2, 1), Color::Blue);
        put(&mut buffer, &mut pool, 0, 1, "a", &Style::new().bold());
        let mut bytes = Vec::new();
        pool.serialize(
            buffer.rows().next().unwrap(),
            ColorLevel::TrueColor,
            &mut bytes,
        );
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            "\x1b[0;1;44ma\x1b[0;44m \x1b[0m"
        );
        let mut bytes = Vec::new();
        pool.serialize(buffer.rows().next().unwrap(), ColorLevel::None, &mut bytes);
        assert_eq!(String::from_utf8(bytes).unwrap(), "\x1b[0;1ma\x1b[0m ");
    }

    #[test]
    fn a_tile_names_its_row_and_column() {
        let (mut buffer, mut pool) = (Buffer::new(2, 1), Pool::default());
        let brush = pool.brush(&Style::new().fg(Color::Rgb(0, 1, 2)));
        let tile = |column, row, mark| Tile { column, row, mark };
        buffer.put_tile((0, 0), tile(1, 0, 0), brush);
        buffer.put_tile((1, 0), tile(296, 296, 3), brush);
        assert_eq!(
            pool.plain(buffer.rows().next().unwrap()),
            "\u{10eeee}\u{305}\u{30d}\u{10eeee}\u{1d244}\u{1d244}\u{310}"
        );
    }

    #[test]
    fn links_open_and_close_around_their_text() {
        let (mut buffer, mut pool) = (Buffer::new(2, 1), Pool::default());
        put(
            &mut buffer,
            &mut pool,
            0,
            1,
            "a",
            &Style::new().link("http://x\x07y"),
        );
        let mut bytes = Vec::new();
        pool.serialize(
            buffer.rows().next().unwrap(),
            ColorLevel::TrueColor,
            &mut bytes,
        );
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            "\x1b]8;;http://xy\x1b\\a\x1b]8;;\x1b\\ "
        );
    }
}
