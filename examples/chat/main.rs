//! A chat with a scripted assistant that runs commands and edits files, in
//! the terminal's own scrollback or fullscreen.
//!
//! ```sh
//! cargo run --release --example chat --features markdown,highlight -- --history 100000
//! ```
//!
//! While a question waits, keys go to the draft if there is one, until Tab.
//! Alt+Up and Alt+Down go from one of your messages to the next, Ctrl+F
//! searches, and Ctrl+D or Ctrl+C on an empty draft quits.

mod assistant;
mod chat;
mod composer;
mod script;

use inkfish::{Mode, Options, component, run};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut options = Options::default();
    let mut history = 0;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--fullscreen" => options.mode = Mode::Fullscreen,
            "--history" => history = args.next().ok_or("--history needs a number")?.parse()?,
            _ => return Err(format!("unknown argument {arg}").into()),
        }
    }
    run(component(chat::chat, history), options)?;
    Ok(())
}
