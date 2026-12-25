//! Markdown, judged by what a terminal emulator shows.

use std::cell::Cell;
use std::rc::Rc;

use inkfish::{
    Color, Element, Feed, ItemId, List, Markdown, MarkdownTheme, Mode, Scope, Style, View,
    component,
};

#[path = "common/terminal.rs"]
mod terminal;

use terminal::Terminal;

const ANSWER: &str = include_str!("common/answer.md");

/// Documents whose blocks end and nest in different ways, most of them from
/// the tests of eink-rs.
const DOCUMENTS: &[&str] = &[
    "# ATX\n\nSetext\n===\n\nUnicode 界 e\u{301} 👩‍💻: *em*, **strong**, ~~strike~~, `code`, [link](https://example.com).\n",
    "- one\n- two\n- three\n",
    "    code with spaces  \n    next  \n\nparagraph\n",
    "- item\n\n      code with spaces  \n\n- next\n",
    "- one\n\n- two\n\n- three\n",
    "- one\n- two\n\n- three\n- four\n",
    "- one\n  - two\n    - three\n  - four\n- five\n",
    "- [x] done\n- [ ] open\n",
    "8. eight\n9. nine\n1. ten\n1. eleven\n",
    "1. one\n1. two\n1. three\n",
    "- one\n- two\n\n* three\n* four\n",
    "Steps:\n- a\n- b\n",
    "# Heading\n1. a\n",
    "1. a\n- b\n",
    "- paragraph\n\n  second paragraph\n\n  ```rust\n  let x = 1;\n  ```\n\n- next\n",
    "```rust\n/* multi\nline */\nfn main() {}\n```\n\n```typescript\nconst x: string = `a\nb`;\n```\n",
    "before\n\n```\none\n\ntwo\n```\n\nafter\n",
    "~~~rust\nfn main() {}\n~~~~~\n",
    "```not-a-language\nfirst\n\nlast\n```\n",
    "before\n\n```rust\r\nlet x = 1;\r\n```\r\n\r\nafter\n",
    "- \n- x\n\n    indented\n\nparagraph\n",
    "  ```\n\ttext\n  ```\n",
    "  ```rust\n  fn main() {}\n x\n  `````\n",
    "````\n```\nx\n`````\n",
    "```\n```\n\n```rust\n```\n",
    "```rust\nlet x = 1;",
    "> ```rust\n> fn main() {}\n> ```\n",
    "| left | center | right |\n|:---|:---:|---:|\n| a | b | c |\n| wider | d | e |\n",
    "> quote\n>\n> > nested\n\n> [!NOTE]\n> alert\n\nA note[^1].\n\n[^1]: footnote\n\n<div>\nhtml\n</div>\n\n---\n",
    "[ref]: https://example.com\n\n# Heading\n\nA [reference][ref].\n\nAnother [ref].\n",
    "- a\n\n  - b\n\n    paragraph\n\n    - c\n\n  ending\n- d\n",
    "1. a\n   ```rust\n   x\n   ```\n2. b\n",
    "1. a\n   ```\n   x\n   ```\n   tail\n2. b\n",
    "1. a\n   ```\n   x\n   ```\n   tail\n2.5x\n",
    "- a\n\n  ```rust\n  x\n  ```\n\n  tail\n- b\n",
    "- ```rust\n  x\n  ```\n",
    "- ```\n  ```\n",
    "- a\n  - b\n    ```rust\n    x\n    ```\n  - c\n- d\n",
    "10. a\n    ```\n    x\n    ```\n",
    "- a\n  ```rust\n  let x = 1;\n  ```\n  between\n  ```not-a-language\n  x\n  ```\n  tail\n",
    "- a\n  ```rust\n  x\n\n- b\n",
    "- a\n  ```\n  x\n  ```\n  more\nlazy\n",
    "- a\n> ```\n> x\n> ```\n",
    "- a\n  > ```\n  > x\n  > ```\n",
    "-\ta\n\t```rust\n\tx\n\t```\n",
    "- a\n  \t```rust\n  \tx\n  \t```\n",
    "- a\n  ```rust\n  let x = 1;",
    "- [x] done\n  ```rust\n  x\n  ```\n  tail\n- [ ] next\n",
    "- [ ] ```rust\n  x\n  ```\n",
    "- a\n  9. b\n     - c\n       ```rust\n       x\n       ```\n     - d\n  1. e\n- f\n",
    "- a\n  ```\n  ```\n  ```rust\n  ```\n- b\n",
    "- ```\n  x\n  ```\n- b\n",
    "- ```\n  ```\n- ```\n  ```\n",
    "- a\n  - ```rust\n    x\n    ```\n  - c\n- d\n",
    "3. a\n    ```rust\n    x\n    ```\n1. b\n",
    "- a\n    ```rust\n    x\n    ```\n",
    "- a\n  - b\n    ```\n    x\n    ```\n    tail\nlazy\n- c\n",
    "- a\n  ```rust\n  x\n  ```\n\n  > quote\n\n  - child\n\n    text\n- b\n",
    "- a\n  ```rust\n  x\n  ```\n  \t```rust\n  \tx\n  \t```\n",
    "- a\n  ```rust\n\tlet x = 1;\n  ```\n",
    "- a\n\n  9. b\n     - c\n       - d\n         ```rust\n         x\n         ```\n       - e\n     - f\n  1. g\n- h\n",
    "- - ```rust\n    x\n    ```\n  - c\n- d\n",
    "- - ```\n    ```\n",
    "- ```not-a-language\n  x\n  ```\n",
    "- a\n  ```rust\n  界",
    "- a\n  ```rust\n  x\n  ```\n  -\tb\n    ```rust\n    x\n    ```\n",
    "- ```\n  ```\n  tail\n",
    "- ```\n  ```\n\n  tail\n",
    "- ```\n  ```\n  ```rust\n  x\n  ```\n",
    "- a\n  ```\n  x\n  ```\n  \t```\n  \t-\tfoo\n  \t\tfoo\n  \t```\n\n      \tfoo\n\n  tail\n",
];

type Place = (Feed<Markdown>, ItemId);

/// A document in a feed, as an app shows an answer.
#[derive(Clone, Default)]
struct Answer {
    item: Rc<Cell<Option<Place>>>,
    theme: Option<Rc<MarkdownTheme>>,
}

impl PartialEq for Answer {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Answer {
    fn open(&self, columns: u16, rows: u16, mode: Mode) -> Terminal {
        fn show(cx: &mut Scope, answer: &Answer) -> Element {
            let feed = cx.use_feed(Vec::new);
            cx.use_memo((), || {
                let id = feed.push(Markdown::new());
                answer.item.set(Some((feed, id)));
            });
            let theme = answer.theme.clone();
            View::column()
                .grow()
                .child(List::new(
                    feed,
                    move |_, document: &Markdown| match &theme {
                        Some(theme) => document.view_in(theme),
                        None => document.view(),
                    },
                ))
                .into()
        }
        Terminal::new(columns, rows, mode, component(show, self.clone()))
    }

    fn change(&self, terminal: &mut Terminal, f: impl FnOnce(&mut Markdown)) -> String {
        let (feed, id) = self.item.get().expect("open");
        terminal.act(|| {
            feed.update(id, f);
        })
    }

    fn end(&self, terminal: &mut Terminal) {
        let (feed, id) = self.item.get().expect("open");
        terminal.act(|| {
            feed.update(id, Markdown::finish);
            feed.seal(id);
        });
        terminal.harness.settle();
        terminal.sync();
    }
}

/// What remains in a terminal of a document that arrives in `pieces`.
fn written<'a>(pieces: impl Iterator<Item = &'a str>, columns: u16) -> Vec<String> {
    let answer = Answer::default();
    let mut terminal = answer.open(columns, 12, Mode::Inline);
    for piece in pieces {
        answer.change(&mut terminal, |document| document.push(piece));
    }
    answer.end(&mut terminal);
    terminal.transcript()
}

/// `source` cut after every so many characters.
fn cut(source: &str, every: usize) -> impl Iterator<Item = &str> {
    let mut rest = source;
    std::iter::from_fn(move || {
        let at = rest
            .char_indices()
            .nth(every)
            .map_or(rest.len(), |(at, _)| at);
        let (piece, after) = rest.split_at(at);
        rest = after;
        (!piece.is_empty()).then_some(piece)
    })
}

fn check(source: &'static str, columns: u16, cut: impl Fn(&'static str) -> Vec<&'static str>) {
    let whole = written([source].into_iter(), columns);
    let pieces = written(cut(source).into_iter(), columns);
    assert_eq!(pieces, whole, "{source}");
}

#[test]
fn single_characters_add_up_to_the_document() {
    for source in DOCUMENTS {
        check(source, 60, |source| cut(source, 1).collect());
    }
}

#[test]
fn pieces_add_up_to_the_document() {
    for source in DOCUMENTS {
        check(source, 60, |source| cut(source, 3).collect());
        check(source, 24, |source| cut(source, 17).collect());
        check(source, 24, |source| source.split_inclusive('\n').collect());
    }
}

#[test]
fn a_long_answer_in_small_pieces_adds_up() {
    check(ANSWER, 60, |source| cut(source, 11).collect());
}

#[test]
fn a_long_answer_in_lines_adds_up() {
    check(ANSWER, 80, |source| source.split_inclusive('\n').collect());
}

/// What a terminal shows of a whole document.
fn shown(source: &str, columns: u16) -> Vec<String> {
    written([source].into_iter(), columns)
}

#[test]
fn blocks_look_like_what_they_are() {
    let source = "# Title\nText with **bold** and `code`,\\\nand a [link](https://a.b).\n\n\
        3. three\n4. four\n\n   more\n\n   ```sh\n   ls\n   ```\n- bullet\n  - inner\n    \
        1. deep\n    2. deeper\n- [x] done\n- [ ] open\n\n---\n> quote\n>\n> - in it\n\n\
        > [!WARNING]\n> Hot.\n\n![a picture](p.png) <kbd>x</kbd>[^1]\n\n[^1]: A note.\n\n\
        <div>\n  html\n</div>";
    assert_eq!(
        shown(source, 30),
        [
            "Title",
            "",
            "Text with bold and code,",
            "and a link.",
            "",
            "3. three",
            "4. four",
            "",
            "   more",
            "",
            "   sh",
            "     ls",
            "",
            "• bullet",
            "  ◦ inner",
            "    1. deep",
            "    2. deeper",
            "[x] done",
            "[ ] open",
            "",
            "──────────────────────────────",
            "",
            "▎ quote",
            "▎",
            "▎ • in it",
            "",
            "▎ Warning",
            "▎ Hot.",
            "",
            "[a picture] <kbd>x</kbd>[^1]",
            "",
            "[^1] A note.",
            "",
            "<div>",
            "  html",
            "</div>",
        ]
    );
}

#[test]
fn the_columns_of_a_table_line_up_and_share_the_width() {
    let source = "| Name | Size | What it is |\n|:--|--:|:-:|\n\
        | a | 1 | several words that do not fit |\n| long name | 22 | one<br>two |\n| short |\n";
    assert_eq!(
        shown(source, 60),
        [
            "Name       Size            What it is",
            "─────────  ────  ─────────────────────────────",
            "a             1  several words that do not fit",
            "long name    22               one",
            "                              two",
            "short",
        ]
    );
    assert_eq!(
        shown(source, 30),
        [
            "Name       Size    What it is",
            "─────────  ────  ─────────────",
            "a             1  several words",
            "                 that do not",
            "                 fit",
            "long name    22       one",
            "                      two",
            "short",
        ]
    );
}

#[test]
fn finished_parts_reach_the_history_while_the_rest_is_written() {
    for (before, line, last) in [
        // Whole blocks, items, lines of code and blocks in a quote.
        ("", "paragraph #\n\n", ""),
        ("A list:\n\n", "- item #\n", ""),
        ("1. outer\n", "   - inner #\n", ""),
        ("```rust\n", "let line = #;\n", "```\n"),
        ("- code:\n  ```rust\n", "  let line = #;\n", "  ```\n"),
        ("> quote\n", ">\n> paragraph #\n", ""),
    ] {
        let answer = Answer::default();
        let mut terminal = answer.open(40, 6, Mode::Inline);
        answer.change(&mut terminal, |document| document.push(before));
        for number in 100..115 {
            let line = line.replace('#', &number.to_string());
            answer.change(&mut terminal, |document| document.push(&line));
            terminal.harness.settle();
            terminal.sync();
            // The part that may still change is short, so nothing is cut off.
            let transcript = terminal.transcript().join("\n");
            for number in 100..number {
                let count = transcript.matches(&number.to_string()).count();
                assert_eq!(count, 1, "{number} after {line:?}:\n{transcript}");
            }
        }
        answer.change(&mut terminal, |document| document.push(last));
        answer.end(&mut terminal);
        let source = answer
            .item
            .get()
            .and_then(|(feed, id)| feed.with(id, Markdown::source));
        let source = source.expect("still there");
        assert_eq!(terminal.transcript(), shown(&source, 40));
    }
}

#[test]
fn links_find_their_address_wherever_it_is_defined() {
    let answer = Answer::default();
    let mut terminal = answer.open(40, 8, Mode::Fullscreen);
    answer.change(&mut terminal, |document| {
        document.push("See [the docs][ Docs ].\n\nMore text.\n\n");
    });
    assert_eq!(terminal.row(0), "See [the docs][ Docs ].");
    let output = answer.change(&mut terminal, |document| {
        document.push("[docs]: https://a.b\n[docs]: https://no\n");
    });
    assert_eq!(terminal.row(0), "See the docs.");
    assert!(output.contains("https://a.b") && !output.contains("https://no"));
}

#[test]
fn a_theme_sets_the_styles_and_shows_addresses() {
    let theme = MarkdownTheme {
        code: Style::new().fg(Color::Magenta),
        show_addresses: true,
        ..MarkdownTheme::default()
    };
    let answer = Answer {
        theme: Some(Rc::new(theme)),
        ..Answer::default()
    };
    let mut terminal = answer.open(60, 8, Mode::Fullscreen);
    answer.change(&mut terminal, |document| {
        *document = "`x` in [the docs](https://a.b), <https://c.d>".into();
    });
    assert_eq!(terminal.row(0), "x in the docs (https://a.b), https://c.d");
    let cell = terminal.parser.screen().cell(0, 0).expect("on screen");
    assert_eq!(cell.fgcolor(), vt100::Color::Idx(5));
}
