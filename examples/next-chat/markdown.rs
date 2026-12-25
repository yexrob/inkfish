//! Markdown as elements.

use std::rc::Rc;

use ink_rs::next::{Element, Scope, Spans, Style, Text, View, Wrap, component};
use ink_rs::{Color, text_width};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

fn parser(source: &str) -> Parser<'_> {
    Parser::new_ext(
        source,
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS,
    )
}

/// Markdown that arrives in pieces.
#[derive(Default)]
pub struct Document {
    /// Blocks that later text cannot change any more. Each is parsed once.
    complete: Vec<Rc<str>>,
    /// What follows them.
    rest: String,
}

impl Document {
    pub fn push(&mut self, text: &str) {
        self.rest.push_str(text);
        while let Some(at) = next_block(&self.rest) {
            let rest = self.rest.split_off(at);
            let block = std::mem::replace(&mut self.rest, rest);
            self.complete.push(block.into());
        }
    }

    pub fn show(&self) -> View {
        fn block(_: &mut Scope, source: &Rc<str>) -> Element {
            render(source).into()
        }
        let complete = self.complete.iter().cloned();
        View::column()
            .gap(1)
            .children(complete.map(|source| component(block, source)))
            .child(render(&self.rest))
            .sealed(self.complete.len())
    }
}

impl From<&str> for Document {
    fn from(source: &str) -> Self {
        let mut document = Self::default();
        document.push(source);
        document
    }
}

/// Where the second block of `source` starts. Text added at the end cannot
/// change the first one any more.
fn next_block(source: &str) -> Option<usize> {
    // What a line is depends on all of it: `|` may become a table's next row.
    let source = &source[..source.rfind('\n')? + 1];
    let mut depth = 0;
    let mut blocks = 0;
    for (event, range) in parser(source).into_offset_iter() {
        if depth == 0 {
            blocks += 1;
            if blocks == 2 {
                return Some(range.start);
            }
        }
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
    }
    None
}

fn render(source: &str) -> View {
    View::column()
        .gap(1)
        .children(Reader(parser(source)).blocks())
}

struct Reader<'a>(Parser<'a>);

impl Reader<'_> {
    /// Reads blocks up to the end of the enclosing one.
    fn blocks(&mut self) -> Vec<Element> {
        let mut blocks = Vec::new();
        // Items of tight lists hold their text without a paragraph.
        let mut line = Spans::new();
        while let Some(event) = self.0.next() {
            let block = match event {
                Event::End(_) => break,
                Event::Rule => Text::new("─".repeat(500))
                    .dim()
                    .wrap(Wrap::Clip)
                    .selectable(false)
                    .into(),
                Event::Start(tag) if !is_inline(&tag) => self.block(tag),
                event => {
                    self.inline(event, &Style::new(), &mut line);
                    continue;
                }
            };
            flush(&mut line, &mut blocks);
            blocks.push(block);
        }
        flush(&mut line, &mut blocks);
        blocks
    }

    fn block(&mut self, tag: Tag) -> Element {
        match tag {
            Tag::Heading { level, .. } => {
                let style = match level {
                    HeadingLevel::H1 => Style::new().bold().underline(),
                    HeadingLevel::H2 => Style::new().bold(),
                    _ => Style::new().bold().dim(),
                };
                Text::from(self.line(&style)).into()
            }
            Tag::CodeBlock(kind) => {
                let mut code = String::new();
                for event in self.0.by_ref() {
                    match event {
                        Event::Text(text) => code.push_str(&text),
                        Event::End(TagEnd::CodeBlock) => break,
                        _ => {}
                    }
                }
                let language = match &kind {
                    CodeBlockKind::Fenced(language) if !language.is_empty() => {
                        Some(Text::new(&**language).dim().selectable(false))
                    }
                    _ => None,
                };
                View::column()
                    .bar('│', Style::new().dim())
                    .padding_x(1)
                    .children(language)
                    .child(Text::new(code.trim_end()).fg(Color::Cyan))
                    .into()
            }
            Tag::BlockQuote(_) => View::column()
                .bar('▎', Style::new().fg(Color::Yellow))
                .padding_x(1)
                .gap(1)
                .children(self.blocks())
                .into(),
            Tag::List(start) => self.list(start),
            Tag::Table(_) => self.table(),
            Tag::Paragraph => Text::from(self.line(&Style::new())).into(),
            _ => View::column().children(self.blocks()).into(),
        }
    }

    fn list(&mut self, start: Option<u64>) -> Element {
        let mut items = Vec::new();
        while let Some(Event::Start(Tag::Item)) = self.0.next() {
            items.push(self.blocks());
        }
        let last = start.map(|start| start + items.len() as u64 - 1);
        let width = last.map_or(1, |last| last.to_string().len() + 1);
        let rows = items.into_iter().enumerate().map(|(index, item)| {
            let marker = match start {
                Some(start) => {
                    let number = format!("{}.", start + index as u64);
                    Text::new(format!("{number:>width$} "))
                }
                None => Text::new("• ").selectable(false),
            };
            View::row()
                .child(marker.dim().rigid())
                .child(View::column().grow().children(item))
        });
        View::column().children(rows).into()
    }

    fn table(&mut self) -> Element {
        let mut rows: Vec<Vec<Spans>> = Vec::new();
        for_each_until(self, |reader, event| match event {
            Event::Start(Tag::TableHead | Tag::TableRow) => rows.push(Vec::new()),
            Event::Start(Tag::TableCell) => {
                let style = if rows.len() == 1 {
                    Style::new().bold()
                } else {
                    Style::new()
                };
                let cell = reader.line(&style);
                rows.last_mut().expect("cells are in rows").push(cell);
            }
            _ => {}
        });
        let columns = rows.first().map_or(0, Vec::len);
        let widths: Vec<u16> = (0..columns)
            .map(|column| {
                let cells = rows.iter().filter_map(|row| row.get(column));
                cells
                    .map(|cell| text_width(cell.as_str()) as u16)
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let line = |cells: Vec<Text>| {
            let cells = cells.into_iter().zip(&widths);
            View::row()
                .gap(3)
                .children(cells.map(|(text, &width)| View::column().width(width).child(text)))
        };
        let mut rows = rows
            .into_iter()
            .map(|row| line(row.into_iter().map(Text::from).collect()));
        let rule = line(
            widths
                .iter()
                .map(|&width| {
                    Text::new("─".repeat(usize::from(width)))
                        .dim()
                        .wrap(Wrap::Clip)
                        .selectable(false)
                })
                .collect(),
        );
        View::column()
            .children(rows.next())
            .child(rule)
            .children(rows)
            .into()
    }

    /// Reads inline content up to the end of the enclosing tag.
    fn line(&mut self, style: &Style) -> Spans {
        let mut line = Spans::new();
        self.inlines(style, &mut line);
        line
    }

    fn inlines(&mut self, style: &Style, line: &mut Spans) {
        while let Some(event) = self.0.next() {
            if matches!(event, Event::End(_)) {
                break;
            }
            self.inline(event, style, line);
        }
    }

    fn inline(&mut self, event: Event, style: &Style, line: &mut Spans) {
        let style = style.clone();
        match event {
            Event::Text(text) => line.push(&text, style),
            Event::Code(code) => line.push(&code, style.fg(Color::Cyan)),
            Event::SoftBreak => line.push(" ", style),
            Event::HardBreak => line.push("\n", style),
            Event::TaskListMarker(true) => line.push("✓ ", style.fg(Color::Green)),
            Event::TaskListMarker(false) => line.push("○ ", style.dim()),
            Event::InlineHtml(html) | Event::Html(html) => line.push(&html, style.dim()),
            Event::Start(tag) => {
                let style = match tag {
                    Tag::Emphasis => style.italic(),
                    Tag::Strong => style.bold(),
                    Tag::Strikethrough => style.attrs(ink_rs::next::Attrs::STRIKETHROUGH),
                    Tag::Link { dest_url, .. } => style.underline().link(&*dest_url),
                    _ => style,
                };
                self.inlines(&style, line);
            }
            _ => {}
        }
    }
}

/// Passes on every event up to the end of the enclosing table.
fn for_each_until<'a>(reader: &mut Reader<'a>, mut f: impl FnMut(&mut Reader<'a>, Event<'a>)) {
    while let Some(event) = reader.0.next() {
        if matches!(event, Event::End(TagEnd::Table)) {
            break;
        }
        f(reader, event);
    }
}

fn is_inline(tag: &Tag) -> bool {
    matches!(
        tag,
        Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. }
    )
}

fn flush(line: &mut Spans, blocks: &mut Vec<Element>) {
    if !line.as_str().is_empty() {
        blocks.push(Text::from(std::mem::take(line)).into());
    }
}
