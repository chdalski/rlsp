// SPDX-License-Identifier: MIT
//
// Where the errors of a quoted scalar stand, by the rule on error positions
// (`docs/conformance/prose.md`): something missing at the end of the input
// stands there, a wrong line at its first character that is no space or tab,
// a scalar over the length limit at its opening quote, and an escape at its
// backslash.

#![expect(missing_docs, reason = "test code")]

mod error_position_support;
mod position_support;

use rstest::rstest;

use rlsp_yaml_parser::loader::LoadError;
use rlsp_yaml_parser::{ErrorKind, MAX_SCALAR_LEN, load, parse_events};

use error_position_support::assert_first_error_at;
use position_support::position_at;

/// Asserts that the first error of `input` stands at the byte `at` with a
/// message that holds `message`, through `parse_events` and through `load`.
fn assert_error(input: &str, at: usize, message: &str) {
    assert_first_error_at(input, at);
    let text = parse_events(input)
        .find_map(Result::err)
        .map(|error| error.message);
    assert!(
        text.as_deref().is_some_and(|text| text.contains(message)),
        "{text:?} in {input:?}"
    );
    let loaded = load(input).map(|_| ()).map_err(|error| {
        if let LoadError::Parse { pos, message, .. } = error {
            Some(((pos.byte_offset, pos.line, pos.column), message))
        } else {
            None
        }
    });
    assert_eq!(
        loaded,
        Err(Some((position_at(input, at), text.unwrap_or_default()))),
        "load of {input:?}"
    );
}

fn first_error_kind(input: &str) -> Option<ErrorKind> {
    parse_events(input)
        .find_map(Result::err)
        .map(|error| error.kind)
}

// ---------------------------------------------------------------------------
// A missing closing quote: the end of the input
// ---------------------------------------------------------------------------

#[rstest]
#[case::no_line_break("a: 'x")]
#[case::line_feed("a: 'x\n")]
#[case::carriage_return_line_feed("a: 'x\r\n")]
#[case::carriage_return("a: 'x\r")]
#[case::empty_lines_after_it("a: 'x\n\n   \n")]
#[case::multibyte_text("a: 'é")]
#[case::byte_order_mark_before_it("\u{feff}a: 'x")]
#[case::in_a_flow_sequence("['x")]
#[case::in_a_flow_mapping("{a: 'x\n")]
#[case::as_a_key("'k")]
#[case::text_on_a_second_line("key: 'value\n  continuation")]
fn an_unterminated_quoted_scalar_is_an_error_at_the_end_of_the_input(#[case] single: &str) {
    assert_error(single, single.len(), "unterminated single-quoted scalar");
    let double = single.replace('\'', "\"");
    assert_error(&double, double.len(), "unterminated double-quoted scalar");
}

#[rstest]
#[case::line_feed("a: 'x\n", (6, 2, 0))]
#[case::no_line_break("a: 'x", (5, 1, 5))]
fn an_unterminated_single_quoted_scalar_has_the_position_the_plan_names(
    #[case] input: &str,
    #[case] expected: (usize, usize, usize),
) {
    let error = parse_events(input).find_map(Result::err).unwrap();
    assert_eq!(
        (error.pos.byte_offset, error.pos.line, error.pos.column),
        expected
    );
}

// ---------------------------------------------------------------------------
// A continuation line with too little indentation: its first character that
// is no space or tab
// ---------------------------------------------------------------------------

#[rstest]
#[case::single_quoted("k:\n  a: 'x\n y'\n", "y")]
#[case::double_quoted("k:\n  a: \"x\n  y\"\n", "y")]
#[case::single_quoted_tab_before_the_text("k:\n  a: 'x\n \ty'\n", "y")]
#[case::double_quoted_tab_before_the_text("k:\n  a: \"x\n\ty\"\n", "y")]
#[case::single_quoted_multibyte_first_character("k:\n  a: 'x\n é'\n", "é")]
#[case::double_quoted_multibyte_first_character("k:\n  a: \"x\n  é\"\n", "é")]
#[case::single_quoted_carriage_return_line_feed("k:\r\n  a: 'x\r\n y'\r\n", "y")]
#[case::double_quoted_carriage_return_line_feed("k:\r\n  a: \"x\r\n  y\"\r\n", "y")]
#[case::single_quoted_no_indentation("k:\n  a: 'x\ny'\n", "y")]
#[case::double_quoted_after_an_empty_line("k:\n  a: \"x\n\n y\"\n", "y")]
fn a_continuation_line_with_too_little_indentation_is_an_error_at_its_first_non_blank(
    #[case] input: &str,
    #[case] first_non_blank: &str,
) {
    assert_error(
        input,
        input.rfind(first_non_blank).unwrap(),
        "continuation line does not have enough indentation",
    );
}

#[rstest]
#[case::single_quoted("k:\n  a: 'x\n y'\n", (12, 3, 1))]
#[case::double_quoted("k:\n  a: \"x\n  y\"\n", (13, 3, 2))]
fn a_continuation_line_with_too_little_indentation_has_the_position_the_plan_names(
    #[case] input: &str,
    #[case] expected: (usize, usize, usize),
) {
    let error = parse_events(input).find_map(Result::err).unwrap();
    assert_eq!(
        (error.pos.byte_offset, error.pos.line, error.pos.column),
        expected
    );
}

// A line of white space with a tab gets the indentation check of a text line
// and holds no character that is no space or tab.  Its first tab is the first
// character that must not be there: the indentation holds spaces only.
#[rstest]
#[case::single_quoted("k:\n  a: 'x\n \t\n  y'\n")]
#[case::double_quoted("k:\n  a: \"x\n \t\n   y\"\n")]
#[case::single_quoted_at_the_end_of_the_input("k:\n  a: 'x\n \t")]
#[case::single_quoted_tab_at_the_start_of_the_line("k:\n  a: 'x\n\t \n  y'\n")]
#[case::double_quoted_two_tabs("k:\n  a: \"x\n \t\t\n   y\"\n")]
#[case::double_quoted_at_the_end_of_the_input("k:\n  a: \"x\n \t")]
fn a_white_space_line_with_too_little_indentation_is_an_error_at_its_first_tab(
    #[case] input: &str,
) {
    assert_error(
        input,
        input.find('\t').unwrap(),
        "continuation line does not have enough indentation",
    );
}

// ---------------------------------------------------------------------------
// A scalar over the length limit: its opening quote
// ---------------------------------------------------------------------------

fn text(length: usize) -> String {
    "a".repeat(length)
}

fn over_the_limit_inputs(quote: char) -> Vec<(&'static str, String)> {
    let over = text(MAX_SCALAR_LEN + 1);
    let half = text(MAX_SCALAR_LEN / 2 + 1);
    vec![
        ("on one line", format!("key: {quote}{over}{quote}\n")),
        (
            "on a first line without its end",
            format!("key: {quote}{over}\n  b{quote}\n"),
        ),
        (
            "over two lines",
            format!("key: {quote}{half}\n  {half}{quote}\n"),
        ),
        (
            "over three lines, crossed on the second",
            format!("key: {quote}{half}\n  {half}\n  b{quote}\n"),
        ),
        (
            "on a continuation line",
            format!("key: {quote}x\n  {over}{quote}\n"),
        ),
        (
            "on a continuation line without its end",
            format!("key: {quote}x\n  {over}\n  b{quote}\n"),
        ),
        (
            "indented, in a sequence",
            format!("k:\n  - {quote}{over}{quote}\n"),
        ),
        ("in a flow sequence", format!("[a, {quote}{over}{quote}]\n")),
    ]
}

#[rstest]
#[case::single_quoted('\'')]
#[case::double_quoted('"')]
fn a_quoted_scalar_over_the_length_limit_is_an_error_at_its_opening_quote(#[case] quote: char) {
    for (name, input) in over_the_limit_inputs(quote) {
        let open = input.find(quote).unwrap();
        assert!(open > 0, "{name}: the quote stands inside its line");
        assert_first_error_at(&input, open);
        let error = parse_events(&input).find_map(Result::err).unwrap();
        assert_eq!(
            error.message, "scalar exceeds maximum allowed length (1 MiB)",
            "{name}"
        );
    }
}

#[test]
fn a_single_quoted_scalar_over_the_length_limit_by_empty_lines_is_an_error_at_its_opening_quote() {
    let input = format!("key: 'a{} b'\n", "\n".repeat(MAX_SCALAR_LEN + 1));
    assert_error(&input, 5, "scalar exceeds maximum allowed length (1 MiB)");
}

#[rstest]
#[case::escape_crosses_it_on_the_first_line(format!("key: \"{}\\n\"\n", text(MAX_SCALAR_LEN)))]
#[case::escape_crosses_it_on_a_continuation_line(
    format!("key: \"x\n  {}\\n\"\n", text(MAX_SCALAR_LEN))
)]
#[case::text_after_an_escape_crosses_it(format!("key: \"\\n{}\"\n", text(MAX_SCALAR_LEN)))]
#[case::text_after_an_escape_crosses_it_without_its_end(
    format!("key: \"\\n{}\n  b\"\n", text(MAX_SCALAR_LEN))
)]
#[case::text_after_an_escape_crosses_it_on_a_continuation_line(
    format!("key: \"x\n  \\n{}\"\n", text(MAX_SCALAR_LEN))
)]
#[case::multibyte_text_before_the_escape(
    format!("key: \"{}\\n\"\n", "é".repeat(MAX_SCALAR_LEN / 2))
)]
fn a_double_quoted_scalar_over_the_length_limit_with_an_escape_is_an_error_at_its_opening_quote(
    #[case] input: String,
) {
    assert_error(&input, 5, "scalar exceeds maximum allowed length (1 MiB)");
}

#[rstest]
#[case::single_quoted('\'')]
#[case::double_quoted('"')]
fn a_quoted_scalar_at_the_length_limit_loads(#[case] quote: char) {
    let input = format!("key: {quote}{}{quote}\n", text(MAX_SCALAR_LEN));
    assert!(parse_events(&input).all(|event| event.is_ok()));
}

// ---------------------------------------------------------------------------
// Positions that stay
// ---------------------------------------------------------------------------

// Plan Decisions, "An escape counts as a whole": an invalid escape stays an
// error at its backslash.  The escapes stand on a continuation line of a
// scalar whose quote is not at column 0, so neither the opening quote nor the
// start of the line can pass for the backslash.
#[rstest]
#[case::invalid_escape("key: \"x\n  é\\q\"\n", ErrorKind::Syntax, "invalid escape sequence")]
#[case::escape_that_gives_a_non_printable_character(
    "key: \"x\n  é\\x01\"\n",
    ErrorKind::InvalidCharacter,
    "escape produces non-printable character"
)]
#[case::escape_that_gives_a_bidirectional_control_character(
    "key: \"x\n  é\\u202E\"\n",
    ErrorKind::Syntax,
    "escape produces bidirectional control character"
)]
#[case::invalid_escape_on_the_first_line("key: \"é\\q\"\n", ErrorKind::Syntax, "invalid escape")]
fn an_escape_that_is_an_error_stays_at_its_backslash(
    #[case] input: &str,
    #[case] kind: ErrorKind,
    #[case] message: &str,
) {
    assert_error(input, input.find('\\').unwrap(), message);
    assert_eq!(first_error_kind(input), Some(kind));
}

#[rstest]
#[case::double_quoted_continuation_line("key: \"x\n  é\u{1}\"\n")]
#[case::single_quoted_continuation_line("key: 'x\n  é\u{1}'\n")]
#[case::double_quoted_first_line("key: \"é\u{1}\"\n")]
#[case::single_quoted_first_line("key: 'é\u{1}'\n")]
fn a_non_printable_character_in_a_quoted_scalar_stays_an_error_at_that_character(
    #[case] input: &str,
) {
    assert_error(input, input.find('\u{1}').unwrap(), "non-printable");
    assert_eq!(first_error_kind(input), Some(ErrorKind::InvalidCharacter));
}

#[rstest]
#[case::single_quoted_directives_end("key: 'x\n--- y'\n", "---")]
#[case::double_quoted_directives_end("key: \"x\n--- y\"\n", "---")]
#[case::single_quoted_document_end("key: 'x\n...\n", "...")]
#[case::double_quoted_document_end("key: \"x\n...\n", "...")]
fn a_document_marker_in_a_quoted_scalar_stays_an_error_at_the_marker(
    #[case] input: &str,
    #[case] marker: &str,
) {
    assert_error(
        input,
        input.find(marker).unwrap(),
        "is not allowed inside a quoted scalar",
    );
}
