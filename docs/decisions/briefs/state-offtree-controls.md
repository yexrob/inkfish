# Task: State identity, off-tree renders inside a render and with contexts, control bytes in text runs

## Goal

Four small changes found by comparing bingo's TUI with the library. Each removes a workaround in the app. The decisions are in `<repo>/docs/decisions/079-state-offtree-controls.md`; read it first, then `<repo>/CLAUDE.md` and `<repo>/docs/design.md`.

## 1. `State<T>` identity

- Read `<repo>/src/runtime/state.rs` (`State`, `resolve`, `get`, `set`).
- Implement `PartialEq`, `Eq`, `Hash` and `Debug` for `State<T>` by the handle's identity (runtime, slot, generation; the thread too if that is what makes two handles the same), with no bound on `T` (hand-written impls, as `Clone` and `Copy` are).
- Add `pub fn try_get(self) -> Option<T>` (`T: Clone`): `None` after unmount, where `get` panics. Wrong-thread access keeps its panic.
- Tests: two handles from one `use_state` are equal across renders; handles of two states differ; a handle of a remounted component differs from the one before; `try_get` after unmount is `None`.

## 2. An off-tree render inside a render

- Read `RENDER_DEPTH`, `assert_not_rendering`, `RenderGuard` in `<repo>/src/runtime/state.rs` and every caller.
- Today the depth is one counter for the thread. A component whose render calls `render_to_string` or `render_to_rows` starts a second runtime; when a component of that inner tree writes its own state in an effect or a layout effect, the outer render's count makes the debug assertion fire.
- Make the check belong to the runtime: a write to a state (or an output write) of runtime A is forbidden while A renders, and is allowed while only another runtime renders. Keep the cost on the write path small.
- Check the other thread-locals a nested runtime shares with the outer one (the current scope, the registry, anything `Runtime::new` or `render_if_due` sets and restores) and make the nested call leave them as it found them. Say in the report what you found.
- Where the docs say such a write panics, say that debug builds panic.
- Tests: a component whose render calls `render_to_rows` on a tree with a component that sets state in `use_effect` and in `use_layout_effect` renders without panic and the inner rows show the state after the effect, in a debug build; a write to the outer runtime's state during its render keeps panicking in debug builds (`#[should_panic]`, `cfg(debug_assertions)`).

## 3. Contexts for an off-tree render

- Read `<repo>/src/runtime/context.rs`, `Scope::provide`, `Scope::use_context` in `<repo>/src/runtime/hooks.rs`, and where `child_contexts` is filled in `<repo>/src/runtime/mod.rs`.
- `pub fn contexts(&self) -> ContextSnapshot` on `Scope`: the contexts a child of this component sees at this point: those of the ancestors and those this render has provided before the call. It holds the values as they are at the call.
- `ContextSnapshot::provide(&self, child: impl Into<Element>) -> Element`: an element that provides every value of the snapshot to `child`. Used as the root of `render_to_string` or `render_to_rows`, the inner tree's `use_context::<T>()` finds what the outer tree would give at the place of the call. It works in the live tree too (it is an ordinary element).
- `ContextSnapshot::without::<T: 'static>(self) -> Self`: the snapshot without the context of value type `T`.
- `ContextSnapshot` is `Clone`; give it `PartialEq` if a cheap, correct one exists (identity of the captured chain is enough), so it can sit in props.
- The inner tree does not subscribe to the outer runtime's providers, and a later change of an outer value does not reach a snapshot taken before it.
- Tests: an off-tree render under `snapshot.provide(..)` reads an ancestor's context and one provided earlier in the same render; `without::<T>()` hides one and leaves the others; a snapshot taken before a provider's value changed keeps the old value; an inner `provide` of the same type wins over the snapshot's.

## 4. Control bytes in a text run

- Read `<repo>/src/input/parser.rs` and its tests, and `<repo>/src/runtime/input.rs`.
- A chunk of legacy input such as `abc\r`, `ab\x18cd` or `x\x7f` reaches `use_input` handlers today as one text with the control bytes inside. Split it: each printable run is a text event, each control byte (`0x00–0x1f`, `0x7f`) is the key event it would be when it arrives alone (enter, tab, backspace, escape, ctrl+letter, and so on), in order.
- Bracketed paste content is not split and keeps going to `use_paste`. Escape sequences keep today's parsing; an ESC that starts a sequence is not a control byte to split at.
- Find where a lone control byte becomes its key event today and reuse that mapping; do not write a second table.
- Tests: `abc\r` gives text `abc` and enter; `ab\x18cd` gives `ab`, ctrl+x, `cd`; `x\x7f` gives `x` and backspace; a paste holding `\r` and `\t` is delivered whole; an arrow key sequence after text is the arrow key.

## Rules

- No unsafe code. No junk code written for a test. Small functions.
- Public items get doc comments; export new public types from `src/lib.rs`.
- Each new test has a one-line comment above it naming the mistake it prevents.
- Comments and docs do not use these adverbs: only, never, then, still, again, just, already, always, simply, directly, really; in Chinese text: 都、也、就、只、已、再、先、还、很、最、直接、仍、又、才、同样、即、便、将、总、必须、全部、其实、却、真、同时、一起.
- Update `<repo>/docs/design.md` where it describes state, contexts, off-tree rendering and input (rewrite the sentences in place). Do not edit `docs/decisions/`.
- One commit for each of the four parts, Conventional Commits messages.

## Work and checks

- `git -C <repo> worktree add <scratchpad>/ink-wt-079 -b wt/state-offtree-controls main`. Work and commit there. Do not push. Do not publish. Do not touch the main checkout.
- Checks, all passing: `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo clippy --workspace --all-targets --no-default-features -- -D warnings`; `cargo test --workspace`; `cargo test --workspace --no-default-features`; `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps`.
- If one of the four cannot be done as written, stop on that part, finish the others, and report it.
- Report (under 500 words): the commits, the public API as written, where the code departs from this brief and why, the result of each check, problems seen and left alone.
