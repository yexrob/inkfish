//! `tint_color` and `tint_inverse`: restyling painted cells without replacing them.

mod common;

use common::{render, *};
use ink_rs::*;

/// A row of `text` with a childless absolute box over cells `left..left + width`.
fn overlay(text: Text, left: i16, width: u16, tint: impl FnOnce(View) -> View) -> View {
    View::new().width(8).height(1).child(text).child(tint(
        View::new()
            .position(Position::Absolute)
            .left(left)
            .width(width)
            .height(1),
    ))
}

fn render_at(element: impl Into<Element>, color_level: ColorLevel) -> String {
    render_to_string(
        element,
        RenderOptions {
            columns: 20,
            color_level,
        },
    )
}

// A later sibling's tint must not replace the glyphs or colours under it.
#[test]
fn a_tinted_sibling_keeps_glyphs_and_foreground_and_sets_the_background() {
    let output = render(overlay(Text::new("abc").color(Color::Red), 1, 2, |v| {
        v.tint_color(Color::Blue)
    }));
    assert_ansi_eq(&output, &styled(&["{fg=red}a{fg=red,bg=blue}bc{/}"]));
}

// Cells nothing was written to must take the tint as well.
#[test]
fn blank_cells_get_the_background() {
    let output = render(overlay(Text::new("ab"), 1, 4, |v| {
        v.tint_color(Color::Blue)
    }));
    assert_ansi_eq(&output, &styled(&["a{bg=blue}b   {/}"]));
}

// A box edge between a wide glyph and its continuation must not split its style.
#[test]
fn a_wide_glyph_cut_by_the_box_edge_is_tinted_whole() {
    let output = render(overlay(Text::new("你好吗"), 1, 2, |v| {
        v.tint_color(Color::Blue)
    }));
    assert_ansi_eq(&output, &styled(&["{bg=blue}你好{/}吗"]));
}

// The tint must stay inside an ancestor that hides its overflow.
#[test]
fn an_ancestor_with_hidden_overflow_clips_the_tint() {
    let output = render(
        View::new()
            .width(8)
            .height(1)
            .child(Text::new("abcdef"))
            .child(
                View::new()
                    .position(Position::Absolute)
                    .width(3)
                    .height(1)
                    .overflow(Overflow::Hidden)
                    .child(
                        View::new()
                            .position(Position::Absolute)
                            .left(1)
                            .width(5)
                            .height(1)
                            .tint_color(Color::Blue),
                    ),
            ),
    );
    assert_ansi_eq(&output, &styled(&["a{bg=blue}bc{/}def"]));
}

// Without colours the tint must stay visible.
#[test]
fn no_color_level_flips_inverse() {
    let output = render_at(
        overlay(Text::new("abc"), 1, 2, |v| v.tint_color(Color::Blue)),
        ColorLevel::None,
    );
    assert_ansi_eq(&output, &styled(&["a{inverse}bc{/}"]));
}

// The box's own fill must not hide its tint.
#[test]
fn a_tint_applies_after_the_box_fill() {
    let output = render(
        View::new()
            .width(3)
            .height(1)
            .background_color(Color::Red)
            .tint_color(Color::Blue),
    );
    assert_ansi_eq(&output, &styled(&["{bg=blue}   {/}"]));
}

// Children paint over the tint and do not inherit it.
#[test]
fn children_are_not_tinted() {
    let output = render(
        View::new()
            .width(4)
            .height(1)
            .tint_color(Color::Blue)
            .child(Text::new("ab")),
    );
    assert_ansi_eq(&output, &styled(&["ab{bg=blue}  {/}"]));
}

// Dropping the tint must repaint the cells as they were.
#[test]
fn removing_the_tint_on_a_rerender_restores_the_cells() {
    fn example(_: &mut Scope, tinted: &bool) -> Element {
        let tinted = *tinted;
        overlay(Text::new("abc").color(Color::Red), 1, 2, |v| {
            v.tint_color(tinted.then_some(Color::Blue))
        })
        .into()
    }
    let mut instance = testing::render(component(example, true));
    assert_ansi_eq(
        instance.last_frame(),
        &styled(&["{fg=red}a{fg=red,bg=blue}bc{/}"]),
    );
    instance.rerender(component(example, false));
    assert_ansi_eq(instance.last_frame(), &styled(&["{fg=red}abc{/}"]));
}

// An inverse tint must keep glyphs and colours at a level that has colours.
#[test]
fn tint_inverse_keeps_glyphs_and_foreground_and_sets_inverse() {
    let output = render(overlay(Text::new("abc").color(Color::Red), 1, 2, |v| {
        v.tint_inverse(true)
    }));
    assert_ansi_eq(&output, &styled(&["{fg=red}a{fg=red,inverse}bc{/}"]));
}

// The inverse tint flips the flag, so inverse text stands out by losing it.
#[test]
fn tint_inverse_flips_a_cell_that_was_inverse() {
    let output = render(overlay(Text::new("abc").inverse(true), 1, 2, |v| {
        v.tint_inverse(true)
    }));
    assert_ansi_eq(&output, &styled(&["{inverse}a{/}bc"]));
}

// Both tints at no colour level must flip inverse once, not twice.
#[test]
fn both_tints_without_colors_flip_inverse_once() {
    let output = render_at(
        overlay(Text::new("abc"), 1, 2, |v| {
            v.tint_color(Color::Blue).tint_inverse(true)
        }),
        ColorLevel::None,
    );
    assert_ansi_eq(&output, &styled(&["a{inverse}bc{/}"]));
}

// Both tints where colours exist must set the background and flip inverse.
#[test]
fn both_tints_with_colors_set_the_background_and_inverse() {
    let output = render(overlay(Text::new("abc"), 1, 2, |v| {
        v.tint_color(Color::Blue).tint_inverse(true)
    }));
    assert_ansi_eq(&output, &styled(&["a{bg=blue,inverse}bc{/}"]));
}

// rsx! must accept the new setters as props.
#[cfg(feature = "macros")]
#[test]
fn rsx_takes_the_tint_props() {
    let output = render(rsx! {
        View(width: 4, height: 1) {
            Text { "ab" }
            View(position: Position::Absolute, width: 1, height: 1, tint_color: Color::Blue, tint_inverse: true)
        }
    });
    assert_ansi_eq(&output, &styled(&["{bg=blue,inverse}a{/}b"]));
}
