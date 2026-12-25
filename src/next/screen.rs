//! The terminal as the app sees it, and the bytes that draw a frame on it.

use std::cell::{Cell as StdCell, RefCell};

use super::cell::{Buffer, Cell, Pool};
use super::state;
use super::tree::NodeId;
use crate::ColorLevel;

/// How the interface is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Below the shell prompt. Final list items join the terminal's history.
    #[default]
    Inline,
    /// On the alternate screen, with the mouse.
    Fullscreen,
}

pub(super) struct ScreenState {
    size: StdCell<(u16, u16)>,
    mode: StdCell<Mode>,
    subscribers: RefCell<Vec<NodeId>>,
    copied: RefCell<Vec<String>>,
}

impl ScreenState {
    pub(super) fn new(mode: Mode, size: (u16, u16)) -> Self {
        Self {
            size: StdCell::new(size),
            mode: StdCell::new(mode),
            subscribers: RefCell::default(),
            copied: RefCell::default(),
        }
    }

    pub(super) fn subscribe(&self, node: NodeId) {
        let mut subscribers = self.subscribers.borrow_mut();
        if !subscribers.contains(&node) {
            subscribers.push(node);
        }
    }

    pub(super) fn take_subscribers(&self) -> Vec<NodeId> {
        self.subscribers.take()
    }

    pub(super) fn size(&self) -> (u16, u16) {
        self.size.get()
    }

    pub(super) fn set_size(&self, size: (u16, u16)) -> bool {
        self.size.replace(size) != size
    }

    pub(super) fn mode(&self) -> Mode {
        self.mode.get()
    }

    pub(super) fn set_mode(&self, mode: Mode) -> bool {
        self.mode.replace(mode) != mode
    }

    pub(super) fn copy(&self, text: String) {
        self.copied.borrow_mut().push(text);
    }

    pub(super) fn take_copied(&self) -> Vec<String> {
        self.copied.take()
    }
}

/// The terminal. `Copy`, for use on the UI thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen(pub(super) u64);

impl Screen {
    /// Columns and rows.
    pub fn size(self) -> (u16, u16) {
        state::find(self.0).map_or((0, 0), |store| store.screen.size())
    }

    /// How the interface is shown now.
    pub fn mode(self) -> Mode {
        state::find(self.0).map_or(Mode::Inline, |store| store.screen.mode())
    }

    /// Shows the same interface inline or fullscreen. Items that became final
    /// in between reach the terminal's history on the way back.
    pub fn set_mode(self, mode: Mode) {
        if let Some(store) = state::find(self.0)
            && store.screen.set_mode(mode)
        {
            store.screen_changed();
        }
    }

    /// Puts text on the clipboard through the terminal (OSC 52), which also
    /// works over SSH. Some terminals ask first or ignore it.
    pub fn copy(self, text: impl Into<String>) {
        if let Some(store) = state::find(self.0) {
            store.screen.copy(text.into());
            store.mark_stale();
        }
    }
}

/// What is on the screen, and how to turn it into something else.
///
/// Rows are addressed relative to the first one drawn, because inline the
/// app does not know where on the screen that is.
#[derive(Default)]
pub(super) struct Output {
    live: Buffer,
    /// Row and column of the cursor. A column equal to the width is the
    /// terminal's pending-wrap position.
    cursor: (usize, usize),
    /// The last row that exists; going further takes line feeds.
    reached: usize,
    /// Where the cursor goes when the app ends.
    rest: (usize, usize),
    declared: Option<(usize, usize)>,
    hidden: bool,
    /// The frame is as tall as the screen.
    full: bool,
    /// Rows a shrinking screen pushed into history, and their width. Growing
    /// may bring them back.
    spilled: usize,
    spilled_width: usize,
}

impl Output {
    /// Writes `history` above the frame for good, then changes the frame into
    /// `live`. `rows` is the height of the screen; `live` is not taller.
    pub(super) fn render(
        &mut self,
        history: &[Buffer],
        live: Buffer,
        cursor: Option<(usize, usize)>,
        rows: usize,
        (pool, level): (&Pool, ColorLevel),
        bytes: &mut Vec<u8>,
    ) {
        let height = live.height();
        let full = height == rows;
        if history.is_empty()
            && self.live.height() == height
            && self.declared == cursor
            && self.full == full
            && self.live.rows().map(content).eq(live.rows().map(content))
        {
            return;
        }
        self.hide(bytes);
        if !history.is_empty() {
            self.spilled = 0;
            self.move_to((0, 0), bytes);
            erase_down(bytes);
            for row in history.iter().flat_map(Buffer::rows) {
                pool.serialize(content(row), level, bytes);
                bytes.extend_from_slice(b"\r\n");
            }
            self.forget();
        }
        let before = std::mem::take(&mut self.live);
        for (y, row) in live.rows().map(content).enumerate() {
            let old = before.row(y).map_or(&[][..], content);
            let end = old.len().max(row.len());
            let Some(mut start) = (0..end).find(|&x| old.get(x) != row.get(x)) else {
                continue;
            };
            let mut end = 1
                + (start..end)
                    .rfind(|&x| old.get(x) != row.get(x))
                    .expect("found from the other side");
            // A glyph is replaced whole, on either side.
            let split = |x| {
                let inside =
                    |row: &[Cell]| row.get(x).is_some_and(|cell: &Cell| cell.is_continuation());
                inside(old) || inside(row)
            };
            while split(start) {
                start -= 1;
            }
            while split(end) {
                end += 1;
            }
            self.move_to((start, y), bytes);
            let written = end.min(row.len());
            if start < written {
                pool.serialize(&row[start..written], level, bytes);
                self.cursor.0 = written;
            }
            if row.len() < old.len() {
                // Erasing in the pending-wrap position would take the last
                // cell along; a shortened row ends before it.
                self.move_to((row.len(), y), bytes);
                bytes.extend_from_slice(b"\x1b[K");
            }
        }
        for y in height..before.height() {
            self.move_to((0, y), bytes);
            bytes.extend_from_slice(b"\x1b[K");
        }
        // Rest below the frame, or on its last row when there is no more room.
        self.rest = (0, if full { height - 1 } else { height });
        self.move_to(self.rest, bytes);
        self.reached = self.rest.1;
        if let Some(position) = cursor {
            self.move_to(position, bytes);
            bytes.extend_from_slice(b"\x1b[?25h");
            self.hidden = false;
        }
        self.live = live;
        self.declared = cursor;
        self.full = full;
    }

    /// Takes the frame off the screen; the next one starts in its place.
    pub(super) fn clear(&mut self, bytes: &mut Vec<u8>) {
        self.spilled = 0;
        if self.live.height() == 0 {
            return;
        }
        self.hide(bytes);
        self.move_to((0, 0), bytes);
        erase_down(bytes);
        self.forget();
    }

    /// Accounts for what the terminal did to an inline frame when its size
    /// changed. Terminals rewrap rows that no longer fit, and push rows into
    /// history or pull them back out.
    pub(super) fn resize(
        &mut self,
        previous: (usize, usize),
        (columns, rows): (usize, usize),
        bytes: &mut Vec<u8>,
    ) {
        if columns < self.spilled_width {
            self.spilled = 0;
        }
        if self.live.height() == 0 {
            return;
        }
        let narrower = columns < previous.0;
        let shorter = rows < previous.1;
        let growth = rows.saturating_sub(previous.1);
        let (mut up, mut rewrapped) = (self.cursor.1, false);
        if narrower {
            up = 0;
            for (y, row) in self
                .live
                .rows()
                .map(content)
                .take(self.cursor.1 + 1)
                .enumerate()
            {
                let on_cursor = y == self.cursor.1;
                let (height, cursor) = rewrap(row, columns, self.cursor.0);
                up += if on_cursor { cursor } else { height };
                rewrapped |= height > 1;
            }
        }
        let pulled = if growth > 0 { self.spilled } else { 0 };
        if rewrapped {
            // Rewrapped rows may now sit above the ones pushed out before.
            self.spilled = 0;
        } else if shorter {
            let spilled = (up + 1).saturating_sub(rows);
            if spilled > 0 {
                let pushed = self.live.rows().take(spilled).map(|row| content(row).len());
                let width = pushed.max().unwrap_or(0);
                self.spilled_width = if self.spilled == 0 {
                    width
                } else {
                    self.spilled_width.max(width)
                };
                self.spilled += spilled;
            }
        }
        if narrower || pulled > 0 {
            self.hide(bytes);
            if up + pulled > 0 {
                bytes.extend_from_slice(format!("\x1b[{}A", up + pulled).as_bytes());
            }
            erase_down(bytes);
            self.forget();
            self.spilled = self.spilled.saturating_sub(growth);
        } else if shorter && self.declared.is_some() {
            self.hide(bytes);
            self.move_to((0, 0), bytes);
            erase_down(bytes);
            self.forget();
        } else if shorter && self.live.height() >= rows {
            bytes.extend_from_slice(b"\x1b[1;1H");
            erase_down(bytes);
            self.forget();
        }
    }

    /// Leaves the cursor below the frame.
    pub(super) fn park(&self, bytes: &mut Vec<u8>) {
        if self.live.height() > 0 {
            let mut position = Self {
                cursor: self.cursor,
                reached: self.reached,
                ..Self::default()
            };
            position.move_to(self.rest, bytes);
            if self.full {
                bytes.extend_from_slice(b"\r\n");
            }
        }
        if self.hidden {
            bytes.extend_from_slice(b"\x1b[?25h");
        }
    }

    pub(super) fn height(&self) -> usize {
        self.live.height()
    }

    /// The rows on the screen, as text.
    pub(super) fn text(&self, pool: &Pool) -> Vec<String> {
        self.live
            .rows()
            .map(|row| {
                let mut bytes = Vec::new();
                pool.serialize(content(row), ColorLevel::None, &mut bytes);
                String::from_utf8_lossy(&bytes).into_owned()
            })
            .collect()
    }

    fn hide(&mut self, bytes: &mut Vec<u8>) {
        if !self.hidden {
            bytes.extend_from_slice(b"\x1b[?25l");
            self.hidden = true;
        }
    }

    /// Something else took the frame off the screen and left the cursor where
    /// the next one starts.
    pub(super) fn forget(&mut self) {
        *self = Self {
            hidden: self.hidden,
            spilled: self.spilled,
            spilled_width: self.spilled_width,
            ..Self::default()
        };
    }

    fn move_to(&mut self, (x, y): (usize, usize), bytes: &mut Vec<u8>) {
        let reachable = y.min(self.reached);
        if self.cursor.1 > reachable {
            bytes.extend_from_slice(format!("\x1b[{}A", self.cursor.1 - reachable).as_bytes());
        } else if self.cursor.1 < reachable {
            bytes.extend_from_slice(format!("\x1b[{}B", reachable - self.cursor.1).as_bytes());
        }
        if self.cursor.1 != reachable {
            // Leaves the pending-wrap position too.
            bytes.push(b'\r');
            self.cursor = (0, reachable);
        }
        // At the bottom of the screen only a line feed makes a new row.
        while self.cursor.1 < y {
            bytes.extend_from_slice(b"\r\n");
            self.cursor = (0, self.cursor.1 + 1);
            self.reached = self.cursor.1;
        }
        if self.cursor.0 != x {
            if x == 0 {
                bytes.push(b'\r');
            } else {
                bytes.extend_from_slice(format!("\x1b[{}G", x + 1).as_bytes());
            }
            self.cursor.0 = x;
        }
    }
}

/// `row` without the blanks at its end.
fn content(row: &[Cell]) -> &[Cell] {
    let end = row.iter().rposition(|&cell| cell != Cell::BLANK);
    &row[..end.map_or(0, |last| last + 1)]
}

/// How many rows a row takes after rewrapping, and on which of them the
/// cursor is.
fn rewrap(row: &[Cell], columns: usize, cursor: usize) -> (usize, usize) {
    let (mut y, mut x, mut cell) = (0, 0, 0);
    let mut cursor_row = None;
    while cell < row.len() {
        let rest = &row[cell + 1..];
        let width = 1 + rest
            .iter()
            .take_while(|cell| cell.is_continuation())
            .count();
        if x > 0 && x + width > columns {
            y += 1;
            x = 0;
        }
        if (cell..cell + width).contains(&cursor) {
            cursor_row = Some(y);
        }
        x += width;
        cell += width;
    }
    (y + 1, cursor_row.unwrap_or(y))
}

/// Erases from the cursor's row down. tmux saves the screen to its history
/// when it is erased from the top left corner, so this starts one cell in.
fn erase_down(bytes: &mut Vec<u8>) {
    bytes.extend_from_slice(b"\x1b[2K\x1b[C\x1b[J\r");
}
