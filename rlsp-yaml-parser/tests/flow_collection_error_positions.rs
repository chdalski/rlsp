// SPDX-License-Identifier: MIT
//
// Where the errors of a flow collection stand, by the rule on error positions
// (`docs/conformance/prose.md`): at the first character that must not be
// there, and a key or a scalar over its length limit at its first character.
//
// Each input is given in two parts: the error stands where the second starts.

#![expect(missing_docs, reason = "test code")]

mod error_position_support;
mod position_support;

use rstest::rstest;

use rlsp_yaml_parser::loader::LoadError;
use rlsp_yaml_parser::{MAX_COLLECTION_DEPTH, load, parse_events};

use error_position_support::assert_first_error_at;
use position_support::position_at;

const CONTINUATION: &str = "flow collection continuation line is not indented enough";
const ANCHOR_GLUED: &str = "anchor must be separated from node content by whitespace";
const TAG_GLUED: &str = "tag must be separated from node content by whitespace";
const KEY_TOO_LONG: &str = "implicit flow key exceeds 1024 Unicode characters (YAML 1.2 §7.4.3)";
const SCALAR_TOO_LONG: &str = "scalar exceeds maximum allowed length (1 MiB)";
const UNTERMINATED: &str = "unterminated flow collection: unexpected end of input";
const MAX_SCALAR_LEN: usize = 1024 * 1024;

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
    assert_eq!(text.as_deref(), Some(message), "{before:?}");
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
        "load after {before:?}"
    );
}

fn loads(input: &str) -> bool {
    parse_events(input).all(|event| event.is_ok()) && load(input).is_ok()
}

// ---------------------------------------------------------------------------
// The positions the plan names
// ---------------------------------------------------------------------------

#[rstest]
#[case::continuation_line_with_too_little_indentation("k:\n  x: [a,\n  b]\n", (3, 2))]
#[case::tag_glued_to_its_content("[!t\"x\"]", (1, 3))]
#[case::anchor_glued_to_its_content("[&a[x]]", (1, 3))]
fn a_flow_collection_error_has_the_line_and_column_the_plan_names(
    #[case] input: &str,
    #[case] expected: (usize, usize),
) {
    let position = parse_events(input)
        .find_map(Result::err)
        .map(|error| (error.pos.line, error.pos.column));
    assert_eq!(position, Some(expected));
}

// ---------------------------------------------------------------------------
// A continuation line with too little indentation: at its first character
// that is not a blank
// ---------------------------------------------------------------------------

#[rstest]
#[case::at_the_column_of_the_key("k:\n  x: [a,\n  ", "b]\n")]
#[case::multibyte_text("k:\n  x: [a,\n  ", "日]\n")]
#[case::after_multibyte_text("ä:\n  ü: [é,\n  ", "b]\n")]
#[case::tab_after_a_space("k:\n  x: {a: 1,\n \t", "b: 2}\n")]
#[case::after_crlf("k:\r\n  x: [a,\r\n  ", "b]\r\n")]
#[case::tab_after_a_space_after_crlf("k:\r\n  x: [a,\r\n \t", "b]\r\n")]
#[case::at_column_zero("k:\n  x: [a,\n", "b]\n")]
#[case::closing_bracket_in_a_sequence_entry("- [a,\n", "]\n")]
#[case::comment_line("k:\n  x: [a,\n  ", "# c\n   b]\n")]
#[case::after_a_blank_line("k:\n  x: [a,\n\n  ", "b]\n")]
#[case::in_a_nested_collection("k:\n  x: [a, [b,\n  ", "c]]\n")]
#[case::after_a_byte_order_mark("\u{FEFF}k:\n  x: [a,\n  ", "b]\n")]
fn a_continuation_line_with_too_little_indentation_is_an_error_at_its_first_character(
    #[case] before: &str,
    #[case] from_the_error: &str,
) {
    assert_error(before, from_the_error, CONTINUATION);
}

// ---------------------------------------------------------------------------
// A property glued to its content: at the first character after the property
// ---------------------------------------------------------------------------

#[rstest]
#[case::tag_before_a_quoted_scalar("[!t", "\"x\"]", TAG_GLUED)]
#[case::tag_before_a_flow_sequence("[!t", "[x]]", TAG_GLUED)]
#[case::tag_in_a_flow_mapping_value("{a: !t", "\"x\"}", TAG_GLUED)]
#[case::tag_after_an_entry("[a, !t", "\"x\"]", TAG_GLUED)]
#[case::tag_after_a_multibyte_entry("[é, !t", "\"x\"]", TAG_GLUED)]
#[case::secondary_tag("[!!str", "\"x\"]", TAG_GLUED)]
#[case::verbatim_tag("[!<tag:x>", "\"y\"]", TAG_GLUED)]
#[case::verbatim_tag_before_a_letter("[!<x>", "a]", TAG_GLUED)]
#[case::bare_tag("[!", "\"x\"]", TAG_GLUED)]
#[case::bare_tag_before_a_multibyte_character("[!", "é\"x\"]", TAG_GLUED)]
#[case::tag_before_a_quote_at_the_end_of_the_input("[!t", "\"", TAG_GLUED)]
#[case::tag_on_a_later_line("[a\n b, !t", "[x]]", TAG_GLUED)]
#[case::tag_after_a_byte_order_mark("\u{FEFF}[!t", "\"x\"]", TAG_GLUED)]
#[case::second_tag("[!a !b", "\"x\"]", TAG_GLUED)]
#[case::anchor_before_a_flow_sequence("[&a", "[x]]", ANCHOR_GLUED)]
#[case::multibyte_anchor("[&日", "[x]]", ANCHOR_GLUED)]
#[case::anchor_of_a_flow_mapping_key("{&a", "[x]: 1}", ANCHOR_GLUED)]
#[case::anchor_before_a_flow_mapping("{&a", "{b: 1}: 2}", ANCHOR_GLUED)]
#[case::anchor_on_a_later_line("[\n&a", "[x]]", ANCHOR_GLUED)]
#[case::anchor_after_a_multibyte_entry("[é, &a", "[x]]", ANCHOR_GLUED)]
#[case::second_anchor("[&a &b", "[x]]", ANCHOR_GLUED)]
#[case::anchor_in_a_block_mapping_value("ä: [&a", "{b: 1}]\n", ANCHOR_GLUED)]
#[case::anchor_after_a_byte_order_mark("\u{FEFF}[&a", "[x]]", ANCHOR_GLUED)]
fn a_property_glued_to_its_content_is_an_error_at_the_first_character_after_it(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] message: &str,
) {
    assert_error(before, from_the_error, message);
}

// A property at the end of the input is no glued property: the collection
// is not closed.
#[rstest]
#[case::tag("[!t")]
#[case::anchor("[&a")]
fn a_property_at_the_end_of_the_input_is_an_unterminated_collection(#[case] input: &str) {
    assert_error(input, "", UNTERMINATED);
}

#[test]
fn a_verbatim_tag_at_the_end_of_the_input_is_an_error_where_its_end_is_missing() {
    assert_error("[!<x", "", "verbatim tag missing closing '>'");
}

// ---------------------------------------------------------------------------
// An implicit flow key over 1024 characters: at its first character
// ---------------------------------------------------------------------------

/// A flow sequence of `length` characters on one line.
fn flow_sequence_of(length: usize) -> String {
    format!("[{}a]", "a,".repeat((length - 3) / 2))
}

#[rstest]
#[case::plain_key("[", "a".repeat(1025))]
#[case::plain_multibyte_key("[", "日".repeat(1025))]
#[case::plain_key_after_an_entry("[é, ", "a".repeat(1025))]
#[case::double_quoted_key("[", format!("\"{}\"", "a".repeat(1023)))]
#[case::single_quoted_key("[", format!("'{}'", "é".repeat(1023)))]
#[case::alias_key("- &a x\n- [", format!("*a{}", " ".repeat(1023)))]
#[case::flow_sequence_key("[", flow_sequence_of(1025))]
#[case::plain_key_in_a_sequence_entry("k:\n  - [", "a".repeat(1025))]
#[case::plain_key_after_a_tag("[!!str ", "a".repeat(1025))]
#[case::plain_key_after_an_anchor("[&a ", "a".repeat(1025))]
#[case::plain_key_on_a_later_line("[x,\n ", "a".repeat(1025))]
#[case::plain_key_after_a_byte_order_mark("\u{FEFF}[", "a".repeat(1025))]
fn an_implicit_flow_key_over_its_length_limit_is_an_error_at_its_first_character(
    #[case] before: &str,
    #[case] key: String,
) {
    assert_eq!(key.chars().count(), 1025);
    assert_error(before, &format!("{key}: v]\n"), KEY_TOO_LONG);
}

#[rstest]
#[case::plain_key("[", "a".repeat(1024))]
#[case::plain_multibyte_key("[", "日".repeat(1024))]
#[case::double_quoted_key("[", format!("\"{}\"", "a".repeat(1022)))]
#[case::flow_sequence_key("[", flow_sequence_of(1023))]
fn an_implicit_flow_key_at_its_length_limit_loads(#[case] before: &str, #[case] key: String) {
    assert!(key.chars().count() >= 1023);
    assert!(loads(&format!("{before}{key}: v]\n")));
}

// ---------------------------------------------------------------------------
// A plain scalar over the length limit that spans several lines: at its
// first character
// ---------------------------------------------------------------------------

/// A plain scalar of two lines whose folded text has `length` bytes: `first`,
/// the space of the fold and a second line of `b`.
fn two_line_scalar(first: &str, line_break: &str, length: usize) -> String {
    format!(
        "{first}{line_break} {}",
        "b".repeat(length - first.len() - " ".len())
    )
}

#[rstest]
#[case::after_the_bracket_and_a_blank("[ ", "a", "\n", "]")]
#[case::multibyte_text("[ ", "é ü", "\n", "]")]
#[case::after_crlf("[ ", "é", "\r\n", "]")]
#[case::after_an_entry("[x, ", "a", "\n", "]")]
#[case::flow_mapping_key("{x: 1, ", "a", "\n", "}")]
#[case::on_a_later_line("[x,\n   ", "a", "\n", "]")]
#[case::in_a_block_mapping_value("ä: [", "a", "\n", "]")]
fn a_plain_scalar_over_the_length_limit_on_a_later_line_is_an_error_at_its_first_character(
    #[case] before: &str,
    #[case] first: &str,
    #[case] line_break: &str,
    #[case] closing: &str,
) {
    let at_the_limit = two_line_scalar(first, line_break, MAX_SCALAR_LEN);
    assert!(loads(&format!("{before}{at_the_limit}{closing}\n")));
    let over_the_limit = two_line_scalar(first, line_break, MAX_SCALAR_LEN + 1);
    assert_error(
        before,
        &format!("{over_the_limit}{closing}\n"),
        SCALAR_TOO_LONG,
    );
}

#[test]
fn a_plain_scalar_over_the_length_limit_on_its_third_line_is_an_error_at_its_first_character() {
    let line = "b".repeat(MAX_SCALAR_LEN / 2);
    assert_error("[x, ", &format!("a\n {line}\n {line}]"), SCALAR_TOO_LONG);
}

// ---------------------------------------------------------------------------
// Positions that stay
// ---------------------------------------------------------------------------

#[rstest]
#[case::unterminated_collection("[a", "", UNTERMINATED)]
#[case::unterminated_collection_after_a_line_break("[a,\n", "", UNTERMINATED)]
#[case::missing_comma("[é, \"x\" ", "\"y\"]", "missing comma in flow sequence")]
#[case::second_tag("[!a ", "!b x]", "a node may not have more than one tag")]
#[case::second_anchor("[&a ", "&b x]", "a node may not have more than one anchor")]
fn an_error_the_rule_fits_keeps_its_position(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] message: &str,
) {
    assert_error(before, from_the_error, message);
}

#[test]
fn the_nesting_depth_stays_an_error_at_the_bracket_over_the_limit() {
    // The loader has a depth limit of its own, so `load` gets no position
    // check here.
    let input = "[".repeat(MAX_COLLECTION_DEPTH + 1);
    assert_first_error_at(&input, MAX_COLLECTION_DEPTH);
    assert!(load(&input).is_err());
}
