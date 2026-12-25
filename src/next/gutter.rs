//! What stands left of the lines of a text: their numbers, or what a patch
//! does to them.

use super::style::Style;
use super::text::Spans;
use crate::Color;

/// Marks of the same width, one for each line of the source. A line that
/// takes several rows has its mark on the first one.
#[derive(Debug)]
pub(super) struct Gutter {
    marks: Marks,
    digits: usize,
}

#[derive(Debug)]
enum Marks {
    /// Counts up from the number of the first line.
    Numbers(usize),
    Patch(Vec<Change>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Change {
    kind: Kind,
    number: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Kept,
    Added,
    Removed,
    /// Lines were left out before this one, which says where it is.
    Skipped,
}

fn digits(number: usize) -> usize {
    number.checked_ilog10().unwrap_or(0) as usize + 1
}

impl Gutter {
    /// Numbers the lines of `content`, starting with `first`.
    pub(super) fn numbers(first: usize, content: &str) -> Self {
        let last = first + content.matches('\n').count();
        Self {
            marks: Marks::Numbers(first),
            digits: digits(last).max(2),
        }
    }

    /// Columns the marks take up, and the space after them.
    pub(super) fn width(&self) -> usize {
        self.digits
            + match self.marks {
                Marks::Numbers(_) => 2,
                Marks::Patch(_) => 3,
            }
    }

    /// The mark of a line, counted from 0.
    pub(super) fn mark(&self, line: usize) -> (String, Style) {
        let digits = self.digits;
        match &self.marks {
            Marks::Numbers(first) => (format!("{:>digits$}", first + line), Style::new().dim()),
            Marks::Patch(changes) => {
                let Some(change) = changes.get(line) else {
                    return Default::default();
                };
                let number = change.number.map(|number| number.to_string());
                let number = number.as_deref().unwrap_or_default();
                match change.kind {
                    Kind::Skipped => (format!("{:>digits$}", '⋮'), Style::new().dim()),
                    Kind::Kept => (format!("{number:>digits$}"), Style::new().dim()),
                    Kind::Added => (format!("{number:>digits$} +"), change.kind.style()),
                    Kind::Removed => (format!("{number:>digits$} -"), change.kind.style()),
                }
            }
        }
    }
}

impl Kind {
    fn style(self) -> Style {
        match self {
            Self::Kept => Style::new(),
            Self::Added => Style::new().fg(Color::Green),
            Self::Removed => Style::new().fg(Color::Red),
            Self::Skipped => Style::new().dim(),
        }
    }
}

/// A patch of one file, taken apart.
pub(super) struct Patch {
    /// The lines without their signs.
    pub(super) lines: Spans,
    pub(super) gutter: Gutter,
    /// Where in `lines` each hunk begins.
    pub(super) hunks: Vec<usize>,
}

/// The lines one side of a hunk is about.
struct Side {
    next: usize,
    left: usize,
}

impl Side {
    fn read(range: &str, sign: char) -> Option<Self> {
        let range = range.strip_prefix(sign)?;
        let (next, left) = range.split_once(',').unwrap_or((range, "1"));
        Some(Self {
            next: next.parse().ok()?,
            left: left.parse().ok()?,
        })
    }

    fn step(&mut self) -> Option<usize> {
        self.left = self.left.checked_sub(1)?;
        let number = self.next;
        self.next = self.next.checked_add(1)?;
        Some(number)
    }
}

/// Reads `@@ -1,2 +1,3 @@ heading`.
fn hunk(line: &str) -> Option<(Side, Side, &str)> {
    let (ranges, heading) = line.strip_prefix("@@ ")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(' ')?;
    Some((
        Side::read(old, '-')?,
        Side::read(new, '+')?,
        heading.trim_start(),
    ))
}

impl Patch {
    /// Reads a unified diff of one file. What precedes the first hunk is left
    /// out. `None` when it is anything else, or not complete.
    pub(super) fn read(source: &str) -> Option<Self> {
        let mut lines = Vec::new();
        let mut hunks = Vec::new();
        let mut sides: Option<(Side, Side)> = None;
        for line in source.lines() {
            let Some((old, new)) = sides
                .as_mut()
                .filter(|(old, new)| old.left > 0 || new.left > 0)
            else {
                match hunk(line) {
                    Some((old, new, heading)) => {
                        // The numbers tell where the first one is.
                        if !(hunks.is_empty() && heading.is_empty()) {
                            lines.push((Kind::Skipped, None, heading));
                        }
                        hunks.push(lines.len().saturating_sub(1));
                        sides = Some((old, new));
                    }
                    None if sides.is_none() => {}
                    None if line.starts_with('\\') => lines.push((Kind::Kept, None, line)),
                    // Blank lines may follow a patch.
                    None if line.trim().is_empty() => {}
                    None => return None,
                }
                continue;
            };
            let sign = line.chars().next().unwrap_or(' ');
            let text = line.get(1..).unwrap_or_default();
            lines.push(match sign {
                ' ' => {
                    old.step()?;
                    (Kind::Kept, Some(new.step()?), text)
                }
                '-' => (Kind::Removed, Some(old.step()?), text),
                '+' => (Kind::Added, Some(new.step()?), text),
                '\\' => (Kind::Kept, None, line),
                _ => return None,
            });
        }
        let (old, new) = sides?;
        if (old.left, new.left) != (0, 0) {
            return None;
        }
        let highest = lines.iter().filter_map(|&(_, number, _)| number).max();
        let changes = lines
            .iter()
            .map(|&(kind, number, _)| Change { kind, number });
        let gutter = Gutter {
            marks: Marks::Patch(changes.collect()),
            digits: digits(highest.unwrap_or(0)).max(2),
        };
        let mut text = Spans::new();
        let mut starts = Vec::with_capacity(lines.len());
        for (index, (kind, _, line)) in lines.iter().enumerate() {
            if index > 0 {
                text.push("\n", Style::new());
            }
            starts.push(text.as_str().len());
            text.push(line, kind.style());
        }
        Some(Self {
            lines: text,
            gutter,
            hunks: hunks
                .into_iter()
                .filter_map(|line| starts.get(line).copied())
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "\
diff --git a/x.rs b/x.rs
--- a/x.rs
+++ b/x.rs
@@ -1,3 +1,4 @@
 one
-two
+2
+--- not a header
 three
@@ -98,2 +99,2 @@ fn last() {
 ninety-nine
-hundred
\\ No newline at end of file
+hundred
";

    fn shown(source: &str) -> Option<Vec<String>> {
        let patch = Patch::read(source)?;
        let lines = patch.lines.as_str().split('\n').enumerate();
        Some(
            lines
                .map(|(index, line)| format!("{:6}{line}", patch.gutter.mark(index).0))
                .collect(),
        )
    }

    #[test]
    fn a_patch_numbers_its_lines_and_marks_what_it_left_out() {
        assert_eq!(
            shown(PATCH).unwrap(),
            [
                "  1   one",
                "  2 - two",
                "  2 + 2",
                "  3 + --- not a header",
                "  4   three",
                "  ⋮   fn last() {",
                " 99   ninety-nine",
                " 99 - hundred",
                "      \\ No newline at end of file",
                "100 + hundred",
            ]
        );
        let patch = Patch::read(PATCH).unwrap();
        let hunks = patch.hunks.iter().map(|&at| &patch.lines.as_str()[at..]);
        assert!(
            hunks
                .zip(["one\n", "fn last"])
                .all(|(text, start)| text.starts_with(start))
        );
    }

    #[test]
    fn what_is_not_the_patch_of_one_file_is_refused() {
        assert!(shown("").is_none());
        assert!(shown("just text").is_none());
        // Still being written.
        assert!(shown("@@ -1,2 +1,2 @@\n one\n").is_none());
        assert!(shown(&format!("{PATCH}{PATCH}")).is_none());
        assert!(shown("@@ -1 +1 @@\n-a\n+b\n+c").is_none());
        assert_eq!(shown("@@ -1 +1 @@\n-a\n+b\n\n").unwrap().len(), 2);
    }
}
