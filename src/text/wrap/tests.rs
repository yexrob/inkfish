// Ported from ink test/wrap-text.tsx @ 26d2c3f.

use super::*;

fn wrap_text(text: &str, max_width: usize, wrap: TextWrap) -> String {
    let lines = crate::text::styled::parse(text);
    super::wrap_text(&lines, max_width, wrap)
        .iter()
        .map(|line| crate::text::styled::serialize(line))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn wraps_text() {
    assert_eq!(
        wrap_text("hello world", 5, TextWrap::Wrap),
        // Ink: "hello\n \nworld". ink-rs drops the space at the break.
        "hello\nworld"
    );
}

#[test]
fn truncates_text_at_the_end() {
    assert_eq!(
        wrap_text("hello world", 5, TextWrap::TruncateEnd),
        "hell\u{2026}"
    );
}

#[test]
fn truncates_each_line_of_multi_line_text_separately() {
    assert_eq!(
        wrap_text("hello world\nfoo", 6, TextWrap::TruncateEnd),
        "hello\u{2026}\nfoo"
    );
    assert_eq!(
        wrap_text("foo\nhello world", 6, TextWrap::TruncateEnd),
        "foo\nhello\u{2026}"
    );
    assert_eq!(
        wrap_text("ab\ncdefgh\nij", 4, TextWrap::TruncateEnd),
        "ab\ncde\u{2026}\nij"
    );
    assert_eq!(
        wrap_text("hello world\nfoo", 6, TextWrap::TruncateMiddle),
        "hel\u{2026}ld\nfoo"
    );
    assert_eq!(
        wrap_text("hello world\nfoo", 6, TextWrap::TruncateStart),
        "\u{2026}world\nfoo"
    );
}

#[test]
fn truncated_multi_line_text_keeps_styles_that_span_a_newline() {
    assert_eq!(
        wrap_text(
            "\u{1b}[31mabcdef\nuvwxyz\u{1b}[39m",
            4,
            TextWrap::TruncateEnd
        ),
        "\u{1b}[31mabc\u{2026}\u{1b}[39m\n\u{1b}[31muvw\u{2026}\u{1b}[39m"
    );
    let link = "\u{1b}]8;;https://example.com\u{7}";
    let link_end = "\u{1b}]8;;\u{7}";
    assert_eq!(
        wrap_text(
            &format!("{link}abcdef\nuvwxyz{link_end}"),
            4,
            TextWrap::TruncateEnd
        ),
        format!("{link}abc{link_end}\u{2026}\n{link}uvw{link_end}\u{2026}")
    );
}

#[test]
fn keeps_text_at_its_natural_width_when_there_is_no_room_to_wrap() {
    assert_eq!(wrap_text("hello", 0, TextWrap::Wrap), "hello");
    assert_eq!(wrap_text("hello", 0, TextWrap::Hard), "hello");
}

#[test]
fn leaves_truncation_at_zero_columns_alone() {
    assert_eq!(wrap_text("hello", 0, TextWrap::TruncateEnd), "");
}

#[test]
fn uses_separate_cache_entries_for_different_widths() {
    assert_eq!(
        wrap_text("hello world", 5, TextWrap::TruncateEnd),
        "hell\u{2026}"
    );
    assert_eq!(
        wrap_text("hello world", 8, TextWrap::TruncateEnd),
        "hello w\u{2026}"
    );
}

#[test]
fn uses_separate_cache_entries_for_texts_that_end_with_digits() {
    assert_eq!(wrap_text("ab", 12, TextWrap::Wrap), "ab");
    assert_eq!(wrap_text("ab1", 2, TextWrap::Wrap), "ab\n1");
}

// ink-rs: a break between words consumes the spaces at the break, so the
// continuation row starts with the word. wrap-ansi with trim:false opens the
// row with the space when the previous row is exactly full.

#[test]
fn a_break_after_an_exactly_full_row_drops_the_space() {
    assert_eq!(
        wrap_text(
            "README.md has not been read in this session; Read it before changing it",
            52,
            TextWrap::Wrap
        ),
        "README.md has not been read in this session; Read it\nbefore changing it"
    );
    assert_eq!(wrap_text("abcd efg", 4, TextWrap::Wrap), "abcd\nefg");
}

#[test]
fn a_row_one_column_short_keeps_the_space_at_its_end() {
    assert_eq!(wrap_text("abc efg", 4, TextWrap::Wrap), "abc \nefg");
}

#[test]
fn a_break_drops_every_space_that_falls_on_it() {
    assert_eq!(wrap_text("abcd  efg", 4, TextWrap::Wrap), "abcd\nefg");
    assert_eq!(wrap_text("abc  efg", 4, TextWrap::Wrap), "abc \nefg");
    assert_eq!(wrap_text("ab    cd", 4, TextWrap::Wrap), "ab  \ncd");
}

#[test]
fn a_space_at_a_full_row_at_the_end_of_the_text_adds_no_row() {
    assert_eq!(wrap_text("abcd ", 4, TextWrap::Wrap), "abcd");
}

#[test]
fn a_styled_space_at_the_break_is_dropped_with_its_style() {
    assert_eq!(
        wrap_text(
            "\u{1b}[31mabcd\u{1b}[41m \u{1b}[49mefg\u{1b}[39m",
            4,
            TextWrap::Wrap
        ),
        "\u{1b}[31mabcd\u{1b}[39m\n\u{1b}[31mefg\u{1b}[39m"
    );
    assert_eq!(
        wrap_text("abc\u{1b}[41m \u{1b}[49mefg", 4, TextWrap::Wrap),
        "abc\u{1b}[41m \u{1b}[49m\nefg"
    );
}

#[test]
fn a_break_after_a_full_row_of_wide_characters_drops_the_space() {
    assert_eq!(
        wrap_text("你好世界 abc", 8, TextWrap::Wrap),
        "你好世界\nabc"
    );
    assert_eq!(wrap_text("你好 世界", 4, TextWrap::Wrap), "你好\n世界");
    assert_eq!(wrap_text("你好 世界", 5, TextWrap::Wrap), "你好 \n世界");
}

#[test]
fn a_break_after_a_hard_wrapped_word_drops_the_space() {
    assert_eq!(
        wrap_text("abcdefgh ij", 4, TextWrap::Wrap),
        "abcd\nefgh\nij"
    );
}

#[test]
fn spaces_that_are_not_at_a_break_stay() {
    assert_eq!(wrap_text("  ab cd", 4, TextWrap::Wrap), "  ab\ncd");
    assert_eq!(wrap_text("abcd\n  ef", 4, TextWrap::Wrap), "abcd\n  ef");
    assert_eq!(wrap_text("a  b", 4, TextWrap::Wrap), "a  b");
}

#[test]
fn hard_wrap_still_places_the_space_at_the_start_of_a_row() {
    assert_eq!(
        wrap_text("hello world", 5, TextWrap::Hard),
        "hello\n worl\nd"
    );
}

// How each row begins: a source line, a break at whitespace, or a split word.

const LINE: RowStart = RowStart::Line;
const SPACE: RowStart = RowStart::Wrap { space: true };
const SPLIT: RowStart = RowStart::Wrap { space: false };

fn starts(text: &str, max_width: usize, wrap: TextWrap) -> Vec<RowStart> {
    let wrapped = wrap_rows(&crate::text::styled::parse(text), max_width, wrap);
    assert_eq!(wrapped.rows.len(), wrapped.starts.len());
    wrapped.starts
}

// A break that consumes the space must say the words were apart.
#[test]
fn a_break_that_consumes_the_space_is_a_space_break() {
    assert_eq!(starts("abcd efg", 4, TextWrap::Wrap), [LINE, SPACE]);
}

// The separator left at the end of the row above is a word break, not a split.
#[test]
fn a_break_after_the_separator_on_the_row_above_is_a_space_break() {
    assert_eq!(starts("abc efg", 4, TextWrap::Wrap), [LINE, SPACE]);
}

// A long token cut in its middle must join without a space.
#[test]
fn a_long_token_split_is_not_a_space_break() {
    assert_eq!(starts("abcdefgh", 4, TextWrap::Wrap), [LINE, SPLIT]);
    assert_eq!(
        starts("ab cdefghij", 4, TextWrap::Wrap),
        [LINE, SPACE, SPLIT]
    );
}

// A wide first cell that does not fit breaks between the words, not inside one.
#[test]
fn a_long_word_whose_first_cell_does_not_fit_breaks_at_the_space() {
    assert_eq!(starts("ab 你好a", 4, TextWrap::Wrap), [LINE, SPACE, SPLIT]);
}

// A run without whitespace splits with nothing between the rows.
#[test]
fn a_cjk_run_split_is_not_a_space_break() {
    assert_eq!(starts("你好世界", 4, TextWrap::Wrap), [LINE, SPLIT]);
    assert_eq!(
        starts("ab 你好世界", 4, TextWrap::Wrap),
        [LINE, SPACE, SPLIT]
    );
}

// Hard places spaces as characters, so none of its breaks consume one.
#[test]
fn hard_breaks_are_not_space_breaks() {
    assert_eq!(
        starts("hello world", 5, TextWrap::Hard),
        [LINE, SPLIT, SPLIT]
    );
}

// Merging a trailing zero-width fragment must drop the break it undoes.
#[test]
fn a_merged_zero_width_fragment_keeps_rows_and_starts_aligned() {
    assert_eq!(
        wrap_text("abcdefgh\u{200b}", 4, TextWrap::Wrap),
        "abcd\nefgh\u{200b}"
    );
    assert_eq!(starts("abcdefgh\u{200b}", 4, TextWrap::Wrap), [LINE, SPLIT]);
}

// Each source line opens with its own first row.
#[test]
fn each_source_line_starts_as_a_line() {
    assert_eq!(
        starts("ab\ncd efgh", 4, TextWrap::Wrap),
        [LINE, LINE, SPACE]
    );
}

// Truncation and a zero width keep one row for each source line.
#[test]
fn unwrapped_rows_start_as_lines() {
    assert_eq!(
        starts("hello world\nfoo", 5, TextWrap::TruncateEnd),
        [LINE, LINE]
    );
    assert_eq!(starts("hello world", 0, TextWrap::Wrap), [LINE]);
}
