//! A chat with a scripted assistant that runs commands and edits files, in
//! the terminal's own scrollback or fullscreen.
//!
//! ```sh
//! cargo run --release --example next-chat --features next,markdown,highlight -- --history 100000
//! ```

mod assistant;
mod chat;
mod composer;
mod script;

use ink_rs::next::{Mode, Options, component, run};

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
