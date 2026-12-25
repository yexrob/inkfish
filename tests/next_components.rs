//! The components of the next core, judged by what a terminal emulator shows.

use std::time::Duration;

use ink_rs::next::{Mode, Spinner, View};

#[path = "common/next.rs"]
mod terminal;

use terminal::Terminal;

#[test]
fn a_spinner_turns_with_the_clock_and_only_while_it_is_there() {
    let spinner = Spinner::new().frames(&["a", "b", "c"], Duration::from_millis(100));
    let root = View::row().gap(1).child(spinner).child("working");
    let mut terminal = Terminal::new(20, 3, Mode::Inline, root);
    let after = |terminal: &mut Terminal, millis| {
        terminal.harness.advance(Duration::from_millis(millis));
        terminal.sync();
        terminal.row(0)
    };
    assert_eq!(terminal.row(0), "a working");
    assert_eq!(after(&mut terminal, 90), "a working");
    assert_eq!(after(&mut terminal, 20), "b working");
    assert_eq!(after(&mut terminal, 100), "c working");
    assert_eq!(after(&mut terminal, 400), "a working");
}
