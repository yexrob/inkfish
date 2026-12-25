//! The conversation and how each entry looks.

use inkfish::{
    Color, Element, Feed, ItemId, List, ListHandle, Markdown, Scope, Screen, Spans, State, Style,
    Text, View, component,
};

use crate::assistant::Assistant;
use crate::composer::{self, Composer};
use crate::script;

/// Terminals drop what is too much to copy at once; tmux takes one megabyte
/// as it is sent, a third more than the text.
const COPY_LIMIT: usize = 700_000;

/// One entry of the conversation.
pub enum Entry {
    User(String),
    Answer(Markdown),
    Command {
        line: String,
        output: String,
    },
    /// A change to a file, as a patch of it.
    Edit {
        file: &'static str,
        patch: &'static str,
    },
    /// What the app itself has to say, such as why an answer ends.
    Note(&'static str),
}

/// What all parts of the app work with.
#[derive(Clone, Copy, PartialEq)]
pub struct Chat {
    pub feed: Feed<Entry>,
    pub list: ListHandle,
    pub screen: Screen,
    pub assistant: Assistant,
    /// What became of the last key or copy, until the next key.
    pub notice: State<&'static str>,
}

impl Chat {
    pub fn copy(self, text: String) {
        if text.len() > COPY_LIMIT {
            self.notice.set("not copied: too long for a terminal");
        } else {
            self.screen.copy(text);
            self.notice.set("sent to the clipboard");
        }
    }

    /// Goes to the last of the user's own messages above the window, or to
    /// the first one below its top.
    pub fn to_message(self, below: bool) {
        let Some(top) = self.list.info().first else {
            return;
        };
        let is_own = |id: &ItemId| {
            let own = |entry: &Entry| matches!(entry, Entry::User(_));
            self.feed.with(*id, own) == Some(true)
        };
        let mut ids = self.feed.ids().into_iter();
        let message = if below {
            ids.find(|id| *id > top && is_own(id))
        } else {
            ids.rfind(|id| *id < top && is_own(id))
        };
        match message {
            Some(id) => self.list.to_item(id),
            None if below => self.list.to_end(),
            None => self.list.to_start(),
        }
    }
}

/// The app, with a conversation preceded by `history` entries of an earlier
/// one.
pub fn chat(cx: &mut Scope, history: &usize) -> Element {
    let feed = cx.use_feed(|| script::history(*history));
    let chat = Chat {
        feed,
        list: cx.use_list(),
        screen: cx.use_screen(),
        assistant: Assistant::new(cx, feed),
        notice: cx.use_state(|| ""),
    };
    let omitted = |count| {
        let text = format!("… {count} earlier entries, ctrl+o shows them");
        View::row().padding_x(2).child(Text::new(text).dim())
    };
    View::column()
        .grow()
        .gap(1)
        .child(
            List::new(feed, |_, item| entry(item))
                .gap(1)
                .handle(chat.list)
                .scrollbar(true)
                .omitted(omitted)
                .on_select(move |text| chat.copy(text.to_owned())),
        )
        .child(component(composer::composer, Composer { chat }))
        .into()
}

pub fn entry(entry: &Entry) -> Element {
    match entry {
        Entry::User(text) => View::column()
            .bar('▌', Style::new().fg(Color::Cyan))
            .padding_x(1)
            .child(Text::new(text.as_str()).bold())
            .into(),
        Entry::Answer(answer) => View::column().padding_x(2).child(answer.view()).into(),
        Entry::Command { line, output } => action(
            "$",
            line,
            (!output.is_empty()).then(|| {
                View::column()
                    .padding_x(2)
                    .child(Text::new(output.as_str()).sealed(output.len()))
            }),
        ),
        Entry::Edit { file, patch } => {
            let change = Text::patch(patch).unwrap_or_else(|_| Text::new(*patch));
            action("±", file, Some(change.highlight(*file)))
        }
        Entry::Note(text) => View::row()
            .padding_x(2)
            .child(Text::new(*text).fg(Color::Yellow))
            .into(),
    }
}

/// Something the assistant did, and what came of it.
fn action(sign: &str, title: &str, result: Option<impl Into<Element>>) -> Element {
    let mut heading = Spans::new();
    heading.push(sign, Style::new().fg(Color::Green));
    heading.push(" ", Style::new());
    heading.push(title, Style::new().bold());
    View::column()
        .padding_x(2)
        .child(heading)
        .children(result)
        .into()
}
