//! The components of the next core, judged by what a terminal emulator shows.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use ink_rs::next::{
    Choice, Draft, Element, Feed, Handled, Input, KeyPress, List, Mode, Scope, Select, Spinner,
    State, Text, View, component,
};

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

const UP: &str = "\x1b[A";
const DOWN: &str = "\x1b[B";
const LEFT: &str = "\x1b[D";

/// What an app with an input box and a select did, and its draft.
#[derive(Clone, Default)]
struct Log {
    said: Rc<RefCell<Vec<String>>>,
    draft: Rc<RefCell<Option<State<Draft>>>>,
}

impl PartialEq for Log {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Log {
    fn say(&self, text: impl Into<String>) {
        self.said.borrow_mut().push(text.into());
    }

    fn take(&self) -> Vec<String> {
        self.said.take()
    }

    fn draft(&self) -> State<Draft> {
        self.draft.borrow().expect("the app has rendered")
    }
}

fn cursor(terminal: &Terminal) -> (u16, u16) {
    let (y, x) = terminal.parser.screen().cursor_position();
    (x, y)
}

fn prompt(cx: &mut Scope, (log, rows): &(Log, Option<u16>)) -> Element {
    let draft = cx.use_state(Draft::default);
    *log.draft.borrow_mut() = Some(draft);
    let mut input = Input::new(draft).placeholder("Ask");
    if let Some(rows) = rows {
        input = input.rows(*rows);
    }
    let log = log.clone();
    let on_key = move |key: &KeyPress| {
        if key.is("enter") {
            let mut sent = String::new();
            draft.update(|draft| sent = draft.take());
            log.say(sent);
        } else {
            log.say(format!("{:?}", key.code));
        }
        Handled::Yes
    };
    View::row()
        .on_key(on_key)
        .child(Text::new("> ").rigid())
        .child(input)
        .child(Text::new("!!").rigid())
        .into()
}

#[test]
fn an_input_box_grows_with_its_text_and_scrolls() {
    let log = Log::default();
    let mut terminal = Terminal::new(
        12,
        6,
        Mode::Inline,
        component(prompt, (log.clone(), Some(3))),
    );
    assert_eq!(terminal.row(0), "> Ask     !!");
    assert_eq!(cursor(&terminal), (2, 0));
    // Seven columns, and one for the cursor.
    terminal.input("abcdefg");
    assert_eq!(terminal.row(0), "> abcdefg !!");
    assert_eq!(cursor(&terminal), (9, 0));
    terminal.input("h ij");
    assert_eq!(terminal.rows()[..2], ["> abcdefg !!", "  h ij"]);
    terminal.input("\x1b\rk\nl");
    assert_eq!(terminal.rows()[..4], ["> h ij    !!", "  k", "  l", ""]);
    assert_eq!(cursor(&terminal), (3, 2));
    for _ in 0..3 {
        terminal.input(UP);
    }
    assert_eq!(terminal.rows()[..3], ["> abcdefg !!", "  h ij", "  k"]);
    assert_eq!(cursor(&terminal), (3, 0));
    assert!(log.take().is_empty());
    // What the box has no use for reaches the view around it.
    terminal.input(UP);
    terminal.input("\t");
    terminal.input("\r");
    assert_eq!(log.take(), ["Up", "Tab", "abcdefgh ij\nk\nl"]);
    assert_eq!(terminal.row(0), "> Ask     !!");
}

#[test]
fn an_input_box_for_one_line_keeps_to_it() {
    let log = Log::default();
    let mut terminal = Terminal::new(12, 6, Mode::Inline, component(prompt, (log.clone(), None)));
    terminal.input("\x1b[200~one\rtwo three\x1b[201~");
    assert_eq!(terminal.rows()[..2], ["> three   !!", ""]);
    log.draft()
        .with(|draft| assert_eq!(draft.text(), "one two three"));
    terminal.input(UP);
    terminal.input("\n");
    assert_eq!(log.take(), ["Up", "Text(\"j\")"]);
}

#[test]
fn a_click_in_an_input_box_puts_the_cursor_there() {
    let log = Log::default();
    let mut terminal = Terminal::new(
        12,
        6,
        Mode::Fullscreen,
        component(prompt, (log.clone(), Some(2))),
    );
    log.draft()
        .update(|draft| draft.set_text("one\ntwo\nthree"));
    terminal.act(|| ());
    assert_eq!(terminal.rows()[..2], ["> two     !!", "  three"]);
    let click = |terminal: &mut Terminal, x, y| {
        terminal.mouse(0, x, y, true);
        terminal.mouse(0, x, y, false);
        terminal.harness.advance(Duration::from_secs(1));
        terminal.sync();
        log.draft().with(Draft::cursor)
    };
    assert_eq!(click(&mut terminal, 4, 1), 10);
    assert_eq!(cursor(&terminal), (4, 1));
    // After the end of a line.
    assert_eq!(click(&mut terminal, 8, 0), 7);
    // Two keys at once, the second going by what the first one did.
    terminal.input(&format!("{LEFT}{UP}"));
    assert_eq!(log.draft().with(Draft::cursor), 2);
}

fn menu(cx: &mut Scope, (log, rows): &(Log, u16)) -> Element {
    let marked = cx.use_state(|| 0);
    let picked = log.clone();
    let choices = [
        Choice::new("Yes"),
        Choice::new("Always").hint("for cargo test"),
        "No".into(),
    ];
    let select = Select::new(marked, choices, move |at| picked.say(at.to_string()));
    let log = log.clone();
    View::column()
        .on_key(move |key| {
            log.say(format!("{:?}", key.code));
            Handled::Yes
        })
        .child(select.numbered().rows(*rows))
        .into()
}

#[test]
fn a_select_marks_and_picks() {
    let log = Log::default();
    let root = component(menu, (log.clone(), 2));
    let mut terminal = Terminal::new(30, 6, Mode::Fullscreen, root);
    let rows = |terminal: &Terminal| terminal.rows()[..3].to_vec();
    assert_eq!(
        rows(&terminal),
        ["❯ 1. Yes", "  2. Always  for cargo test", ""]
    );
    terminal.input(UP);
    assert_eq!(
        rows(&terminal),
        ["  2. Always  for cargo test", "❯ 3. No", ""]
    );
    terminal.input("\r");
    terminal.input(DOWN);
    terminal.input("\r");
    assert_eq!(rows(&terminal)[0], "❯ 1. Yes");
    terminal.input("2");
    assert_eq!(rows(&terminal)[1], "❯ 2. Always  for cargo test");
    // The hint is part of the choice.
    terminal.mouse(0, 20, 1, true);
    terminal.mouse(0, 20, 1, false);
    assert_eq!(log.take(), ["2", "0", "1", "1"]);
    terminal.input("4");
    terminal.input("x");
    assert_eq!(log.take(), ["Text(\"4\")", "Text(\"x\")"]);
}

/// An input box with suggestions that take the arrows and Enter.
fn suggestions(cx: &mut Scope, log: &Log) -> Element {
    let draft = cx.use_state(Draft::default);
    let marked = cx.use_state(|| 0);
    let text = draft.with(|draft| draft.text().to_owned());
    let names = ["/clear", "/copy", "/help"];
    let names = names.into_iter().filter(|name| name.starts_with(&text));
    let names: Vec<_> = names.filter(|_| !text.is_empty()).collect();
    let picked = names.clone();
    let menu = Select::new(marked, names, move |at| {
        draft.update(|draft| draft.set_text(picked[at]));
    })
    .focus(false);
    let log = log.clone();
    View::column()
        .on_key(move |key| {
            log.say(format!("{:?}", key.code));
            Handled::Yes
        })
        .child(Input::new(draft).on_key(menu.keys()))
        .child(menu)
        .into()
}

#[test]
fn a_select_can_serve_an_input_box() {
    let log = Log::default();
    let root = component(suggestions, log.clone());
    let mut terminal = Terminal::new(20, 6, Mode::Inline, root);
    terminal.input("\r");
    assert_eq!(log.take(), ["Enter"]);
    terminal.input("/c");
    assert_eq!(terminal.rows()[..4], ["/c", "❯ /clear", "  /copy", ""]);
    assert_eq!(cursor(&terminal), (2, 0));
    terminal.input(DOWN);
    terminal.input("\r");
    assert_eq!(terminal.rows()[..3], ["/copy", "❯ /copy", ""]);
    assert!(log.take().is_empty());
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
