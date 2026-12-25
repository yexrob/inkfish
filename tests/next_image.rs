//! Pictures in the next core, from the answers of a terminal to what it gets.

use std::cell::Cell;
use std::io::Cursor;
use std::rc::Rc;
use std::time::Duration;

use image::{ImageFormat, Rgba, RgbaImage};
use ink_rs::ColorLevel;
use ink_rs::next::testing::Harness;
use ink_rs::next::{
    Element, Handled, Image, List, Mode, Options, Picture, Scope, Screen, View, component,
};
use ink_rs::testing::TestTerminal;

const KITTY: &str = "\x1b_Gi=31;OK\x1b\\\x1b_Gi=32,e=T,U=1;OK\x1b\\\x1b[?62;c";
const NO_GRAPHICS: &str = "\x1b[?62;c";
/// The question whether there are placeholders, and the last one of all.
const QUESTION: &str = "\x1b_Ga=q,i=32,e=T,U=1\x1b\\";
const LAST_QUESTION: &str = "\x1b[c";

/// Red, two cells wide and two high.
fn png() -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    RgbaImage::from_pixel(20, 40, Rgba([255, 0, 0, 255]))
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

fn start(mode: Mode, root: impl Into<Element>) -> Harness {
    let mut harness = on(terminal(), mode, root);
    assert!(harness.take_output().contains(QUESTION));
    harness
}

fn terminal() -> TestTerminal {
    TestTerminal::new(20, 6).with_cell_pixels(10, 20)
}

fn on(terminal: TestTerminal, mode: Mode, root: impl Into<Element>) -> Harness {
    let options = Options {
        mode,
        ..Options::default()
    };
    Harness::on(terminal, ColorLevel::TrueColor, options, root)
}

/// A list of one picture that `q` exits from.
#[derive(Clone)]
struct Album {
    picture: Picture,
    screen: Rc<Cell<Option<Screen>>>,
}

impl PartialEq for Album {
    fn eq(&self, other: &Self) -> bool {
        self.picture == other.picture
    }
}

impl Album {
    fn new() -> Self {
        Self {
            picture: Picture::new(png()).unwrap(),
            screen: Rc::default(),
        }
    }
}

fn album(cx: &mut Scope, props: &Album) -> Element {
    let feed = cx.use_feed(|| vec![props.picture.clone()]);
    let app = cx.use_app();
    props.screen.set(Some(cx.use_screen()));
    View::column()
        .grow()
        .child(List::new(feed, |picture: &Picture| Image::new(picture)))
        .focus(true)
        .on_key(move |key| {
            if key.is("q") {
                app.exit();
            }
            Handled::Yes
        })
        .into()
}

fn placeholders(output: &str) -> usize {
    output.matches('\u{10eeee}').count()
}

#[test]
fn a_terminal_with_graphics_gets_the_picture_before_the_cells_that_show_it() {
    let picture = Picture::new(png()).unwrap();
    let mut harness = start(Mode::Fullscreen, Image::new(&picture));
    harness.input(KITTY);
    harness.wait_for_pictures();
    let output = harness.take_output();
    let sent = output.find("f=100").expect("the picture is sent");
    assert!(sent < output.find('\u{10eeee}').expect("the picture is shown"));
    assert_eq!(placeholders(&output), 4);
    assert!(harness.finish().contains("a=d,d=I"));
}

#[test]
fn other_terminals_show_half_blocks() {
    let picture = Picture::new(png()).unwrap();
    let mut harness = start(Mode::Fullscreen, Image::new(&picture));
    harness.input(NO_GRAPHICS);
    harness.wait_for_pictures();
    let mut parser = vt100::Parser::new(6, 20, 0);
    parser.process(harness.take_output().as_bytes());
    for (row, column) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        let cell = parser.screen().cell(row, column).unwrap();
        assert_eq!(cell.contents(), "▀");
        assert_eq!(cell.fgcolor(), vt100::Color::Rgb(255, 0, 0));
        assert_eq!(cell.bgcolor(), vt100::Color::Rgb(255, 0, 0));
    }
}

#[test]
fn a_broken_picture_is_described() {
    let mut bytes = png();
    bytes.truncate(60);
    let picture = Picture::new(bytes).unwrap();
    let mut harness = start(Mode::Fullscreen, Image::new(&picture).alt("a cat"));
    harness.input(KITTY);
    harness.wait_for_pictures();
    assert_eq!(harness.rows()[0].trim_end(), "[a cat]");
}

#[test]
fn a_final_item_reaches_the_history_with_its_picture() {
    let mut harness = start(Mode::Inline, component(album, Album::new()));
    harness.input(KITTY);
    harness.wait_for_pictures();
    assert!(placeholders(&harness.take_output()) >= 4);
    // What the history shows must outlive the app.
    assert!(!harness.finish().contains("a=d"));
}

#[test]
fn a_silent_terminal_gets_half_blocks_after_a_while() {
    let picture = Picture::new(png()).unwrap();
    let mut harness = start(Mode::Fullscreen, Image::new(&picture));
    harness.advance(Duration::from_millis(900));
    harness.wait_for_pictures();
    assert!(!harness.take_output().contains('▀'));
    harness.advance(Duration::from_millis(200));
    harness.wait_for_pictures();
    assert_eq!(harness.take_output().matches('▀').count(), 4);
}

#[test]
fn an_app_that_exits_at_once_stays_for_the_answer() {
    let mut harness = start(Mode::Inline, component(album, Album::new()));
    harness.input("q");
    assert!(!harness.has_ended());
    harness.input(KITTY);
    assert!(harness.has_ended());
    let output = harness.finish();
    let sent = output.find("f=100").expect("the picture is sent");
    assert!(sent < output.find('\u{10eeee}').expect("the picture is shown"));
    assert_eq!(placeholders(&output), 4);
}

#[test]
fn an_app_that_exits_does_not_wait_forever() {
    let mut harness = start(Mode::Inline, component(album, Album::new()));
    harness.input("q");
    harness.advance(Duration::from_millis(1100));
    assert!(harness.has_ended());
    assert_eq!(harness.finish().matches('▀').count(), 4);
}

#[test]
fn each_screen_is_sent_its_own_pictures() {
    let props = Album::new();
    let screen = props.screen.clone();
    let mut harness = start(Mode::Inline, component(album, props));
    let screen = screen.get().unwrap();
    // Before the picture could go to the history.
    screen.set_mode(Mode::Fullscreen);
    harness.input(KITTY);
    harness.wait_for_pictures();
    let output = harness.take_output();
    let entered = output.find("\x1b[?1049h").expect("fullscreen");
    assert!(entered < output.find("f=100").expect("the picture is sent"));
    // Back on the main screen for the last frame, which cannot wait.
    let output = harness.finish();
    let dropped = output.find("a=d,d=I").expect("the picture is dropped");
    let left = output.find("\x1b[?1049l").expect("back");
    let sent = output.find("f=100").expect("the picture is sent again");
    assert!(dropped < left && left < sent);
    assert!(sent < output.find('\u{10eeee}').expect("the picture is shown"));
}

#[test]
fn inside_tmux_the_terminal_around_it_is_asked_and_told() {
    let picture = Picture::new(png()).unwrap();
    let mut harness = on(
        terminal().with_tmux(),
        Mode::Fullscreen,
        Image::new(&picture),
    );
    let wrapped =
        |command: &str| format!("\x1bPtmux;{}\x1b\\", command.replace('\x1b', "\x1b\x1b"));
    let questions = harness.take_output();
    assert!(questions.contains(&wrapped(QUESTION)));
    assert!(questions.contains(&wrapped(LAST_QUESTION)));
    harness.input(KITTY);
    harness.wait_for_pictures();
    let output = harness.take_output();
    assert!(output.contains("\x1bPtmux;\x1b\x1b_Ga=t,t=d,f=100"));
    assert_eq!(placeholders(&output), 4);
}
