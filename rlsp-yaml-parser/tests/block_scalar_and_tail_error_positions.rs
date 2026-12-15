// SPDX-License-Identifier: MIT
//
// Where the errors in a block scalar's header and leading lines and the error
// for content after a quoted scalar stand, by the rule on error positions
// (`docs/conformance/prose.md`): at the first character that must not be
// there, not at the blank before it.

#![expect(missing_docs, reason = "test code")]

mod error_position_support;
mod position_support;

use rstest::rstest;

use rlsp_yaml_parser::loader::LoadError;
use rlsp_yaml_parser::{load, parse_events};

use error_position_support::assert_first_error_at;
use position_support::position_at;

/// Asserts that the first error of `input` stands at the byte `at` with the
/// message `message`, through `parse_events` and through `load`.
fn assert_error(input: &str, at: usize, message: &str) {
    assert_first_error_at(input, at);
    let text = parse_events(input)
        .find_map(Result::err)
        .map(|error| error.message);
    assert_eq!(text.as_deref(), Some(message), "{input:?}");
    let loaded = load(input).map(|_| ()).map_err(|error| {
        if let LoadError::Parse { pos, message, .. } = error {
            Some(((pos.byte_offset, pos.line, pos.column), message))
        } else {
            None
        }
    });
    assert_eq!(
        loaded,
        Err(Some((position_at(input, at), message.to_owned()))),
        "load of {input:?}"
    );
}

fn first_error_position(input: &str) -> Option<(usize, usize)> {
    parse_events(input)
        .find_map(Result::err)
        .map(|error| (error.pos.line, error.pos.column))
}

// ---------------------------------------------------------------------------
// Content after a block scalar indicator
// ---------------------------------------------------------------------------

#[rstest]
#[case::literal("a: | x\n", "x")]
#[case::folded("a: > x\n", "x")]
#[case::on_the_directives_end_line("--- | x\n", "x")]
#[case::after_a_chomping_and_an_indentation_indicator("a: |-2 x\n", "x")]
#[case::after_several_blanks("a: |  \t x\n", "x")]
#[case::after_a_tab("a: |\tx\n", "x")]
#[case::multibyte_content("a: | é\n", "é")]
#[case::in_a_sequence("- | x\n", "x")]
#[case::without_a_line_break("a: | x", "x")]
#[case::carriage_return_line_feed("a: | x\r\n", "x")]
#[case::byte_order_mark_before_the_line("\u{feff}a: | x\n", "x")]
#[case::content_and_a_comment("a: | x # c\n", "x")]
fn content_after_a_block_scalar_indicator_is_an_error_at_its_first_character(
    #[case] input: &str,
    #[case] content: &str,
) {
    assert_error(
        input,
        input.find(content).unwrap(),
        "invalid content after block scalar indicator",
    );
}

#[rstest]
#[case::as_a_value("a: | x", (1, 5))]
#[case::on_the_directives_end_line("--- | x", (1, 6))]
fn content_after_a_block_scalar_indicator_has_the_position_the_plan_names(
    #[case] input: &str,
    #[case] expected: (usize, usize),
) {
    assert_eq!(first_error_position(input), Some(expected));
}

// A character that is no indicator, right after the indicators, is the first
// character that must not be there, and a `#` without a blank before it too.
#[rstest]
#[case::no_indicator("a: |x\n", "x", "invalid block scalar indicator character 'x'")]
#[case::second_chomping_indicator(
    "a: |-+\n",
    "+",
    "duplicate chomp indicator in block scalar header"
)]
#[case::indentation_indicator_zero(
    "a: |0\n",
    "0",
    "indent indicator '0' is not valid in block scalar header"
)]
#[case::comment_without_a_blank(
    "a: |#c\n",
    "#",
    "comment after block scalar indicator requires at least one space before '#'"
)]
fn an_error_in_a_block_scalar_header_stays_at_its_character(
    #[case] input: &str,
    #[case] character: &str,
    #[case] message: &str,
) {
    assert_error(input, input.find(character).unwrap(), message);
}

// ---------------------------------------------------------------------------
// Content after a quoted scalar
// ---------------------------------------------------------------------------

#[rstest]
#[case::double_quoted_root("\"a\" b\n", "b")]
#[case::single_quoted_root("'a' b\n", "b")]
#[case::double_quoted_value_after_two_blanks("a: \"x\"  y\n", "y")]
#[case::single_quoted_value_after_a_tab("a: 'x'\ty\n", "y")]
#[case::double_quoted_after_a_tab("\"a\"\tb\n", "b")]
#[case::multibyte_content("\"a\" 日\n", "日")]
#[case::multibyte_text_in_the_scalar("- \"é\" w\n", "w")]
#[case::in_a_sequence("- 'q' w\n", "w")]
#[case::on_the_directives_end_line("--- 'q' w\n", "w")]
#[case::after_a_scalar_over_two_lines("\"a\n  b\" c\n", "c")]
#[case::after_a_single_quoted_value_over_two_lines("a: 'a\n  b' w\n", "w")]
#[case::carriage_return_line_feed("\"a\" b\r\n", "b")]
#[case::without_a_line_break("\"a\" b", "b")]
#[case::byte_order_mark_before_the_line("\u{feff}\"a\" b", "b")]
#[case::no_blank_before_the_content("\"a\"b\n", "b")]
#[case::content_and_a_comment("\"a\" b # c\n", "b")]
fn content_after_a_quoted_scalar_is_an_error_at_its_first_character(
    #[case] input: &str,
    #[case] content: &str,
) {
    assert_error(
        input,
        input.rfind(content).unwrap(),
        "unexpected content after quoted scalar",
    );
}

#[rstest]
#[case::single_quoted_key("'k' x: v\n", "x")]
#[case::double_quoted_key("\"k\" x: v\n", "x")]
#[case::after_two_blanks("'k'  x: v\n", "x")]
#[case::after_a_tab("\"k\"\tx: v\n", "x")]
#[case::multibyte_content("'k' é: v\n", "é")]
#[case::multibyte_text_in_the_key("'é' x: v\n", "x")]
#[case::nested_key("a:\n  'k' x: v\n", "x")]
#[case::no_blank_before_the_content("'k'x: v\n", "x")]
#[case::carriage_return_line_feed("'k' x: v\r\n", "x")]
#[case::byte_order_mark_before_the_line("\u{feff}'k' x: v\n", "x")]
fn content_after_a_quoted_key_is_an_error_at_its_first_character(
    #[case] input: &str,
    #[case] content: &str,
) {
    assert_error(
        input,
        input.find(content).unwrap(),
        "unexpected content after quoted scalar",
    );
}

#[rstest]
#[case::root("\"a\" b", (1, 4))]
#[case::value_after_two_blanks("a: \"x\"  y", (1, 8))]
#[case::key("'k' x: v", (1, 4))]
#[case::no_blank_before_the_content("\"a\"b", (1, 3))]
fn content_after_a_quoted_scalar_has_the_position_the_plan_names(
    #[case] input: &str,
    #[case] expected: (usize, usize),
) {
    assert_eq!(first_error_position(input), Some(expected));
}

#[rstest]
#[case::double_quoted("\"a\"#c\n")]
#[case::single_quoted_value("a: 'x'#c\n")]
fn a_comment_without_a_blank_after_a_quoted_scalar_stays_an_error_at_its_hash(#[case] input: &str) {
    assert_error(
        input,
        input.find('#').unwrap(),
        "comment requires at least one space before '#'",
    );
}

// ---------------------------------------------------------------------------
// A leading empty line of a block scalar with more spaces than the content
// ---------------------------------------------------------------------------

// Each input is given in two parts: the error stands where the second starts.
#[rstest]
#[case::literal_in_a_sequence("- |\n  ", "  \n  x\n", (2, 2))]
#[case::folded_in_a_sequence("- >\n  ", "  \n  x\n", (2, 2))]
#[case::as_a_value("k: |\n   ", "  \n   x\n", (2, 3))]
#[case::at_the_root("|\n ", "  \n a\n", (2, 1))]
#[case::content_at_column_zero("|\n", "  \nx\n", (2, 0))]
#[case::second_leading_line("- |\n  \n  ", "   \n  x\n", (3, 2))]
#[case::carriage_return_line_feed("- |\r\n  ", "  \r\n  x\r\n", (2, 2))]
#[case::carriage_return("- |\r  ", "  \r  x\r", (2, 2))]
#[case::one_space_too_many("- |\n  ", " \n  x\n", (2, 2))]
#[case::byte_order_mark_before_the_first_line("\u{feff}- |\n  ", "  \n  x\n", (2, 2))]
fn a_leading_empty_line_with_more_spaces_than_the_content_is_an_error_past_the_content_indentation(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] expected: (usize, usize),
) {
    let input = format!("{before}{from_the_error}");
    assert_error(
        &input,
        before.len(),
        "block scalar blank line has more indentation than the content",
    );
    assert_eq!(first_error_position(&input), Some(expected));
}
