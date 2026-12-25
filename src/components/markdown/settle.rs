//! Prepares the end of a document that is still being written, so that it
//! looks the way it will once the rest of its line is there.

use std::borrow::Cow;

use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};

use super::options;

/// How many characters after a `[` wait for the one that tells what it is.
/// This many are no text of a link.
const LONGEST_LINK: usize = 80;

/// Hides what the next characters may still turn into something else, and
/// closes the styles that are open at the end.
pub(super) fn settle(source: &str) -> Cow<'_, str> {
    let lines = source.rfind('\n').map_or(0, |at| at + 1);
    let (complete, partial) = source.split_at(lines);
    if let Some(block) = verbatim_end(source) {
        let is_fence = |fence| {
            let line = bare(partial).trim_end();
            !line.is_empty() && line.chars().all(|c| c == fence)
        };
        // The fence that opens it lacks the rest of the language's name; one
        // that closes it, some of its characters.
        let is_open = block.start >= lines || block.fence.is_some_and(is_fence);
        return Cow::Borrowed(if is_open { complete } else { source });
    }
    let text = if holds(partial) { complete } else { source };
    let mut text = &text[..pending_table(text)];
    let start = inline_start(text);
    if let Some(at) = Inline::read(&text[start..]).waiting {
        text = &text[..start + at];
        let line = text.rfind('\n').map_or(0, |at| at + 1);
        if holds(&text[line..]) {
            text = &text[..line];
        }
    }
    if !text.ends_with('\n') {
        // What such a character means depends on the one after it.
        text = text.trim_end_matches(['*', '_', '~', '`', '\\']);
    }
    let start = inline_start(text);
    let (cut, closers) = Inline::read(&text[start..]).close();
    if closers.is_empty() {
        return Cow::Borrowed(text);
    }
    // After a space they would open a style.
    let kept = text[..start + cut].trim_end();
    Cow::Owned(format!("{kept}{closers}"))
}

/// A block whose text shows as it is written.
struct Verbatim {
    start: usize,
    /// The character of the fences around it.
    fence: Option<char>,
}

/// The block of code or HTML that `source` ends with, closed or not.
fn verbatim_end(source: &str) -> Option<Verbatim> {
    let mut last = None;
    let mut inside = false;
    for (event, range) in Parser::new_ext(source, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_))) => {
                last = Some(Verbatim {
                    start: range.start,
                    fence: source[range.start..].chars().next(),
                });
                inside = true;
            }
            Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock) => {
                last = Some(Verbatim {
                    start: 0,
                    fence: None,
                });
                inside = true;
            }
            Event::End(TagEnd::CodeBlock | TagEnd::HtmlBlock) => inside = false,
            Event::End(_) => {}
            _ if inside => {}
            _ => last = None,
        }
    }
    last
}

/// A line without the indentation and the marks of the quotes it is in.
fn bare(line: &str) -> &str {
    line.trim_start_matches(|c: char| c.is_whitespace() || c == '>')
}

/// Whether an unfinished line stays hidden: a row of a table, the kind of an
/// alert, a number that may count a list item, or nothing but characters that
/// may yet become a rule, the line below a heading, a fence or a bullet.
fn holds(line: &str) -> bool {
    let line = bare(line);
    let after_number = line.trim_start_matches(|c: char| c.is_ascii_digit());
    line.starts_with('|')
        || (line.starts_with("[!") && !line.starts_with("[!["))
        || matches!(after_number.trim_end(), "" | "." | ")")
        || line
            .chars()
            .all(|c| c.is_whitespace() || "#*-+=_~`:|".contains(c))
}

/// Where a table begins that still lacks the line below its head, or the end.
fn pending_table(text: &str) -> usize {
    let mut table: Option<(usize, usize, bool)> = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        table = bare(line).starts_with('|').then(|| {
            let (start, rows, is_table) = table.unwrap_or((offset, 0, false));
            (
                start,
                rows + 1,
                is_table || (rows == 1 && is_delimiter_row(bare(line))),
            )
        });
        offset += line.len();
    }
    match table {
        Some((start, _, false)) => start,
        _ => text.len(),
    }
}

fn is_delimiter_row(line: &str) -> bool {
    let cells = line.trim().trim_matches('|');
    cells.split('|').all(|cell| {
        let cell = cell.trim();
        let cell = cell.strip_prefix(':').unwrap_or(cell);
        let cell = cell.strip_suffix(':').unwrap_or(cell);
        !cell.is_empty() && cell.chars().all(|c| c == '-')
    })
}

/// Where the text around the end begins: after the last blank line, or at the
/// last line that begins a block of its own.
fn inline_start(text: &str) -> usize {
    let mut start = 0;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if bare(line).is_empty() {
            start = offset + line.len();
        } else if starts_block(bare(line)) {
            start = offset;
        }
        offset += line.len();
    }
    start
}

fn starts_block(line: &str) -> bool {
    let after_number = line.trim_start_matches(|c: char| c.is_ascii_digit());
    ["- ", "* ", "+ ", "#", "|"]
        .iter()
        .any(|mark| line.starts_with(mark))
        || (after_number.len() < line.len()
            && (after_number.starts_with(". ") || after_number.starts_with(") ")))
}

enum Open {
    Emphasis(char, usize),
    Bracket(Bracket),
    Destination(usize),
}

/// A `[`, by the index of its character.
#[derive(Clone, Copy)]
struct Bracket {
    at: usize,
    /// Characters in the addresses of links before it.
    addresses: usize,
}

/// The end of an inline run.
struct Inline {
    length: usize,
    open: Vec<Open>,
    /// How many backticks began the code that is still open.
    code: usize,
    /// Where a `[` is that may still begin a link, a footnote or the box of a
    /// task, or the mark of a picture before it.
    waiting: Option<usize>,
}

impl Inline {
    /// Where to cut the run and what to append: the closing markers of styles
    /// still open, innermost first. An unfinished link destination is cut,
    /// leaving `[text]()`.
    fn close(mut self) -> (usize, String) {
        let mut cut = self.length;
        let mut closers = String::new();
        if let Some(Open::Destination(at)) = self.open.last() {
            cut = *at;
            closers.push_str("()");
            self.open.pop();
        }
        closers.push_str(&"`".repeat(self.code));
        for open in self.open.iter().rev() {
            if let Open::Emphasis(c, length) = open {
                closers.extend(std::iter::repeat_n(*c, *length));
            }
        }
        (cut, closers)
    }

    fn read(run: &str) -> Self {
        let chars: Vec<(usize, char)> = run.char_indices().collect();
        let mut stack: Vec<Open> = Vec::new();
        let mut code = 0;
        let mut addresses = 0;
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i].1;
            if matches!(stack.last(), Some(Open::Destination(_))) {
                if c == ')' {
                    stack.pop();
                }
                addresses += 1;
                i += 1;
                continue;
            }
            match c {
                '\\' => i += 1,
                '`' => {
                    let count = run_length(&chars, i);
                    match find_code_close(&chars, i + count, count) {
                        Some(end) => i = end + count - 1,
                        None => {
                            code = count;
                            break;
                        }
                    }
                }
                '*' | '_' | '~' => {
                    let count = run_length(&chars, i);
                    let prev = i.checked_sub(1).map(|at| chars[at].1);
                    let next = chars.get(i + count).map(|&(_, c)| c);
                    let (left, right) = flanking(prev, next);
                    let (opens, closes) = if c == '_' {
                        (
                            left && (!right || prev.is_some_and(is_punctuation)),
                            right && (!left || next.is_some_and(is_punctuation)),
                        )
                    } else {
                        (left, right)
                    };
                    let mut left_over = count;
                    while closes
                        && left_over > 0
                        && let Some(at) = stack
                            .iter()
                            .rposition(|open| matches!(open, Open::Emphasis(o, _) if *o == c))
                        && let Open::Emphasis(_, length) = stack[at]
                    {
                        stack.truncate(at);
                        if length > left_over {
                            stack.push(Open::Emphasis(c, length - left_over));
                        }
                        left_over = left_over.saturating_sub(length);
                    }
                    if left_over > 0 && opens {
                        stack.push(Open::Emphasis(
                            c,
                            left_over.min(if c == '~' { 2 } else { 3 }),
                        ));
                    }
                    i += count - 1;
                }
                '[' => stack.push(Open::Bracket(Bracket { at: i, addresses })),
                ']' => {
                    let brackets = stack.iter().enumerate().rev();
                    let mut brackets = brackets.filter_map(|(depth, open)| match open {
                        Open::Bracket(bracket) => Some((depth, *bracket)),
                        _ => None,
                    });
                    if let Some((depth, bracket)) = brackets.next() {
                        stack.truncate(depth);
                        match chars.get(i + 1).map(|&(_, c)| c) {
                            Some('(') => {
                                stack.push(Open::Destination(chars[i].0 + 1));
                                i += 1;
                            }
                            // The name of the address may follow.
                            Some('[') => {
                                stack.push(Open::Bracket(bracket));
                                i += 1;
                            }
                            Some(_) => {}
                            None => stack.push(Open::Bracket(bracket)),
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let brackets = stack.iter().filter_map(|open| match open {
            Open::Bracket(bracket) => Some(bracket),
            _ => None,
        });
        let waiting = brackets
            .filter(|bracket| {
                let addresses = addresses - bracket.addresses;
                chars.len() - bracket.at - addresses <= LONGEST_LINK
            })
            .map(|&Bracket { at, .. }| {
                let is_picture = at > 0 && chars[at - 1].1 == '!';
                chars[at - usize::from(is_picture)].0
            })
            .next();
        Self {
            length: run.len(),
            open: stack,
            code,
            waiting,
        }
    }
}

fn run_length(chars: &[(usize, char)], start: usize) -> usize {
    let c = chars[start].1;
    chars[start..].iter().take_while(|&&(_, x)| x == c).count()
}

/// The start of a backtick run of exactly `count` at or after `from`.
fn find_code_close(chars: &[(usize, char)], from: usize, count: usize) -> Option<usize> {
    let mut i = from;
    while i < chars.len() {
        if chars[i].1 == '`' {
            let length = run_length(chars, i);
            if length == count {
                return Some(i);
            }
            i += length;
        } else {
            i += 1;
        }
    }
    None
}

/// CommonMark's left- and right-flanking tests; the ends of the run count as
/// whitespace.
fn flanking(prev: Option<char>, next: Option<char>) -> (bool, bool) {
    let space = |c: Option<char>| c.is_none_or(char::is_whitespace);
    let punctuation = |c: Option<char>| c.is_some_and(is_punctuation);
    let left = !space(next) && (!punctuation(next) || space(prev) || punctuation(prev));
    let right = !space(prev) && (!punctuation(prev) || space(next) || punctuation(next));
    (left, right)
}

fn is_punctuation(c: char) -> bool {
    !c.is_alphanumeric() && !c.is_whitespace()
}

#[cfg(test)]
mod tests {
    use super::settle;

    #[test]
    fn an_open_end_looks_closed() {
        for (source, shown) in [
            ("some **bold te", "some **bold te**"),
            ("some **bold ", "some **bold**"),
            ("some **", "some "),
            ("***both* bold", "***both* bold**"),
            ("a ~~gone", "a ~~gone~~"),
            ("call `f(x", "call `f(x`"),
            ("see [the docs](https://exa", "see [the docs]()"),
            ("a * b", "a * b"),
            ("a *b [link](x) c", "a *b [link](x) c*"),
            ("snake_case_na", "snake_case_na"),
            ("a line\nand *more", "a line\nand *more*"),
            ("> a *quote\n> goes on", "> a *quote\n> goes on*"),
            // What ended stays open.
            ("no *end\n\nnext", "no *end\n\nnext"),
            ("- no *end\n- next", "- no *end\n- next"),
        ] {
            assert_eq!(settle(source), shown, "{source:?}");
        }
    }

    #[test]
    fn a_line_that_may_become_something_else_waits() {
        for (source, shown) in [
            ("title\n==", "title\n"),
            ("- one\n- ", "- one\n"),
            ("- one\n1", "- one\n"),
            ("1) ", ""),
            ("##", ""),
            ("text\n\n```ru", "text\n\n"),
            ("- one\n- ```ru", "- one\n"),
            ("> [!NO", ""),
            ("see [the do", "see "),
            ("see [the docs]", "see "),
            ("a *b\n[", "a *b*"),
            ("a *[", "a "),
            ("- [x] [", "- [x] "),
            ("see [1] ", "see [1] "),
            ("see [the docs][re", "see "),
            ("a *b ![pict", "a *b*"),
            ("an [`arr", "an "),
            ("[![badge](a.svg", ""),
            ("- one\n- [", "- one\n"),
            ("- one\n- [x]", "- one\n"),
            ("- one\n- [x] t", "- one\n- [x] t"),
            ("text\n- [ ", "text\n"),
            ("text\n\n| a | b |\n", "text\n\n"),
            ("text\n\n| a | b |\n| - | :-", "text\n\n"),
            ("| a | b |\n| - | :-: |\n| 1", "| a | b |\n| - | :-: |\n"),
        ] {
            assert_eq!(settle(source), shown, "{source:?}");
        }
    }

    #[test]
    fn a_bracket_does_not_hold_up_more_than_a_link_would() {
        let text = format!("from [0, {}", "word ".repeat(20));
        assert_eq!(settle(&text), text);
        // Addresses do not show, however long they are.
        let badge = format!("[![badge](https://{}) and", "a".repeat(100));
        assert_eq!(settle(&badge), "");
    }

    #[test]
    fn code_shows_as_it_is_written() {
        for (source, shown) in [
            ("```\na *b", "```\na *b"),
            ("```\na\n``", "```\na\n"),
            ("```\na\n```", "```\na\n"),
            ("~~~\na\n``", "~~~\na\n``"),
            ("> ```\n> a *b\n> ``", "> ```\n> a *b\n"),
            ("- ```\n  a *b", "- ```\n  a *b"),
            (
                "- ```\n  a\n  ```\n  and *more",
                "- ```\n  a\n  ```\n  and *more*",
            ),
            // The item is over, and its code with it.
            ("- ```\n  a\n\n- and *more", "- ```\n  a\n\n- and *more*"),
            ("text\n\n    a *b", "text\n\n    a *b"),
            ("<div>\na *b", "<div>\na *b"),
        ] {
            assert_eq!(settle(source), shown, "{source:?}");
        }
    }
}
