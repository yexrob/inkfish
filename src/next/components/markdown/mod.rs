//! Markdown, whole or while it is being written.

mod read;
mod settle;
mod theme;

use std::collections::HashMap;
use std::rc::Rc;

use pulldown_cmark::{Event, Options, Parser};

use crate::next::{Element, Scope, View, component};

pub use theme::MarkdownTheme;

/// Where the links go whose address stands elsewhere in the document.
type Links = HashMap<String, Rc<str>>;

/// A Markdown document, for example an answer that arrives in pieces.
///
/// It is made to be the item of a [`crate::next::Feed`]: [`Self::push`] text
/// to it as it arrives and show it with [`Self::view`]. What is written so far
/// looks the way it will once the rest is there: a marker that has begun is
/// not shown and a style that is still open counts as closed.
///
/// Inline, the parts that later text cannot change move into the terminal's
/// own history meanwhile, by [`View::sealed`]. A link whose address is defined
/// further down is no link in what has already moved there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Markdown {
    /// The blocks that later text cannot change, each with what is between it
    /// and the next one.
    blocks: Vec<Rc<str>>,
    /// What follows them.
    rest: String,
    links: Rc<Links>,
}

impl Markdown {
    /// An empty document.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds text at the end, cut anywhere.
    pub fn push(&mut self, text: &str) {
        self.rest.push_str(text);
        if text.contains('\n') {
            // What a line is depends on all of it.
            let lines = self.rest.rfind('\n').map_or(0, |at| at + 1);
            self.split(lines, false);
        }
    }

    /// Declares the document complete, so that it shows as it is written. Text
    /// that comes after all starts a new block.
    pub fn finish(&mut self) {
        self.split(self.rest.len(), true);
    }

    /// The text of the document.
    pub fn source(&self) -> String {
        self.blocks.concat() + &self.rest
    }

    /// Shows the document in the default theme.
    pub fn view(&self) -> View {
        self.themed(None)
    }

    /// Shows the document in `theme`.
    pub fn view_in(&self, theme: &Rc<MarkdownTheme>) -> View {
        self.themed(Some(theme))
    }

    fn themed(&self, theme: Option<&Rc<MarkdownTheme>>) -> View {
        let part = |source: Rc<str>, stable| {
            let part = Part {
                source,
                stable,
                links: self.links.clone(),
                theme: theme.cloned(),
            };
            component(show, part)
        };
        let rest = settle::settle(&self.rest);
        let rest = (!rest.trim().is_empty()).then(|| {
            let stable = self.rest.rfind('\n').map_or(0, |at| at + 1);
            part(rest.into(), Some(stable))
        });
        View::column()
            .gap(1)
            .children(self.blocks.iter().map(|block| part(block.clone(), None)))
            .children(rest)
            .sealed(self.blocks.len())
    }

    /// Moves the blocks that are complete out of the rest, whose first `lines`
    /// bytes are to be read. With `last`, nothing follows them.
    fn split(&mut self, lines: usize, last: bool) {
        let lines = &self.rest[..lines];
        let parser = Parser::new_ext(lines, options());
        for (name, link) in parser.reference_definitions().iter() {
            // Of several with the same name, the first counts.
            let name = link_name(name);
            if !self.links.contains_key(&name) {
                Rc::make_mut(&mut self.links).insert(name, (*link.dest).into());
            }
        }
        let mut start = 0;
        for next in block_starts(parser, lines).skip(1) {
            if next > start {
                self.blocks.push(lines[start..next].into());
                start = next;
            }
        }
        if last && start < lines.len() {
            self.blocks.push(lines[start..].into());
            start = lines.len();
        }
        self.rest.drain(..start);
    }
}

impl From<&str> for Markdown {
    /// A complete document.
    fn from(source: &str) -> Self {
        source.to_owned().into()
    }
}

impl From<String> for Markdown {
    /// A complete document.
    fn from(source: String) -> Self {
        let mut document = Self {
            rest: source,
            ..Self::default()
        };
        document.finish();
        document
    }
}

/// Where the outermost blocks start, at the beginning of a line.
fn block_starts<'a>(parser: Parser<'a>, source: &'a str) -> impl Iterator<Item = usize> + 'a {
    let mut depth = 0;
    parser.into_offset_iter().filter_map(move |(event, range)| {
        let is_outermost = depth == 0;
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
        // Without its indentation, code would be a paragraph.
        is_outermost.then(|| source[..range.start].rfind('\n').map_or(0, |at| at + 1))
    })
}

/// A part of a document, made of whole blocks.
#[derive(PartialEq)]
struct Part {
    source: Rc<str>,
    /// While it is being written, how many bytes are in complete lines.
    stable: Option<usize>,
    links: Rc<Links>,
    theme: Option<Rc<MarkdownTheme>>,
}

fn show(_: &mut Scope, part: &Part) -> Element {
    let default;
    let theme = match &part.theme {
        Some(theme) => &**theme,
        None => {
            default = MarkdownTheme::default();
            &default
        }
    };
    read::read(&part.source, part.stable, &part.links, theme).into()
}

fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM
}

/// The name of a link's address, as CommonMark compares them.
fn link_name(name: &str) -> String {
    let words: Vec<_> = name.split_whitespace().collect();
    words.join(" ").to_lowercase()
}
