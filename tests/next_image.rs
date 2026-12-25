//! Pictures in the next core, from the answers of a terminal to what it gets.

use std::io::Cursor;

use image::{ImageFormat, Rgba, RgbaImage};
use ink_rs::ColorLevel;
use ink_rs::next::testing::Harness;
use ink_rs::next::{Element, Image, List, Mode, Options, Picture, Scope, component};
use ink_rs::testing::TestTerminal;

const KITTY: &str = "\x1b_Gi=31;OK\x1b\\\x1b_Gi=32,e=T,U=1;OK\x1b\\\x1b[?62;c";
const NO_GRAPHICS: &str = "\x1b[?62;c";

/// Red, two cells wide and two high.
fn png() -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    RgbaImage::from_pixel(20, 40, Rgba([255, 0, 0, 255]))
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

fn start(mode: Mode, root: impl Into<Element>) -> Harness {
    let terminal = TestTerminal::new(20, 6).with_cell_pixels(10, 20);
    let options = Options {
        mode,
        ..Options::default()
    };
    let mut harness = Harness::on(terminal, ColorLevel::TrueColor, options, root);
    assert!(harness.take_output().contains("\x1b_Ga=q,i=32"));
    harness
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
    fn list(cx: &mut Scope, picture: &Picture) -> Element {
        let feed = cx.use_feed(|| vec![picture.clone()]);
        List::new(feed, |picture: &Picture| Image::new(picture)).into()
    }
    let picture = Picture::new(png()).unwrap();
    let mut harness = start(Mode::Inline, component(list, picture));
    harness.input(KITTY);
    harness.wait_for_pictures();
    assert!(placeholders(&harness.take_output()) >= 4);
    // What the history shows must outlive the app.
    assert!(!harness.finish().contains("a=d"));
}
