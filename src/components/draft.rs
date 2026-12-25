//! Text being edited.

use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation as _};

use crate::text::Lines;
use crate::{KeyPress, Wrap};

/// The text in an [`super::Input`], with its cursor. Keep it in
/// [`crate::Scope::use_state`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Draft {
    text: String,
    /// Between two characters as people see them.
    cursor: usize,
    /// What was cut last, by one key or by several in a row.
    cut: String,
    /// The last key cut something, so what the next one cuts goes with it.
    cutting: bool,
    /// The column the cursor aims for while it moves up and down.
    column: Option<usize>,
}

impl From<&str> for Draft {
    fn from(text: &str) -> Self {
        let mut draft = Self::default();
        draft.set_text(text);
        draft
    }
}

impl From<String> for Draft {
    fn from(text: String) -> Self {
        text.as_str().into()
    }
}

/// `offset`, or the next place after it where a cursor can stand.
fn ceil(text: &str, offset: usize) -> usize {
    match GraphemeCursor::new(offset, text.len(), true).is_boundary(text, 0) {
        Ok(false) => after(text, offset),
        _ => offset,
    }
}

fn after(text: &str, offset: usize) -> usize {
    let next = GraphemeCursor::new(offset, text.len(), true).next_boundary(text, 0);
    next.ok().flatten().unwrap_or(text.len())
}

fn before(text: &str, offset: usize) -> usize {
    let previous = GraphemeCursor::new(offset, text.len(), true).prev_boundary(text, 0);
    previous.ok().flatten().unwrap_or(0)
}

/// Skips spaces, then goes over one word or one run of symbols. `far` tells
/// the far end of a piece.
fn run_end<'a>(
    pieces: impl Iterator<Item = (usize, &'a str)>,
    far: impl Fn((usize, &'a str)) -> usize,
) -> Option<usize> {
    let is_space = |piece: &str| piece.chars().all(char::is_whitespace);
    let is_word = |piece: &str| piece.chars().any(|c| c.is_alphanumeric() || c == '_');
    let mut pieces = pieces.skip_while(|&(_, piece)| is_space(piece));
    let first = pieces.next()?;
    if is_word(first.1) {
        return Some(far(first));
    }
    let symbols = pieces.take_while(|&(_, piece)| !is_space(piece) && !is_word(piece));
    Some(far(symbols.last().unwrap_or(first)))
}

impl Draft {
    /// The text as it stands.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether there is no text.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Where the cursor is, in bytes.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Moves the cursor to the byte `offset`, or the next place after it where
    /// it can stand.
    pub fn move_to(&mut self, offset: usize) {
        let mut offset = offset.min(self.text.len());
        while !self.text.is_char_boundary(offset) {
            offset += 1;
        }
        self.cursor = ceil(&self.text, offset);
        self.column = None;
        self.cutting = false;
    }

    /// Replaces the text and puts the cursor after it.
    pub fn set_text(&mut self, text: &str) {
        self.text.clear();
        self.cursor = 0;
        self.insert(text);
    }

    /// Empties the draft and returns what was in it.
    pub fn take(&mut self) -> String {
        self.move_to(0);
        std::mem::take(&mut self.text)
    }

    /// Adds text at the cursor.
    pub fn insert(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        self.text.insert_str(self.cursor, &text);
        self.move_to(self.cursor + text.len());
    }

    /// Edits the text as an [`super::Input`] of several rows does when it
    /// gets `key`, for keys that go elsewhere while a draft is on the screen.
    /// Returns whether the key was of any use.
    pub fn key(&mut self, key: &KeyPress) -> bool {
        self.edit(key, Some(usize::MAX))
    }

    /// `columns` is the width the text breaks at when it may have several
    /// lines, and `None` when it has only one.
    pub(super) fn edit(&mut self, key: &KeyPress, columns: Option<usize>) -> bool {
        let cursor = self.cursor;
        let is = |patterns: &[&str]| patterns.iter().any(|pattern| key.is(pattern));
        if let Some(text) = key.text() {
            self.insert(text);
        } else if columns.is_some() && is(&["shift+enter", "alt+enter", "ctrl+j"]) {
            self.insert("\n");
        } else if columns.is_some() && key.is("enter") && self.text[..cursor].ends_with('\\') {
            self.delete(cursor - 1);
            self.insert("\n");
        } else if is(&["left", "ctrl+b"]) {
            self.move_to(before(&self.text, cursor));
            return self.cursor != cursor;
        } else if is(&["right", "ctrl+f"]) {
            self.move_to(after(&self.text, cursor));
            return self.cursor != cursor;
        } else if is(&["up", "ctrl+p"]) {
            return columns.is_some_and(|columns| self.climb(columns, false));
        } else if is(&["down", "ctrl+n"]) {
            return columns.is_some_and(|columns| self.climb(columns, true));
        } else if key.is("ctrl+home") {
            self.move_to(0);
            return self.cursor != cursor;
        } else if key.is("ctrl+end") {
            self.move_to(self.text.len());
            return self.cursor != cursor;
        } else if is(&["ctrl+left", "alt+left", "alt+b"]) {
            self.move_to(self.word_start());
        } else if is(&["ctrl+right", "alt+right", "alt+f"]) {
            self.move_to(self.word_end());
        } else if is(&["home", "ctrl+a"]) {
            self.move_to(self.line_start());
        } else if is(&["end", "ctrl+e"]) {
            self.move_to(self.line_end());
        } else if is(&["backspace", "shift+backspace"]) {
            return !self.delete(before(&self.text, cursor)).is_empty();
        } else if is(&["delete", "ctrl+d"]) {
            return !self.delete(after(&self.text, cursor)).is_empty();
        } else if is(&["ctrl+w", "ctrl+backspace", "alt+backspace"]) {
            self.cut(self.word_start());
        } else if is(&["alt+d", "ctrl+delete", "alt+delete"]) {
            self.cut(self.word_end());
        } else if key.is("ctrl+u") {
            self.cut(self.line_start());
        } else if key.is("ctrl+k") {
            let end = self.line_end();
            // At the end of a line, what is left of it is the break.
            self.cut(if end == cursor {
                after(&self.text, end)
            } else {
                end
            });
        } else if key.is("ctrl+y") {
            self.insert(&self.cut.clone());
        } else {
            return false;
        }
        true
    }

    /// Removes what is between the cursor and `other`.
    fn delete(&mut self, other: usize) -> String {
        let start = self.cursor.min(other);
        let removed = self.text.drain(start..self.cursor.max(other)).collect();
        self.move_to(start);
        removed
    }

    /// Removes what is between the cursor and `other`, to be put back later.
    fn cut(&mut self, other: usize) {
        let goes_on = self.cutting;
        let is_before = other < self.cursor;
        let removed = self.delete(other);
        self.cutting = goes_on || !removed.is_empty();
        if removed.is_empty() {
            return;
        }
        if !goes_on {
            self.cut = removed;
        } else if is_before {
            self.cut.insert_str(0, &removed);
        } else {
            self.cut.push_str(&removed);
        }
    }

    /// Where the word or the run of symbols before the cursor begins. It is on
    /// the same line, unless the cursor is at the beginning of one.
    fn word_start(&self) -> usize {
        let line = self.line_start();
        if line == self.cursor {
            return before(&self.text, line);
        }
        let pieces = self.text[line..self.cursor].split_word_bound_indices();
        let pieces = pieces.rev().map(|(at, piece)| (line + at, piece));
        let start = run_end(pieces, |(at, _)| at);
        start.unwrap_or(line)
    }

    /// Where the word or the run of symbols after the cursor ends.
    fn word_end(&self) -> usize {
        let line = self.line_end();
        if line == self.cursor {
            return after(&self.text, line);
        }
        let pieces = self.text[self.cursor..line].split_word_bound_indices();
        let pieces = pieces.map(|(at, piece)| (self.cursor + at, piece));
        let end = run_end(pieces, |(at, piece)| at + piece.len());
        end.unwrap_or(line)
    }

    fn line_start(&self) -> usize {
        self.text[..self.cursor].rfind('\n').map_or(0, |at| at + 1)
    }

    fn line_end(&self) -> usize {
        let end = self.text[self.cursor..].find('\n');
        end.map_or(self.text.len(), |at| self.cursor + at)
    }

    /// Moves to the row above or below, if there is one.
    fn climb(&mut self, columns: usize, down: bool) -> bool {
        let lines = Lines::new(&self.text, columns, Wrap::Word);
        let row = lines.row_of(self.cursor);
        let target = if down {
            Some(row + 1).filter(|&row| row < lines.rows.len())
        } else {
            row.checked_sub(1)
        };
        if let Some(target) = target {
            self.go_to(&lines, target);
        }
        target.is_some()
    }

    /// Moves to a row, as far as there is one.
    pub(super) fn move_to_row(&mut self, row: usize, columns: usize) {
        let lines = Lines::new(&self.text, columns, Wrap::Word);
        self.go_to(&lines, row.min(lines.rows.len().saturating_sub(1)));
    }

    fn go_to(&mut self, lines: &Lines, row: usize) {
        let from = lines.row_of(self.cursor);
        let column = self.column;
        let column = column.unwrap_or_else(|| lines.column_on(&self.text, from, self.cursor));
        self.move_to(lines.cursor_at(&self.text, row, column));
        self.column = Some(column);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Code;

    /// Presses a key in a text whose cursor is at the `|`, five columns wide.
    fn press(keys: &str, shown: &str) -> String {
        let mut draft = Draft::from(shown.replacen('|', "", 1));
        draft.move_to(shown.find('|').expect("a cursor"));
        for name in keys.split(' ') {
            draft.edit(&key(name), Some(5));
        }
        show(&draft)
    }

    fn show(draft: &Draft) -> String {
        let (before, after) = draft.text().split_at(draft.cursor());
        format!("{before}|{after}")
    }

    fn key(name: &str) -> KeyPress {
        let (modifiers, name) = name.rsplit_once('+').unwrap_or(("", name));
        KeyPress {
            code: match name {
                "enter" => Code::Enter,
                "left" => Code::Left,
                "right" => Code::Right,
                "up" => Code::Up,
                "down" => Code::Down,
                "home" => Code::Home,
                "end" => Code::End,
                "backspace" => Code::Backspace,
                "delete" => Code::Delete,
                text => Code::Text(text.into()),
            },
            ctrl: modifiers.contains("ctrl"),
            alt: modifiers.contains("alt"),
            shift: modifiers.contains("shift"),
        }
    }

    #[test]
    fn the_cursor_keeps_to_characters_as_people_see_them() {
        assert_eq!(press("left", "a中👩‍💻|z"), "a中|👩‍💻z");
        assert_eq!(press("right", "a中|👩‍💻z"), "a中👩‍💻|z");
        assert_eq!(press("backspace", "a中👩‍💻|z"), "a中|z");
        assert_eq!(press("delete", "a|中👩‍💻z"), "a|👩‍💻z");
        // An accent joins the letter before it.
        assert_eq!(press("\u{301}", "e|z"), "e\u{301}|z");
        let mut draft = Draft::from("中文");
        draft.move_to(1);
        assert_eq!(show(&draft), "中|文");
        draft.move_to(100);
        assert_eq!(show(&draft), "中文|");
    }

    #[test]
    fn words_and_lines_have_ends() {
        assert_eq!(press("alt+b", "one, two!|"), "one, two|!");
        assert_eq!(press("alt+b alt+b", "one, two!|"), "one, |two!");
        assert_eq!(press("alt+f", "one|, two!"), "one,| two!");
        assert_eq!(press("alt+f", "one| two!"), "one two|!");
        assert_eq!(press("alt+b", "one\n|two"), "one|\ntwo");
        assert_eq!(press("alt+f", "one|\ntwo"), "one\n|two");
        assert_eq!(press("ctrl+left", "中文|"), "中|文");
        assert_eq!(press("home", "one\ntwo|\nthree"), "one\n|two\nthree");
        assert_eq!(press("end", "one\n|two\nthree"), "one\ntwo|\nthree");
    }

    #[test]
    fn a_word_is_cut_without_what_is_beside_it() {
        assert_eq!(press("ctrl+w", "ok 👍|"), "ok |");
        assert_eq!(press("ctrl+w", "test -- --|"), "test -- |");
        assert_eq!(press("ctrl+w", "one\n  |two"), "one\n|two");
        assert_eq!(press("ctrl+w", "one\n|two"), "one|two");
        assert_eq!(press("ctrl+w", "a::snake_case  |"), "a::|");
        assert_eq!(press("alt+d", "|-- all"), "| all");
        assert_eq!(press("ctrl+w alt+d", "|"), "|");
    }

    #[test]
    fn cuts_in_a_row_are_put_back_as_one() {
        assert_eq!(press("ctrl+w ctrl+w ctrl+y", "a b c|"), "a b c|");
        assert_eq!(press("ctrl+w alt+d ctrl+y", "a b| c d"), "a b c| d");
        assert_eq!(press("ctrl+w left ctrl+w ctrl+y", "a b c|"), "a b| ");
        assert_eq!(press("ctrl+w ctrl+y ctrl+w ctrl+y", "a b|"), "a b|");
    }

    #[test]
    fn what_was_cut_can_be_put_back() {
        assert_eq!(press("ctrl+w", "one, two|!"), "one, |!");
        assert_eq!(press("ctrl+w ctrl+e ctrl+y", "one, two|!"), "one, !two|");
        assert_eq!(press("alt+d", "|one two"), "| two");
        assert_eq!(press("ctrl+u", "a\nbc|d"), "a\n|d");
        assert_eq!(press("ctrl+k", "a|bc\nd"), "a|\nd");
        assert_eq!(press("ctrl+k ctrl+k", "a|bc\nd"), "a|d");
        // Nothing to cut leaves the last cut as it is.
        assert_eq!(press("ctrl+k ctrl+k ctrl+y", "|ab"), "ab|");
        assert_eq!(press("ctrl+u backspace ctrl+y", "ab|"), "ab|");
    }

    #[test]
    fn up_and_down_go_by_rows_and_remember_the_column() {
        assert_eq!(press("up", "one two th|ree"), "one tw|o three");
        assert_eq!(press("up", "abcde\nx\nabc|de"), "abcde\nx|\nabcde");
        assert_eq!(press("up up", "abcde\nx\nabc|de"), "abc|de\nx\nabcde");
        assert_eq!(press("down down", "abc|de\nx\nabcde"), "abcde\nx\nabc|de");
        // The end of a full row is the start of the next one, so the cursor
        // stops before the last character.
        assert_eq!(press("up", "abcdeabcde|"), "abcd|eabcde");
        let mut draft = Draft::from("one\ntwo");
        assert!(!draft.clone().key(&key("down")));
        assert!(draft.key(&key("up")));
        assert!(!draft.key(&key("up")));
        // One line has no rows to go to.
        assert!(!Draft::from("one two").edit(&key("up"), None));
    }

    #[test]
    fn lines_are_broken_only_where_there_may_be_several() {
        for name in ["shift+enter", "alt+enter", "ctrl+j"] {
            assert_eq!(press(name, "a|b"), "a\n|b");
            assert!(!Draft::from("a").edit(&key(name), None));
        }
        assert_eq!(press("enter", "a\\|b"), "a\n|b");
        assert!(!Draft::from("a\\").edit(&key("enter"), None));
        assert!(!Draft::from("a").key(&key("enter")));
    }

    #[test]
    fn keys_without_effect_are_left_to_others() {
        for name in [
            "backspace",
            "delete",
            "left",
            "right",
            "ctrl+b",
            "ctrl+c",
            "ctrl+d",
            "ctrl+end",
            "ctrl+f",
            "ctrl+home",
            "ctrl+n",
            "ctrl+p",
            "alt+x",
        ] {
            assert!(!Draft::default().key(&key(name)), "{name}");
        }
    }

    #[test]
    fn the_keys_of_a_shell_do_the_same_as_the_arrows() {
        assert_eq!(press("ctrl+b ctrl+b ctrl+f", "abc|"), "ab|c");
        assert_eq!(press("ctrl+p", "one\ntw|o"), "on|e\ntwo");
        assert_eq!(press("ctrl+n", "on|e\ntwo"), "one\ntw|o");
        assert_eq!(press("ctrl+d", "a|bc"), "a|c");
        assert_eq!(press("ctrl+home", "one\ntw|o"), "|one\ntwo");
        assert_eq!(press("ctrl+end", "on|e\ntwo"), "one\ntwo|");
    }

    #[test]
    fn line_breaks_come_in_one_kind() {
        assert_eq!(show(&Draft::from("a\r\nb\rc")), "a\nb\nc|");
        let mut draft = Draft::from("text");
        assert_eq!(draft.take(), "text");
        assert!(draft.is_empty());
    }
}
