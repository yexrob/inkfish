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

#[derive(Clone, PartialEq)]
struct Theme(&'static str);

#[derive(Clone, PartialEq)]
struct User(&'static str);

#[derive(Clone, Copy, PartialEq)]
struct Count(u32);

fn reader(cx: &mut Scope, _: &()) -> Element {
    let theme = cx.use_context::<Theme>().map_or("-", |theme| theme.0);
    let user = cx.use_context::<User>().map_or("-", |user| user.0);
    let count = cx.use_context::<Count>().map_or(0, |count| count.0);
    Text::new(format!("{theme} {user} {count}")).into()
}

fn with_theme(cx: &mut Scope, child: &Element) -> Element {
    cx.provide(Theme("dark"));
    child.clone()
}

fn snapshot_caller(cx: &mut Scope, hide_theme: &bool) -> Element {
    cx.provide(User("ann"));
    let mut snapshot = cx.contexts();
    if *hide_theme {
        snapshot = snapshot.without::<Theme>();
    }
    Text::new(render_to_string(
        snapshot.provide(component(reader, ())),
        options(),
    ))
    .into()
}

// An off-tree root with no snapshot sees none of the caller's contexts.
#[test]
fn a_snapshot_carries_ancestor_and_own_contexts_to_an_off_tree_render() {
    let tree = component(with_theme, component(snapshot_caller, false));
    assert_eq!(render_to_string(tree, options()), "dark ann 0");
}

// without must remove one type and keep the rest.
#[test]
fn without_hides_one_context_and_keeps_the_others() {
    let tree = component(with_theme, component(snapshot_caller, true));
    assert_eq!(render_to_string(tree, options()), "- ann 0");
}

fn override_theme(cx: &mut Scope, _: &()) -> Element {
    cx.provide(Theme("light"));
    component(reader, ())
}

fn overriding_caller(cx: &mut Scope, _: &()) -> Element {
    let snapshot = cx.contexts();
    Text::new(render_to_string(
        snapshot.provide(component(override_theme, ())),
        options(),
    ))
    .into()
}

// The snapshot's provider must sit above the child, not shadow providers inside it.
#[test]
fn an_inner_provide_wins_over_the_snapshot() {
    let tree = component(with_theme, component(overriding_caller, ()));
    assert_eq!(render_to_string(tree, options()), "light - 0");
}

thread_local! {
    static COUNT: Cell<Option<State<u32>>> = const { Cell::new(None) };
    static SNAPSHOTS: std::cell::RefCell<Vec<ContextSnapshot>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn taker(cx: &mut Scope, _: &u32) -> Element {
    SNAPSHOTS.with_borrow_mut(|snapshots| snapshots.push(cx.contexts()));
    Text::new("taken").into()
}

fn counting(cx: &mut Scope, _: &()) -> Element {
    let count = cx.use_state(|| 0_u32);
    COUNT.set(Some(count));
    cx.provide(Count(count.get()));
    View::new().child(component(taker, count.get())).into()
}

fn off_tree(snapshot: &ContextSnapshot) -> String {
    render_to_string(snapshot.provide(component(reader, ())), options())
}

// A snapshot holding the live provider would follow later changes.
#[test]
fn a_snapshot_keeps_the_values_of_its_moment() {
    SNAPSHOTS.take();
    let mut instance = testing::render(component(counting, ()));
    COUNT.get().unwrap().set(1);
    instance.settle();
    let snapshots = SNAPSHOTS.take();
    assert_eq!(snapshots.len(), 2);
    assert_eq!(off_tree(&snapshots[0]), "- - 0");
    assert_eq!(off_tree(&snapshots[1]), "- - 1");
    assert!(snapshots[0] != snapshots[1]);
    assert!(snapshots[1] == snapshots[1].clone().without::<Theme>());
}

fn live(cx: &mut Scope, _: &()) -> Element {
    let count = cx.use_state(|| 0_u32);
    COUNT.set(Some(count));
    cx.provide(Count(count.get()));
    let mut snapshot = cx.contexts();
    if count.get() >= 2 {
        snapshot = snapshot.without::<User>();
    }
    View::new()
        .child(snapshot.provide(component(reader, ())))
        .into()
}

// A changed value must reach a reader under a live snapshot, and a changed set of types must not break hook order.
#[test]
fn a_snapshot_in_the_live_tree_updates_its_readers() {
    fn root(cx: &mut Scope, _: &()) -> Element {
        cx.provide(User("ann"));
        component(live, ())
    }
    let mut instance = testing::render(component(root, ()));
    assert_eq!(instance.last_frame(), "- ann 0");
    COUNT.get().unwrap().set(1);
    instance.settle();
    assert_eq!(instance.last_frame(), "- ann 1");
    COUNT.get().unwrap().set(2);
    instance.settle();
    // The live ancestors provide User, so hiding it from the snapshot changes
    // the snapshot's types, not what the reader sees.
    assert_eq!(instance.last_frame(), "- ann 2");
}
