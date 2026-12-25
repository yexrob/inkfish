//! What a terminal that rewraps its rows makes of a resized app: the bytes go
//! to a pane of a real tmux. Passes without checking anything where there is no
//! tmux.
#![cfg(unix)]

use std::cell::Cell;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;

use inkfish::testing::Harness;
use inkfish::{
    BorderStyle, Element, Feed, ItemId, List, Mode, Options, Scope, Screen, Style, Text, View,
    component,
};

const FRAME: Duration = Duration::from_millis(17);
/// Longer than an inline app waits for the size to hold still.
const SETTLED: Duration = Duration::from_millis(350);

struct Tmux {
    socket: String,
    /// The pane's terminal. What is written to it shows in the pane.
    pane: Option<File>,
    written: usize,
}

impl Tmux {
    fn open(name: &str, columns: u16, rows: u16) -> Option<Self> {
        if Command::new("tmux").arg("-V").output().is_err() {
            eprintln!("skipped: tmux is not installed");
            return None;
        }
        let mut tmux = Self {
            socket: format!("inkfish-{name}-{}", std::process::id()),
            pane: None,
            written: 0,
        };
        let (columns, rows) = (columns.to_string(), rows.to_string());
        let program = "stty raw -echo; printf '\\033]2;ready\\033\\\\'; exec sleep 600";
        tmux.run(&[
            "new-session",
            "-d",
            "-x",
            &columns,
            "-y",
            &rows,
            "sh",
            "-c",
            program,
        ]);
        tmux.wait_for("ready");
        let path = tmux.run(&["display-message", "-p", "#{pane_tty}"]);
        let pane = OpenOptions::new().write(true).open(path.trim());
        tmux.pane = Some(pane.expect("the pane has a terminal"));
        Some(tmux)
    }

    fn run(&self, arguments: &[&str]) -> String {
        let output = Command::new("tmux")
            .args(["-L", &self.socket, "-f", "/dev/null"])
            .args(arguments)
            .output()
            .expect("tmux runs");
        assert!(output.status.success(), "{arguments:?}: {output:?}");
        String::from_utf8(output.stdout).expect("tmux writes UTF-8")
    }

    /// Waits until the pane has the title, which it takes from the output.
    fn wait_for(&self, title: &str) {
        for _ in 0..1000 {
            if self.run(&["display-message", "-p", "#{pane_title}"]).trim() == title {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("tmux never got to {title}");
    }

    fn write(&mut self, output: &str) {
        self.written += 1;
        let title = format!("written {}", self.written);
        let pane = self.pane.as_mut().expect("opened");
        write!(pane, "{output}\x1b]2;{title}\x1b\\").expect("the pane is open");
        self.wait_for(&title);
    }

    fn resize(&self, columns: u16, rows: u16) {
        let (columns, rows) = (columns.to_string(), rows.to_string());
        self.run(&["resize-window", "-x", &columns, "-y", &rows]);
    }

    fn transcript(&self) -> String {
        self.run(&["capture-pane", "-p", "-S", "-"])
    }
}

impl Drop for Tmux {
    fn drop(&mut self) {
        let tmux = |arguments: &[&str]| {
            let mut tmux = Command::new("tmux");
            tmux.args(["-L", &self.socket]).args(arguments).output()
        };
        let path = tmux(&["display-message", "-p", "#{socket_path}"]);
        let _ = tmux(&["kill-server"]);
        // tmux leaves its socket behind.
        if let Some(path) = path.ok().and_then(|it| String::from_utf8(it.stdout).ok()) {
            let _ = std::fs::remove_file(path.trim());
        }
    }
}

/// A chat in the pane: finished questions, an answer that is being written,
/// and a box as wide as the screen.
struct Session {
    tmux: Tmux,
    harness: Harness,
    feed: Feed<String>,
    screen: Screen,
    answer: ItemId,
    questions: usize,
}

impl Session {
    fn open(name: &str, columns: u16, rows: u16, questions: usize) -> Option<Self> {
        let tmux = Tmux::open(name, columns, rows)?;
        let out = Rc::new(Cell::new(None));
        let root = component(chat, Chat(questions, out.clone()));
        let harness = Harness::new(columns, rows, Options::default(), root);
        let (feed, screen) = out.take().expect("rendered");
        let mut session = Self {
            tmux,
            harness,
            feed,
            screen,
            answer: feed.push(String::new()),
            questions,
        };
        session.advance(FRAME);
        Some(session)
    }

    /// Moves the clock and shows what the app wrote.
    fn advance(&mut self, time: Duration) -> String {
        self.harness.advance(time);
        let output = self.harness.take_output();
        if !output.is_empty() {
            self.tmux.write(&output);
        }
        output
    }

    fn answer(&mut self, text: &str) {
        self.feed
            .update(self.answer, |answer| *answer = text.into());
        self.advance(FRAME);
    }

    fn resize(&mut self, columns: u16, rows: u16) {
        self.tmux.resize(columns, rows);
        self.harness.resize(columns, rows);
    }

    /// Every question is there once and in order, and so is what follows.
    fn check(&self, end: &str) {
        let transcript = self.tmux.transcript();
        let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let questions = (0..self.questions).map(|n| format!("question-{n} "));
        let expected = words(&(questions.collect::<String>() + end));
        assert_eq!(words(&transcript), expected, "{transcript}");
    }
}

type Handles = Rc<Cell<Option<(Feed<String>, Screen)>>>;

#[derive(Clone)]
struct Chat(usize, Handles);

impl PartialEq for Chat {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

fn chat(cx: &mut Scope, Chat(questions, out): &Chat) -> Element {
    let questions = *questions;
    let feed = cx.use_feed(move || (0..questions).map(|n| format!("question-{n}")));
    out.set(Some((feed, cx.use_screen())));
    View::column()
        .child(List::new(feed, |_, text: &String| Text::new(text.clone())))
        .child(
            View::row()
                .border(BorderStyle::Classic, Style::new())
                .child(Text::new("ask").cursor(Some(0))),
        )
        .child("ready")
        .into()
}

/// The box as text.
fn asked(columns: usize) -> String {
    let edge = format!("+{}+", "-".repeat(columns - 2));
    format!("{edge} |ask | {edge} ready")
}

#[test]
fn a_narrower_terminal_keeps_one_copy_of_everything() {
    let Some(mut session) = Session::open("narrower", 60, 20, 40) else {
        return;
    };
    session.answer("one two three four five six seven eight nine ten eleven");
    session.resize(35, 20);
    session.advance(SETTLED);
    session.check(&format!(
        "one two three four five six seven eight nine ten eleven {}",
        asked(35)
    ));
}

#[test]
fn rows_that_were_longer_once_take_no_more_room() {
    let Some(mut session) = Session::open("shorter", 60, 20, 40) else {
        return;
    };
    // The answer grows into the rows of the box, which moves down.
    session.answer("a\nb\nc\nd");
    session.resize(35, 20);
    session.advance(SETTLED);
    session.check(&format!("a b c d {}", asked(35)));
}

#[test]
fn a_dragged_border_draws_one_frame_when_it_stops() {
    let Some(mut session) = Session::open("dragged", 60, 20, 40) else {
        return;
    };
    let mut answer = String::from("start");
    session.answer(&answer);
    for step in 1..=25 {
        session.resize(60 - step, 20);
        answer += &format!(" {step}");
        session
            .feed
            .update(session.answer, |text| text.clone_from(&answer));
        assert_eq!(session.advance(FRAME), "", "at step {step}");
    }
    assert_eq!(session.advance(SETTLED).matches("\x1b[?2026h").count(), 1);
    session.check(&format!("{answer} {}", asked(35)));
}

#[test]
fn a_terminal_that_shrinks_and_grows_back_is_drawn_again() {
    let Some(mut session) = Session::open("back", 60, 20, 40) else {
        return;
    };
    session.answer("a\nb\nc\nd\ne\nf");
    session.resize(60, 6);
    session.advance(FRAME);
    session.resize(60, 20);
    session.advance(SETTLED);
    session.check(&format!("a b c d e f {}", asked(60)));
    session.resize(60, 6);
    session.advance(SETTLED);
    session.resize(60, 9);
    session.advance(SETTLED);
    session.resize(60, 20);
    session.advance(SETTLED);
    session.check(&format!("a b c d e f {}", asked(60)));
}

#[test]
fn a_size_changed_in_fullscreen_leaves_no_gap_inline() {
    std::thread::scope(|scope| {
        for (questions, size) in [
            (40, (60, 34)),
            (40, (60, 9)),
            (40, (35, 26)),
            (3, (60, 34)),
            (3, (35, 7)),
        ] {
            scope.spawn(move || {
                let name = format!("away-{questions}-{}", size.1);
                let Some(mut session) = Session::open(&name, 60, 20, questions) else {
                    return;
                };
                session.answer("a\nb");
                session.screen.set_mode(Mode::Fullscreen);
                session.advance(FRAME);
                session.resize(size.0, size.1);
                session.advance(SETTLED);
                session.screen.set_mode(Mode::Inline);
                session.advance(SETTLED);
                session.check(&format!("a b {}", asked(size.0.into())));
                let transcript = session.tmux.transcript();
                assert!(!transcript.trim().contains("\n\n"), "{transcript}");
            });
        }
    });
}

/// The size changes when a frame has been written and tmux has not read it.
fn late(before: &str, after: &str, (columns, rows): (u16, u16)) -> Option<Session> {
    let name = format!("late-{columns}-{rows}");
    let mut session = Session::open(&name, 60, 20, 40)?;
    session.answer(before);
    let answer = session.answer;
    session.feed.update(answer, |answer| *answer = after.into());
    session.harness.advance(FRAME);
    let late = session.harness.take_output();
    assert!(!late.is_empty());
    session.tmux.resize(columns, rows);
    session.tmux.write(&late);
    session.harness.resize(columns, rows);
    session.advance(SETTLED);
    Some(session)
}

#[test]
fn a_frame_on_its_way_while_the_size_changes_erases_nothing_above() {
    let before = "one two three four five six seven eight nine\nten";
    let check = |size: (u16, u16)| {
        let after = format!("{before} eleven");
        let Some(session) = late(before, &after, size) else {
            return;
        };
        session.check(&format!("{after} {}", asked(size.0.into())));
        drop(session);
        // The box moves, and its rows wrap over each other.
        for more in ["eleven\ntwelve\nthirteen", "\n\n\n\n\n\nend"] {
            let after = format!("{before}{more}");
            let session = late(before, &after, size).expect("there is a tmux");
            let transcript = session.tmux.transcript();
            let questions = transcript
                .lines()
                .filter(|line| line.starts_with("question-"));
            assert_eq!(questions.count(), 40, "{after:?} at {size:?}: {transcript}");
        }
    };
    std::thread::scope(|scope| {
        for size in [(60, 12), (45, 20), (35, 12), (59, 19), (20, 14)] {
            scope.spawn(move || check(size));
        }
    });
}
