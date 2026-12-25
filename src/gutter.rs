//! What stands left of the lines of a text: their numbers, or what a patch
//! does to them.

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;

use crate::Color;
use crate::style::Style;
use crate::text::Spans;

/// Marks of the same width, one for each line of the source. A line that
/// takes several rows has its mark on the first one.
#[derive(Debug)]
pub(crate) struct Gutter {
    marks: Marks,
    digits: usize,
}

#[derive(Debug)]
enum Marks {
    /// Counts up from the number of the first line.
    Numbers(usize),
    Patch(Vec<Change>),
}

#[derive(Debug)]
struct Change {
    kind: Kind,
    /// The numbers it has, or the next line has, in the old and the new file.
    old: usize,
    new: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Kept,
    Added,
    Removed,
    /// Lines were left out before this one, which says where it is.
    Skipped,
    /// `\ No newline at end of file`.
    Remark,
}

fn digits(number: usize) -> usize {
    number.checked_ilog10().unwrap_or(0) as usize + 1
}

impl Gutter {
    /// Numbers the lines of `content`, starting with `first`.
    pub(crate) fn numbers(first: usize, content: &str) -> Self {
        let last = first + content.matches('\n').count();
        Self {
            marks: Marks::Numbers(first),
            digits: digits(last).max(2),
        }
    }

    /// Columns the marks take up, and the space after them.
    pub(crate) fn width(&self) -> usize {
        self.digits
            + match self.marks {
                Marks::Numbers(_) => 2,
                Marks::Patch(_) => 3,
            }
    }

    /// The mark of a line, counted from 0.
    pub(crate) fn mark(&self, line: usize) -> (String, Style) {
        let digits = self.digits;
        match &self.marks {
            Marks::Numbers(first) => (format!("{:>digits$}", first + line), Style::new().dim()),
            Marks::Patch(changes) => {
                let Some(change) = changes.get(line) else {
                    return Default::default();
                };
                let mark = match change.kind {
                    Kind::Skipped => format!("{:>digits$}", '⋮'),
                    Kind::Kept => format!("{:>digits$}", change.new),
                    Kind::Added => format!("{:>digits$} +", change.new),
                    Kind::Removed => format!("{:>digits$} -", ""),
                    Kind::Remark => String::new(),
                };
                let style = match change.kind {
                    Kind::Kept => Style::new().dim(),
                    _ => change.kind.style(),
                };
                (mark, style)
            }
        }
    }

    /// What to copy when the bytes of `range` of the text are selected: code
    /// that makes sense where it goes, or else something that shows it is a
    /// diff.
    pub(crate) fn copied<'a>(&self, content: &'a str, range: Range<usize>) -> Cow<'a, str> {
        let selected = &content[range.clone()];
        let Marks::Patch(changes) = &self.marks else {
            return Cow::Borrowed(selected);
        };
        let first = content[..range.start].matches('\n').count();
        let lines = changes[first..].iter().zip(selected.split_inclusive('\n'));
        let lines: Vec<_> = lines.collect();
        let has = |kind: Kind| lines.iter().any(|(change, _)| change.kind == kind);
        let is_code = !has(Kind::Skipped) && !has(Kind::Remark);
        let versions_mix = has(Kind::Removed) && (has(Kind::Kept) || has(Kind::Added));
        if lines.len() <= 1 || is_code && !versions_mix {
            return Cow::Borrowed(selected);
        }
        let mut diff = String::new();
        for hunk in lines.chunk_by(|_, (next, _)| next.kind != Kind::Skipped) {
            let (heading, hunk) = match hunk {
                [(first, heading), hunk @ ..] if first.kind == Kind::Skipped => (*heading, hunk),
                _ => ("\n", hunk),
            };
            // Where a hunk is means nothing without its lines.
            let Some((first, _)) = hunk.first() else {
                continue;
            };
            let count = |other: Kind| {
                let is_there = |kind| kind == Kind::Kept || kind == other;
                hunk.iter().filter(|(line, _)| is_there(line.kind)).count()
            };
            let (old, new) = (count(Kind::Removed), count(Kind::Added));
            // Without lines, a range names the one before it.
            let start = |next: usize, count| next - usize::from(count == 0 && next > 0);
            diff.push_str(&format!(
                "@@ -{},{old} +{},{new} @@",
                start(first.old, old),
                start(first.new, new),
            ));
            diff.push_str(if heading.trim_end().is_empty() {
                ""
            } else {
                " "
            });
            diff.push_str(heading);
            for (change, line) in hunk {
                diff.push_str(change.kind.sign());
                diff.push_str(line);
            }
        }
        Cow::Owned(diff)
    }
}

impl Kind {
    fn style(self) -> Style {
        match self {
            Self::Kept => Style::new(),
            Self::Added => Style::new().fg(Color::Green),
            Self::Removed => Style::new().fg(Color::Red),
            Self::Skipped | Self::Remark => Style::new().dim(),
        }
    }

    /// What a diff has before the line.
    fn sign(self) -> &'static str {
        match self {
            Self::Kept => " ",
            Self::Added => "+",
            Self::Removed => "-",
            Self::Skipped | Self::Remark => "",
        }
    }
}

/// The style of a line of a patch when the colors of its language show: green
/// gives way to them.
#[cfg(feature = "highlight")]
pub(crate) fn beside_code(style: &Style) -> Style {
    if *style == Kind::Added.style() {
        Style::new()
    } else {
        style.clone()
    }
}

/// Why something is not a patch [`crate::Text::patch`] can show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchError {
    line: usize,
    reason: &'static str,
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "line {} of the patch: {}", self.line, self.reason)
    }
}

impl std::error::Error for PatchError {}

/// A patch of one file, taken apart.
pub(crate) struct Patch {
    /// The lines without their signs.
    pub(crate) lines: Spans,
    pub(crate) gutter: Gutter,
    /// Where in `lines` each hunk begins.
    pub(crate) hunks: Vec<usize>,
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
        let (next, left): (usize, usize) = (next.parse().ok()?, left.parse().ok()?);
        Some(Self {
            // Without lines, a range names the one before it.
            next: next.checked_add(usize::from(left == 0))?,
            left,
        })
    }

    fn step(&mut self) -> Option<()> {
        self.left = self.left.checked_sub(1)?;
        self.next = self.next.checked_add(1)?;
        Some(())
    }
}

struct Hunk<'a> {
    old: Side,
    new: Side,
    heading: &'a str,
}

impl Hunk<'_> {
    /// The next line, if it is of this kind.
    fn next(&self, kind: Kind) -> Change {
        Change {
            kind,
            old: self.old.next,
            new: self.new.next,
        }
    }

    /// Goes past a line, unless there are more than the ranges say.
    fn step(&mut self, kind: Kind) -> Option<()> {
        if matches!(kind, Kind::Kept | Kind::Removed) {
            self.old.step()?;
        }
        if matches!(kind, Kind::Kept | Kind::Added) {
            self.new.step()?;
        }
        Some(())
    }
}

/// Reads `@@ -1,2 +1,3 @@ heading`.
fn hunk(line: &str) -> Option<Hunk<'_>> {
    let (ranges, heading) = line.strip_prefix("@@ ")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(' ')?;
    Some(Hunk {
        old: Side::read(old, '-')?,
        new: Side::read(new, '+')?,
        heading: heading.trim_start(),
    })
}

impl Patch {
    /// Reads a unified diff of one file. What precedes the first hunk is left
    /// out.
    pub(crate) fn read(source: &str) -> Result<Self, PatchError> {
        let mut lines: Vec<(Change, &str)> = Vec::new();
        let mut hunks = Vec::new();
        let mut open: Option<Hunk> = None;
        for (index, line) in source.lines().enumerate() {
            let error = |reason| PatchError {
                line: index + 1,
                reason,
            };
            let Some(hunk) = open
                .as_mut()
                .filter(|hunk| hunk.old.left > 0 || hunk.new.left > 0)
            else {
                if let Some(hunk) = hunk(line) {
                    // The numbers tell where the first one is.
                    if !(hunks.is_empty() && hunk.heading.is_empty()) {
                        lines.push((hunk.next(Kind::Skipped), hunk.heading));
                    }
                    hunks.push(lines.len().saturating_sub(1));
                    open = Some(hunk);
                } else if let Some(hunk) = &open {
                    if line.starts_with('\\') {
                        lines.push((hunk.next(Kind::Remark), line));
                    } else if !line.trim().is_empty() {
                        return Err(error("not expected after the last hunk"));
                    }
                }
                continue;
            };
            let (kind, text) = match line.chars().next().unwrap_or(' ') {
                ' ' => (Kind::Kept, line.get(1..).unwrap_or_default()),
                '-' => (Kind::Removed, &line[1..]),
                '+' => (Kind::Added, &line[1..]),
                '\\' => (Kind::Remark, line),
                _ => return Err(error("expected a line that begins with a space, + or -")),
            };
            lines.push((hunk.next(kind), text));
            hunk.step(kind)
                .ok_or_else(|| error("more lines than the hunk says it has"))?;
        }
        let end = |reason| PatchError {
            line: source.lines().count() + 1,
            reason,
        };
        let last = open.ok_or_else(|| end("ends without a hunk, such as `@@ -1 +1 @@`"))?;
        if (last.old.left, last.new.left) != (0, 0) {
            return Err(end("ends before the hunk does"));
        }
        let numbered = lines
            .iter()
            .filter(|(change, _)| matches!(change.kind, Kind::Kept | Kind::Added));
        let highest = numbered.map(|(change, _)| change.new).max();
        let mut text = Spans::new();
        let mut starts = Vec::with_capacity(lines.len());
        for (index, (change, line)) in lines.iter().enumerate() {
            if index > 0 {
                text.push("\n", Style::new());
            }
            starts.push(text.as_str().len());
            text.push(line, change.kind.style());
        }
        let changes = lines.into_iter().map(|(change, _)| change);
        Ok(Self {
            lines: text,
            gutter: Gutter {
                marks: Marks::Patch(changes.collect()),
                digits: digits(highest.unwrap_or(0)).max(2),
            },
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

    fn shown(source: &str) -> Result<Vec<String>, PatchError> {
        let patch = Patch::read(source)?;
        let lines = patch.lines.as_str().split('\n').enumerate();
        Ok(lines
            .map(|(index, line)| format!("{:6}{line}", patch.gutter.mark(index).0))
            .collect())
    }

    #[test]
    fn a_patch_numbers_its_lines_and_marks_what_it_left_out() {
        assert_eq!(
            shown(PATCH).unwrap(),
            [
                "  1   one",
                "    - two",
                "  2 + 2",
                "  3 + --- not a header",
                "  4   three",
                "  ⋮   fn last() {",
                " 99   ninety-nine",
                "    - hundred",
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
        let error = |source: &str| shown(source).unwrap_err().to_string();
        assert_eq!(
            error("just text"),
            "line 2 of the patch: ends without a hunk, such as `@@ -1 +1 @@`"
        );
        // Still being written.
        assert_eq!(
            error("@@ -1,2 +1,2 @@\n one\n"),
            "line 3 of the patch: ends before the hunk does"
        );
        assert_eq!(
            error(&format!("{PATCH}{PATCH}")),
            "line 15 of the patch: not expected after the last hunk"
        );
        assert_eq!(
            error("@@ -1 +1 @@\n-a\n-b"),
            "line 3 of the patch: more lines than the hunk says it has"
        );
        assert_eq!(
            error("@@ -1 +1 @@\n-a\nb"),
            "line 3 of the patch: expected a line that begins with a space, + or -"
        );
        assert_eq!(shown("@@ -1 +1 @@\n-a\n+b\n\n").unwrap().len(), 2);
    }

    #[test]
    fn copied_lines_are_code_of_one_version_or_a_diff() {
        let patch = Patch::read(PATCH).unwrap();
        let content = patch.lines.as_str();
        let copied = |from: &str, to: &str| {
            let start = content.find(from).unwrap();
            let end = start + content[start..].find(to).unwrap() + to.len();
            patch.gutter.copied(content, start..end).into_owned()
        };
        assert_eq!(copied("wo", "wo"), "wo");
        assert_eq!(copied("2", "three"), "2\n--- not a header\nthree");
        // Enough of a hunk to be applied.
        assert_eq!(copied("one", "2"), "@@ -1,2 +1,2 @@\n one\n-two\n+2");
        assert_eq!(copied("two", "2\n"), "@@ -2,1 +2,1 @@\n-two\n+2\n");
        assert_eq!(
            copied("three", "ninety-nine\n"),
            "@@ -3,1 +4,1 @@\n three\n@@ -98,1 +99,1 @@ fn last() {\n ninety-nine\n"
        );
        assert_eq!(copied("fn last", "() {"), "fn last() {");
        let lines = PATCH.split_inclusive('\n').skip(3).collect::<String>();
        let whole = patch.gutter.copied(content, 0..content.len());
        assert_eq!(format!("{whole}\n"), lines);
    }
}
