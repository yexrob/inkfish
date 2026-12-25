//! What is below the conversation: the box to type in, what takes its place
//! and the status line.

use ink_rs::next::{
    Choice, Draft, Element, Handled, Input, Justify, KeyPress, ListHandle, ListInfo, Mode, Scope,
    Select, SelectionStage, Spinner, State, Style, Text, View, Wrap,
};
use ink_rs::{AppHandle, BorderStyle, Color};

use crate::chat::{Chat, Entry};

const DRAFT_ROWS: u16 = 8;

#[derive(Clone, Copy)]
enum Command {
    Copy,
    Search,
    Screen,
    Clear,
    Quit,
}

const COMMANDS: [(&str, &str, Command); 5] = [
    ("/copy", "the last answer, as Markdown", Command::Copy),
    ("/search", "the conversation", Command::Search),
    ("/screen", "inline or fullscreen", Command::Screen),
    ("/clear", "start over", Command::Clear),
    ("/quit", "leave the chat", Command::Quit),
];

#[derive(Clone, Copy, PartialEq)]
pub struct Composer {
    pub chat: Chat,
}

/// What was sent before, to send again.
#[derive(Default)]
struct Past {
    sent: Vec<String>,
    /// How many of them back the draft is.
    back: usize,
    /// The draft from before going back.
    kept: String,
}

impl Past {
    fn step(&mut self, back: usize, draft: &str) -> Option<String> {
        if self.back == 0 {
            draft.clone_into(&mut self.kept);
        }
        let text = match back {
            0 => self.kept.clone(),
            _ => self.sent.get(self.sent.len().checked_sub(back)?)?.clone(),
        };
        self.back = back;
        Some(text)
    }
}

/// The state behind the box, and what its keys do.
#[derive(Clone, Copy)]
struct Desk {
    chat: Chat,
    draft: State<Draft>,
    past: State<Past>,
    query: State<Draft>,
    searching: State<bool>,
    /// The command to run, of those the draft may mean.
    marked: State<usize>,
    /// The answer to the assistant's question.
    choice: State<usize>,
    /// The app ends; only the conversation stays on the screen.
    closing: State<bool>,
}

pub fn composer(cx: &mut Scope, &Composer { chat }: &Composer) -> Element {
    let desk = Desk {
        chat,
        draft: cx.use_state(Draft::default),
        past: cx.use_state(Past::default),
        query: cx.use_state(Draft::default),
        searching: cx.use_state(|| false),
        marked: cx.use_state(|| 0),
        choice: cx.use_state(|| 0),
        closing: cx.use_state(|| false),
    };
    let app = cx.use_app();
    let query = if desk.searching.get() {
        desk.query.with(|query| query.text().to_owned())
    } else {
        String::new()
    };
    cx.use_effect(query.clone(), move || chat.list.search(query));

    if desk.closing.get() {
        return ().into();
    }
    let info = chat.list.info();
    let sender = app.clone();
    let (prompt, activity) = if desk.searching.get() {
        (desk.search_box(&info), Activity::Searching)
    } else if let Some(command) = chat.assistant.question() {
        (desk.permission(&command), Activity::Asking)
    } else if chat.assistant.is_busy() {
        (desk.message_box(app), Activity::Answering)
    } else {
        (desk.message_box(app), Activity::None)
    };
    View::column()
        .rigid()
        .on_key(move |key| desk.key(key, &sender))
        .child(prompt)
        .child(status(&activity, chat.screen.mode(), desk.news(&info)))
        .into()
}

impl Desk {
    fn message_box(self, app: AppHandle) -> View {
        let commands = self.draft.with(|draft| matching(draft.text()));
        let is_open = !commands.is_empty();
        let choices: Vec<Choice> = commands
            .iter()
            .map(|&(name, hint, _)| Choice::new(name).hint(hint))
            .collect();
        let run = move |at: usize| {
            self.draft.update(|draft| draft.set_text(""));
            self.marked.set(0);
            self.run(commands[at].2, &app);
        };
        let menu = Select::new(self.marked, choices, run).focus(false);
        let menu_keys = menu.keys();
        let input = Input::new(self.draft)
            .rows(DRAFT_ROWS)
            .placeholder("Ask anything, or / for commands")
            .on_key(move |key| {
                self.chat.notice.set("");
                menu_keys(key)
            });
        View::column()
            .children(is_open.then(|| View::column().padding_x(2).child(menu)))
            .child(framed("› ", Color::Cyan, input, String::new()))
    }

    fn search_box(self, info: &ListInfo) -> View {
        let input = Input::new(self.query).placeholder("Search the conversation");
        framed("/ ", Color::Yellow, input, matches(info))
    }

    fn permission(self, command: &str) -> View {
        let assistant = self.chat.assistant;
        let choices = ["Yes", "Yes, and don't ask again", "No"];
        let pick = move |at| {
            self.choice.set(0);
            match at {
                0 => assistant.allow(false),
                1 => assistant.allow(true),
                _ => assistant.stop("Not allowed"),
            }
        };
        View::column()
            .border(BorderStyle::Round, Style::new().fg(Color::Yellow))
            .padding_x(1)
            .gap(1)
            .child(
                View::column()
                    .child(Text::new("Run this command?").bold())
                    .child(View::row().padding_x(2).child(command)),
            )
            .child(
                Select::new(self.choice, choices, pick)
                    .numbered()
                    .color(Color::Yellow),
            )
    }

    /// Takes what the box and the lists have no use for.
    fn key(self, key: &KeyPress, app: &AppHandle) -> Handled {
        let Self { chat, .. } = self;
        let list = chat.list;
        chat.notice.set("");
        if key.is("ctrl+c") {
            self.closing.set(true);
            return Handled::No;
        }
        if navigate(key, list) {
            return Handled::Yes;
        }
        let searching = self.searching.get();
        if key.is("ctrl+o") {
            self.switch_screen();
        } else if key.is("ctrl+f") {
            self.search();
        } else if key.is("esc") {
            if searching {
                self.searching.set(false);
            } else if list.info().selection != SelectionStage::None {
                list.clear_selection();
            } else if chat.assistant.is_busy() {
                chat.assistant.stop("Stopped");
            }
        } else if searching {
            if key.is("enter") || key.is("up") {
                list.previous_match();
            } else if key.is("down") {
                list.next_match();
            } else {
                return Handled::No;
            }
        } else if key.is("enter") {
            self.send(app.clone());
        } else if key.is("up") {
            self.recall(1);
        } else if key.is("down") {
            self.recall(-1);
        } else {
            return Handled::No;
        }
        Handled::Yes
    }

    fn send(self, app: AppHandle) {
        let Self { chat, .. } = self;
        let text = self.draft.with(|draft| draft.text().trim().to_owned());
        if text.is_empty() {
            return;
        }
        if chat.assistant.is_busy() {
            chat.notice.set("one answer at a time");
            return;
        }
        self.draft.update(|draft| draft.set_text(""));
        self.past.update(|past| {
            past.back = 0;
            past.sent.push(text.clone());
        });
        chat.feed.push_sealed(Entry::User(text));
        chat.list.to_end();
        chat.assistant.answer(app);
    }

    /// Goes `steps` back in what was sent.
    fn recall(self, steps: isize) {
        let draft = self.draft.with(|draft| draft.text().to_owned());
        let mut text = None;
        self.past.update(|past| {
            let back = past.back.checked_add_signed(steps);
            text = back.and_then(|back| past.step(back, &draft));
        });
        if let Some(text) = text {
            self.draft.update(|draft| draft.set_text(&text));
        }
    }

    fn run(self, command: Command, app: &AppHandle) {
        let Self { chat, .. } = self;
        match command {
            Command::Copy => match chat.assistant.last_answer() {
                Some(answer) => chat.copy(answer),
                None => chat.notice.set("no answer yet"),
            },
            Command::Search => self.search(),
            Command::Screen => self.switch_screen(),
            Command::Clear if chat.assistant.is_busy() => {
                chat.notice.set("not while it answers");
            }
            Command::Clear => chat.feed.clear(),
            Command::Quit => {
                self.closing.set(true);
                app.exit();
            }
        }
    }

    fn search(self) {
        // The terminal can search its own history; this searches ours.
        self.chat.screen.set_mode(Mode::Fullscreen);
        self.query.update(|query| query.set_text(""));
        self.searching.set(true);
    }

    fn switch_screen(self) {
        let Chat { screen, list, .. } = self.chat;
        self.searching.set(false);
        // Inline, what is selected would not show.
        list.clear_selection();
        screen.set_mode(match screen.mode() {
            Mode::Inline => Mode::Fullscreen,
            Mode::Fullscreen => Mode::Inline,
        });
    }

    /// What there is to say about the conversation as it is shown.
    fn news(self, info: &ListInfo) -> &'static str {
        let notice = self.chat.notice.get();
        let is_fullscreen = self.chat.screen.mode() == Mode::Fullscreen;
        match info.selection {
            _ if !notice.is_empty() => notice,
            SelectionStage::Collecting => "collecting",
            SelectionStage::None if is_fullscreen && !info.at_end => "ctrl+end for the latest",
            _ => "",
        }
    }
}

/// The commands `draft` may be the beginning of.
fn matching(draft: &str) -> Vec<(&'static str, &'static str, Command)> {
    COMMANDS
        .into_iter()
        .filter(|(name, ..)| !draft.is_empty() && name.starts_with(draft))
        .collect()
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

fn framed(mark: &'static str, color: Color, input: Input, note: String) -> View {
    View::row()
        .border(BorderStyle::Round, Style::new().dim())
        .padding_x(1)
        .child(Text::new(mark).fg(color).bold().rigid())
        .child(input)
        .child(Text::new(note).dim().rigid())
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

enum Activity {
    None,
    Answering,
    Asking,
    Searching,
}

fn status(activity: &Activity, mode: Mode, news: &'static str) -> View {
    let other = match mode {
        Mode::Fullscreen => "ctrl+o inline",
        Mode::Inline => "ctrl+o fullscreen",
    };
    let waiting = Style::new().fg(Color::Yellow);
    let dot = |style: &Style| Element::from(Text::new("●").style(style.clone()));
    let ready = Style::new().fg(Color::Green);
    let (sign, state, style, hints) = match activity {
        Activity::None => (
            dot(&ready),
            "ready",
            ready,
            format!("{other}  ctrl+f search  ctrl+c quit"),
        ),
        Activity::Answering => (
            Spinner::new().style(waiting.clone()).into(),
            "answering",
            waiting,
            format!("esc stop  {other}  ctrl+f search"),
        ),
        Activity::Asking => (
            dot(&waiting),
            "waiting for you",
            waiting,
            "↑↓ choose  enter confirm  esc stop".to_owned(),
        ),
        Activity::Searching => (
            dot(&waiting),
            "searching",
            waiting,
            "↑ older  ↓ newer  esc close".to_owned(),
        ),
    };
    let state = View::row()
        .rigid()
        .gap(1)
        .child(sign)
        .child(Text::new(state).style(style));
    View::row()
        .padding_x(2)
        .gap(2)
        .justify(Justify::Between)
        .child(
            View::row()
                .rigid()
                .gap(2)
                .child(state)
                .child(Text::new(news).dim()),
        )
        .child(Text::new(hints).dim().wrap(Wrap::Truncate))
}
