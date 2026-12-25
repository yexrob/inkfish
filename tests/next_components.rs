//! The components of the next core, judged by what a terminal emulator shows.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use ink_rs::next::{Element, Feed, List, Mode, Scope, Spinner, Text, View, component};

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

/// Texts in a list, and what is selected in it.
#[derive(Clone, Default)]
struct Texts {
    texts: Rc<RefCell<Vec<Text>>>,
    feed: Rc<RefCell<Option<Feed<Text>>>>,
    copied: Rc<RefCell<Vec<String>>>,
}

impl PartialEq for Texts {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Texts {
    fn open(&self, columns: u16, rows: u16, mode: Mode, texts: Vec<Text>) -> Terminal {
        fn show(cx: &mut Scope, texts: &Texts) -> Element {
            let feed = cx.use_feed(|| texts.texts.take());
            *texts.feed.borrow_mut() = Some(feed);
            let copied = texts.copied.clone();
            View::column()
                .grow()
                .child(
                    List::new(feed, |text: &Text| text.clone())
                        .on_select(move |text| copied.borrow_mut().push(text.to_owned())),
                )
                .into()
        }
        *self.texts.borrow_mut() = texts;
        Terminal::new(columns, rows, mode, component(show, self.clone()))
    }
}

#[test]
fn numbers_stand_beside_lines_and_are_no_part_of_them() {
    let source: Vec<_> = (0..30).map(|n| format!("line {n}")).collect();
    let source = source.join("\n") + "\none that is too long to fit\nlast";
    let texts = Texts::default();
    let text = Text::new(source).numbered(90);
    let mut terminal = texts.open(16, 6, Mode::Fullscreen, vec![text]);
    assert_eq!(
        terminal.rows(),
        [
            "118  line 28",
            "119  line 29",
            "120  one that is",
            "     too long to",
            "     fit",
            "121  last",
        ]
    );
    // From the first letter of one line, over numbers, to the end of another.
    terminal.mouse(0, 5, 1, true);
    terminal.mouse(32, 1, 2, true);
    terminal.mouse(32, 12, 2, true);
    terminal.mouse(0, 12, 2, false);
    assert_eq!(*texts.copied.borrow(), ["line 29\none that"]);
    let highlighted = |terminal: &Terminal, x| {
        let cell = terminal.parser.screen().cell(1, x).unwrap();
        cell.inverse() || cell.bgcolor() != vt100::Color::Default
    };
    assert!(highlighted(&terminal, 5));
    assert!(!highlighted(&terminal, 2));
}

#[test]
fn a_patch_shows_numbers_and_signs() {
    let patch = "@@ -9,3 +9,3 @@\n fn main() {\n-    old();\n+    new();\n }\n";
    let root = View::row().child(Text::patch(patch).unwrap());
    let terminal = Terminal::new(30, 5, Mode::Inline, root);
    let rows = terminal.rows();
    assert_eq!(
        rows[..4],
        [
            " 9   fn main() {",
            "10 -     old();",
            "10 +     new();",
            "11   }",
        ]
    );
    let color = |x, y| terminal.parser.screen().cell(y, x).unwrap().fgcolor();
    assert_eq!(color(3, 1), vt100::Color::Idx(1));
    assert_eq!(color(9, 1), vt100::Color::Idx(1));
    assert_eq!(color(9, 2), vt100::Color::Idx(2));
    assert_eq!(color(5, 0), vt100::Color::Default);
}

#[cfg(feature = "highlight")]
mod highlight {
    use super::*;

    /// The color, and whether it is dimmed.
    type Look = (vt100::Color, bool);

    const PLAIN: Look = (vt100::Color::Default, false);

    fn look(cell: &vt100::Cell) -> Look {
        (cell.fgcolor(), cell.dim())
    }

    fn color(terminal: &Terminal, text: &str) -> Look {
        let (x, y) = terminal.find(text).expect(text);
        look(terminal.parser.screen().cell(y, x).unwrap())
    }

    fn settle(terminal: &mut Terminal) -> String {
        terminal.harness.settle();
        terminal.sync()
    }

    #[test]
    fn code_shows_first_and_takes_its_colors_when_they_are_there() {
        let code = "/* a\ncomment */\nlet x = \"text\";\n1 + 1";
        let texts = Texts::default();
        let mut terminal = texts.open(
            20,
            8,
            Mode::Fullscreen,
            vec![
                Text::new(code).highlight("rust"),
                Text::new("true").highlight("src/config.toml"),
                Text::new("let y = 1;").highlight("no such language"),
            ],
        );
        assert!(terminal.find("comment").is_some());
        settle(&mut terminal);
        let comment = color(&terminal, "comment");
        assert_ne!(comment, PLAIN);
        assert_eq!(color(&terminal, "/* a"), comment);
        assert_ne!(color(&terminal, "\"text"), PLAIN);
        assert_ne!(color(&terminal, "\"text"), comment);
        assert_ne!(color(&terminal, "1 + 1"), PLAIN);
        assert_ne!(color(&terminal, "true"), PLAIN);
        assert_eq!(color(&terminal, "let y"), PLAIN);
        // What is open at the end of a line goes on when the text grows.
        let feed = texts.feed.borrow().unwrap();
        let mut code = "/* one\ntw".to_owned();
        let id = feed.push(Text::new(code.as_str()).highlight("rust"));
        terminal.act(|| ());
        settle(&mut terminal);
        code.push_str("o\nthree */ let");
        feed.update(id, |text| {
            *text = Text::new(code.as_str()).highlight("rust");
        });
        terminal.act(|| ());
        settle(&mut terminal);
        assert_eq!(color(&terminal, "two"), comment);
        assert_eq!(color(&terminal, "three"), comment);
        assert_ne!(color(&terminal, "let"), comment);
    }

    #[test]
    fn a_patch_starts_anew_at_each_place() {
        let patch = "@@ -1 +1 @@\n-/* old\n+/* new\n@@ -9 +9 @@\n-1\n+22\n";
        let text = Text::patch(patch).unwrap().highlight("rust");
        let mut terminal = Terminal::new(30, 6, Mode::Inline, View::row().child(text));
        settle(&mut terminal);
        assert_ne!(color(&terminal, "/* new"), color(&terminal, "22"));
        assert_ne!(color(&terminal, "22"), PLAIN);
    }

    #[test]
    fn what_goes_to_the_history_has_its_colors() {
        let code = |n| Text::new(format!("let x = {n}; // {n}\n").repeat(3)).highlight("rust");
        let texts = Texts::default();
        let mut terminal = texts.open(20, 6, Mode::Inline, (0..5).map(code).collect());
        settle(&mut terminal);
        let feed = texts.feed.borrow().unwrap();
        feed.push_sealed(code(5));
        terminal.act(|| ());
        settle(&mut terminal);
        terminal.finish();
        assert_eq!(terminal.transcript().len(), 6 * 4 - 1);
        terminal.parser.screen_mut().set_scrollback(usize::MAX);
        let mut above = terminal.parser.screen().scrollback();
        while above > 0 {
            terminal.parser.screen_mut().set_scrollback(above);
            let cell = |x| terminal.parser.screen().cell(0, x).unwrap();
            if cell(0).has_contents() {
                assert_ne!(look(cell(0)), PLAIN, "{above}");
                assert_ne!(look(cell(12)), PLAIN, "{above}");
            }
            above -= 1;
        }
    }

    #[test]
    fn an_app_that_ends_at_once_leaves_code_in_color() {
        let text = Text::new("let x = 1;").highlight("rust");
        let mut terminal = Terminal::new(20, 6, Mode::Inline, View::row().child(text));
        terminal.finish();
        assert_ne!(color(&terminal, "let"), PLAIN);
    }
}
