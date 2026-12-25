//! What is below the conversation: the box to type in, what takes its place
//! and the status line.

use inkfish::{
    AppHandle, BorderStyle, Choice, Color, Draft, Element, Handled, Input, Justify, KeyPress,
    ListInfo, Mode, Scope, Select, SelectionStage, Spinner, State, Style, Text, View, Wrap,
};

use crate::chat::{Chat, Entry};

const DRAFT_ROWS: u16 = 8;

#[derive(Clone, Copy, PartialEq)]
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

/// What to answer when the assistant asks to run a command.
#[derive(Clone, Copy, PartialEq)]
enum Answer {
    Once,
    Always,
    No,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Composer {
    pub chat: Chat,
}

/// What was sent or dropped before, to send again.
#[derive(Default)]
struct Past {
    sent: Vec<String>,
    /// How many of them back the draft is.
    back: usize,
    /// The draft from before going back.
    kept: String,
}

impl Past {
    fn push(&mut self, text: String) {
        self.back = 0;
        self.sent.push(text);
    }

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
    /// The mode a search began in, for as long as it goes on.
    search_from: State<Option<Mode>>,
    /// The command to run, of those the draft may mean.
    command: State<Option<Command>>,
    /// The draft that is no command, as Esc said, whatever it looks like.
    plain: State<String>,
    /// The answer to the assistant's question.
    answer: State<Option<Answer>>,
    /// Whether keys are for the draft and not for the question, as the last
    /// key said since it came up.
    writing: State<Option<bool>>,
    /// The app ends; only the conversation stays on the screen.
    closing: State<bool>,
}

pub fn composer(cx: &mut Scope, &Composer { chat }: &Composer) -> Element {
    let desk = Desk {
        chat,
        draft: cx.use_state(Draft::default),
        past: cx.use_state(Past::default),
        query: cx.use_state(Draft::default),
        search_from: cx.use_state(|| None),
        command: cx.use_state(|| None),
        plain: cx.use_state(String::new),
        answer: cx.use_state(|| None),
        writing: cx.use_state(|| None),
        closing: cx.use_state(|| false),
    };
    let app = cx.use_app();
    let query = if desk.is_searching() {
        desk.query.with(|query| query.text().to_owned())
    } else {
        String::new()
    };
    cx.use_effect(query.clone(), move || chat.list.search(query));
    cx.use_effect(chat.assistant.question(), move || desk.writing.set(None));
    let is_plain = desk.is_plain();
    let forget_plain = move || {
        if !is_plain {
            desk.plain.set(String::new());
        }
    };
    cx.use_effect(is_plain, forget_plain);

    if desk.closing.get() {
        return ().into();
    }
    let info = chat.list.info();
    let sender = app.clone();
    let (prompt, activity) = if desk.is_searching() {
        (desk.search_box(&info), Activity::Searching)
    } else if let Some(command) = chat.assistant.question() {
        let activity = if desk.is_writing() {
            Activity::Interrupted
        } else {
            Activity::Asking
        };
        (desk.permission(&command), activity)
    } else if chat.assistant.is_busy() {
        (desk.message_box(app), Activity::Answering)
    } else if !desk.draft.with(Draft::is_empty) {
        (desk.message_box(app), Activity::Drafting)
    } else {
        (desk.message_box(app), Activity::None)
    };
    View::column()
        .rigid()
        .on_key(move |key| desk.key(key, &sender))
        .on_paste(move |text| desk.paste(text))
        .child(prompt)
        .child(status(
            &activity,
            chat.screen.mode(),
            chat.notice.get(),
            desk.place(&info),
        ))
        .into()
}

impl Desk {
    fn message_box(self, app: AppHandle) -> View {
        let is_command = self.is_command();
        let commands = self.draft.with(|draft| matching(draft.text().trim_end()));
        let commands = if is_command { commands } else { Vec::new() };
        let is_open = !commands.is_empty();
        let choices = commands
            .iter()
            .map(|&(name, hint, command)| Choice::new(command, name).hint(hint));
        let run = move |command| {
            self.draft.update(|draft| draft.set_text(""));
            self.run(command, &app);
        };
        let menu = Select::new(self.command, choices, run).focus(false);
        let menu_keys = menu.keys();
        let before_key = move |key: &KeyPress| {
            if menu_keys(key) == Handled::Yes {
                return Handled::Yes;
            }
            if is_command && key.is("esc") {
                self.plain
                    .set(self.draft.with(|draft| draft.text().to_owned()));
                return Handled::Yes;
            }
            if is_open && key.is("tab") {
                let marked = self.command.with(|marked| *marked);
                let marked = commands
                    .iter()
                    .find(|(.., command)| Some(*command) == marked);
                let (name, ..) = marked.unwrap_or(&commands[0]);
                self.draft.update(|draft| draft.set_text(name));
                return Handled::Yes;
            }
            // Another draft has another best match.
            self.command.set(None);
            Handled::No
        };
        View::column()
            .children(is_open.then(|| View::column().padding_x(2).child(menu)))
            .child(self.draft_box(true, before_key))
    }

    /// Whether the draft looks like a command, and not like a path or a
    /// sentence.
    fn is_command(self) -> bool {
        self.draft.with(|draft| {
            let name = draft.text().trim_end().strip_prefix('/');
            name.is_some_and(|name| name.chars().all(|c| c.is_ascii_lowercase()))
        }) && !self.is_plain()
    }

    fn is_plain(self) -> bool {
        self.draft
            .with(|draft| self.plain.with(|plain| plain == draft.text()))
    }

    fn is_searching(self) -> bool {
        self.search_from.with(Option::is_some)
    }

    /// Whether keys are for the draft while a question waits. Until a key says
    /// otherwise, they are if there is one: people who stop to think in the
    /// middle of a sentence are not answering.
    fn is_writing(self) -> bool {
        self.writing
            .get()
            .unwrap_or_else(|| !self.draft.with(Draft::is_empty))
    }

    fn draft_box(self, focus: bool, before_key: impl Fn(&KeyPress) -> Handled + 'static) -> View {
        let before_key = move |key: &KeyPress| {
            self.chat.notice.set("");
            // The box would go to the next character.
            if key.is("ctrl+f") {
                self.search();
                return Handled::Yes;
            }
            before_key(key)
        };
        let input = Input::new(self.draft)
            .rows(DRAFT_ROWS)
            .placeholder("Ask anything, or / for commands")
            .focus(focus)
            .before_key(before_key);
        framed("› ", Color::Cyan, input, String::new())
    }

    fn search_box(self, info: &ListInfo) -> View {
        let input = Input::new(self.query).placeholder("Search the conversation");
        framed("/ ", Color::Yellow, input, matches(info))
    }

    /// The question, and below it what was being typed when it came up.
    fn permission(self, command: &str) -> View {
        let assistant = self.chat.assistant;
        let choices = [
            Choice::new(Answer::Once, "Yes"),
            Choice::new(Answer::Always, "Yes, and don't ask again"),
            Choice::new(Answer::No, "No"),
        ];
        let pick = move |answer| {
            self.answer.set(None);
            match answer {
                Answer::Once => assistant.allow(false),
                Answer::Always => assistant.allow(true),
                Answer::No => assistant.stop("Not allowed"),
            }
        };
        let is_writing = self.is_writing();
        let waiting = Style::new().fg(Color::Yellow);
        let mark = if is_writing {
            Style::new()
        } else {
            waiting.clone().bold()
        };
        let question = View::column()
            .guard()
            .border(BorderStyle::Round, waiting)
            .padding_x(1)
            .gap(1)
            .child(
                View::column()
                    .child(Text::new("Run this command?").bold())
                    .child(View::row().padding_x(2).child(command)),
            )
            .child(
                Select::new(self.answer, choices, pick)
                    .numbered()
                    .focus(!is_writing)
                    .mark_style(mark),
            );
        let before_key = move |key: &KeyPress| {
            // Also after the last character is deleted: more may come.
            self.writing.set(Some(!key.is("tab")));
            if key.is("tab") {
                Handled::Yes
            } else {
                Handled::No
            }
        };
        let has_draft = is_writing || !self.draft.with(Draft::is_empty);
        View::column()
            .child(question)
            .children(has_draft.then(|| self.draft_box(is_writing, before_key)))
    }

    /// Takes what is pasted while a question has the focus: it is no answer.
    fn paste(self, text: &str) -> Handled {
        self.draft.update(|draft| draft.insert(text));
        self.writing.set(Some(true));
        Handled::Yes
    }

    /// Takes what the box and the lists have no use for.
    fn key(self, key: &KeyPress, app: &AppHandle) -> Handled {
        let Self { chat, .. } = self;
        let list = chat.list;
        chat.notice.set("");
        if key.is("ctrl+c") {
            return self.back_out();
        }
        if navigate(key, chat) {
            return Handled::Yes;
        }
        let searching = self.is_searching();
        let is_asked = chat.assistant.question().is_some();
        if key.is("ctrl+o") {
            self.switch_screen();
        } else if key.is("ctrl+f") {
            self.search();
        } else if key.is("esc") {
            if searching {
                self.end_search();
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
        } else if is_asked && !self.is_writing() {
            // It takes the keys it knows; the rest are for the draft.
            let mut is_writing = key.is("tab");
            self.draft.update(|draft| is_writing |= draft.key(key));
            if is_writing {
                self.writing.set(Some(true));
            }
        } else if key.is("enter") {
            self.send(app.clone());
        } else if key.is("up") || key.is("ctrl+p") {
            self.recall(1);
        } else if key.is("down") || key.is("ctrl+n") {
            self.recall(-1);
        } else if key.is("ctrl+d") && self.draft.with(Draft::is_empty) && !chat.assistant.is_busy()
        {
            self.quit(app);
        } else {
            return Handled::No;
        }
        Handled::Yes
    }

    /// Ctrl+C: drops the draft, or else stops the answer, or else quits.
    fn back_out(self) -> Handled {
        let assistant = self.chat.assistant;
        if self.is_searching() {
            self.end_search();
        } else if !self.draft.with(Draft::is_empty) {
            self.draft.update(|draft| {
                let text = draft.take();
                self.past.update(|past| past.push(text));
            });
        } else if assistant.is_busy() {
            assistant.stop("Stopped");
        } else {
            self.closing.set(true);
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
        if chat.assistant.question().is_some() {
            chat.notice.set("the question comes first (tab)");
            return;
        }
        if self.is_command() {
            chat.notice.set("no such command (esc keeps it as text)");
            return;
        }
        if chat.assistant.is_busy() {
            chat.notice.set("one answer at a time");
            return;
        }
        self.draft.update(|draft| draft.set_text(""));
        self.past.update(|past| past.push(text.clone()));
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
            Command::Clear => {
                chat.feed.clear();
                // Inline, what the terminal has in its history stays there.
                chat.feed.push_sealed(Entry::Note("A new conversation"));
            }
            Command::Quit => self.quit(app),
        }
    }

    fn quit(self, app: &AppHandle) {
        self.closing.set(true);
        app.exit();
    }

    fn search(self) {
        if self.is_searching() {
            return;
        }
        let screen = self.chat.screen;
        self.search_from.set(Some(screen.mode()));
        self.query.update(|query| query.set_text(""));
        // The terminal can search its own history; this searches ours.
        screen.set_mode(Mode::Fullscreen);
    }

    fn end_search(self) {
        if let Some(mode) = self.search_from.get() {
            self.chat.screen.set_mode(mode);
            self.search_from.set(None);
        }
    }

    fn switch_screen(self) {
        let Chat { screen, list, .. } = self.chat;
        self.search_from.set(None);
        // Inline, what is selected would not show.
        list.clear_selection();
        screen.set_mode(match screen.mode() {
            Mode::Inline => Mode::Fullscreen,
            Mode::Fullscreen => Mode::Inline,
        });
    }

    /// What there is to say about the part of the conversation that shows.
    fn place(self, info: &ListInfo) -> &'static str {
        let is_fullscreen = self.chat.screen.mode() == Mode::Fullscreen;
        match info.selection {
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
        .filter(|(name, ..)| name.starts_with(draft))
        .collect()
}

fn navigate(key: &KeyPress, chat: Chat) -> bool {
    let list = chat.list;
    if key.is("pageup") {
        list.scroll_pages(-1.0);
    } else if key.is("pagedown") {
        list.scroll_pages(1.0);
    } else if key.is("ctrl+home") {
        list.to_start();
    } else if key.is("ctrl+end") {
        list.to_end();
    } else if key.is("alt+up") {
        chat.to_message(false);
    } else if key.is("alt+down") {
        chat.to_message(true);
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
    Drafting,
    Answering,
    Asking,
    /// A question came up while a draft was being written.
    Interrupted,
    Searching,
}

fn status(activity: &Activity, mode: Mode, notice: &'static str, place: &'static str) -> View {
    let other = match mode {
        Mode::Fullscreen => "ctrl+o inline",
        Mode::Inline => "ctrl+o fullscreen",
    };
    let waiting = Style::new().fg(Color::Yellow);
    let dot = |style: &Style| Element::from(Text::new("●").style(style.clone()));
    let ready = Style::new().fg(Color::Green);
    let (sign, state, style, hints) = match activity {
        Activity::Drafting => (
            dot(&ready),
            "ready",
            ready,
            format!("enter send  ctrl+c clear  {other}"),
        ),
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
        Activity::Interrupted => (
            dot(&waiting),
            "waiting for you",
            waiting,
            "tab answer  esc stop".to_owned(),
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
                .child(Text::new(if notice.is_empty() { place } else { notice }).dim()),
        )
        // What has just happened matters more, for as long as it is there.
        .children(
            notice
                .is_empty()
                .then(|| Text::new(hints).dim().wrap(Wrap::Truncate)),
        )
}
