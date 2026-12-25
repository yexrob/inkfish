use ink_rs::next::{KeyPress, Text};
use unicode_segmentation::UnicodeSegmentation;

/// A line of text being edited.
#[derive(Clone, Default)]
pub struct Field {
    pub text: String,
    /// Byte offset of the cursor.
    cursor: usize,
}

impl Field {
    /// Edits the text. Returns whether the key means anything here.
    pub fn key(&mut self, key: &KeyPress) -> bool {
        let before = self.text[..self.cursor].graphemes(true).next_back();
        let after = self.text[self.cursor..].graphemes(true).next();
        let (before, after) = (before.map_or(0, str::len), after.map_or(0, str::len));
        if let Some(text) = key.text() {
            self.text.insert_str(self.cursor, text);
            self.cursor += text.len();
        } else if key.is("alt+enter") {
            self.text.insert(self.cursor, '\n');
            self.cursor += 1;
        } else if key.is("backspace") {
            self.cursor -= before;
            self.text.drain(self.cursor..self.cursor + before);
        } else if key.is("delete") {
            self.text.drain(self.cursor..self.cursor + after);
        } else if key.is("left") {
            self.cursor -= before;
        } else if key.is("right") {
            self.cursor += after;
        } else if key.is("home") || key.is("ctrl+a") {
            self.cursor = 0;
        } else if key.is("end") || key.is("ctrl+e") {
            self.cursor = self.text.len();
        } else if key.is("ctrl+u") {
            self.text.drain(..self.cursor);
            self.cursor = 0;
        } else {
            return false;
        }
        true
    }

    pub fn show(&self, placeholder: &str) -> Text {
        if self.text.is_empty() {
            Text::new(placeholder).dim().cursor(Some(0))
        } else {
            Text::new(self.text.as_str()).cursor(Some(self.cursor))
        }
    }
}
