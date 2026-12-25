//! Turns blocks of Markdown into elements.

use std::ops::Range;

use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, CowStr, Event, HeadingLevel, Parser, Tag, TagEnd,
};

use super::{Links, MarkdownTheme, link_name, options};
use crate::text::CODE_HANG;
use crate::{Attrs, Element, Justify, Spans, Style, Text, View};

/// Bullets by how deep the list is in others.
const BULLETS: [&str; 3] = ["•", "◦", "▪"];

/// Shows `source`. While it is being written, `stable` is how many of its
/// bytes are in complete lines, and the parts that nothing can change any more
/// are declared final.
pub(super) fn read(
    source: &str,
    stable: Option<usize>,
    links: &Links,
    theme: &MarkdownTheme,
) -> View {
    let find = |link: pulldown_cmark::BrokenLink<'_>| {
        let address = links.get(&link_name(&link.reference))?;
        Some((CowStr::from(address.to_string()), CowStr::from("")))
    };
    let parser = Parser::new_with_broken_link_callback(source, options(), Some(find));
    let mut reader = Reader {
        source,
        events: Box::new(parser.into_offset_iter()),
        stable,
        theme,
        depth: 0,
        task: None,
    };
    let blocks = reader.blocks(Spacing::Apart);
    reader.column(blocks)
}

struct Reader<'a> {
    source: &'a str,
    events: Box<dyn Iterator<Item = (Event<'a>, Range<usize>)> + 'a>,
    stable: Option<usize>,
    theme: &'a MarkdownTheme,
    /// How many lists are open.
    depth: usize,
    /// Whether the open item is a task, and one that is done.
    task: Option<bool>,
}

struct Block {
    start: usize,
    /// Whether a blank row separates it from the one before.
    apart: bool,
    element: Element,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Spacing {
    /// A blank row between all blocks.
    Apart,
    /// A blank row where the source has one.
    AsWritten,
}

impl<'a> Reader<'a> {
    fn next(&mut self) -> Option<Event<'a>> {
        self.events.next().map(|(event, _)| event)
    }

    /// Reads blocks up to the end of the enclosing one.
    fn blocks(&mut self, spacing: Spacing) -> Vec<Block> {
        let mut blocks = Vec::new();
        let source = self.source;
        let mut add = |start, element| {
            blocks.push(Block {
                start,
                apart: spacing == Spacing::Apart || follows_blank(source, start),
                element,
            });
        };
        // The items of tight lists hold text without a paragraph around it.
        let mut line = Spans::new();
        let mut line_start = 0;
        while let Some((event, range)) = self.events.next() {
            let block = match event {
                Event::End(_) => break,
                Event::Rule => View::row().rule('─', self.theme.rule.clone()).into(),
                Event::Start(tag) if !is_inline(&tag) => self.block(tag),
                event => {
                    if line.as_str().is_empty() {
                        line_start = range.start;
                    }
                    self.inline(event, &Style::new(), &mut line);
                    continue;
                }
            };
            if !line.as_str().is_empty() {
                add(line_start, std::mem::take(&mut line).into());
            }
            add(range.start, block);
        }
        if !line.as_str().is_empty() {
            add(line_start, line.into());
        }
        blocks
    }

    /// Blocks below each other.
    fn column(&self, blocks: Vec<Block>) -> View {
        let mut view = View::column();
        let mut sealed = 0;
        for (index, block) in blocks.into_iter().enumerate() {
            if index > 0 && block.apart {
                view = view.child(View::row().height(1).rigid());
            }
            if self.stable.is_some_and(|stable| block.start < stable) {
                // It has begun for sure, so all before it has ended.
                sealed = view.children.len();
            }
            view = view.child(block.element);
        }
        match self.stable {
            Some(_) => view.sealed(sealed),
            None => view,
        }
    }

    fn block(&mut self, tag: Tag) -> Element {
        match tag {
            Tag::Paragraph => Text::from(self.line(&Style::new())).into(),
            Tag::Heading { level, .. } => {
                let style = match level {
                    HeadingLevel::H1 => &self.theme.title,
                    HeadingLevel::H2 => &self.theme.section,
                    _ => &self.theme.heading,
                };
                Text::from(self.line(style)).into()
            }
            Tag::CodeBlock(kind) => self.code(&kind).into(),
            Tag::HtmlBlock => {
                let html = self.verbatim().0;
                Text::new(html.trim_end())
                    .style(self.theme.html.clone())
                    .into()
            }
            Tag::BlockQuote(kind) => self.quote(kind).into(),
            Tag::List(first) => self.list(first).into(),
            Tag::Table(alignments) => self.table(&alignments).into(),
            Tag::FootnoteDefinition(name) => {
                let name = Text::new(format!("[^{name}] ")).style(self.theme.marker.clone());
                self.beside(name, Spacing::Apart).into()
            }
            _ => {
                let blocks = self.blocks(Spacing::Apart);
                self.column(blocks).into()
            }
        }
    }

    /// The blocks up to the end of the enclosing one, beside `marker`.
    fn beside(&mut self, marker: Text, spacing: Spacing) -> View {
        let blocks = self.blocks(spacing);
        View::row()
            .child(marker.rigid())
            .child(self.column(blocks).grow())
    }

    /// The text up to the end of the enclosing block, and how many bytes of it
    /// are final.
    fn verbatim(&mut self) -> (String, usize) {
        let mut text = String::new();
        let mut sealed = 0;
        for (event, range) in self.events.by_ref() {
            match event {
                Event::Text(piece) | Event::Html(piece) => {
                    let stable = self.stable.unwrap_or(0).saturating_sub(range.start);
                    if stable > 0 {
                        sealed = text.len() + stable.min(piece.len());
                    }
                    text.push_str(&piece);
                }
                Event::End(_) => break,
                _ => {}
            }
        }
        (text, sealed)
    }

    fn code(&mut self, kind: &CodeBlockKind) -> View {
        let language = match kind {
            CodeBlockKind::Fenced(info) => info.split_whitespace().next(),
            CodeBlockKind::Indented => None,
        };
        let (mut code, sealed) = self.verbatim();
        if code.ends_with('\n') {
            code.pop();
        }
        let mut text = Text::new(code)
            .style(self.theme.code_block.clone())
            .hang(CODE_HANG);
        if self.stable.is_some() {
            text = text.sealed(sealed);
        }
        #[cfg(feature = "highlight")]
        if let Some(language) = language {
            text = text.highlight(language);
        }
        let name = language.map(|language| {
            Text::new(language)
                .style(self.theme.language.clone())
                .selectable(false)
        });
        View::column()
            .children(name)
            .child(View::column().padding_x(2).child(text))
    }

    fn quote(&mut self, kind: Option<BlockQuoteKind>) -> View {
        let theme = self.theme;
        let (title, style) = match kind {
            None => (None, &theme.quote),
            Some(BlockQuoteKind::Note) => (Some("Note"), &theme.note),
            Some(BlockQuoteKind::Tip) => (Some("Tip"), &theme.tip),
            Some(BlockQuoteKind::Important) => (Some("Important"), &theme.important),
            Some(BlockQuoteKind::Warning) => (Some("Warning"), &theme.warning),
            Some(BlockQuoteKind::Caution) => (Some("Caution"), &theme.caution),
        };
        let title = title.map(|title| Text::new(title).style(style.clone()).bold());
        let blocks = self.blocks(Spacing::Apart);
        View::column()
            .bar('▎', style.clone())
            .padding_x(1)
            .children(title)
            .child(self.column(blocks))
    }

    fn list(&mut self, first: Option<u64>) -> View {
        let bullet = BULLETS[self.depth % BULLETS.len()];
        let mut number = first;
        let mut items = Vec::new();
        self.depth += 1;
        while let Some((Event::Start(Tag::Item), range)) = self.events.next() {
            let outer = self.task.take();
            let blocks = self.blocks(Spacing::AsWritten);
            let theme = self.theme;
            let marker = match (std::mem::replace(&mut self.task, outer), &mut number) {
                (Some(true), _) => Text::new("[x] ").style(theme.done.clone()),
                (Some(false), _) => Text::new("[ ] ").style(theme.open.clone()),
                (None, Some(number)) => {
                    Text::new(format!("{number}. ")).style(theme.marker.clone())
                }
                (None, None) => Text::new(format!("{bullet} "))
                    .style(theme.marker.clone())
                    .selectable(false),
            };
            if let Some(number) = &mut number {
                *number = number.saturating_add(1);
            }
            items.push(Block {
                start: range.start,
                apart: follows_blank(self.source, range.start),
                element: View::row()
                    .child(marker.rigid())
                    .child(self.column(blocks).grow())
                    .into(),
            });
        }
        self.depth -= 1;
        self.column(items)
    }

    fn table(&mut self, alignments: &[Alignment]) -> View {
        let mut grid = View::grid(alignments.len()).gap_x(2);
        let mut style = &self.theme.table_head;
        let body = Style::new();
        let mut columns = alignments.iter();
        while let Some(event) = self.next() {
            match event {
                Event::Start(Tag::TableHead | Tag::TableRow) => columns = alignments.iter(),
                Event::Start(Tag::TableCell) => {
                    let text = Text::from(self.line(style));
                    let justify = match columns.next() {
                        Some(Alignment::Right) => Justify::End,
                        Some(Alignment::Center) => Justify::Center,
                        _ => Justify::Start,
                    };
                    grid = grid.child(View::row().justify(justify).child(text));
                }
                Event::End(end @ (TagEnd::TableHead | TagEnd::TableRow)) => {
                    grid = grid.children(columns.by_ref().map(|_| View::row()));
                    if end == TagEnd::TableHead {
                        let line = |_| View::row().rule('─', self.theme.rule.clone());
                        grid = grid.children(alignments.iter().map(line));
                        style = &body;
                    }
                }
                Event::End(TagEnd::Table) => break,
                _ => {}
            }
        }
        grid
    }

    /// Reads inline content up to the end of the enclosing tag.
    fn line(&mut self, style: &Style) -> Spans {
        let mut line = Spans::new();
        self.inlines(style, &mut line);
        line
    }

    fn inlines(&mut self, style: &Style, line: &mut Spans) {
        while let Some(event) = self.next() {
            if matches!(event, Event::End(_)) {
                break;
            }
            self.inline(event, style, line);
        }
    }

    fn inline(&mut self, event: Event, style: &Style, line: &mut Spans) {
        let theme = self.theme;
        match event {
            Event::Text(text) => line.push(&text, style.clone()),
            Event::Code(code) => line.push(&code, style.under(&theme.code)),
            Event::SoftBreak => line.push(" ", style.clone()),
            Event::HardBreak => line.push("\n", style.clone()),
            Event::InlineHtml(html) if is_line_break(&html) => line.push("\n", style.clone()),
            Event::InlineHtml(html) | Event::Html(html) => {
                line.push(&html, style.under(&theme.html));
            }
            // It looks like one that has no definition yet, which is text.
            Event::FootnoteReference(name) => line.push(&format!("[^{name}]"), style.clone()),
            Event::TaskListMarker(done) => self.task = Some(done),
            Event::Start(Tag::Emphasis) => self.inlines(&style.clone().italic(), line),
            Event::Start(Tag::Strong) => self.inlines(&style.clone().bold(), line),
            Event::Start(Tag::Strikethrough) => {
                self.inlines(&style.clone().attrs(Attrs::STRIKETHROUGH), line);
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                let start = line.as_str().len();
                let mut link = style.under(&theme.link);
                if !dest_url.is_empty() {
                    link = link.link(&*dest_url);
                }
                self.inlines(&link, line);
                if theme.show_addresses
                    && !dest_url.is_empty()
                    && line.as_str()[start..] != *dest_url
                {
                    line.push(&format!(" ({dest_url})"), style.under(&theme.address));
                }
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                let image = style.under(&theme.link).link(&*dest_url);
                line.push("[", image.clone());
                self.inlines(&image, line);
                line.push("]", image);
            }
            Event::Start(_) => self.inlines(style, line),
            _ => {}
        }
    }
}

fn is_inline(tag: &Tag) -> bool {
    matches!(
        tag,
        Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. }
    )
}

/// In the cells of tables there is no other way to break a line.
fn is_line_break(html: &str) -> bool {
    let name = html.trim_matches(['<', '>', '/', ' ']);
    name.eq_ignore_ascii_case("br")
}

/// Whether the line before the one with byte `at` is blank.
fn follows_blank(source: &str, at: usize) -> bool {
    let mut above = source[..at].rsplit('\n').skip(1);
    above
        .next()
        .is_some_and(|line| line.chars().all(|c| c.is_whitespace() || c == '>'))
}
