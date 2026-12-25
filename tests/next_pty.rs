//! The next core on a real terminal device, with the chat example as the app.
//! One executable serves as harness and fixture so Cargo builds both together.

#[path = "../examples/next-chat/assistant.rs"]
mod assistant;
#[path = "../examples/next-chat/chat.rs"]
mod chat;
#[path = "../examples/next-chat/composer.rs"]
mod composer;
#[path = "../examples/next-chat/script.rs"]
mod script;
#[path = "common/pty.rs"]
mod session;

use ink_rs::next::{Mode, Options, component, run};
use session::Session;

const FIXTURE: &str = "INK_RS_NEXT_FIXTURE";
const ROWS: u16 = 20;
const COLUMNS: u16 = 80;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Case {
    name: &'static str,
    app: fn() -> Result,
    check: fn(&mut Terminal) -> Result,
}

const CASES: &[Case] = &[
    Case {
        name: "a conversation moves between the screens and stays in the history",
        app: conversation,
        check: check_conversation,
    },
    #[cfg(unix)]
    Case {
        name: "SIGTERM gives the terminal back before it ends the process",
        app: terminated,
        check: check_terminated,
    },
];

struct Terminal {
    session: Session,
    parser: vt100::Parser,
    consumed: usize,
}

impl Terminal {
    fn open(case: &str) -> Result<Self> {
        let executable = std::env::current_exe()?;
        let env = [(FIXTURE, case)];
        Ok(Self {
            session: Session::spawn(executable.as_os_str(), &[], &env, ROWS, COLUMNS)?,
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

    /// Checks that a shell could go on from here.
    fn check_restored(&mut self) -> Result {
        self.sync();
        let screen = self.parser.screen();
        let clean = !screen.alternate_screen()
            && !screen.hide_cursor()
            && !screen.bracketed_paste()
            && screen.mouse_protocol_mode() == vt100::MouseProtocolMode::None;
        clean
            .then_some(())
            .ok_or_else(|| "the terminal was left in another mode".into())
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
    terminal.see_text("Run this command?")?;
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
    terminal.see_text("± src/reflow.rs")?;
    terminal.see_text("What changed")?;
    terminal.send("Why?\r")?;
    terminal.see_text("one answer at a time")?;
    terminal.send("\x1b")?;
    terminal.see_text("Stopped")?;
    terminal.see_text("● ready")?;
    // What was not sent gives way to a command.
    terminal.send("\x15/q")?;
    terminal.see_text("leave the chat")?;
    terminal.send("\r")?;
    let status = terminal.session.wait_exit()?;
    if !status.success() {
        return Err(format!("the app ended with {status:?}").into());
    }
    terminal.check_restored()?;
    let history = session::contents_with_scrollback(&mut terminal.parser);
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

#[cfg(unix)]
fn terminated() -> Result {
    use ink_rs::next::{Element, Handled, KeyPress, Scope, View};

    fn root(_: &mut Scope, (): &()) -> Element {
        View::column()
            .focus(true)
            .on_key(|_: &KeyPress| {
                let signal = signal_hook::consts::SIGTERM;
                signal_hook::low_level::raise(signal).expect("a valid signal");
                Handled::Yes
            })
            .child("press a key")
            .into()
    }
    let options = Options {
        mode: Mode::Fullscreen,
        ..Options::default()
    };
    run(component(root, ()), options)?;
    Ok(())
}

#[cfg(unix)]
fn check_terminated(terminal: &mut Terminal) -> Result {
    terminal.see_text("press a key")?;
    terminal.send("x")?;
    let status = terminal.session.wait_exit()?;
    if status.signal().is_none() {
        return Err(format!("the app ended with {status:?}").into());
    }
    terminal.check_restored()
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
                    let mut terminal = Terminal::open(case.name).map_err(|e| e.to_string())?;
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
