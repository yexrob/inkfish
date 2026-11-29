//! `render_to_rows`: plain rows with marks for the rows that continue wrapped text.

use ink_rs::*;

fn rows(element: impl Into<Element>) -> Vec<Row> {
    render_to_rows(
        element,
        RenderOptions {
            columns: 20,
            color_level: ColorLevel::None,
        },
    )
}

fn texts(rows: &[Row]) -> Vec<&str> {
    rows.iter().map(|row| row.text.as_str()).collect()
}

fn marks(rows: &[Row]) -> Vec<Vec<Soft>> {
    rows.iter().map(|row| row.soft.clone()).collect()
}

fn soft(column: usize, width: usize, space: bool) -> Soft {
    Soft {
        column,
        width,
        space,
    }
}

// A break at a space must be marked with the cells of the continued text.
#[test]
fn a_paragraph_wrapped_at_a_space_marks_its_continuation() {
    let rows = rows(View::new().width(10).child(Text::new("hello world foo")));
    assert_eq!(texts(&rows), ["hello", "world foo"]);
    assert_eq!(marks(&rows), [vec![], vec![soft(0, 9, true)]]);
}

// A long token cut apart must join without a space.
#[test]
fn a_long_token_split_is_marked_without_space() {
    let rows = rows(View::new().width(4).child(Text::new("abcdefghij")));
    assert_eq!(texts(&rows), ["abcd", "efgh", "ij"]);
    assert_eq!(
        marks(&rows),
        [vec![], vec![soft(0, 4, false)], vec![soft(0, 2, false)]]
    );
}

// A CJK run has no whitespace, so its rows join with nothing between.
#[test]
fn a_cjk_run_split_is_marked_without_space() {
    let rows = rows(View::new().width(4).child(Text::new("你好世界")));
    assert_eq!(texts(&rows), ["你好", "世界"]);
    assert_eq!(marks(&rows), [vec![], vec![soft(0, 4, false)]]);
}

// Hard keeps its spaces as characters, so no break asks for one back.
#[test]
fn hard_wrap_marks_are_without_space() {
    let rows = rows(
        View::new()
            .width(5)
            .child(Text::new("hello world").wrap(TextWrap::Hard)),
    );
    assert_eq!(texts(&rows), ["hello", " worl", "d"]);
    assert_eq!(
        marks(&rows),
        [vec![], vec![soft(0, 5, false)], vec![soft(0, 1, false)]]
    );
}

// The column must be where the text paints, past padding and a list marker.
#[test]
fn a_list_item_marks_its_text_past_the_marker() {
    let rows = rows(
        View::new()
            .width(12)
            .padding_left(2)
            .child(View::new().width(2).flex_shrink(0.0).child(Text::new("•")))
            .child(Text::new("alpha beta gamma")),
    );
    assert_eq!(texts(&rows), ["  • alpha", "    beta", "    gamma"]);
    assert_eq!(
        marks(&rows),
        [vec![], vec![soft(4, 5, true)], vec![soft(4, 5, true)]]
    );
}

// Two texts continuing on one row need one mark each, ordered by column.
#[test]
fn two_wrapped_texts_side_by_side_mark_the_row_twice() {
    let rows = rows(
        View::new()
            .width(10)
            .child(View::new().width(5).child(Text::new("aaa bbb")))
            .child(View::new().width(5).child(Text::new("ccc dddd"))),
    );
    assert_eq!(texts(&rows), ["aaa  ccc", "bbb  dddd"]);
    assert_eq!(
        marks(&rows),
        [vec![], vec![soft(0, 3, true), soft(5, 4, true)]]
    );
}

// A source newline starts a line; it is not a soft wrap.
#[test]
fn a_source_newline_is_not_marked() {
    let rows = rows(View::new().width(4).child(Text::new("ab\ncd efgh")));
    assert_eq!(texts(&rows), ["ab", "cd", "efgh"]);
    assert_eq!(marks(&rows), [vec![], vec![], vec![soft(0, 4, true)]]);
}

// Truncation keeps one row for each source line and marks none.
#[test]
fn truncated_text_is_not_marked() {
    let rows = rows(
        View::new()
            .width(5)
            .child(Text::new("hello world").wrap(TextWrap::TruncateEnd)),
    );
    assert_eq!(texts(&rows), ["hell\u{2026}"]);
    assert_eq!(marks(&rows), [vec![]]);
}

// A function transform can change the rows, so its text gets no marks.
#[test]
fn text_under_a_function_transform_is_not_marked() {
    let rows = rows(
        View::new()
            .width(5)
            .child(Transform::new(|line, _| line.to_uppercase()).child(Text::new("hello world"))),
    );
    assert_eq!(texts(&rows), ["HELLO", "WORLD"]);
    assert_eq!(marks(&rows), [vec![], vec![]]);
}

// A continuation keeps its mark when the clip hides the row it continues.
#[test]
fn a_continuation_whose_first_row_is_clipped_keeps_its_mark() {
    let rows = rows(
        View::new()
            .width(4)
            .height(2)
            .overflow(Overflow::Hidden)
            .content_offset_y(1)
            .child(
                View::new()
                    .flex_direction(FlexDirection::Column)
                    .flex_shrink(0.0)
                    .child(Text::new("abcdefghijkl")),
            ),
    );
    assert_eq!(texts(&rows), ["efgh", "ijkl"]);
    assert_eq!(
        marks(&rows),
        [vec![soft(0, 4, false)], vec![soft(0, 4, false)]]
    );
}

// A continuation the clip hides must not mark the row painted in its place.
#[test]
fn a_clipped_away_continuation_is_not_marked() {
    let rows = rows(
        View::new()
            .width(4)
            .flex_direction(FlexDirection::Column)
            .child(
                View::new()
                    .height(1)
                    .overflow(Overflow::Hidden)
                    .child(Text::new("abcdefgh")),
            )
            .child(Text::new("zz")),
    );
    assert_eq!(texts(&rows), ["abcd", "zz"]);
    assert_eq!(marks(&rows), [vec![], vec![]]);
}

// The rows must be the plain rows render_to_string gives, Static first.
#[test]
fn texts_equal_the_plain_rows_of_render_to_string() {
    let element = || {
        Element::fragment::<[Element; 2]>([
            Static::new(vec!["one", "two"], |item, _| Text::new(*item).into()).into(),
            View::new()
                .width(9)
                .border_style(BorderStyle::Round)
                .child(Text::new("wrap this 你好 text").color(Color::Red))
                .into(),
        ])
    };
    let options = RenderOptions {
        columns: 20,
        color_level: ColorLevel::None,
    };
    let rows = render_to_rows(element(), options);
    let plain = render_to_string(element(), options);
    assert_eq!(texts(&rows), plain.split('\n').collect::<Vec<_>>());
    assert_eq!(rows[3].soft, []);
    assert_eq!(rows[6].soft, [soft(1, 4, true)]);
}
