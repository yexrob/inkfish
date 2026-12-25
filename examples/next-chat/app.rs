use std::time::Duration;

use ink_rs::next::{
    Element, Feed, Handled, ItemId, Justify, KeyPress, List, ListHandle, ListInfo, Mode, Scope,
    Screen, Spans, State, Style, Text, View, Wrap, component,
};
use ink_rs::{BorderStyle, Color};

use crate::field::Field;
use crate::markdown;
use crate::script::{self, Event};

/// One entry of the conversation.
pub enum Entry {
    User(String),
    /// One block of Markdown.
    Answer(String),
    Command {
        line: String,
        output: String,
    },
}

/// The conversation, preceded by `history` entries of an earlier one.
pub fn chat(cx: &mut Scope, history: &usize) -> Element {
    let feed = cx.use_feed(|| script::history(*history));
    let list = cx.use_list();
    let screen = cx.use_screen();
    View::column()
        .grow()
        .gap(1)
        .child(
            List::new(feed, entry)
                .gap(1)
                .handle(list)
                .scrollbar(true)
                .on_select(move |text| screen.copy(text)),
        )
        .child(component(footer, Footer { feed, list, screen }))
        .into()
}

pub fn entry(entry: &Entry) -> Element {
    match entry {
        Entry::User(text) => View::column()
            .bar('▌', Style::new().fg(Color::Cyan))
            .padding_x(1)
            .child(Text::new(text.as_str()).bold())
            .into(),
        Entry::Answer(source) => View::column()
            .padding_x(2)
            .child(markdown::render(source))
            .into(),
        Entry::Command { line, output } => {
            let mut title = Spans::new();
            title.push("$ ", Style::new().fg(Color::Green));
            title.push(line, Style::new().bold());
            let output = (!output.is_empty()).then(|| {
                View::column()
                    .bar('│', Style::new().dim())
                    .padding_x(1)
                    .child(Text::new(output.as_str()).dim())
            });
            View::column()
                .padding_x(2)
                .child(Text::from(title))
                .children(output)
                .into()
        }
    }
}

/// Adds what the assistant does to the conversation.
#[derive(Clone, Copy)]
struct Writer {
    feed: Feed<Entry>,
    /// The entry being written.
    open: State<Option<ItemId>>,
}

impl Writer {
    fn take(self, event: Event) {
        match event {
            Event::Say(chunk) => self.say(&chunk),
            Event::Run(line) => {
                self.finish();
                let output = String::new();
                self.open
                    .set(Some(self.feed.push(Entry::Command { line, output })));
            }
            Event::Output(row) => {
                self.write(|entry| {
                    if let Entry::Command { output, .. } = entry {
                        if !output.is_empty() {
                            output.push('\n');
                        }
                        output.push_str(&row);
                    }
                });
            }
        }
    }

    fn say(self, chunk: &str) {
        let more = self.write(|entry| {
            let Entry::Answer(source) = entry else {
                return Some(chunk.to_owned());
            };
            source.push_str(chunk);
            markdown::next_block(source).map(|at| source.split_off(at))
        });
        // Blocks before the last one are complete: seal them, so that they
        // are neither parsed nor laid out again.
        match more {
            Some(None) => {}
            Some(Some(rest)) => {
                self.finish();
                self.say(&rest);
            }
            None => {
                let entry = self.feed.push(Entry::Answer(String::new()));
                self.open.set(Some(entry));
                self.say(chunk);
            }
        }
    }

    fn write<R>(self, f: impl FnOnce(&mut Entry) -> R) -> Option<R> {
        self.feed.update(self.open.get()?, f)
    }

    fn finish(self) {
        if let Some(id) = self.open.get() {
            self.feed.seal(id);
            self.open.set(None);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Footer {
    feed: Feed<Entry>,
    list: ListHandle,
    screen: Screen,
}

fn footer(cx: &mut Scope, props: &Footer) -> Element {
    let Footer { feed, list, screen } = *props;
    let draft = cx.use_state(Field::default);
    // Open while there is a query to edit.
    let query = cx.use_state(|| None::<Field>);
    let turn = cx.use_state(|| 0);
    let busy = cx.use_state(|| false);
    let writer = Writer {
        feed,
        open: cx.use_state(|| None),
    };
    let app = cx.use_app();
    let info = list.info();
    let searching = query.with(Option::is_some);

    let send = move || {
        let text = draft.with(|draft| draft.text.trim().to_owned());
        if text.is_empty() || busy.get() {
            return;
        }
        draft.set(Field::default());
        feed.push_sealed(Entry::User(text));
        list.to_end();
        busy.set(true);
        let (app, script) = (app.clone(), script::answer(turn.get()));
        turn.update(|turn| *turn += 1);
        // Stands in for a model or a child process.
        std::thread::spawn(move || {
            for (pause, event) in script {
                std::thread::sleep(Duration::from_millis(pause));
                app.update(move || writer.take(event));
            }
            app.update(move || {
                writer.finish();
                busy.set(false);
            });
        });
    };
    let look_for = move |field: Field| {
        list.search(field.text.as_str());
        query.set(Some(field));
    };
    let end_search = move || {
        list.search("");
        query.set(None);
    };
    let on_key = move |key: &KeyPress| {
        if navigate(key, list) {
            return Handled::Yes;
        }
        if key.is("ctrl+o") {
            end_search();
            screen.set_mode(match screen.mode() {
                Mode::Inline => Mode::Fullscreen,
                Mode::Fullscreen => Mode::Inline,
            });
        } else if key.is("ctrl+f") {
            // The terminal can search its own history; this searches ours.
            screen.set_mode(Mode::Fullscreen);
            query.set(Some(Field::default()));
        } else if let Some(mut field) = query.get() {
            if key.is("esc") {
                end_search();
            } else if key.is("enter") || key.is("up") {
                list.previous_match();
            } else if key.is("down") {
                list.next_match();
            } else if field.key(key) {
                look_for(field);
            } else {
                return Handled::No;
            }
        } else if key.is("enter") {
            send();
        } else if key.is("alt+enter") {
            draft.update(|draft| draft.insert("\n"));
        } else if key.is("esc") {
            list.clear_selection();
        } else {
            let mut field = draft.get();
            if !field.key(key) {
                return Handled::No;
            }
            draft.set(field);
        }
        Handled::Yes
    };

    let on_paste = move |text: &str| {
        match query.get() {
            // Queries are one line.
            Some(mut field) => {
                field.insert(text.lines().next().unwrap_or_default());
                look_for(field);
            }
            None => draft.update(|draft| draft.insert(text)),
        }
        Handled::Yes
    };

    let field = match query.get() {
        Some(query) => query.show("Search the conversation"),
        None => draft.with(|draft| draft.show("Ask anything")),
    };
    let (mark, color) = if searching {
        ("/ ", Color::Yellow)
    } else {
        ("› ", Color::Cyan)
    };
    View::column()
        .rigid()
        .focus(true)
        .on_key(on_key)
        .on_paste(on_paste)
        .child(
            View::row()
                .border(BorderStyle::Round, Style::new().dim())
                .padding_x(1)
                .child(Text::new(mark).fg(color).bold())
                .child(View::column().grow().child(field))
                .child(Text::new(matches(&info)).dim()),
        )
        .child(status(&info, screen.mode(), searching, busy.get()))
        .into()
}

fn navigate(key: &KeyPress, list: ListHandle) -> bool {
    if key.is("pageup") {
        list.scroll_pages(-1.0);
    } else if key.is("pagedown") {
        list.scroll_pages(1.0);
    } else if key.is("ctrl+home") {
        list.to_start();
    } else if key.is("ctrl+end") {
        list.to_end();
    } else {
        return false;
    }
    true
}

fn matches(info: &ListInfo) -> String {
    let Some(search) = &info.search else {
        return String::new();
    };
    match (search.current, search.done) {
        (Some(current), true) => format!("{current} of {}", search.total),
        // Those further away may still turn up on either side.
        (Some(_), false) => format!("{} so far", search.total),
        (None, true) => "no matches".to_owned(),
        (None, false) => "searching".to_owned(),
    }
}

fn status(info: &ListInfo, mode: Mode, searching: bool, busy: bool) -> View {
    let state = if busy {
        Text::new("● answering").fg(Color::Yellow)
    } else {
        Text::new("● ready").fg(Color::Green)
    };
    let place = match mode {
        Mode::Fullscreen if info.selection => "copied",
        Mode::Fullscreen if !info.at_end => "ctrl+end for the latest",
        _ => "",
    };
    let hints = match (searching, mode) {
        (true, _) => "↑ older  ↓ newer  esc close",
        (_, Mode::Fullscreen) => "ctrl+o inline  ctrl+f search  ctrl+c quit",
        (_, Mode::Inline) => "ctrl+o fullscreen  ctrl+f search  ctrl+c quit",
    };
    View::row()
        .padding_x(2)
        .gap(2)
        .justify(Justify::Between)
        .child(
            View::row()
                .rigid()
                .gap(2)
                .child(state)
                .child(Text::new(place).dim()),
        )
        .child(Text::new(hints).dim().wrap(Wrap::Truncate))
}
