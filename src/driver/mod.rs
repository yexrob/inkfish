//! The process's terminal: raw mode, input, signals, and giving it back.

use std::sync::mpsc;

use crate::handle::Wake;
pub use process::{Termination, TerminationLocked, set_termination};
pub use run::run;

mod environment;
mod process;
mod run;
mod stdin;
mod sys;

/// What reaches the loop of an app from other threads.
enum Message {
    Wake,
    Resize,
    Signal,
    /// The process stops once the sender is gone.
    #[cfg(unix)]
    Stop(mpsc::Sender<()>),
    #[cfg(unix)]
    Continue,
    Input(Vec<u8>),
    InputStarted,
    InputEnded,
}

#[derive(Clone)]
struct Sender(mpsc::Sender<Message>);

impl Sender {
    fn post(&self, message: Message) {
        // An app that has ended does not listen any more.
        let _ = self.0.send(message);
    }
}

impl Wake for Sender {
    fn wake(&self) {
        self.post(Message::Wake);
    }
}
