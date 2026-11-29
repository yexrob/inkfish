//! `State` handles compare by identity, and `try_get` reads without panicking.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use ink_rs::{Element, Scope, State, Text, component, testing};

thread_local! {
    static HANDLES: RefCell<Vec<State<u32>>> = const { RefCell::new(Vec::new()) };
    static OTHER: Cell<Option<State<u32>>> = const { Cell::new(None) };
}

fn counter(cx: &mut Scope, _: &()) -> Element {
    let value = cx.use_state(|| 0_u32);
    let other = cx.use_state(|| 0_u32);
    HANDLES.with_borrow_mut(|handles| handles.push(value));
    OTHER.set(Some(other));
    Text::new(value.get().to_string()).into()
}

fn single(cx: &mut Scope, _: &()) -> Element {
    let value = cx.use_state(|| 0_u32);
    HANDLES.with_borrow_mut(|handles| handles.push(value));
    Text::new(value.get().to_string()).into()
}

// One state, so a remount reuses the freed slot with a new generation.
fn parent(_: &mut Scope, show: &bool) -> Element {
    if *show {
        component(single, ())
    } else {
        Element::empty()
    }
}

fn handles() -> Vec<State<u32>> {
    HANDLES.take()
}

// A handle compared by value or by address would differ across renders.
#[test]
fn handles_from_one_use_state_are_equal_across_renders() {
    handles();
    let mut instance = testing::render(component(counter, ()));
    let first = handles()[0];
    first.set(1);
    instance.settle();
    let second = handles()[0];
    assert_eq!(first, second);
    assert_eq!(
        HashSet::from([first, second]).len(),
        1,
        "equal handles hash alike"
    );
    assert_eq!(format!("{first:?}"), format!("{second:?}"));
}

// Comparing the runtime alone would make every state of a tree equal.
#[test]
fn handles_of_two_states_differ() {
    handles();
    let _instance = testing::render(component(counter, ()));
    let value = handles()[0];
    let other = OTHER.get().unwrap();
    assert_eq!(value.get(), other.get());
    assert_ne!(value, other);
}

// Ignoring the generation would equate a remounted state with its reused slot.
#[test]
fn a_remounted_component_has_a_different_handle() {
    handles();
    let mut instance = testing::render(component(parent, true));
    let before = handles()[0];
    instance.rerender(component(parent, false));
    instance.rerender(component(parent, true));
    let after = handles()[0];
    assert_ne!(before, after);
}

// try_get must not panic where get does.
#[test]
fn try_get_after_unmount_is_none() {
    handles();
    let mut instance = testing::render(component(parent, true));
    let value = handles()[0];
    assert_eq!(value.try_get(), Some(0));
    instance.rerender(component(parent, false));
    assert_eq!(value.try_get(), None);
}
