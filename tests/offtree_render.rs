//! Off-tree renders (`render_to_rows`, `render_to_string`) called inside a
//! component's render.

use std::cell::Cell;

use ink_rs::*;

fn options() -> RenderOptions {
    RenderOptions {
        columns: 20,
        color_level: ColorLevel::None,
    }
}

thread_local! {
    static PASSIVE_RAN: Cell<bool> = const { Cell::new(false) };
    static OUTER: Cell<Option<State<u32>>> = const { Cell::new(None) };
}

fn effects(cx: &mut Scope, _: &()) -> Element {
    let layout = cx.use_state(|| 0_u32);
    let passive = cx.use_state(|| 0_u32);
    cx.use_layout_effect((), move || layout.set(1));
    cx.use_effect((), move || {
        passive.set(2);
        PASSIVE_RAN.set(true);
    });
    Text::new(format!("layout {} passive {}", layout.get(), passive.get())).into()
}

fn rows_inside(_: &mut Scope, _: &()) -> Element {
    let rows = render_to_rows(component(effects, ()), options());
    Text::new(rows[0].text.clone()).into()
}

// A thread-wide render count took the inner runtime's effect writes for writes during the outer render.
#[test]
fn an_inner_tree_writes_its_own_state_in_effects() {
    PASSIVE_RAN.set(false);
    let output = render_to_string(component(rows_inside, ()), options());
    // Passive effects run after the rows are captured, as for render_to_string.
    assert_eq!(output, "layout 1 passive 0");
    assert!(PASSIVE_RAN.get());
}

fn writes_outer(cx: &mut Scope, _: &()) -> Element {
    let outer = OUTER.get().unwrap();
    cx.use_layout_effect((), move || outer.set(1));
    Text::new("inner").into()
}

fn outer_written_from_inside(cx: &mut Scope, _: &()) -> Element {
    OUTER.set(Some(cx.use_state(|| 0_u32)));
    render_to_string(component(writes_outer, ()), options());
    Text::new("outer").into()
}

// The inner runtime's own render guard must not hide that the outer runtime is rendering.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "state and output writes during render are forbidden")]
fn an_inner_effect_writing_the_outer_state_panics() {
    render_to_string(component(outer_written_from_inside, ()), options());
}

fn writes_itself(cx: &mut Scope, _: &()) -> Element {
    let value = cx.use_state(|| 0_u32);
    value.set(1);
    Text::new(value.get().to_string()).into()
}

// Per-runtime render marks must keep a write during the writer's own render forbidden.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "state and output writes during render are forbidden")]
fn a_write_during_the_owning_render_panics() {
    render_to_string(component(writes_itself, ()), options());
}
