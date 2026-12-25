//! Key presses as components see them.

use unicode_segmentation::UnicodeSegmentation as _;

use crate::input::keypress::ParsedKey;

/// Whether an event stops here or goes on to the enclosing view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handled {
    /// The event is used up.
    Yes,
    /// The enclosing view gets it next.
    No,
}

/// Which key was pressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Code {
    /// Typed characters. Fast typing can arrive as several at once.
    Text(String),
    /// Return, on the main block or the keypad.
    Enter,
    /// Escape.
    Esc,
    /// Tab.
    Tab,
    /// Delete backwards.
    Backspace,
    /// Delete forwards.
    Delete,
    /// Insert.
    Insert,
    /// Arrow up.
    Up,
    /// Arrow down.
    Down,
    /// Arrow left.
    Left,
    /// Arrow right.
    Right,
    /// Home.
    Home,
    /// End.
    End,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// A function key, from one.
    F(u8),
}

/// A key with its modifiers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyPress {
    /// The key itself.
    pub code: Code,
    /// Control was held.
    pub ctrl: bool,
    /// Alt or Option was held.
    pub alt: bool,
    /// Shift was held. Not reported for characters that shift turns into
    /// others, such as `!`.
    pub shift: bool,
}

fn is_modifier(name: &str) -> bool {
    matches!(name, "" | "ctrl" | "alt" | "shift")
}

fn is_key(name: &str) -> bool {
    const NAMES: [&str; 15] = [
        "enter",
        "esc",
        "tab",
        "space",
        "backspace",
        "delete",
        "insert",
        "up",
        "down",
        "left",
        "right",
        "home",
        "end",
        "pageup",
        "pagedown",
    ];
    let function = name.strip_prefix('f').map(str::parse::<u8>);
    NAMES.contains(&name) || matches!(function, Some(Ok(_))) || name.graphemes(true).count() == 1
}

impl KeyPress {
    /// Whether this is the key `pattern` names: modifiers and a key joined by
    /// `+`, such as `ctrl+f`, `shift+tab`, `pageup` or `/`.
    ///
    /// Debug builds panic on a pattern that names no key.
    pub fn is(&self, pattern: &str) -> bool {
        let (modifiers, name) = match pattern.rfind('+') {
            Some(at) if at + 1 < pattern.len() => (&pattern[..at], &pattern[at + 1..]),
            // The plus key itself, alone or with modifiers.
            Some(at) => (pattern[..at].trim_end_matches('+'), "+"),
            None => ("", pattern),
        };
        debug_assert!(
            is_key(name) && modifiers.split('+').all(is_modifier),
            "no key is called {pattern:?}"
        );
        let has = |modifier: &str| modifiers.split('+').any(|part| part == modifier);
        let named = match &self.code {
            Code::Text(text) => {
                return self.ctrl == has("ctrl")
                    && self.alt == has("alt")
                    && (text == name || (text == " " && name == "space"));
            }
            Code::Enter => name == "enter",
            Code::Esc => name == "esc",
            Code::Tab => name == "tab",
            Code::Backspace => name == "backspace",
            Code::Delete => name == "delete",
            Code::Insert => name == "insert",
            Code::Up => name == "up",
            Code::Down => name == "down",
            Code::Left => name == "left",
            Code::Right => name == "right",
            Code::Home => name == "home",
            Code::End => name == "end",
            Code::PageUp => name == "pageup",
            Code::PageDown => name == "pagedown",
            Code::F(number) => name.strip_prefix('f') == Some(number.to_string().as_str()),
        };
        named && self.ctrl == has("ctrl") && self.alt == has("alt") && self.shift == has("shift")
    }

    /// The typed characters, when no modifier turns them into a command.
    pub fn text(&self) -> Option<&str> {
        match &self.code {
            Code::Text(text) if !self.ctrl && !self.alt => Some(text),
            _ => None,
        }
    }

    /// `None` for sequences no key is known for.
    pub(super) fn from_parsed(key: ParsedKey) -> Option<Self> {
        let mut ctrl = key.ctrl;
        let code = match key.name.as_str() {
            "return" => Code::Enter,
            // A line feed is what Ctrl+J sends.
            "enter" => {
                ctrl = true;
                Code::Text("j".into())
            }
            "escape" => Code::Esc,
            "tab" => Code::Tab,
            "backspace" => Code::Backspace,
            "delete" => Code::Delete,
            "insert" => Code::Insert,
            "up" => Code::Up,
            "down" => Code::Down,
            "left" => Code::Left,
            "right" => Code::Right,
            "home" => Code::Home,
            "end" => Code::End,
            "pageup" => Code::PageUp,
            "pagedown" => Code::PageDown,
            "space" => Code::Text(" ".into()),
            name => match name.strip_prefix('f').and_then(|n| n.parse().ok()) {
                Some(number) => Code::F(number),
                None if key.ctrl => Code::Text(name.into()),
                None => {
                    let text = key.sequence.strip_prefix('\x1b').unwrap_or(&key.sequence);
                    let known = !text.is_empty() && !text.contains(char::is_control);
                    let sequence = key.sequence.len() > text.len() && !key.meta;
                    if !known || sequence {
                        return None;
                    }
                    Code::Text(text.into())
                }
            },
        };
        Some(Self {
            code,
            ctrl,
            alt: key.meta,
            shift: key.shift,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::keypress::parse_keypress;

    fn key(bytes: &str) -> KeyPress {
        KeyPress::from_parsed(parse_keypress(bytes)).unwrap()
    }

    #[test]
    fn patterns_name_keys_and_modifiers() {
        assert!(key("\x06").is("ctrl+f"));
        assert!(key("\r").is("enter"));
        assert!(key("\n").is("ctrl+j"));
        assert!(key("\x1b[Z").is("shift+tab"));
        assert!(!key("\x1b[Z").is("tab"));
        assert!(key("\x1b[5~").is("pageup"));
        assert!(key("\x1bb").is("alt+b"));
        assert!(key("+").is("+"));
        assert!(key(" ").is("space"));
        assert!(key("\x1b[15~").is("f5"));
        assert_eq!(key("你好").text(), Some("你好"));
        assert_eq!(key("A").text(), Some("A"));
        assert_eq!(key("\x06").text(), None);
        for pattern in ["ctrl+f12", "shift++", "é", "alt+space"] {
            assert!(!key("x").is(pattern));
        }
    }

    #[test]
    #[should_panic = "no key is called \"ctrl+entr\""]
    #[cfg(debug_assertions)]
    fn a_misspelled_pattern_is_found_out() {
        key("x").is("ctrl+entr");
    }
}
