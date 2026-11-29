//! A legacy input chunk that mixes printable text and control bytes reaches
//! `use_input` as text runs and keys, in order.

use std::cell::RefCell;

use ink_rs::*;

thread_local! {
    static INPUTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static PASTES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn describe(input: &str, key: KeyEvent) -> String {
    if key.enter {
        "enter".into()
    } else if key.tab {
        "tab".into()
    } else if key.backspace {
        "backspace".into()
    } else if key.up_arrow {
        "up".into()
    } else if key.ctrl {
        format!("ctrl+{input}")
    } else {
        input.into()
    }
}

fn recorder(cx: &mut Scope, paste: &bool) -> Element {
    cx.use_input(true, |input, key| {
        INPUTS.with_borrow_mut(|inputs| inputs.push(describe(input, key)));
    });
    cx.use_paste(*paste, |text| {
        PASTES.with_borrow_mut(|pastes| pastes.push(text.into()));
    });
    Element::empty()
}

fn inputs(bytes: &str) -> Vec<String> {
    INPUTS.take();
    let mut instance = testing::render(component(recorder, false));
    instance.input(bytes);
    INPUTS.take()
}

// A CR left inside the run would reach handlers as text instead of Enter.
#[test]
fn text_then_carriage_return_is_text_and_enter() {
    assert_eq!(inputs("abc\r"), ["abc", "enter"]);
}

// A control byte inside a run would hide Ctrl+X in the middle of the text.
#[test]
fn a_control_byte_between_text_is_its_ctrl_key() {
    assert_eq!(inputs("ab\x18cd"), ["ab", "ctrl+x", "cd"]);
}

// DEL after text must arrive as Backspace, not as part of the text.
#[test]
fn text_then_delete_is_text_and_backspace() {
    assert_eq!(inputs("x\x7f"), ["x", "backspace"]);
}

// Splitting must stop at an ESC that starts a sequence and leave the arrow whole.
#[test]
fn an_arrow_sequence_after_text_is_the_arrow_key() {
    assert_eq!(inputs("ab\x1b[A"), ["ab", "up"]);
}

// Splitting a paste would turn its newlines and tabs into keys.
#[test]
fn a_bracketed_paste_with_controls_is_delivered_whole() {
    INPUTS.take();
    PASTES.take();
    let mut instance = testing::render(component(recorder, true));
    instance.input("\x1b[200~a\rb\tc\x1b[201~");
    assert_eq!(PASTES.take(), ["a\rb\tc"]);
    assert!(INPUTS.take().is_empty());
}
