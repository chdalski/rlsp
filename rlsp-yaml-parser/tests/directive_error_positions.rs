// SPDX-License-Identifier: MIT
//
// Where the errors of a directive line stand, by the rule on error positions
// (`docs/conformance/prose.md`): a wrong character at that character, a
// missing part where it belongs, a handle or prefix over its length limit at
// its first character.
//
// Each input is given in two parts: the error stands where the second starts.

#![expect(missing_docs, reason = "test code")]

mod error_position_support;
mod position_support;

use rstest::rstest;

use rlsp_yaml_parser::loader::LoadError;
use rlsp_yaml_parser::{
    ErrorKind, MAX_DIRECTIVES_PER_DOC, MAX_TAG_HANDLE_BYTES, MAX_TAG_LEN, load, parse_events,
};

use error_position_support::assert_first_error_at;
use position_support::position_at;

/// Asserts that the first error of `before` followed by `from_the_error`
/// stands where the second part starts and has the message `message`,
/// through `parse_events` and through `load`.
fn assert_error(before: &str, from_the_error: &str, message: &str) {
    let input = format!("{before}{from_the_error}");
    let at = before.len();
    assert_first_error_at(&input, at);
    let text = parse_events(&input)
        .find_map(Result::err)
        .map(|error| error.message);
    assert_eq!(text.as_deref(), Some(message), "{input:?}");
    let loaded = load(&input).map(|_| ()).map_err(|error| {
        if let LoadError::Parse { pos, message, .. } = error {
            Some(((pos.byte_offset, pos.line, pos.column), message))
        } else {
            None
        }
    });
    assert_eq!(
        loaded,
        Err(Some((position_at(&input, at), message.to_owned()))),
        "load of {input:?}"
    );
}

fn first_error_line_and_column(input: &str) -> Option<(usize, usize)> {
    parse_events(input)
        .find_map(Result::err)
        .map(|error| (error.pos.line, error.pos.column))
}

fn first_error_kind(input: &str) -> Option<ErrorKind> {
    parse_events(input)
        .find_map(Result::err)
        .map(|error| error.kind)
}

fn loads(input: &str) -> bool {
    parse_events(input).all(|event| event.is_ok())
}

// ---------------------------------------------------------------------------
// The positions the plan names
// ---------------------------------------------------------------------------

#[rstest]
#[case::non_printable_in_a_yaml_name("%YA\x01ML 1.2", (1, 3))]
#[case::non_printable_in_a_reserved_parameter("%FOO b\x01r", (1, 6))]
#[case::non_printable_in_a_version("%YAML 1.\x012", (1, 8))]
#[case::non_printable_in_a_prefix("%TAG !e! tag:x\x01y", (1, 14))]
#[case::content_after_a_version("%YAML 1.2 foo", (1, 10))]
#[case::content_after_a_prefix("%TAG !e! tag:x foo", (1, 15))]
#[case::malformed_handle("%TAG e! tag:x", (1, 5))]
#[case::character_a_prefix_must_not_hold("%TAG !e! tag:x{y", (1, 14))]
#[case::version_without_a_dot("%YAML 12", (1, 8))]
#[case::handle_without_a_prefix("%TAG !e!", (1, 8))]
#[case::handle_and_a_blank_without_a_prefix("%TAG !e! ", (1, 9))]
#[case::letter_after_the_minor_number("%YAML 1.2x", (1, 9))]
#[case::letter_in_the_major_number("%YAML 1x.2", (1, 7))]
#[case::second_dot("%YAML 1.2.3", (1, 9))]
#[case::hash_after_the_minor_number("%YAML 1.2#c", (1, 9))]
#[case::letter_for_the_minor_number("%YAML 1.x", (1, 8))]
#[case::letter_for_the_major_number("%YAML x.2", (1, 6))]
#[case::major_number_too_large("%YAML 256.0", (1, 6))]
#[case::minor_number_too_large("%YAML 1.256", (1, 8))]
#[case::no_directives_end_before_content("%YAML 1.2\n\n  a: b\n", (3, 0))]
fn a_directive_error_has_the_line_and_column_the_plan_names(
    #[case] input: &str,
    #[case] expected: (usize, usize),
) {
    assert_eq!(first_error_line_and_column(input), Some(expected));
}

// ---------------------------------------------------------------------------
// A character that is not printable: at that character
// ---------------------------------------------------------------------------

#[rstest]
#[case::yaml_name("%YA", "\x01ML 1.2\n---\n", "name", "U+0001")]
#[case::yaml_name_after_multibyte_text("%YA日", "\x01ML 1.2\n---\n", "name", "U+0001")]
#[case::reserved_name("%FO", "\x07O a\n---\n", "name", "U+0007")]
#[case::reserved_parameter("%FOO b", "\x01r\n---\n", "parameter", "U+0001")]
#[case::reserved_parameter_after_multibyte_text("%FOO é", "\x01\n---\n", "parameter", "U+0001")]
#[case::reserved_second_parameter("%FOO a\tb ", "\x01\n---\n", "parameter", "U+0001")]
#[case::yaml_version("%YAML 1.", "\x012\n---\n", "parameter", "U+0001")]
#[case::yaml_after_the_version("%YAML 1.2 ", "\x01\n---\n", "parameter", "U+0001")]
#[case::yaml_before_the_version("%YAML ", "\x01 1.2\n---\n", "parameter", "U+0001")]
#[case::tag_prefix("%TAG !e! tag:x", "\x01y\n---\n", "parameter", "U+0001")]
#[case::tag_prefix_after_multibyte_text("%TAG !e! tag:é", "\x01\n---\n", "parameter", "U+0001")]
#[case::tag_handle("%TAG !", "\x01! tag:x\n---\n", "parameter", "U+0001")]
#[case::second_line("# c\r\n%FOO b", "\x01\r\n---\n", "parameter", "U+0001")]
#[case::byte_order_mark_before_the_line("\u{feff}%FOO b", "\x01\n---\n", "parameter", "U+0001")]
fn a_non_printable_character_in_a_directive_is_an_error_at_that_character(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] part: &str,
    #[case] code_point: &str,
) {
    assert_error(
        before,
        from_the_error,
        &format!("directive {part} contains non-printable character {code_point}"),
    );
    assert_eq!(
        first_error_kind(&format!("{before}{from_the_error}")),
        Some(ErrorKind::InvalidCharacter)
    );
}

// ---------------------------------------------------------------------------
// Content after the last parameter: at its first character
// ---------------------------------------------------------------------------

#[rstest]
#[case::word("%YAML 1.2 ", "foo", "\"foo\"")]
#[case::word_after_a_tab("%YAML\t1.2\t", "foo", "\"foo\"")]
#[case::multibyte_content("%YAML 1.2 ", "日", "\"日\"")]
#[case::word_and_a_comment("%YAML 1.2  ", "foo # c", "\"foo # c\"")]
#[case::second_line_with_carriage_return_line_feed("# c\r\n%YAML 1.2 ", "foo", "\"foo\"")]
#[case::byte_order_mark_before_the_line("\u{feff}%YAML 1.2 ", "foo", "\"foo\"")]
fn content_after_a_yaml_version_is_an_error_at_its_first_character(
    #[case] before: &str,
    #[case] content: &str,
    #[case] quoted: &str,
) {
    assert_error(
        before,
        &format!("{content}\n---\n"),
        &format!("malformed %YAML directive: unexpected trailing content {quoted}"),
    );
}

#[rstest]
#[case::word("%TAG !e! tag:x ", "foo\n---\n")]
#[case::word_after_tabs("%TAG\t!e!\ttag:x\t", "foo\n---\n")]
#[case::multibyte_content("%TAG !e! tag:é ", "日\n---\n")]
#[case::without_a_line_break("%TAG !e! tag:x  ", "foo")]
fn content_after_a_tag_prefix_is_an_error_at_its_first_character(
    #[case] before: &str,
    #[case] from_the_error: &str,
) {
    assert_error(
        before,
        from_the_error,
        "malformed %TAG directive: unexpected trailing content after prefix",
    );
}

// ---------------------------------------------------------------------------
// A handle or a prefix that is wrong
// ---------------------------------------------------------------------------

#[rstest]
#[case::no_leading_exclamation_mark("%TAG ", "e! tag:x\n---\n", "\"e!\"")]
#[case::no_closing_exclamation_mark("%TAG ", "!e tag:x\n---\n", "\"!e\"")]
#[case::after_tabs("%TAG\t\t", "e! tag:x\n---\n", "\"e!\"")]
#[case::multibyte_handle("%TAG ", "!é! tag:x\n---\n", "\"!é!\"")]
fn a_malformed_tag_handle_is_an_error_at_its_first_character(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] quoted: &str,
) {
    assert_error(
        before,
        from_the_error,
        &format!("malformed %TAG handle: {quoted} is not a valid tag handle"),
    );
}

// The message names no byte offset: the position stands in the error.
#[rstest]
#[case::brace("%TAG !e! tag:x", "{y\n---\n")]
#[case::multibyte_character("%TAG !e! tag:", "é{\n---\n")]
#[case::first_character_of_a_global_prefix("%TAG !e! ", "{tag\n---\n")]
#[case::percent_without_two_hex_digits("%TAG !e! tag:x", "%zz\n---\n")]
#[case::at_the_end_of_a_long_prefix(&format!("%TAG !e! tag:{}", "x".repeat(1000)), "{\n---\n")]
#[case::in_a_local_prefix("%TAG !e! !x", "{\n---\n")]
fn a_character_a_tag_prefix_must_not_hold_is_an_error_at_that_character(
    #[case] before: &str,
    #[case] from_the_error: &str,
) {
    assert_error(
        before,
        from_the_error,
        "tag prefix contains character not allowed in URI",
    );
}

// ---------------------------------------------------------------------------
// A missing part: where it belongs
// ---------------------------------------------------------------------------

#[rstest]
#[case::no_dot("%YAML 12", "\n---\n", "\"12\"")]
#[case::no_dot_at_the_end_of_the_input("%YAML 12", "", "\"12\"")]
#[case::no_dot_before_a_comment("%YAML 12", " # c\n---\n", "\"12 # c\"")]
#[case::no_version_before_a_comment("%YAML ", "#c\n---\n", "\"#c\"")]
#[case::no_version("%YAML", "\n---\n", "\"\"")]
#[case::no_dot_in_a_multibyte_version("%YAML 日", "\n---\n", "\"日\"")]
fn a_yaml_version_without_its_dot_is_an_error_at_the_end_of_the_version(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] quoted: &str,
) {
    assert_error(
        before,
        from_the_error,
        &format!("malformed %YAML directive: expected 'major.minor', got {quoted}"),
    );
}

#[rstest]
#[case::handle_alone(
    "%TAG !e!",
    "\n---\n",
    "malformed %TAG directive: expected 'handle prefix', got \"!e!\""
)]
#[case::handle_alone_at_the_end_of_the_input(
    "%TAG !e!",
    "",
    "malformed %TAG directive: expected 'handle prefix', got \"!e!\""
)]
#[case::no_parameter(
    "%TAG",
    "\n---\n",
    "malformed %TAG directive: expected 'handle prefix', got \"\""
)]
#[case::comment_where_the_handle_belongs(
    "%TAG ",
    "#c\n---\n",
    "malformed %TAG directive: expected 'handle prefix', got \"#c\""
)]
#[case::handle_with_a_hash_and_no_blank(
    "%TAG !e!#c",
    "\n---\n",
    "malformed %TAG directive: expected 'handle prefix', got \"!e!#c\""
)]
#[case::handle_and_a_blank("%TAG !e! ", "\n---\n", "malformed %TAG directive: missing prefix")]
#[case::handle_and_blanks_at_the_end_of_the_input(
    "%TAG !e! \t ",
    "",
    "malformed %TAG directive: missing prefix"
)]
fn a_tag_directive_without_its_prefix_is_an_error_where_the_prefix_belongs(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] message: &str,
) {
    assert_error(before, from_the_error, message);
}

// ---------------------------------------------------------------------------
// A handle or a prefix over its length limit: at its first character
// ---------------------------------------------------------------------------

fn handle_of(length: usize) -> String {
    format!("!{}!", "a".repeat(length - 2))
}

fn prefix_of(length: usize) -> String {
    format!("tag:{}", "x".repeat(length - 4))
}

#[test]
fn a_tag_handle_over_its_length_limit_is_an_error_at_its_first_character() {
    for length in [MAX_TAG_HANDLE_BYTES - 1, MAX_TAG_HANDLE_BYTES] {
        let input = format!("%TAG {} tag:x\n---\n", handle_of(length));
        assert!(loads(&input), "a handle of {length} bytes");
    }
    assert_error(
        "%TAG  ",
        &format!("{} tag:x\n---\n", handle_of(MAX_TAG_HANDLE_BYTES + 1)),
        &format!("tag handle exceeds maximum length of {MAX_TAG_HANDLE_BYTES} bytes"),
    );
}

#[test]
fn a_tag_prefix_over_its_length_limit_is_an_error_at_its_first_character() {
    for length in [MAX_TAG_LEN - 1, MAX_TAG_LEN] {
        let input = format!("%TAG !e! {}\n---\n", prefix_of(length));
        assert!(loads(&input), "a prefix of {length} bytes");
    }
    assert_error(
        "%TAG !e!  ",
        &format!("{}\n---\n", prefix_of(MAX_TAG_LEN + 1)),
        &format!("tag prefix exceeds maximum length of {MAX_TAG_LEN} bytes"),
    );
}

// The length is checked before the characters, so a prefix over the limit
// with a wrong character at its end is an error at its first character.
#[test]
fn a_tag_prefix_over_its_length_limit_with_a_wrong_character_is_an_error_at_its_first_character() {
    assert_error(
        "%TAG !e! ",
        &format!("{}{{\n---\n", prefix_of(MAX_TAG_LEN)),
        &format!("tag prefix exceeds maximum length of {MAX_TAG_LEN} bytes"),
    );
}

// ---------------------------------------------------------------------------
// A wrong character in a version number: at that character
// ---------------------------------------------------------------------------

#[rstest]
#[case::letter_after_the_minor_number("%YAML 1.2", "x\n---\n", "minor version: \"2x\"")]
#[case::letter_in_the_major_number("%YAML 1", "x.2\n---\n", "major version: \"1x\"")]
#[case::second_dot("%YAML 1.2", ".3\n---\n", "minor version: \"2.3\"")]
#[case::hash_after_the_minor_number("%YAML 1.2", "#c\n---\n", "minor version: \"2#c\"")]
#[case::letter_for_the_minor_number("%YAML 1.", "x\n---\n", "minor version: \"x\"")]
#[case::letter_for_the_major_number("%YAML ", "x.2\n---\n", "major version: \"x\"")]
#[case::multibyte_character_after_a_digit("%YAML 1.2", "日\n---\n", "minor version: \"2日\"")]
#[case::blank_in_the_major_number("%YAML 12", " 1.2\n---\n", "major version: \"12 1\"")]
#[case::no_major_number("%YAML ", ".2\n---\n", "major version: \"\"")]
#[case::no_minor_number("%YAML 1.", "\n---\n", "minor version: \"\"")]
#[case::major_number_too_large("%YAML ", "256.0\n---\n", "major version: \"256\"")]
#[case::minor_number_too_large("%YAML 1.", "256\n---\n", "minor version: \"256\"")]
#[case::after_tabs("%YAML\t1.", "x\n---\n", "minor version: \"x\"")]
fn a_wrong_character_in_a_yaml_version_is_an_error_at_that_character(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] message_end: &str,
) {
    assert_error(
        before,
        from_the_error,
        &format!("malformed %YAML {message_end}"),
    );
}

// ---------------------------------------------------------------------------
// Positions that stay
// ---------------------------------------------------------------------------

#[rstest]
#[case::before_content("%YAML 1.2\n\n", "  a: b\n")]
#[case::before_a_document_end("%YAML 1.2\n", "...\n")]
#[case::at_the_end_of_the_input("%YAML 1.2\n", "")]
#[case::after_a_tag_directive("%TAG !e! tag:x\n# c\n", "a\n")]
fn directives_without_a_directives_end_stay_an_error_where_it_is_missing(
    #[case] before: &str,
    #[case] from_the_error: &str,
) {
    assert_error(
        before,
        from_the_error,
        "directives must be followed by a '---' document-start marker",
    );
}

#[rstest]
#[case::second_yaml_directive(
    "%YAML 1.2\n",
    "%YAML 1.2\n---\n",
    "duplicate %YAML directive in the same document"
)]
#[case::second_tag_directive_for_a_handle(
    "%TAG !e! tag:x\n",
    "%TAG !e! tag:y\n---\n",
    "duplicate %TAG directive for handle \"!e!\""
)]
#[case::unsupported_major_version(
    "%YAML ",
    "2.1\n---\n",
    "unsupported YAML version 2.1: only 1.x is supported"
)]
fn a_duplicate_directive_and_an_unsupported_version_keep_their_positions(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] message: &str,
) {
    assert_error(before, from_the_error, message);
}

#[test]
fn a_directive_over_the_count_limit_stays_an_error_at_its_percent() {
    let within_the_limit = "%FOO a\n".repeat(MAX_DIRECTIVES_PER_DOC);
    assert!(loads(&format!("{within_the_limit}---\n")));
    assert_error(
        &within_the_limit,
        "%FOO a\n---\n",
        &format!("directive count exceeds maximum of {MAX_DIRECTIVES_PER_DOC} per document"),
    );
}
