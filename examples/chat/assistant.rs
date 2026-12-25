//! Plays the script. Stands in for a model that streams its answer and for
//! the tools it uses.

use std::sync::{Arc, mpsc};
use std::time::Duration;

use ink_rs::{AppHandle, Feed, ItemId, Markdown, Scope, State};

use crate::chat::Entry;
use crate::script::{self, Event};

/// All of it is state, so every copy is the same assistant.
#[derive(Clone, Copy, PartialEq)]
pub struct Assistant {
    feed: Feed<Entry>,
    /// Goes away when the turn is over, which stops the thread that plays it.
    turn: State<Option<Arc<()>>>,
    turns: State<usize>,
    /// The entry being written.
    open: State<Option<ItemId>>,
    last_answer: State<Option<ItemId>>,
    question: State<Option<Question>>,
    /// Whether commands may run without a question.
    trusted: State<bool>,
}

/// A command that waits for permission.
#[derive(Clone)]
struct Question {
    command: String,
    allow: mpsc::Sender<()>,
}

impl Assistant {
    pub fn new(cx: &mut Scope, feed: Feed<Entry>) -> Self {
        Self {
            feed,
            turn: cx.use_state(|| None),
            turns: cx.use_state(|| 0),
            open: cx.use_state(|| None),
            last_answer: cx.use_state(|| None),
            question: cx.use_state(|| None),
            trusted: cx.use_state(|| false),
        }
    }

    pub fn is_busy(self) -> bool {
        self.turn.with(Option::is_some)
    }

    /// The command that waits for permission.
    pub fn question(self) -> Option<String> {
        self.question
            .with(|question| question.as_ref().map(|question| question.command.clone()))
    }

    /// The last answer, as Markdown.
    pub fn last_answer(self) -> Option<String> {
        self.feed
            .with(self.last_answer.get()?, |entry| match entry {
                Entry::Answer(answer) => Some(answer.source()),
                _ => None,
            })?
    }

    /// Lets the command run, and with `always` all that come after it.
    pub fn allow(self, always: bool) {
        if let Some(question) = self.question.get() {
            // The thread is gone if the turn is over.
            let _ = question.allow.send(());
        }
        self.question.set(None);
        if always {
            self.trusted.set(true);
            let note = "Commands run without asking from now on";
            self.feed.push_sealed(Entry::Note(note));
        }
    }

    /// Ends the turn early.
    pub fn stop(self, why: &'static str) {
        self.end_turn();
        self.feed.push_sealed(Entry::Note(why));
    }

    /// Answers what was sent last.
    pub fn answer(self, app: AppHandle) {
        let turn = Arc::new(());
        let alive = Arc::downgrade(&turn);
        self.turn.set(Some(turn));
        let script = script::answer(self.turns.get());
        self.turns.update(|turns| *turns += 1);
        std::thread::spawn(move || {
            let act = |f: Box<dyn FnOnce() + Send>| {
                let alive = alive.clone();
                app.update(move || {
                    // The turn may have ended since.
                    if alive.strong_count() > 0 {
                        f();
                    }
                });
            };
            for (pause, event) in script {
                std::thread::sleep(Duration::from_millis(pause));
                if alive.strong_count() == 0 {
                    return;
                }
                if let Event::Ask(command) = event {
                    let (allow, allowed) = mpsc::channel();
                    act(Box::new(move || self.ask(Question { command, allow })));
                    if allowed.recv().is_err() {
                        return;
                    }
                } else {
                    act(Box::new(move || self.take(event)));
                }
            }
            act(Box::new(move || self.end_turn()));
        });
    }

    fn ask(self, question: Question) {
        self.end_entry();
        if self.trusted.get() {
            let _ = question.allow.send(());
        } else {
            self.question.set(Some(question));
        }
    }

    fn take(self, event: Event) {
        match event {
            Event::Say(text) => {
                let is_written = self.write(|entry| match entry {
                    Entry::Answer(answer) => {
                        answer.push(&text);
                        true
                    }
                    _ => false,
                });
                if is_written != Some(true) {
                    let mut answer = Markdown::new();
                    answer.push(&text);
                    let id = self.begin(Entry::Answer(answer));
                    self.last_answer.set(Some(id));
                }
            }
            Event::Run(line) => {
                let output = String::new();
                self.begin(Entry::Command { line, output });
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
            Event::Edit { file, patch } => {
                self.begin(Entry::Edit { file, patch });
            }
            Event::Ask(_) => unreachable!("goes to `ask`"),
        }
    }

    fn begin(self, entry: Entry) -> ItemId {
        self.end_entry();
        let id = self.feed.push(entry);
        self.open.set(Some(id));
        id
    }

    fn write<R>(self, f: impl FnOnce(&mut Entry) -> R) -> Option<R> {
        self.feed.update(self.open.get()?, f)
    }

    fn end_entry(self) {
        self.write(|entry| {
            if let Entry::Answer(answer) = entry {
                answer.finish();
            }
        });
        if let Some(id) = self.open.get() {
            self.feed.seal(id);
            self.open.set(None);
        }
    }

    fn end_turn(self) {
        self.end_entry();
        self.question.set(None);
        self.turn.set(None);
    }
}
