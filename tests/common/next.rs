//! A terminal emulator that shows what an app of the next core writes.

// Not every test uses all of it.
#![allow(dead_code)]

use std::time::Duration;

use ink_rs::next::testing::Harness;
use ink_rs::next::{Element, Mode, Options};

pub struct Terminal {
    pub harness: Harness,
    pub parser: vt100::Parser,
    size: (u16, u16),
}

impl Terminal {
    pub fn new(columns: u16, rows: u16, mode: Mode, root: impl Into<Element>) -> Self {
        let options = Options {
            mode,
            ..Options::default()
        };
        let mut terminal = Self {
            harness: Harness::new(columns, rows, options, root),
            parser: vt100::Parser::new(rows, columns, 10_000),
            size: (columns, rows),
        };
        terminal.sync();
        terminal
    }

    /// Shows the app's output and returns it.
    pub fn sync(&mut self) -> String {
        let output = self.harness.take_output();
        self.parser.process(output.as_bytes());
        output
    }

    /// Ends the app; the terminal stays as it leaves it.
    pub fn finish(&mut self) {
        let nothing = Harness::new(1, 1, Options::default(), ());
        let output = std::mem::replace(&mut self.harness, nothing).finish();
        self.parser.process(output.as_bytes());
    }

    pub fn input(&mut self, bytes: &str) -> String {
        self.harness.input(bytes);
        self.sync()
    }

    pub fn act(&mut self, f: impl FnOnce()) -> String {
        f();
        // A request is served by one frame, and a search shows in the next.
        self.harness.advance(Duration::from_millis(50));
        self.sync()
    }

    pub fn resize(&mut self, columns: u16, rows: u16) {
        self.parser.screen_mut().set_size(rows, columns);
        self.size = (columns, rows);
        self.harness.resize(columns, rows);
        // Inline, the app waits for the size to hold still.
        self.harness.advance(Duration::from_millis(350));
        self.sync();
    }

    pub fn mouse(&mut self, button: u8, x: u16, y: u16, down: bool) -> String {
        let end = if down { 'M' } else { 'm' };
        self.input(&format!("\x1b[<{button};{};{}{end}", x + 1, y + 1))
    }

    pub fn rows(&self) -> Vec<String> {
        self.parser.screen().rows(0, self.size.0).collect()
    }

    pub fn row(&self, y: usize) -> String {
        self.rows()[y].clone()
    }

    /// The row and column of the first place that shows `text`.
    pub fn find(&self, text: &str) -> Option<(u16, u16)> {
        self.rows().iter().enumerate().find_map(|(y, row)| {
            let x = row[..row.find(text)?].chars().count();
            Some((x as u16, y as u16))
        })
    }

    /// History and screen, as someone scrolling back would read them.
    pub fn transcript(&mut self) -> Vec<String> {
        let (columns, rows) = self.size;
        self.parser.screen_mut().set_scrollback(usize::MAX);
        let mut above = self.parser.screen().scrollback();
        let mut output = Vec::new();
        while above > 0 {
            self.parser.screen_mut().set_scrollback(above);
            let count = above.min(usize::from(rows));
            output.extend(self.parser.screen().rows(0, columns).take(count));
            above -= count;
        }
        self.parser.screen_mut().set_scrollback(0);
        output.extend(self.rows());
        while output.last().is_some_and(String::is_empty) {
            output.pop();
        }
        output
    }
}
