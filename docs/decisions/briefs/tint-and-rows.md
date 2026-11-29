# Task: tint painted cells, and render to rows with soft-wrap marks

## Goal

bingo selects text with the mouse in its full-screen TUI. Two things need the library:

1. A highlight that keeps the text under it: give the cells a box covers a background colour without replacing their glyphs or their other styles.
2. Copying wrapped text as one line: an off-screen render that returns each screen row as plain text together with marks saying which rows continue the row above because a `Text` wrapped.

## Read first

- `<repo>/CLAUDE.md`.
- `<repo>/docs/decisions/078-tint-and-rows.md`: the decisions and the options weighed.
- `<repo>/docs/design.md`: the sections on painting and text.
- `<repo>/src/paint.rs`: `Cell`, `Frame`, `row_to_line`, `walk`, `decoration`, `write`, `write_row`, `clear_glyph`, `Clip`.
- `<repo>/src/text/wrap.rs` and `<repo>/src/text/wrap/tests.rs`: `wrap_text`, `wrap_line`, `wrap_word`, the merge of a trailing zero-width fragment.
- `<repo>/src/style.rs`: `Style`, the `setters!` block of `Styled` (how `background_color` is declared).
- `<repo>/src/render.rs` and `<repo>/src/runtime/mod.rs` (`render_if_due`, `Runtime::paint`).
- `<repo>/src/host.rs`: `text_style`, `LineTransform`.
- `<repo>/tests/background.rs`, `tests/position.rs`, `tests/overflow.rs`, `tests/wrap_text.rs`, `tests/render_to_string.rs` as models for the new tests.

## Tint

- `Styled::tint_color(impl Into<Option<Color>>)`, declared like `background_color`; `rsx!` takes it as `View(tint_color: color)`.
- A node with a tint, when its decoration is painted, restyles the cells its box covers (the whole box, inside the ancestors' clip): the background of each cell becomes the colour at the frame's colour level; glyphs, foreground and the other style flags stay. Blank cells get the background too. A wide glyph is restyled whole: its `Glyph` cell and its `Continuation` cells together, also when the box's edge falls between them.
- With `ColorLevel::None` no colour can be drawn: the tint flips `inverse` on the cells in place of setting a background.
- The tint is not inherited by children and does not change what children paint afterwards.
- A node can carry both `background_color` and `tint_color`; the fill is painted, and the tint is applied after it.
- The usual use is an absolutely positioned later sibling without children, over cells painted by earlier siblings. Test that shape.

### Addition sent to the worker while it ran (2026-11-29)

Also add `Styled::tint_inverse(bool)`. At 16 colours bingo's selection colour approximates to ANSI blue, and blue text on it disappears; bingo lights the selection with inverse there, so the library offers that drawing and does not decide it from the colour level alone.

- `tint_inverse(true)` on a node flips `inverse` on the cells its box covers (glyphs, colours and other flags stay; blank cells get inverse; wide glyphs whole; ancestors' clip respected), at every colour level. It is not inherited.
- `tint_color` keeps its rule: the background at the frame's level, and at `ColorLevel::None` it flips inverse.
- A node with both: the colour is applied where a colour can be drawn and inverse is flipped once (not twice at `ColorLevel::None`).
- Tests: `tint_inverse` over coloured text at `ColorLevel::Basic` keeps glyph and foreground and sets inverse; a cell that was inverse before comes out not inverse; both props together at `ColorLevel::None` flip once.

## Rows with soft-wrap marks

- Public: `render_to_rows(element: impl Into<Element>, options: RenderOptions) -> Vec<Row>`, beside `render_to_string`, through the same runtime, layout and paint.
- `pub struct Row { pub text: String, pub soft: Vec<Soft> }`: `text` is the row's graphemes without SGR, with the trailing blanks trimmed the way `row_to_line` trims them, continuation cells skipped.
- `pub struct Soft { pub column: usize, pub width: usize, pub space: bool }`: on this row, the text in the box that starts at cell `column` and is `width` cells wide continues that box's text from the row above. `space` is true when the break consumed whitespace (a reader joining the rows puts one space back) and false when a long token or a run without whitespace was split (the rows join with nothing between). A row where several text boxes continue carries one mark for each, ordered by column.
- `wrap_line` knows both facts at the moment it breaks; carry them out of `wrap_text` beside the rows (keep the alignment through the zero-width-fragment merge). `TextWrap::Hard` places spaces as characters, so its breaks have `space: false`. Truncating modes give one row for each source line and no marks. The first row of each source line has no mark.
- Measure `column` and `width` on the painted result (after NFC, tab expansion, clipping), not on the source.
- Text under a function `Transform` gets no marks: the function can change the number of rows.
- A continuation row that is clipped away gets no mark; a continuation row whose first row is clipped away keeps its mark.
- Collect the marks on this off-screen path. The frame of a running app, its `PartialEq` and the diffed output stay as they are; the live path pays nothing beyond an `Option` check.

## Rules

- No unsafe code. No junk code written for a test. Small functions; a new concern gets its own file where the module grows.
- Public items get doc comments; add both functions' types to the `pub use` list in `src/lib.rs`.
- Each new test has a one-line comment above it naming the mistake it prevents.
- Comments and docs do not use these adverbs: only, never, then, still, again, just, already, always, simply, directly, really; in Chinese text: 都、也、就、只、已、再、先、还、很、最、直接、仍、又、才、同样、即、便、将、总、必须、全部、其实、却、真、同时、一起.
- Update `<repo>/docs/design.md` where it describes painting and text wrapping (rewrite the sentences in place). Do not edit `docs/decisions/`.

## Tests

- Tint: a tinted absolute sibling over coloured text keeps glyphs and foreground and sets the background; blank cells get the background; a wide glyph cut by the box's edge is tinted whole; an ancestor with `Overflow::Hidden` clips the tint; `ColorLevel::None` gives inverse; removing the tint on a rerender restores the cells (through `ink_rs::testing`).
- Rows: a paragraph wrapped at a space (`space: true`, `column` and `width` of the text box); a long token split (`space: false`); a CJK run split (`space: false`); `TextWrap::Hard`; a text with a left margin from a parent's padding and a fixed-width marker beside it (the list-item shape: `column` is past the marker); two wrapped texts side by side (two marks on a row); a source `\n` (no mark); truncation (no mark); a function `Transform` (no mark); `text` equals the plain rows of `render_to_string` with `ColorLevel::None` for the same element.
- Unit tests in `src/text/wrap/tests.rs` for the flags, among them the zero-width-fragment merge and a break where the separator space was pushed onto the row before the break.

## Work and checks

- Work in a git worktree: `git -C <repo> worktree add <scratchpad>/ink-wt-tint -b wt/tint-and-rows main`. Commit there in small steps with Conventional Commits messages. Do not push. Do not touch the main checkout.
- Checks, all passing: `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo clippy --workspace --all-targets --no-default-features -- -D warnings`; `cargo test --workspace`; `cargo test --workspace --no-default-features`; `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps`.
- Report: the commits, the public API as written, where the code departs from this brief and why, problems seen and left alone.
