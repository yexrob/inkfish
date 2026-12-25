//! Asks the terminal whether it can draw pictures among text.

use crate::runtime::passthrough;

/// What the terminal has answered so far.
///
/// That a terminal knows kitty graphics does not mean that it knows the
/// placeholders which tie pictures to cells: Konsole prints those as text.
/// kitty 0.50 can be asked about them. Of the terminals before that, those
/// that are known to have them are told by their name or their error message.
#[derive(Default)]
pub(super) struct Probe {
    has_graphics: bool,
    has_placeholders: Option<bool>,
    is_libghostty: bool,
    name: String,
}

/// What a sequence from the terminal turned out to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reply {
    /// Something else, such as a key press.
    Other,
    /// An answer to one of the questions.
    Answer,
    /// The size of a cell in pixels.
    CellSize(u16, u16),
    /// The answer to the last question. Every terminal gives one.
    Last,
}

/// The questions, for the terminal around tmux if there is one.
pub(super) fn questions(tmux: bool) -> Vec<u8> {
    let mut output = Vec::new();
    for question in [
        "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\",
        "\x1b_Ga=q,i=32,e=T,U=1\x1b\\",
        "\x1b[>q",
    ] {
        output.extend(passthrough(question.as_bytes(), tmux));
    }
    // tmux knows how large its own cells are.
    output.extend_from_slice(b"\x1b[16t");
    output.extend(passthrough(b"\x1b[c", tmux));
    output
}

impl Probe {
    pub(super) fn read(&mut self, reply: &str) -> Reply {
        let body = |start: &str| {
            let body = reply.strip_prefix(start)?;
            body.strip_suffix("\x1b\\")
                .or_else(|| body.strip_suffix('\x07'))
        };
        if let Some(body) = body("\x1b_G") {
            let (keys, message) = body.split_once(';').unwrap_or((body, ""));
            let has = |key| keys.split(',').any(|other| other == key);
            if has("i=31") {
                self.has_graphics = message == "OK";
            } else if has("i=32") {
                if has("e=T") {
                    self.has_placeholders = Some(has("U=1"));
                }
                self.is_libghostty = message == "EINVAL: dimensions required";
            }
            Reply::Answer
        } else if let Some(name) = body("\x1bP>|") {
            self.name = name.to_ascii_lowercase();
            Reply::Answer
        } else {
            read_report(reply)
        }
    }

    /// Whether the terminal can draw a picture into the cells that hold its
    /// placeholders. A wrong yes shows blanks or gibberish, a wrong no shows
    /// the picture in blocks.
    pub(super) fn supports_placeholders(&self) -> bool {
        let is_known = ["kitty", "ghostty", "rio"]
            .iter()
            .any(|name| self.name.starts_with(name));
        self.has_placeholders
            .unwrap_or(self.has_graphics && (is_known || self.is_libghostty))
    }
}

fn read_report(reply: &str) -> Reply {
    let is_list = |text: &str| text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b';'));
    let report = |start: &str, end: char| {
        let body = reply.strip_prefix(start)?.strip_suffix(end)?;
        is_list(body).then_some(body)
    };
    if report("\x1b[?", 'c').is_some() {
        return Reply::Last;
    }
    let Some(size) = report("\x1b[6;", 't') else {
        return Reply::Other;
    };
    let size = size
        .split_once(';')
        .and_then(|(height, width)| Some((width.parse().ok()?, height.parse().ok()?)));
    size.map_or(Reply::Answer, |(width, height)| {
        Reply::CellSize(width, height)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether a terminal that answers like this gets placeholders. The
    /// answers are those of real terminals.
    fn supported(replies: &[&str]) -> bool {
        let mut probe = Probe::default();
        let (last, others) = replies.split_last().unwrap();
        for reply in others {
            assert_ne!(probe.read(reply), Reply::Other, "{reply:?}");
        }
        assert_eq!(probe.read(last), Reply::Last);
        probe.supports_placeholders()
    }

    #[test]
    fn terminals_are_told_apart_by_their_answers() {
        let ok = "\x1b_Gi=31;OK\x1b\\";
        let size = "\x1b[6;20;10t";
        let libghostty = "\x1b_Gi=32;EINVAL: dimensions required\x1b\\";
        let kitty = [ok, "\x1bP>|kitty(0.48.0)\x1b\\", size, "\x1b[?62;52;c"];
        assert!(supported(&kitty));
        let rex = [
            ok,
            libghostty,
            "\x1bP>|rex 1.0.1\x1b\\",
            size,
            "\x1b[?62;22c",
        ];
        assert!(supported(&rex));
        let konsole = [ok, "\x1bP>|Konsole 25.04.2\x1b\\", size, "\x1b[?62;1;4c"];
        assert!(!supported(&konsole));
        assert!(!supported(&["\x1bP>|XTerm(390)\x1b\\", "\x1b[?64;1;2;6c"]));
    }

    #[test]
    fn a_direct_answer_counts_more_than_the_name() {
        let ok = "\x1b_Gi=31;OK\x1b\\";
        let (yes, no) = ("\x1b_Gi=32,e=T,U=1;OK\x1b\\", "\x1b_Gi=32,e=T;OK\x1b\\");
        let (kitty, last) = ("\x1bP>|kitty(0.50.0)\x1b\\", "\x1b[?62;c");
        assert!(supported(&[ok, yes, "\x1bP>|new 1.0\x1b\\", last]));
        assert!(!supported(&[ok, no, kitty, last]));
    }

    #[test]
    fn keys_are_not_taken_for_answers() {
        let mut probe = Probe::default();
        for key in ["c", "t", "\x1b[A", "\x1b[6~", "\x1b[1;5C", "\x1bOP"] {
            assert_eq!(probe.read(key), Reply::Other, "{key:?}");
        }
    }

    #[test]
    fn the_terminal_around_tmux_is_asked() {
        let asked = String::from_utf8(questions(true)).unwrap();
        assert!(asked.starts_with("\x1bPtmux;\x1b\x1b_Gi=31"));
        assert!(asked.ends_with("\x1b[16t\x1bPtmux;\x1b\x1b[c\x1b\\"));
    }
}
