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
        Self::on(terminal, ColorLevel::TrueColor, options, root)
    }

    /// Starts an app on this terminal, which shows so many colors, and draws
    /// its first frame.
    pub fn on(
        terminal: TestTerminal,
        level: ColorLevel,
        options: Options,
        root: impl Into<Element>,
    ) -> Self {
        let app = App::new(root.into(), Box::new(terminal.clone()), level, options);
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

    /// Changes the size of the terminal and tells the app, which draws for it
    /// as the clock moves.
    pub fn resize(&mut self, columns: u16, rows: u16) {
        self.terminal.resize(columns, rows);
        self.app.resized(self.now);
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

    /// Waits until the pictures on the screen are decoded and the code on it
    /// has its colors, which takes real time, and draws them.
    pub fn settle(&mut self) {
        while self.app.is_preparing() {
            std::thread::sleep(Duration::from_millis(1));
            self.advance(Duration::from_millis(20));
        }
    }

    /// Whether the app is done, having been asked to exit.
    pub fn has_ended(&mut self) -> bool {
        matches!(self.app.step(self.now), Next::Exit)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::next::{Handled, Scope, View, component};

    #[test]
    fn a_frame_that_is_due_before_the_signal_comes_is_not_drawn_for_the_old_size() {
        fn app(cx: &mut Scope, (): &()) -> Element {
            let (columns, _) = cx.use_screen().size();
            let keys = cx.use_state(|| 0);
            View::row()
                .focus(true)
                .on_key(move |_| {
                    keys.set(keys.get() + 1);
                    Handled::Yes
                })
                .child(format!("{} at {columns}", keys.get()))
                .into()
        }
        let mut harness = Harness::new(40, 10, Options::default(), component(app, ()));
        assert_eq!(harness.rows(), ["0 at 40"]);
        harness.take_output();
        harness.terminal.resize(20, 10);
        harness.input("x");
        assert_eq!(harness.take_output(), "");
        harness.advance(Duration::from_millis(350));
        assert_eq!(harness.rows(), ["1 at 20"]);
    }

    #[test]
    fn the_start_of_a_paste_is_forgotten_with_the_terminal() {
        fn app(cx: &mut Scope, (): &()) -> Element {
            let typed = cx.use_state(String::new);
            View::row()
                .focus(true)
                .on_key(move |key| {
                    typed.update(|typed| typed.push_str(key.text().unwrap_or_default()));
                    Handled::Yes
                })
                .child(format!("typed {}", typed.get()))
                .into()
        }
        let mut harness = Harness::new(40, 10, Options::default(), component(app, ()));
        harness.input("a\x1b[200~half");
        harness.app.suspend();
        harness.app.resume();
        harness.input("b");
        assert_eq!(harness.rows(), ["typed ab"]);
    }
}
