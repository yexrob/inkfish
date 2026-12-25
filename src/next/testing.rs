//! Runs apps without a terminal, on a clock the test moves.

use std::time::Duration;

use super::app::{App, Next};
use super::{Element, Options};
use crate::ColorLevel;
use crate::testing::TestTerminal;

/// An app on an in-memory terminal.
pub struct Harness {
    app: App,
    terminal: TestTerminal,
    now: Duration,
    read: usize,
}

impl Harness {
    /// Starts an app and draws its first frame.
    pub fn new(columns: u16, rows: u16, options: Options, root: impl Into<Element>) -> Self {
        let terminal = TestTerminal::new(columns, rows);
        let app = App::new(
            root.into(),
            Box::new(terminal.clone()),
            ColorLevel::TrueColor,
            options,
        );
        let mut harness = Self {
            app,
            terminal,
            now: Duration::ZERO,
            read: 0,
        };
        harness.advance(Duration::ZERO);
        harness
    }

    /// Feeds bytes as the terminal would send them, then lets the next frame
    /// come due.
    pub fn input(&mut self, bytes: &str) {
        self.app.input(bytes.as_bytes(), self.now);
        self.advance(Duration::from_millis(20));
    }

    /// Changes the size of the terminal and draws a frame for it.
    pub fn resize(&mut self, columns: u16, rows: u16) {
        self.terminal.resize(columns, rows);
        self.app.resized();
        self.advance(Duration::from_millis(20));
    }

    /// Moves the clock, taking every step that comes due on the way. Work
    /// that asks for no pause, such as a search, runs to its end.
    pub fn advance(&mut self, time: Duration) {
        let end = self.now + time;
        while let Next::At(due) = self.app.step(self.now) {
            if due > end {
                break;
            }
            self.now = self.now.max(due);
        }
        self.now = end;
        self.app.step(self.now);
    }

    /// The rows of the last frame, without styles.
    pub fn rows(&self) -> Vec<String> {
        self.app.rows()
    }

    /// What was written to the terminal since the last call.
    pub fn take_output(&mut self) -> String {
        let writes = self.terminal.writes();
        let output = writes[self.read..].concat();
        self.read = writes.len();
        output
    }

    /// Ends the app. Returns what it wrote on the way out.
    pub fn finish(mut self) -> String {
        self.take_output();
        let Self {
            app,
            terminal,
            read,
            ..
        } = self;
        let _ = app.finish();
        terminal.writes()[read..].concat()
    }
}
