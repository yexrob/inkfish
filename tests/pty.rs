//! Apps on a real terminal device, the chat example among them.
//! One executable serves as harness and fixture so Cargo builds both together.

#[path = "../examples/chat/assistant.rs"]
mod assistant;
#[path = "../examples/chat/chat.rs"]
mod chat;
#[path = "../examples/chat/composer.rs"]
mod composer;
#[path = "../examples/chat/script.rs"]
mod script;
#[path = "common/pty.rs"]
mod session;

use std::ffi::OsStr;
use std::io::{self, Write};
use std::process::{Command, Stdio};
#[cfg(unix)]
use std::sync::Arc;
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use inkfish::{Element, Handled, KeyPress, Mode, Options, Scope, Text, View, component, run};
#[cfg(unix)]
use inkfish::{Termination, set_termination};
use session::{Session, contents_with_scrollback};
#[cfg(unix)]
use signal_hook::consts::SIGTERM;

const FIXTURE: &str = "PTY_FIXTURE";
const ROWS: u16 = 20;
const COLUMNS: u16 = 80;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Case {
    name: &'static str,
    app: fn() -> Result,
    check: fn(&mut Terminal) -> Result,
    /// Runs it as a job of an interactive shell, which brings it back to the
    /// foreground when it stops.
    in_shell: bool,
}

impl Case {
    const fn new(
        name: &'static str,
        app: fn() -> Result,
        check: fn(&mut Terminal) -> Result,
    ) -> Self {
        Self {
            name,
            app,
            check,
            in_shell: false,
        }
    }

    #[cfg(unix)]
    const fn under_shell(mut self) -> Self {
        self.in_shell = true;
        self
    }
}

const CASES: &[Case] = &[
    Case::new(
        "a conversation moves between the screens and stays in the history",
        conversation,
        check_conversation,
    ),
    Case::new(
        "a child has the terminal to itself, then the app draws again",
        keys,
        check_child,
    ),
    Case::new(
        "a value comes back from the app, and the terminal as it was",
        keys_then_line,
        check_value,
    ),
    Case::new(
        "an error comes back from the app in fullscreen",
        keys_fullscreen,
        check_error,
    ),
    Case::new(
        "a panic gives the terminal back before it is reported",
        keys_fullscreen,
        check_panic,
    ),
    Case::new(
        "frames as high as the screen leave nothing in the history",
        full_height,
        check_full_height,
    ),
    Case::new(
        "without a terminal there is an error and no output",
        keys,
        check_pipe,
    ),
    #[cfg(unix)]
    Case::new(
        "Ctrl+Z hands the terminal to the shell and fg draws again",
        keys,
        check_job,
    )
    .under_shell(),
    #[cfg(unix)]
    Case::new(
        "Ctrl+Z does nothing where nobody could continue the app",
        keys,
        check_orphan,
    ),
    #[cfg(unix)]
    Case::new(
        "SIGTERM gives the terminal back before it ends the process",
        keys_fullscreen,
        check_terminated,
    ),
    #[cfg(unix)]
    Case::new(
        "an application takes SIGTERM itself",
        own_signals,
        check_own_signals,
    ),
];

struct Terminal {
    session: Session,
    parser: vt100::Parser,
    consumed: usize,
}

impl Terminal {
    fn open(case: &Case) -> Result<Self> {
        let executable = std::env::current_exe()?;
        let env = [(FIXTURE, case.name)];
        // By its number: bash can miss that a job it just started is the current one.
        let job = ["--norc", "--noprofile", "-i", "-c", "\"$0\"; fg %1"].map(OsStr::new);
        let session = if case.in_shell {
            let args = [&job[..], &[executable.as_os_str()]].concat();
            Session::spawn(OsStr::new("bash"), &args, &env, ROWS, COLUMNS)?
        } else {
            Session::spawn(executable.as_os_str(), &[], &env, ROWS, COLUMNS)?
        };
        Ok(Self {
            session,
            parser: vt100::Parser::new(ROWS, COLUMNS, 1000),
            consumed: 0,
        })
    }

    fn sync(&mut self) {
        let output = self.session.output();
        self.parser.process(&output[self.consumed..]);
        self.consumed = output.len();
    }

    fn send(&mut self, input: &str) -> Result {
        Ok(self.session.send(input.as_bytes())?)
    }

    /// Waits until the screen passes `done`.
    fn see(&mut self, what: &str, done: impl Fn(&vt100::Screen) -> bool) -> Result {
        let (parser, consumed) = (&mut self.parser, &mut self.consumed);
        let result = self.session.wait_for(|output| {
            parser.process(&output[*consumed..]);
            *consumed = output.len();
            done(parser.screen())
        });
        result.map_err(|error| {
            let screen = self.parser.screen().contents();
            format!("waiting for {what}: {error}\n{screen}").into()
        })
    }

    fn see_text(&mut self, text: &str) -> Result {
        self.see(text, |screen| screen.contents().contains(text))
    }

    /// The history and the screen once the app ended well.
    fn see_end(&mut self) -> Result<String> {
        let status = self.session.wait_exit()?;
        self.check_restored()?;
        let text = contents_with_scrollback(&mut self.parser);
        if !status.success() {
            return Err(format!("the app ended with {status:?}:\n{text}").into());
        }
        Ok(text)
    }

    /// Checks that a shell could go on from here.
    fn check_restored(&mut self) -> Result {
        self.sync();
        let screen = self.parser.screen();
        let has_mouse = screen.mouse_protocol_mode() != vt100::MouseProtocolMode::None;
        let left = [
            ("the alternate screen", screen.alternate_screen()),
            ("a hidden cursor", screen.hide_cursor()),
            ("bracketed paste", screen.bracketed_paste()),
            ("mouse reports", has_mouse),
        ];
        let left: Vec<_> = left
            .iter()
            .filter(|(_, on)| *on)
            .map(|(what, _)| what)
            .collect();
        if left.is_empty() {
            return Ok(());
        }
        let output = self.session.output();
        let last = String::from_utf8_lossy(&output[output.len().saturating_sub(600)..]);
        Err(format!("the terminal was left with {left:?} after {last:?}").into())
    }
}

fn conversation() -> Result {
    let root = component(chat::chat, 0);
    run(root, Options::default())?;
    Ok(())
}

fn check_conversation(terminal: &mut Terminal) -> Result {
    terminal.see_text("Ask anything")?;
    // Later turns get the short answer, but the first one runs a command.
    terminal.send("What broke?\r")?;
    terminal.see_text("answering")?;
    terminal.send("Take")?;
    terminal.see_text("Run this command?")?;
    // Nothing goes from a draft to the question, also after a pause in it.
    std::thread::sleep(Duration::from_millis(600));
    terminal.send(" 2\r")?;
    terminal.see_text("the question comes first")?;
    terminal.send(&"\x7f".repeat(6))?;
    terminal.send("1")?;
    terminal.see_text("› 1")?;
    terminal.send("\x7f\t")?;
    terminal.see_text("enter confirm")?;
    terminal.send("1")?;
    terminal.see_text("$ cargo test")?;
    terminal.send("\x0f")?;
    terminal.see("the alternate screen", vt100::Screen::alternate_screen)?;
    terminal.see_text("ctrl+o inline")?;
    terminal.session.resize(ROWS + 4, COLUMNS - 20)?;
    terminal
        .parser
        .screen_mut()
        .set_size(ROWS + 4, COLUMNS - 20);
    terminal.see_text("test layout::case_30")?;
    terminal.send("\x0f")?;
    terminal.see("the main screen", |screen| !screen.alternate_screen())?;
    // The patch before it is higher than the screen, so its heading only passes.
    terminal.see_text("What changed")?;
    terminal.send("Why?\r")?;
    terminal.see_text("one answer at a time")?;
    terminal.send("\x1b")?;
    terminal.see_text("Stopped")?;
    terminal.see_text("● ready")?;
    // What looks like a command goes out only when told that it is none.
    terminal.send("\x15/what\r")?;
    terminal.see_text("no such command")?;
    terminal.send("\x1b")?;
    terminal.see_text("ctrl+c clear")?;
    terminal.send("\r")?;
    terminal.see_text("▌ /what")?;
    terminal.send("\x1b")?;
    terminal.see_text("● ready")?;
    // What was not sent gives way to a command.
    terminal.send("\x15/q")?;
    terminal.see_text("leave the chat")?;
    terminal.send("\r")?;
    let history = terminal.see_end()?;
    // The second is Markdown: "1. `reflow` counts".
    for text in [
        "What broke?",
        "1. reflow counts",
        "$ cargo test",
        "case_00",
        "case_59",
        "± src/reflow.rs",
        "for grapheme in line.graphemes(true)",
    ] {
        let count = history.matches(text).count();
        if count != 1 {
            return Err(format!("{text:?} is {count} times in the history:\n{history}").into());
        }
    }
    for text in ["**", "Why?", "Run this command?", "/quit", "● ready"] {
        if history.contains(text) {
            return Err(format!("{text:?} was left behind:\n{history}").into());
        }
    }
    Ok(())
}

/// An app whose keys do what a case asks for.
fn key_app(cx: &mut Scope, (): &()) -> Element {
    let app = cx.use_app();
    let is_broken = cx.use_state(|| false);
    assert!(!is_broken.get(), "a broken component");
    let on_key = move |key: &KeyPress| {
        if key.is("q") {
            app.exit();
        } else if key.is("v") {
            app.exit_with("a value");
        } else if key.is("e") {
            app.exit_with_error("an error");
        } else if key.is("p") {
            is_broken.set(true);
        } else if key.is("s") {
            app.suspend_terminal(child).expect("not suspended yet");
        } else if key.is("t") {
            #[cfg(unix)]
            signal_hook::low_level::raise(SIGTERM).expect("a valid signal");
        } else {
            return Handled::No;
        }
        Handled::Yes
    };
    View::column()
        .focus(true)
        .on_key(on_key)
        .child("press a key")
        .into()
}

/// What a program does that knows nothing of the app: it reads a line.
fn child() {
    print!("what is your name? ");
    io::stdout().flush().expect("a terminal");
    let mut name = String::new();
    io::stdin().read_line(&mut name).expect("a terminal");
    println!("hello {}", name.trim());
}

fn keys() -> Result {
    run_keys(Options::default())
}

fn keys_fullscreen() -> Result {
    run_keys(Options {
        mode: Mode::Fullscreen,
        ..Options::default()
    })
}

fn keys_then_line() -> Result {
    keys()?;
    child();
    Ok(())
}

fn run_keys(options: Options) -> Result {
    let value = run(component(key_app, ()), options)?;
    match value.and_then(|value| value.downcast::<&str>().ok()) {
        Some(value) => println!("the app gave {value}"),
        None => println!("the app gave nothing"),
    }
    Ok(())
}

fn check_child(terminal: &mut Terminal) -> Result {
    terminal.see_text("press a key")?;
    terminal.send("s")?;
    terminal.see("the child's prompt", |screen| {
        screen.contents().contains("what is your name?") && !screen.hide_cursor()
    })?;
    // It is echoed only out of raw mode, and "s" would suspend again.
    terminal.send("sq\r")?;
    terminal.see("the app below", |screen| {
        let text = screen.contents();
        let end = text.split_once("what is your name? sq").map(|(_, end)| end);
        end.is_some_and(|end| end.contains("hello sq") && end.contains("press a key"))
    })?;
    terminal.send("q")?;
    terminal.see_end()?;
    Ok(())
}

fn check_value(terminal: &mut Terminal) -> Result {
    terminal.see_text("press a key")?;
    terminal.send("v")?;
    terminal.see_text("what is your name?")?;
    terminal.send("sq\r")?;
    let text = terminal.see_end()?;
    ["the app gave a value", "what is your name? sq", "hello sq"]
        .iter()
        .all(|part| text.contains(part))
        .then_some(())
        .ok_or_else(|| format!("no value or no echo:\n{text}").into())
}

fn check_error(terminal: &mut Terminal) -> Result {
    terminal.see_text("press a key")?;
    terminal.send("e")?;
    let status = terminal.session.wait_exit()?;
    terminal.check_restored()?;
    let text = contents_with_scrollback(&mut terminal.parser);
    (status.exit_code() == 1 && text.contains("an error"))
        .then_some(())
        .ok_or_else(|| format!("{status:?}, no error:\n{text}").into())
}

fn check_panic(terminal: &mut Terminal) -> Result {
    terminal.see("the alternate screen", |screen| {
        screen.alternate_screen() && screen.contents().contains("press a key")
    })?;
    terminal.send("p")?;
    let status = terminal.session.wait_exit()?;
    terminal.check_restored()?;
    // On the main screen, where it stays, and not as a staircase.
    let text = contents_with_scrollback(&mut terminal.parser);
    let message = text
        .lines()
        .any(|line| line.starts_with("a broken component"));
    (status.exit_code() == 101 && message)
        .then_some(())
        .ok_or_else(|| format!("{status:?}, no message:\n{text}").into())
}

fn full_height() -> Result {
    fn root(cx: &mut Scope, (): &()) -> Element {
        let app = cx.use_app();
        let (columns, rows) = cx.use_screen().size();
        let frame = cx.use_ticks(Duration::from_millis(60));
        cx.use_effect(frame >= 8, move || {
            if frame >= 8 {
                app.exit();
            }
        });
        let digit = frame.min(8).to_string();
        View::column()
            .height(rows)
            .child("top")
            .child(View::column().grow().child(format!("frame {digit}")))
            // Reaches the last cell of the screen, and changes it.
            .child(Text::new(digit.repeat(columns.into())))
            .into()
    }
    run(component(root, ()), Options::default())?;
    Ok(())
}

fn check_full_height(terminal: &mut Terminal) -> Result {
    let text = terminal.see_end()?;
    let last = "8".repeat(COLUMNS.into());
    let whole = ["top", "frame ", &last]
        .iter()
        .all(|part| text.matches(part).count() == 1);
    (whole && text.contains("frame 8"))
        .then_some(())
        .ok_or_else(|| format!("other frames than the last one:\n{text}").into())
}

/// Runs the app again, with pipes in place of the terminal.
fn check_pipe(terminal: &mut Terminal) -> Result {
    // The one in the terminal is only there to be ended.
    terminal.see_text("press a key")?;
    terminal.send("q")?;
    terminal.see_end()?;
    let output = Command::new(std::env::current_exe()?)
        .env(
            FIXTURE,
            "without a terminal there is an error and no output",
        )
        .stdin(Stdio::null())
        .output()?;
    let error = String::from_utf8_lossy(&output.stderr);
    (output.status.code() == Some(1)
        && output.stdout.is_empty()
        && error.contains("not a terminal"))
    .then_some(())
    .ok_or_else(|| format!("{output:?}").into())
}

#[cfg(unix)]
fn check_job(terminal: &mut Terminal) -> Result {
    terminal.see_text("press a key")?;
    terminal.session.send(b"\x1a")?;
    // `fg` names the job it brings back, below what the app left.
    terminal.see("the app below", |screen| {
        let text = screen.contents();
        text.split_once("\"$0\"").is_some_and(|(before, after)| {
            !before.contains("press a key") && after.contains("press a key")
        })
    })?;
    terminal.send("q")?;
    terminal.see_end()?;
    Ok(())
}

#[cfg(unix)]
fn check_orphan(terminal: &mut Terminal) -> Result {
    terminal.see_text("press a key")?;
    terminal.send("\x1a")?;
    std::thread::sleep(Duration::from_millis(300));
    terminal.send("q")?;
    terminal.see_end()?;
    Ok(())
}

#[cfg(unix)]
fn check_terminated(terminal: &mut Terminal) -> Result {
    terminal.see_text("press a key")?;
    terminal.send("t")?;
    let status = terminal.session.wait_exit()?;
    if status.signal().is_none() {
        return Err(format!("the app ended with {status:?}").into());
    }
    terminal.check_restored()
}

#[cfg(unix)]
fn own_signals() -> Result {
    set_termination(Termination::Application)?;
    let received = Arc::new(AtomicBool::new(false));
    signal_hook::flag::register(SIGTERM, received.clone())?;
    keys_fullscreen()?;
    // The app that ran must not have put anything in its place.
    println!("one: {}", received.swap(false, Ordering::SeqCst));
    signal_hook::low_level::raise(SIGTERM)?;
    println!("two: {}", received.load(Ordering::SeqCst));
    Ok(())
}

#[cfg(unix)]
fn check_own_signals(terminal: &mut Terminal) -> Result {
    terminal.see_text("press a key")?;
    terminal.send("t")?;
    // Together they would be one event with two characters.
    std::thread::sleep(Duration::from_millis(100));
    terminal.send("v")?;
    let text = terminal.see_end()?;
    ["the app gave a value", "one: true", "two: true"]
        .iter()
        .all(|part| text.contains(part))
        .then_some(())
        .ok_or_else(|| format!("the signal went elsewhere:\n{text}").into())
}

fn main() {
    if let Ok(name) = std::env::var(FIXTURE) {
        let case = CASES.iter().find(|case| case.name == name);
        if let Err(error) = (case.expect("a known case").app)() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    let filter = std::env::args().nth(1).filter(|arg| !arg.starts_with('-'));
    let mut failed = false;
    std::thread::scope(|scope| {
        let runs: Vec<_> = CASES
            .iter()
            .filter(|case| filter.as_ref().is_none_or(|f| case.name.contains(f)))
            .map(|case| {
                let run = || {
                    let mut terminal = Terminal::open(case).map_err(|e| e.to_string())?;
                    (case.check)(&mut terminal).map_err(|error| error.to_string())
                };
                (case.name, scope.spawn(run))
            })
            .collect();
        for (name, run) in runs {
            match run.join().expect("checks return errors") {
                Ok(()) => println!("ok - {name}"),
                Err(error) => {
                    failed = true;
                    println!("not ok - {name}\n{error}");
                }
            }
        }
    });
    if failed {
        std::process::exit(1);
    }
}
