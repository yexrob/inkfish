//! Text being edited.

use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation as _};

use crate::next::text::Lines;
use crate::next::{KeyPress, Wrap};

/// The text in an [`super::Input`], with its cursor. Keep it in
/// [`crate::next::Scope::use_state`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Draft {
    text: String,
    /// Between two characters as people see them.
    cursor: usize,
    /// What a key cut last.
    cut: String,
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

    /// Edits the text as `key` says. `columns` is the width it breaks at when
    /// it may have several lines. Returns whether the key was of any use.
    pub(super) fn key(&mut self, key: &KeyPress, columns: Option<usize>) -> bool {
        let cursor = self.cursor;
        let is = |patterns: &[&str]| patterns.iter().any(|pattern| key.is(pattern));
        if let Some(text) = key.text() {
            self.insert(text);
        } else if columns.is_some() && is(&["shift+enter", "alt+enter", "ctrl+j"]) {
            self.insert("\n");
        } else if columns.is_some() && key.is("enter") && self.text[..cursor].ends_with('\\') {
            self.delete(cursor - 1);
            self.insert("\n");
        } else if key.is("left") {
            self.move_to(before(&self.text, cursor));
            return self.cursor != cursor;
        } else if key.is("right") {
            self.move_to(after(&self.text, cursor));
            return self.cursor != cursor;
        } else if is(&["up", "down"]) {
            return columns.is_some_and(|columns| self.climb(columns, key.is("down")));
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
        } else if key.is("delete") {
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

    fn cut(&mut self, other: usize) {
        let removed = self.delete(other);
        if !removed.is_empty() {
            self.cut = removed;
        }
    }

    fn word_start(&self) -> usize {
        let mut words = self.text[..self.cursor].unicode_word_indices();
        words.next_back().map_or(0, |(at, _)| at)
    }

    fn word_end(&self) -> usize {
        let mut words = self.text[self.cursor..].unicode_word_indices();
        words
            .next()
            .map_or(self.text.len(), |(at, word)| self.cursor + at + word.len())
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
        let Some(target) = target else {
            return false;
        };
        let column = self.column;
        let column = column.unwrap_or_else(|| lines.column_on(&self.text, row, self.cursor));
        self.move_to(lines.cursor_at(&self.text, target, column));
        self.column = Some(column);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::next::Code;

    /// Presses a key in a text whose cursor is at the `|`, five columns wide.
    fn press(keys: &str, shown: &str) -> String {
        let mut draft = Draft::from(shown.replacen('|', "", 1));
        draft.move_to(shown.find('|').expect("a cursor"));
        for name in keys.split(' ') {
            draft.key(&key(name), Some(5));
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
        assert_eq!(press("alt+b", "one, two!|"), "one, |two!");
        assert_eq!(press("alt+f", "one|, two!"), "one, two|!");
        assert_eq!(press("ctrl+left", "中文|"), "中|文");
        assert_eq!(press("home", "one\ntwo|\nthree"), "one\n|two\nthree");
        assert_eq!(press("end", "one\n|two\nthree"), "one\ntwo|\nthree");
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
        assert!(!draft.clone().key(&key("down"), Some(5)));
        assert!(draft.key(&key("up"), Some(5)));
        assert!(!draft.key(&key("up"), Some(5)));
        // One line has no rows to go to.
        assert!(!Draft::from("one two").key(&key("up"), None));
    }

    #[test]
    fn lines_are_broken_only_where_there_may_be_several() {
        for name in ["shift+enter", "alt+enter", "ctrl+j"] {
            assert_eq!(press(name, "a|b"), "a\n|b");
            assert!(!Draft::from("a").key(&key(name), None));
        }
        assert_eq!(press("enter", "a\\|b"), "a\n|b");
        assert!(!Draft::from("a\\").key(&key("enter"), None));
        assert!(!Draft::from("a").key(&key("enter"), Some(5)));
    }

    #[test]
    fn keys_without_effect_are_left_to_others() {
        for name in ["backspace", "delete", "left", "right", "ctrl+c", "alt+x"] {
            assert!(!Draft::default().key(&key(name), Some(5)), "{name}");
        }
    }

    #[test]
    fn line_breaks_come_in_one_kind() {
        assert_eq!(show(&Draft::from("a\r\nb\rc")), "a\nb\nc|");
        let mut draft = Draft::from("text");
        assert_eq!(draft.take(), "text");
        assert!(draft.is_empty());
    }
}
