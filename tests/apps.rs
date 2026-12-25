//! Whole apps, judged by what a terminal emulator shows.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use inkfish::{
    BorderStyle, Color, Element, Feed, Handled, Inset, ItemId, List, ListHandle, Mode, Scope,
    Screen, SelectionStage, State, Style, Text, View, component,
};

#[path = "common/terminal.rs"]
mod terminal;

use terminal::Terminal;

/// Lets a test hold what the components made.
#[derive(Clone)]
struct Handles {
    feed: Feed<String>,
    list: ListHandle,
    screen: Screen,
}

type Out = Rc<RefCell<Option<Handles>>>;

#[derive(Clone)]
struct Chat {
    items: Rc<Vec<String>>,
    out: Out,
    renders: Rc<Cell<usize>>,
    copied: Rc<RefCell<Vec<String>>>,
}

impl PartialEq for Chat {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.items, &other.items)
    }
}

impl Chat {
    fn new(items: impl IntoIterator<Item = String>) -> Self {
        Self {
            items: Rc::new(items.into_iter().collect()),
            out: Rc::default(),
            renders: Rc::default(),
            copied: Rc::default(),
        }
    }

    fn numbered(count: usize) -> Self {
        Self::new((0..count).map(|n| format!("item {n}")))
    }

    fn open(&self, columns: u16, rows: u16, mode: Mode) -> (Terminal, Handles) {
        let terminal = Terminal::new(columns, rows, mode, component(chat, self.clone()));
        let handles = self.out.borrow().clone().unwrap();
        (terminal, handles)
    }
}

thread_local! {
    static MOUNTED: Cell<usize> = const { Cell::new(0) };
}

struct Mounted;

impl Mounted {
    fn new() -> Self {
        MOUNTED.set(MOUNTED.get() + 1);
        Self
    }
}

impl Drop for Mounted {
    fn drop(&mut self) {
        MOUNTED.set(MOUNTED.get() - 1);
    }
}

// Components take their whole props.
#[allow(clippy::ptr_arg)]
fn message(cx: &mut Scope, text: &String) -> Element {
    cx.use_effect((), Mounted::new);
    text.clone().into()
}

fn chat(cx: &mut Scope, props: &Chat) -> Element {
    props.renders.set(props.renders.get() + 1);
    let items = props.items.clone();
    let feed = cx.use_feed(|| items.iter().cloned().collect::<Vec<_>>());
    let list = cx.use_list();
    let screen = cx.use_screen();
    *props.out.borrow_mut() = Some(Handles { feed, list, screen });
    let copied = props.copied.clone();
    View::column()
        .child(
            List::new(feed, |_, text: &String| component(message, text.clone()))
                .handle(list)
                .omitted(|count| format!("{count} earlier"))
                .on_select(move |text| copied.borrow_mut().push(text.to_owned())),
        )
        .child(View::row().rigid().child("prompt"))
        .grow()
        .into()
}

#[test]
fn keys_change_state_and_the_screen_follows() {
    fn counter(cx: &mut Scope, (): &()) -> Element {
        let count: State<i32> = cx.use_state(|| 0);
        View::column()
            .border(BorderStyle::Round, Style::new())
            .width(12)
            .focus(true)
            .on_key(move |key| {
                if key.is("up") {
                    count.update(|n| *n += 1);
                    return Handled::Yes;
                }
                Handled::No
            })
            .child(format!("count {}", count.get()))
            .into()
    }
    let mut terminal = Terminal::new(20, 5, Mode::Inline, component(counter, ()));
    assert_eq!(terminal.row(1), "│count 0   │");
    let output = terminal.input("\x1b[A");
    assert_eq!(
        terminal.rows()[..3],
        ["╭──────────╮", "│count 1   │", "╰──────────╯"]
    );
    assert!(output.len() < 80, "only the digit changes: {output:?}");
}

#[test]
fn a_long_feed_opens_at_its_end_and_mounts_only_what_shows() {
    let chat = Chat::numbered(100_000);
    let (mut terminal, handles) = chat.open(40, 20, Mode::Fullscreen);
    assert_eq!(terminal.row(18), "item 99999");
    assert_eq!(terminal.row(19), "prompt");
    assert!(MOUNTED.get() < 60);

    terminal.act(|| handles.list.scroll_pages(-1.0));
    assert_eq!(terminal.row(18), "item 99982");
    terminal.act(|| handles.list.to_start());
    assert_eq!(terminal.row(0), "item 0");
    assert!(MOUNTED.get() < 60);
    assert!(!handles.list.info().at_end);
    terminal.act(|| handles.list.to_end());
    assert_eq!(terminal.row(18), "item 99999");
    assert_eq!(chat.renders.get(), 1);
}

#[test]
fn text_streams_in_at_the_end_and_holds_still_when_read_above_it() {
    let chat = Chat::numbered(50);
    let (mut terminal, handles) = chat.open(20, 10, Mode::Fullscreen);
    let feed = handles.feed;
    let mut id = None;
    terminal.act(|| id = Some(feed.push("answer".into())));
    let id = id.unwrap();
    assert_eq!(terminal.row(8), "answer");
    for word in ["one", "two", "three", "four"] {
        terminal.act(|| {
            feed.update(id, |text| text.push_str(&format!(" {word}")));
        });
    }
    assert_eq!(terminal.rows()[7..9], ["answer one two three", "four"]);

    terminal.mouse(64, 0, 0, true);
    let held = terminal.rows();
    terminal.act(|| {
        feed.update(id, |text| text.push_str("\nmore\nand more"));
        feed.push("next".into());
        feed.push_front("older".into());
    });
    assert_eq!(terminal.rows()[..6], held[..6]);
    // Down to the end again, where it follows once more.
    for _ in 0..4 {
        terminal.mouse(65, 0, 0, true);
    }
    assert_eq!(terminal.row(8), "next");
    terminal.act(|| {
        feed.push("last".into());
    });
    assert_eq!(terminal.row(8), "last");
    assert_eq!(chat.renders.get(), 1, "the app itself never renders again");
}

#[test]
fn a_selection_spans_screens_and_copies_the_source() {
    let long = "The quick brown fox jumps over the lazy dog and runs away";
    let chat = Chat::new((0..40).map(|n| format!("{n}: {long}")));
    let (mut terminal, handles) = chat.open(20, 10, Mode::Fullscreen);
    terminal.act(|| handles.list.to_start());
    let (x, y) = terminal.find("quick").unwrap();
    terminal.mouse(0, x, y, true);
    // Hold below the list until the window has moved a few screens.
    terminal.mouse(32, 3, 9, true);
    terminal.harness.advance(Duration::from_secs(1));
    terminal.sync();
    let (x, y) = terminal.find("fox").unwrap();
    terminal.mouse(32, x + 2, y, true);
    terminal.mouse(0, x + 2, y, false);

    let copied = chat.copied.borrow().last().unwrap().clone();
    let lines: Vec<_> = copied.split('\n').collect();
    assert!(lines.len() > 4, "{lines:?}");
    assert_eq!(lines[0], &long[4..]);
    assert_eq!(lines[1], format!("1: {long}"));
    let last = lines.len() - 1;
    assert_eq!(lines[last], format!("{last}: The quick brown fox"));

    let before = handles.list.info();
    assert_eq!(before.selection, SelectionStage::Done);
    let output = terminal.act(|| handles.list.copy_selection());
    assert!(output.contains("\x1b]52;c;"));
    // It stays on the same words at another width.
    terminal.resize(50, 10);
    terminal.act(|| handles.list.copy_selection());
    terminal.act(|| handles.list.clear_selection());
    assert_eq!(handles.list.info().selection, SelectionStage::None);
}

/// A list on every row of the terminal.
fn whole_screen(cx: &mut Scope, props: &Chat) -> Element {
    let items = props.items.clone();
    let feed = cx.use_feed(|| items.iter().cloned().collect::<Vec<_>>());
    let list = cx.use_list();
    let screen = cx.use_screen();
    *props.out.borrow_mut() = Some(Handles { feed, list, screen });
    let copied = props.copied.clone();
    List::new(feed, |_, text: &String| text.clone())
        .handle(list)
        .scrollbar(true)
        .on_select(move |text| copied.borrow_mut().push(text.to_owned()))
        .into()
}

#[test]
fn a_state_can_be_asked_after_its_component_is_gone() {
    type Out = Rc<Cell<Option<State<u8>>>>;
    #[derive(Clone, Default)]
    struct Kept(Out);
    impl PartialEq for Kept {
        fn eq(&self, _: &Self) -> bool {
            true
        }
    }
    fn child(cx: &mut Scope, kept: &Kept) -> Element {
        kept.0.set(Some(cx.use_state(|| 7)));
        ().into()
    }
    fn parent(cx: &mut Scope, (kept, shown): &(Kept, Rc<Cell<Option<State<bool>>>>)) -> Element {
        let is_shown = cx.use_state(|| true);
        shown.set(Some(is_shown));
        let child = is_shown.get().then(|| component(child, kept.clone()));
        View::column().children(child).into()
    }
    let (kept, shown) = <(Kept, Rc<Cell<_>>)>::default();
    let root = component(parent, (kept.clone(), shown.clone()));
    let mut terminal = Terminal::new(20, 4, Mode::Inline, root);
    let state = kept.0.get().unwrap();
    assert_eq!(state.try_with(|value| *value), Some(7));
    terminal.act(|| shown.get().unwrap().set(false));
    state.set(8);
    assert_eq!(state.try_with(|value| *value), None);
}

#[test]
fn items_are_known_by_their_ids() {
    /// A click on an item leaves its first row.
    fn outputs(cx: &mut Scope, out: &Out) -> Element {
        let feed = cx.use_feed(|| (0..40).map(|n| format!("output {n}\nmore\nmore")));
        let list = cx.use_list();
        out.0.set(Some((feed, list)));
        let output = move |id, text: &String| {
            let fold = move || {
                feed.update(id, |text| {
                    text.truncate(text.find('\n').unwrap_or(text.len()))
                });
            };
            View::column().child(text.clone()).on_click(fold)
        };
        List::new(feed, output).handle(list).into()
    }
    type Handles = (Feed<String>, ListHandle);
    #[derive(Clone, Default)]
    struct Out(Rc<Cell<Option<Handles>>>);
    impl PartialEq for Out {
        fn eq(&self, _: &Self) -> bool {
            true
        }
    }
    let out = Out::default();
    let mut terminal = Terminal::new(20, 9, Mode::Fullscreen, component(outputs, out.clone()));
    let (feed, list) = out.0.get().unwrap();
    let ids = feed.ids();
    assert_eq!(ids.len(), 40);
    assert!(ids.is_sorted());
    assert_eq!(list.info().first, Some(ids[37]));

    terminal.act(|| list.to_item(ids[5]));
    assert_eq!(terminal.row(0), "output 5");
    assert_eq!(list.info().first, Some(ids[5]));
    terminal.mouse(0, 2, 4, true);
    terminal.mouse(0, 2, 4, false);
    assert_eq!(
        terminal.rows()[2..6],
        ["more", "output 6", "output 7", "more"]
    );

    // As near to the first row as it gets.
    terminal.act(|| list.to_item(ids[39]));
    assert_eq!(terminal.row(6), "output 39");
    assert!(list.info().at_end);
    // What is gone cannot be gone to.
    feed.remove(ids[5]);
    terminal.act(|| list.to_item(ids[5]));
    assert!(list.info().at_end);
}

#[test]
fn text_at_the_edge_of_the_screen_can_be_selected_or_dragged_past() {
    let chat = Chat::numbered(100);
    let root = component(whole_screen, chat.clone());
    let mut terminal = Terminal::new(20, 10, Mode::Fullscreen, root);
    assert_eq!(terminal.row(0).trim_end_matches(['█', '│', ' ']), "item 90");
    let shown = terminal.rows();
    let hold = |terminal: &mut Terminal, millis| {
        terminal.harness.advance(Duration::from_millis(millis));
        terminal.sync();
    };

    // Along the first row for as long as it takes.
    terminal.mouse(0, 5, 0, true);
    terminal.mouse(32, 6, 0, true);
    hold(&mut terminal, 2000);
    terminal.mouse(0, 6, 0, false);
    assert_eq!(terminal.rows(), shown);
    assert_eq!(chat.copied.borrow_mut().pop().unwrap(), "90");

    // Up to the first row and no further.
    terminal.mouse(0, 6, 3, true);
    terminal.mouse(32, 5, 0, true);
    hold(&mut terminal, 200);
    assert_eq!(terminal.rows(), shown);
    // Resting there goes on, faster by the second.
    hold(&mut terminal, 1000);
    let first = |terminal: &Terminal| {
        let row = terminal.row(0);
        let digits = row.split(' ').nth(1).unwrap();
        digits.parse::<i32>().unwrap()
    };
    let after_one = first(&terminal);
    assert!((60..90).contains(&after_one), "{after_one}");
    hold(&mut terminal, 1000);
    let after_two = first(&terminal);
    assert!(after_one - after_two > 90 - after_one, "{after_two}");
    terminal.mouse(0, 5, 0, false);
    let copied = chat.copied.borrow_mut().pop().unwrap();
    assert!(
        copied.starts_with(&format!("{after_two}\nitem ")),
        "{copied}"
    );
    assert!(copied.ends_with("item 92\nitem 93"), "{copied}");
}

#[test]
fn a_list_holds_still_under_a_pressed_button() {
    let chat = Chat::numbered(50);
    let (mut terminal, handles) = chat.open(20, 10, Mode::Fullscreen);
    let feed = handles.feed;
    let shown = terminal.rows();
    let (x, y) = terminal.find("item 45").unwrap();
    terminal.mouse(0, x, y, true);
    for n in 0..5 {
        terminal.act(|| {
            feed.push(format!("new {n}"));
        });
    }
    assert_eq!(terminal.rows(), shown);
    terminal.mouse(32, x + 6, y + 1, true);
    terminal.act(|| {
        feed.push("the last".into());
    });
    terminal.mouse(0, x + 6, y + 1, false);
    assert_eq!(chat.copied.borrow_mut().pop().unwrap(), "item 45\nitem 46");
    // It goes on where it was: at the end.
    assert_eq!(terminal.row(8), "the last");

    // Turning the wheel takes the selection along, and the window stays.
    let (x, y) = terminal.find("new 4").unwrap();
    terminal.mouse(0, x + 4, y, true);
    for _ in 0..4 {
        terminal.mouse(64, x, y, true);
    }
    let shown = terminal.rows();
    let first = terminal.row(usize::from(y));
    terminal.mouse(0, x, y, false);
    let copied = chat.copied.borrow_mut().pop().unwrap();
    assert!(copied.starts_with(&format!("{first}\nitem ")), "{copied}");
    assert!(copied.ends_with("new 3\nnew 4"), "{copied}");
    assert_eq!(terminal.rows(), shown);
}

#[test]
fn a_long_selection_is_collected_in_steps() {
    type Stages = Rc<RefCell<Vec<SelectionStage>>>;

    #[derive(Clone)]
    struct Watch(Chat, Stages);
    impl PartialEq for Watch {
        fn eq(&self, _: &Self) -> bool {
            true
        }
    }
    fn stage(_: &mut Scope, props: &Watch) -> Element {
        let handles = props.0.out.borrow().clone().unwrap();
        let stage = handles.list.info().selection;
        if props.1.borrow().last() != Some(&stage) {
            props.1.borrow_mut().push(stage);
        }
        ().into()
    }
    fn root(_: &mut Scope, props: &Watch) -> Element {
        View::column()
            .grow()
            .child(component(whole_screen, props.0.clone()))
            .child(component(stage, props.clone()))
            .into()
    }
    let count = 2000;
    let chat = Chat::numbered(count);
    let stages = Stages::default();
    let props = Watch(chat.clone(), stages.clone());
    let mut terminal = Terminal::new(20, 10, Mode::Fullscreen, component(root, props));
    let handles = chat.out.borrow().clone().unwrap();
    terminal.act(|| handles.list.to_start());
    terminal.mouse(0, 0, 0, true);
    terminal.mouse(32, 5, 1, true);
    terminal.act(|| handles.list.to_end());
    terminal.mouse(32, 18, 9, true);
    terminal.mouse(0, 18, 9, false);
    let copied = chat.copied.borrow_mut().pop().unwrap();
    assert_eq!(copied.split('\n').count(), count);
    assert!(copied.starts_with("item 0\nitem 1\n"));
    assert!(copied.ends_with("item 1998\nitem 1999"));
    use SelectionStage::{Collecting, Done, Dragging, None};
    assert_eq!(*stages.borrow(), [None, Dragging, Collecting, Done]);
}

#[test]
fn tables_are_copied_with_tabs() {
    fn table(cx: &mut Scope, copied: &Copied) -> Element {
        let feed = cx.use_feed(|| ["Name  Size\nfoo   12", "after"]);
        let copied = copied.0.clone();
        List::new(feed, |_, text: &&str| {
            let mut rows: Vec<Element> = Vec::new();
            for row in text.lines() {
                let cells = row.split_whitespace();
                rows.push(View::row().gap(2).children(cells).into());
                // Neither kind of line is a blank row.
                rows.push(match row.starts_with("Name") {
                    true => View::row().rule('─', Style::new()).into(),
                    false => Text::new("──────────").selectable(false).into(),
                });
            }
            let mark = Text::new("- ").selectable(false);
            let bold = View::row().gap(1).child("two").child("words");
            rows.push(View::row().child(mark).child(bold).into());
            View::column().children(rows)
        })
        .gap(1)
        .on_select(move |text| copied.borrow_mut().push(text.to_owned()))
        .into()
    }
    #[derive(Clone, Default)]
    struct Copied(Rc<RefCell<Vec<String>>>);
    impl PartialEq for Copied {
        fn eq(&self, _: &Self) -> bool {
            true
        }
    }
    let copied = Copied::default();
    let root = component(table, copied.clone());
    let mut terminal = Terminal::new(20, 10, Mode::Fullscreen, root);
    assert_eq!(terminal.row(0), "Name  Size");
    terminal.mouse(0, 0, 0, true);
    terminal.mouse(32, 19, 8, true);
    terminal.mouse(0, 19, 8, false);
    assert_eq!(
        copied.0.borrow()[0],
        "Name\tSize\nfoo\t12\ntwo words\n\nafter\ntwo words"
    );
}

#[test]
fn the_scrollbar_can_be_dragged() {
    let chat = Chat::numbered(100);
    let root = component(whole_screen, chat.clone());
    let mut terminal = Terminal::new(20, 10, Mode::Fullscreen, root);
    let first = |terminal: &Terminal| terminal.row(0)[..7].trim_end().to_owned();
    terminal.mouse(0, 19, 0, true);
    assert_eq!(first(&terminal), "item 0");
    terminal.mouse(32, 19, 5, true);
    assert_eq!(first(&terminal), "item 50");
    // Off the bar, it is still what is being dragged.
    terminal.mouse(32, 3, 2, true);
    assert_eq!(first(&terminal), "item 20");
    terminal.mouse(32, 3, 9, true);
    assert_eq!(first(&terminal), "item 90");
    terminal.mouse(0, 3, 9, false);
    let handles = chat.out.borrow().clone().unwrap();
    assert!(handles.list.info().at_end);
    assert_eq!(handles.list.info().selection, SelectionStage::None);
    assert!(chat.copied.borrow().is_empty());
}

#[test]
fn a_clipped_view_shows_the_cursor() {
    fn input(cx: &mut Scope, (): &()) -> Element {
        let draft = cx.use_state(String::new);
        let text = draft.get();
        let cursor = text.len();
        View::column()
            .focus(true)
            .on_paste(move |text| {
                draft.update(|draft| draft.push_str(text));
                Handled::Yes
            })
            .child(
                View::column()
                    .border(BorderStyle::Round, Style::new())
                    .max_height(5)
                    .clip()
                    .child(Text::new(text).cursor(Some(cursor))),
            )
            .child(
                View::row()
                    .child("a hint that is far too long")
                    .child(Text::new("3 of 14").rigid()),
            )
            .into()
    }
    let mut terminal = Terminal::new(20, 9, Mode::Inline, component(input, ()));
    // Terminals send the Enter key for a line break.
    terminal.input("\x1b[200~one\rtwo\r\nthree\x1b[201~");
    assert_eq!(terminal.row(3), "│three             │");
    terminal.input("\x1b[200~\nfour\nfive\x1b[201~");
    let rows = terminal.rows();
    assert_eq!(rows[1], "│three             │");
    assert_eq!(rows[3], "│five              │");
    assert_eq!(rows[4], "╰──────────────────╯");
    assert_eq!(terminal.parser.screen().cursor_position(), (3, 5));
    assert_eq!(&rows[5][13..], "3 of 14");
}

#[test]
fn a_clipped_view_shows_what_is_revealed() {
    fn menu(cx: &mut Scope, (): &()) -> Element {
        let current = cx.use_state(|| 0);
        let row = |index| {
            let mark = if index == current.get() { ">" } else { " " };
            View::row()
                .reveal(index == current.get())
                .child(format!("{mark} {index}"))
        };
        View::column()
            .focus(true)
            .on_key(move |key| {
                current.set(key.text().and_then(|text| text.parse().ok()).unwrap_or(0));
                Handled::Yes
            })
            .max_height(3)
            .clip()
            .children((0..9).map(row))
            .into()
    }
    let mut terminal = Terminal::new(20, 9, Mode::Inline, component(menu, ()));
    let shown = |terminal: &mut Terminal, key| {
        terminal.input(key);
        terminal.rows()[..3].join(",")
    };
    assert_eq!(shown(&mut terminal, "1"), "  0,> 1,  2");
    assert_eq!(shown(&mut terminal, "5"), "  3,  4,> 5");
    assert_eq!(shown(&mut terminal, "4"), "  3,> 4,  5");
    assert_eq!(shown(&mut terminal, "2"), "> 2,  3,  4");
    assert_eq!(shown(&mut terminal, "8"), "  6,  7,> 8");
}

#[test]
fn grid_columns_line_up_and_share_what_there_is() {
    let table = || {
        let rule = || View::column().rule('─', Style::new()).into();
        let cells: [Element; 9] = [
            "id".into(),
            "name".into(),
            "what it is for".into(),
            rule(),
            rule(),
            rule(),
            "7".into(),
            "a".into(),
            "nothing at all".into(),
        ];
        View::grid(3).gap_x(2).children(cells)
    };
    let terminal = Terminal::new(40, 6, Mode::Inline, table());
    assert_eq!(
        terminal.rows()[..3],
        [
            "id  name  what it is for",
            "──  ────  ──────────────",
            "7   a     nothing at all"
        ]
    );
    let terminal = Terminal::new(18, 6, Mode::Inline, table());
    assert_eq!(
        terminal.rows()[..5],
        [
            "id  name  what it",
            "          is for",
            "──  ────  ────────",
            "7   a     nothing",
            "          at all"
        ]
    );
}

#[test]
fn inline_a_list_searches_but_leaves_scrolling_to_the_terminal() {
    let chat = Chat::numbered(50);
    let (mut terminal, handles) = chat.open(20, 10, Mode::Inline);
    terminal.act(|| handles.list.search("item 4"));
    terminal.act(|| handles.list.to_start());
    assert_eq!(handles.list.info().search.unwrap().total, 11);
    terminal.act(|| handles.list.search(""));
    terminal.act(|| handles.screen.set_mode(Mode::Fullscreen));
    assert_eq!(terminal.row(8), "item 49");
}

#[test]
fn double_and_triple_clicks_take_words_and_lines() {
    let chat = Chat::new(["let foo_bar = 你好世界 + 1;\nnext line".to_owned()]);
    let (mut terminal, _) = chat.open(16, 10, Mode::Fullscreen);
    let (x, y) = terminal.find("foo").unwrap();
    for _ in 0..3 {
        terminal.mouse(0, x + 1, y, true);
        terminal.mouse(0, x + 1, y, false);
    }
    assert_eq!(
        *chat.copied.borrow(),
        ["foo_bar", "let foo_bar = 你好世界 + 1;"]
    );
}

#[test]
fn search_goes_up_from_the_window_and_wraps() {
    let mut items: Vec<_> = (0..5000).map(|n| format!("item {n}")).collect();
    items[10] = "first\nsecond\nthe Needle here".into();
    items[4000] = "a needle and a needle".into();
    let chat = Chat::new(items);
    let (mut terminal, handles) = chat.open(40, 21, Mode::Fullscreen);
    let current = |handles: &Handles| {
        let search = handles.list.info().search.unwrap();
        assert!(search.done);
        (search.current.unwrap(), search.total)
    };
    terminal.act(|| handles.list.search("needle"));
    assert_eq!(current(&handles), (3, 3));
    assert_eq!(terminal.find("a needle and"), Some((0, 10)));
    terminal.act(|| handles.list.previous_match());
    assert_eq!(current(&handles), (2, 3));
    terminal.act(|| handles.list.previous_match());
    assert_eq!(current(&handles), (1, 3));
    assert_eq!(terminal.find("the Needle"), Some((0, 10)));
    terminal.act(|| handles.list.previous_match());
    assert_eq!(current(&handles), (3, 3));
    terminal.act(|| handles.list.next_match());
    assert_eq!(current(&handles), (1, 3));

    // What streams in while searching is found too.
    let mut id = None;
    terminal.act(|| id = Some(handles.feed.push("new".into())));
    terminal.act(|| {
        handles
            .feed
            .update(id.unwrap(), |text| text.push_str(" needle"));
    });
    assert_eq!(current(&handles), (1, 4));
    terminal.act(|| handles.list.search("Needle"));
    assert_eq!(current(&handles), (1, 1));
    terminal.act(|| handles.list.search(""));
    assert_eq!(handles.list.info().search, None);
}

#[test]
fn a_search_in_an_empty_list_finds_what_comes_later() {
    let chat = Chat::new([]);
    let (mut terminal, handles) = chat.open(12, 6, Mode::Fullscreen);
    terminal.act(|| handles.list.search("word"));
    let search = |list: ListHandle| {
        let search = list.info().search.unwrap();
        (search.current, search.total, search.done)
    };
    assert_eq!(search(handles.list), (None, 0, true));
    terminal.act(|| {
        handles.feed.push("a word".into());
    });
    assert_eq!(search(handles.list), (None, 1, true));
    terminal.act(|| handles.list.previous_match());
    assert_eq!(search(handles.list), (Some(1), 1, true));
}

#[test]
fn matches_are_highlighted_across_a_wrap() {
    let chat = Chat::new(["some words that wrap".to_owned()]);
    let (mut terminal, handles) = chat.open(12, 6, Mode::Fullscreen);
    terminal.act(|| handles.list.search("words that"));
    let marked = |y, x| {
        let cell = terminal.parser.screen().cell(y, x).unwrap();
        cell.bgcolor() != vt100::Color::Default
    };
    assert_eq!(terminal.rows()[..2], ["some words", "that wrap"]);
    assert!(!marked(0, 4) && marked(0, 5) && marked(0, 9) && !marked(0, 10));
    assert!(marked(1, 0) && marked(1, 3) && !marked(1, 4));
}

#[test]
fn highlights_look_the_same_over_any_text() {
    fn root(cx: &mut Scope, (): &()) -> Element {
        let feed = cx.use_feed(|| [()]);
        let list = cx.use_list();
        cx.use_effect((), move || list.search("b"));
        let texts = |(): &()| {
            View::column()
                .child(Text::new("a b").fg(Color::Red).dim())
                .child(Text::new("a b").bold())
        };
        View::column()
            .grow()
            .child(List::new(feed, move |_, item| texts(item)).handle(list))
            .into()
    }
    let mut terminal = Terminal::new(6, 3, Mode::Fullscreen, component(root, ()));
    terminal.mouse(0, 0, 0, true);
    terminal.mouse(32, 5, 1, true);
    terminal.act(|| ());
    let screen = terminal.parser.screen();
    let look = |y, x| {
        let cell = screen.cell(y, x).unwrap();
        (cell.inverse(), cell.fgcolor(), cell.bgcolor(), cell.dim())
    };
    let plain = vt100::Color::Default;
    let selected = (true, plain, plain, false);
    assert_eq!((look(0, 0), look(1, 0)), (selected, selected));
    // Matches show inside the selection.
    for y in [0, 1] {
        let (inverse, _, back, dim) = look(y, 2);
        assert!(!inverse && back != plain && !dim);
    }
    assert!(screen.cell(1, 0).unwrap().bold());
}

#[test]
fn final_items_enter_the_history_once_across_mode_switches() {
    let chat = Chat::numbered(3);
    let (mut terminal, handles) = chat.open(20, 6, Mode::Inline);
    let feed = handles.feed;
    assert_eq!(
        terminal.transcript(),
        ["item 0", "item 1", "item 2", "prompt"]
    );

    let mut id = None;
    terminal.act(|| id = Some(feed.push("live".into())));
    let id: ItemId = id.unwrap();
    let mut expected: Vec<String> = ["item 0", "item 1", "item 2"].map(String::from).into();
    // Taller than the screen: only its end shows until it is final.
    terminal.act(|| {
        feed.update(id, |text| {
            text.push_str(&(0..12).map(|n| format!("\nrow {n}")).collect::<String>());
        });
    });
    assert_eq!(terminal.row(4), "row 11");
    terminal.act(|| handles.screen.set_mode(Mode::Fullscreen));
    assert_eq!(terminal.row(4), "row 11");
    terminal.act(|| {
        feed.seal(id);
        feed.push_sealed("while away".into());
    });
    terminal.act(|| handles.list.scroll(-5));
    terminal.act(|| handles.screen.set_mode(Mode::Inline));
    expected.push("live".into());
    expected.extend((0..12).map(|n| format!("row {n}")));
    expected.push("while away".into());
    expected.push("prompt".into());
    assert_eq!(terminal.transcript(), expected);

    terminal.finish();
    assert!(!terminal.parser.screen().alternate_screen());
    assert!(!terminal.parser.screen().hide_cursor());
}

/// An answer that grows block by block.
#[derive(Default)]
struct Answer {
    blocks: Vec<String>,
    /// How many of them are final.
    sealed: usize,
}

type Answers = Rc<RefCell<Option<(Feed<Answer>, Screen)>>>;

#[derive(Clone)]
struct AnswersOut(Answers);

impl PartialEq for AnswersOut {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

fn answers(cx: &mut Scope, out: &AnswersOut) -> Element {
    let feed = cx.use_feed(Vec::new);
    *out.0.borrow_mut() = Some((feed, cx.use_screen()));
    let answer = |answer: &Answer| {
        let blocks = View::column()
            .gap(1)
            .children(answer.blocks.iter().map(String::as_str))
            .sealed(answer.sealed);
        View::row().child(Text::new("* ").rigid()).child(blocks)
    };
    View::column()
        .grow()
        .child(List::new(feed, move |_, item| answer(item)).gap(1))
        .child("prompt")
        .into()
}

fn open_answers(columns: u16, rows: u16) -> (Terminal, Feed<Answer>, Screen) {
    let out = AnswersOut(Rc::default());
    let root = component(answers, out.clone());
    let terminal = Terminal::new(columns, rows, Mode::Inline, root);
    let (feed, screen) = out.0.borrow().expect("rendered");
    (terminal, feed, screen)
}

#[test]
fn the_final_part_of_an_answer_enters_the_history_while_the_rest_is_written() {
    let (mut terminal, feed, screen) = open_answers(20, 6);
    let mut id = None;
    terminal.act(|| {
        feed.push_sealed(Answer {
            blocks: vec!["before".into()],
            sealed: 0,
        });
        id = Some(feed.push(Answer::default()));
    });
    let id: ItemId = id.unwrap();
    let mut expected: Vec<String> = vec!["* before".into()];
    for n in 0..6 {
        terminal.act(|| {
            feed.update(id, |answer| {
                answer.sealed = answer.blocks.len();
                answer.blocks.push(format!("block {n}\nof six"));
            });
        });
        let mark = if n == 0 { '*' } else { ' ' };
        expected.extend([
            String::new(),
            format!("{mark} block {n}"),
            "  of six".to_owned(),
        ]);
        let shown = [&expected[..], &["prompt".into()]].concat();
        assert_eq!(terminal.transcript(), shown);
    }
    // Only the block that is being written is still drawn.
    let output = terminal.act(|| {
        feed.update(id, |answer| answer.blocks[5].push('!'));
    });
    assert!(!output.contains("block"), "{output:?}");
    expected.last_mut().unwrap().push('!');

    // Fullscreen, it is one item. The way back goes on where it was.
    terminal.act(|| screen.set_mode(Mode::Fullscreen));
    assert_eq!(terminal.row(0), "  block 4");
    terminal.act(|| {
        feed.update(id, |answer| {
            answer.blocks.push("last".into());
            answer.sealed = 6;
        });
    });
    terminal.act(|| screen.set_mode(Mode::Inline));
    expected.extend(["", "  last"].map(String::from));
    let shown = [&expected[..], &["prompt".into()]].concat();
    assert_eq!(terminal.transcript(), shown);

    terminal.act(|| {
        feed.seal(id);
        feed.push(Answer {
            blocks: vec!["after".into()],
            sealed: 0,
        });
    });
    expected.extend(["", "* after", "prompt"].map(String::from));
    assert_eq!(terminal.transcript(), expected);
}

#[test]
fn an_answer_goes_on_in_the_right_place_at_another_width() {
    let (mut terminal, feed, _) = open_answers(40, 8);
    let block = |n| format!("block {n} is long enough to wrap when narrow");
    let mut id = None;
    terminal.act(|| {
        id = Some(feed.push(Answer {
            blocks: (0..3).map(block).collect(),
            sealed: 2,
        }));
    });
    let id = id.unwrap();
    terminal.resize(24, 8);
    terminal.act(|| {
        feed.update(id, |answer| {
            answer.blocks.push(block(3));
            answer.sealed = 3;
        });
    });
    terminal.act(|| feed.seal(id));
    let text = terminal.transcript().concat();
    for n in 0..4 {
        let count = text.matches(&format!("block {n}")).count();
        assert_eq!(count, 1, "block {n} in {text:?}");
    }
}

#[test]
fn text_enters_the_history_by_whole_lines() {
    type Output = Rc<RefCell<Option<Feed<String>>>>;

    #[derive(Clone)]
    struct Out(Output);
    impl PartialEq for Out {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.0, &other.0)
        }
    }
    fn root(cx: &mut Scope, out: &Out) -> Element {
        let feed = cx.use_feed(Vec::new);
        *out.0.borrow_mut() = Some(feed);
        let output = |output: &String| {
            let text = Text::new(output.as_str()).sealed(output.len());
            View::column()
                .bar('|', Style::new())
                .child("$ make")
                .child(text)
        };
        View::column()
            .child(List::new(feed, move |_, item| output(item)))
            .child("prompt")
            .into()
    }

    let out = Out(Rc::default());
    let mut terminal = Terminal::new(12, 5, Mode::Inline, component(root, out.clone()));
    let feed = out.0.borrow().expect("rendered");
    let mut id = None;
    terminal.act(|| id = Some(feed.push("one\ntwo thr".into())));
    let id = id.unwrap();
    // The last line may still wrap in another place.
    terminal.act(|| {
        feed.update(id, |output| output.push_str("ee four\nfive"));
    });
    let mut expected = ["|$ make", "|one", "|two three", "|four", "|five", "prompt"].to_vec();
    assert_eq!(terminal.transcript(), expected);
    let output = terminal.act(|| {
        feed.update(id, |output| output.push_str("\nsix"));
    });
    assert!(!output.contains("four"), "{output:?}");
    terminal.act(|| feed.seal(id));
    expected.insert(5, "|six");
    assert_eq!(terminal.transcript(), expected);
}

#[test]
fn only_the_end_of_a_long_feed_is_written_at_the_start() {
    let chat = Chat::numbered(100_000);
    let (mut terminal, handles) = chat.open(20, 6, Mode::Inline);
    let transcript = terminal.transcript();
    assert_eq!(transcript.len(), 1002);
    assert_eq!(transcript[..2], ["99000 earlier", "item 99000"]);
    // It is not part of the feed.
    terminal.act(|| handles.screen.set_mode(Mode::Fullscreen));
    terminal.act(|| handles.list.to_start());
    assert_eq!(terminal.row(0), "item 0");
}

#[test]
fn an_app_started_inline_leaves_its_whole_frame_when_it_ends_fullscreen() {
    let chat = Chat::numbered(2);
    let (mut terminal, handles) = chat.open(20, 5, Mode::Inline);
    terminal.act(|| handles.screen.set_mode(Mode::Fullscreen));
    terminal.act(|| {
        let rows: Vec<_> = (0..8).map(|n| format!("row {n}")).collect();
        handles.feed.push(rows.join("\n"));
    });
    terminal.finish();
    let mut expected: Vec<_> = (0..2).map(|n| format!("item {n}")).collect();
    expected.extend((0..8).map(|n| format!("row {n}")));
    expected.push("prompt".into());
    assert_eq!(terminal.transcript(), expected);
}

#[test]
fn the_text_on_the_first_row_stays_there_when_the_width_changes() {
    let words: Vec<_> = (0..300).map(|n| format!("w{n}")).collect();
    let chat = Chat::new([words.join(" "), "tail".to_owned()]);
    let (mut terminal, handles) = chat.open(40, 10, Mode::Fullscreen);
    terminal.act(|| handles.list.scroll(-12));
    let first = terminal.row(0).split(' ').next().unwrap().to_owned();
    for columns in [30, 61, 25] {
        terminal.resize(columns, 10);
        assert!(
            terminal.row(0).split(' ').any(|word| word == first),
            "{first} at {columns}: {}",
            terminal.row(0)
        );
    }
}

#[test]
fn overlays_cover_the_list_and_clicks_reach_them() {
    fn app(cx: &mut Scope, (): &()) -> Element {
        let feed = cx.use_feed(|| (0..20).map(|n| format!("row {n} {}", "x".repeat(20))));
        let clicked = cx.use_state(|| false);
        View::column()
            .grow()
            .child(List::new(feed, |_, text: &String| Text::new(text.clone())))
            .child(
                View::row()
                    .absolute(Inset {
                        top: Some(1),
                        right: Some(2),
                        ..Inset::default()
                    })
                    .bg(Color::Blue)
                    .on_click(move || clicked.set(true))
                    .child(if clicked.get() { "clicked" } else { "click me" }),
            )
            .into()
    }
    let mut terminal = Terminal::new(30, 5, Mode::Fullscreen, component(app, ()));
    assert_eq!(
        terminal.row(1),
        format!("row 16 {}click me", "x".repeat(13))
    );
    let (x, y) = terminal.find("click me").unwrap();
    terminal.mouse(0, x, y, true);
    terminal.mouse(0, x, y, false);
    assert_eq!(terminal.row(1), format!("row 16 {}clicked", "x".repeat(14)));
}

/// Whatever happens in between, updating the screen in small steps must end
/// up where drawing it at once would.
#[test]
fn small_updates_add_up_to_the_whole_screen() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let words = [
        "alpha",
        "你好世界",
        "🦀",
        "e\u{301}",
        "\t",
        "long-word-without-spaces",
        "\n",
    ];
    let chat = Chat::numbered(200);
    let (mut terminal, handles) = chat.open(30, 12, Mode::Fullscreen);
    let feed = handles.feed;
    let mut id = feed.push(String::new());
    for step in 0..600 {
        let word = words[random(words.len())];
        match random(12) {
            0..5 => {
                terminal.act(|| {
                    feed.update(id, |text| text.push_str(&format!("{word} ")));
                });
            }
            5 => {
                id = feed.push(word.to_owned());
                terminal.act(|| ());
            }
            6 => {
                terminal.act(|| handles.list.scroll(random(30) as i32 - 15));
            }
            7 => {
                terminal.act(|| handles.list.to_end());
            }
            8 => {
                terminal.mouse(0, random(30) as u16, random(12) as u16, true);
            }
            9 => {
                terminal.mouse(32, random(30) as u16, random(11) as u16, true);
            }
            10 => {
                terminal.act(|| handles.list.search(["a", "你", "", "item 1"][random(4)]));
            }
            _ => terminal.resize(20 + random(30) as u16, 8 + random(8) as u16),
        }
        let expected: Vec<_> = terminal.harness.rows();
        let shown = terminal.rows();
        for (y, (expected, shown)) in expected.iter().zip(&shown).enumerate() {
            assert_eq!(
                expected.trim_end(),
                shown.trim_end(),
                "step {step}, row {y}"
            );
        }
    }
}

#[derive(Clone)]
struct Shared {
    renders: Rc<Cell<usize>>,
    color: Rc<Cell<Option<State<&'static str>>>>,
}

impl PartialEq for Shared {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[test]
fn whoever_reads_a_value_shows_it_changed() {
    fn owner(cx: &mut Scope, props: &Shared) -> Element {
        props.renders.set(props.renders.get() + 1);
        let color = cx.use_state(|| "red");
        props.color.set(Some(color));
        let feed = cx.use_feed(|| ["one", "two"]);
        let screen = cx.use_screen();
        View::column()
            .grow()
            .child(List::new(feed, move |_, item: &&str| {
                Text::new(format!("{item} is {}", color.get()))
            }))
            .child(component(reader, (color, feed, screen)))
            .into()
    }
    fn reader(_: &mut Scope, props: &(State<&'static str>, Feed<&'static str>, Screen)) -> Element {
        let (color, feed, screen) = *props;
        let (color, count, mode) = (color.get(), feed.len(), screen.mode());
        Text::new(format!("{count} are {color}, {mode:?}")).into()
    }

    let shared = Shared {
        renders: Rc::default(),
        color: Rc::default(),
    };
    let mut terminal = Terminal::new(30, 6, Mode::Fullscreen, component(owner, shared.clone()));
    assert_eq!(terminal.row(0), "one is red");
    assert_eq!(terminal.row(5), "2 are red, Fullscreen");
    let color = shared.color.get().unwrap();
    terminal.act(|| color.set("blue"));
    assert_eq!(terminal.row(0), "one is blue");
    assert_eq!(terminal.row(1), "two is blue");
    assert_eq!(terminal.row(5), "2 are blue, Fullscreen");
    // It passes the value on without reading it.
    assert_eq!(shared.renders.get(), 1);
}
