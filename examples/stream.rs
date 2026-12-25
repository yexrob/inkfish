//! Runs a command and shows its output while it comes, however long it gets.
//!
//! ```sh
//! cargo run --example stream -- cargo test
//! ```

use std::io::{BufRead, BufReader};
use std::process::Command;
use std::rc::Rc;

use ink_rs::{
    AppHandle, Element, Error, Feed, Handled, List, Mode, Options, Scope, Spinner, State, Text,
    View, component, run,
};

fn output(cx: &mut Scope, command: &Rc<[String]>) -> Element {
    let lines = cx.use_feed(Vec::<String>::new);
    let outcome = cx.use_state(|| None::<String>);
    let app = cx.use_app();
    let screen = cx.use_screen();

    let started = command.to_vec();
    cx.use_effect((), move || {
        std::thread::spawn(move || follow(&started, &app, lines, outcome));
    });

    let (sign, state) = match outcome.get() {
        None => (Spinner::new().into(), command.join(" ")),
        Some(outcome) => (Element::from("●"), outcome),
    };
    let status = View::row().gap(1).child(sign).child(state);
    let keys = Text::new("ctrl+o switch screens  ctrl+c quit").dim();
    View::column()
        .grow()
        .child(List::new(lines, |line: &String| Text::new(line.as_str())).scrollbar(true))
        .child(View::row().rigid().gap(3).child(status).child(keys))
        .focus(true)
        .on_key(move |key| {
            if !key.is("ctrl+o") {
                return Handled::No;
            }
            screen.set_mode(match screen.mode() {
                Mode::Inline => Mode::Fullscreen,
                Mode::Fullscreen => Mode::Inline,
            });
            Handled::Yes
        })
        .into()
}

/// Works on a thread of its own and has the app take in each line.
fn follow(command: &[String], app: &AppHandle, lines: Feed<String>, done: State<Option<String>>) {
    let result = (|| {
        let (reader, writer) = std::io::pipe()?;
        let mut child = Command::new(&command[0])
            .args(&command[1..])
            .stdout(writer.try_clone()?)
            .stderr(writer)
            .spawn()?;
        for line in BufReader::new(reader).lines() {
            let line = line?;
            app.update(move || _ = lines.push_sealed(line));
        }
        child.wait()
    })();
    let outcome = match result {
        Ok(status) => status.to_string(),
        Err(error) => error.to_string(),
    };
    app.update(move || done.set(Some(outcome)));
}

fn main() -> Result<(), Error> {
    let command: Rc<[_]> = std::env::args().skip(1).collect();
    if command.is_empty() {
        eprintln!("usage: stream COMMAND [ARGUMENT]...");
        std::process::exit(2);
    }
    run(component(output, command), Options::default())?;
    Ok(())
}
