// SPDX-License-Identifier: MIT
//
// Where the errors of a tag, an anchor and an alias stand, by the rule on
// error positions (`docs/conformance/prose.md`): a wrong character at that
// character, a missing part where it belongs, a tag or a name over its length
// limit at its indicator.
//
// Each input is given in two parts: the error stands where the second starts.

#![expect(missing_docs, reason = "test code")]

mod error_position_support;
mod position_support;

use rstest::rstest;

use rlsp_yaml_parser::loader::LoadError;
use rlsp_yaml_parser::{
    MAX_ANCHOR_NAME_BYTES, MAX_RESOLVED_TAG_LEN, MAX_TAG_LEN, load, parse_events,
};

use error_position_support::assert_first_error_at;
use position_support::position_at;

const WRONG_CHARACTER: &str = "verbatim tag URI contains character not allowed by YAML 1.2 §6.8.1";
const WRONG_PERCENT: &str = "verbatim tag URI contains invalid percent-encoding";
const NO_CLOSING: &str = "verbatim tag missing closing '>'";
const EMPTY_URI: &str = "verbatim tag URI must not be empty";
const WRONG_START: &str =
    "verbatim tag must begin with '!' (local tag) or be a valid URI (global tag)";
const NO_SUFFIX: &str = "shorthand tag requires a non-empty suffix";
const NO_NAME: &str = "anchor name must not be empty";
const WRONG_RESOLVED: &str = "resolved tag contains character not allowed in URI";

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

fn loads(input: &str) -> bool {
    parse_events(input).all(|event| event.is_ok()) && load(input).is_ok()
}

// ---------------------------------------------------------------------------
// The positions the plan names
// ---------------------------------------------------------------------------

#[rstest]
#[case::percent_without_two_hex_digits("a: !<fo%zz> x", (1, 7))]
#[case::blank_in_a_verbatim_tag("a: !<fo o> x", (1, 7))]
#[case::verbatim_tag_that_starts_with_a_dollar("a: !<$x> x", (1, 5))]
#[case::verbatim_tag_without_its_end("a: !<foo", (1, 8))]
#[case::empty_verbatim_tag("!<>", (1, 2))]
#[case::secondary_handle_without_a_suffix("a: !! x", (1, 5))]
#[case::named_handle_without_a_suffix("a: !e! x", (1, 6))]
#[case::anchor_without_a_name("a: & x", (1, 4))]
#[case::alias_without_a_name("a: *", (1, 4))]
fn a_tag_or_anchor_error_has_the_line_and_column_the_plan_names(
    #[case] input: &str,
    #[case] expected: (usize, usize),
) {
    assert_eq!(first_error_line_and_column(input), Some(expected));
}

// ---------------------------------------------------------------------------
// A wrong character in a verbatim tag: at that character
// ---------------------------------------------------------------------------

#[rstest]
#[case::blank("a: !<fo", " o> x\n", WRONG_CHARACTER)]
#[case::blank_after_multibyte_text("ä: !<fo", " o> x\n", WRONG_CHARACTER)]
#[case::blank_after_a_byte_order_mark("\u{feff}a: !<fo", " o> x\n", WRONG_CHARACTER)]
#[case::two_byte_character("a: !<fo", "é> x\n", WRONG_CHARACTER)]
#[case::four_byte_character("a: !<fo", "😀> x\n", WRONG_CHARACTER)]
#[case::tab("a: !<fo", "\to> x\n", WRONG_CHARACTER)]
#[case::brace_as_the_first_character("a: !<", "{x> x\n", WRONG_CHARACTER)]
#[case::percent_without_two_hex_digits("a: !<fo", "%zz> x\n", WRONG_PERCENT)]
#[case::percent_with_one_hex_digit("a: !<fo", "%4> x\n", WRONG_PERCENT)]
#[case::percent_at_the_end_of_the_line("a: !<fo", "%", WRONG_PERCENT)]
#[case::percent_after_a_valid_escape("a: !<fo%41", "%z> x\n", WRONG_PERCENT)]
#[case::dollar_as_the_first_character("a: !<", "$x> x\n", WRONG_START)]
#[case::colon_as_the_first_character("a: !<", ":x> x\n", WRONG_START)]
#[case::in_a_flow_sequence("[!<fo", " o>]\n", WRONG_CHARACTER)]
#[case::in_a_flow_mapping("{a: !<fo", "%zz>}\n", WRONG_PERCENT)]
#[case::on_the_second_line_of_a_flow_sequence("[a,\n !<fo", " o>]\n", WRONG_CHARACTER)]
#[case::on_the_second_line("a: b\nc: !<fo", " o> x\n", WRONG_CHARACTER)]
#[case::before_a_mapping_key("!<fo", " o> key: v\n", WRONG_CHARACTER)]
fn a_wrong_character_in_a_verbatim_tag_is_an_error_at_that_character(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] message: &str,
) {
    assert_error(before, from_the_error, message);
}

// ---------------------------------------------------------------------------
// A missing part: where it belongs
// ---------------------------------------------------------------------------

#[rstest]
#[case::at_the_end_of_the_input("a: !<foo", "")]
#[case::before_a_line_feed("a: !<foo", "\nb: c\n")]
#[case::before_a_carriage_return_and_a_line_feed("a: !<foo", "\r\nb: c\n")]
#[case::before_a_carriage_return("a: !<foo", "\rb: c\n")]
#[case::after_multibyte_text("ä: !<foo", "\n")]
#[case::nothing_after_the_opening("a: !<", "\n")]
#[case::in_a_flow_sequence("[!<foo", "\n]\n")]
fn a_verbatim_tag_without_its_end_is_an_error_at_the_end_of_the_line(
    #[case] before: &str,
    #[case] from_the_error: &str,
) {
    assert_error(before, from_the_error, NO_CLOSING);
}

#[rstest]
#[case::empty_uri("!<", ">\n", EMPTY_URI)]
#[case::empty_uri_as_a_value("a: !<", "> x\n", EMPTY_URI)]
#[case::empty_uri_in_a_flow_sequence("[!<", ">]\n", EMPTY_URI)]
#[case::exclamation_mark_alone("a: !<!", "> x\n", WRONG_START)]
fn a_verbatim_tag_without_its_uri_is_an_error_at_its_closing(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] message: &str,
) {
    assert_error(before, from_the_error, message);
}

#[rstest]
#[case::secondary_handle("a: !!", " x\n")]
#[case::secondary_handle_at_the_end_of_the_input("a: !!", "")]
#[case::secondary_handle_after_multibyte_text("ä: !!", " x\n")]
#[case::secondary_handle_before_a_character_no_suffix_holds("a: !!", "{\n")]
#[case::named_handle("a: !e!", " x\n")]
#[case::named_handle_at_the_end_of_the_input("a: !e!", "")]
#[case::long_named_handle("a: !handle-1!", " x\n")]
#[case::secondary_handle_in_a_flow_sequence("[!!", "]\n")]
#[case::named_handle_in_a_flow_sequence("[!e!", " x]\n")]
#[case::secondary_handle_before_a_mapping_key("!!", " key: v\n")]
fn a_tag_handle_without_a_suffix_is_an_error_right_after_the_handle(
    #[case] before: &str,
    #[case] from_the_error: &str,
) {
    assert_error(before, from_the_error, NO_SUFFIX);
}

#[rstest]
#[case::anchor_before_a_blank("a: &", " x\n")]
#[case::anchor_at_the_end_of_the_input("&", "")]
#[case::anchor_in_a_sequence_entry("- &", "\n")]
#[case::anchor_after_multibyte_text("ä: &", " x\n")]
#[case::anchor_before_a_mapping_key("&", " key: v\n")]
#[case::anchor_in_a_flow_sequence("[&", "]\n")]
#[case::anchor_on_the_second_line_of_a_flow_sequence("[a,\n &", " b]\n")]
#[case::alias_at_the_end_of_the_input("a: *", "")]
#[case::alias_before_a_line_break("a: *", "\n")]
#[case::alias_before_a_blank("- *", " x\n")]
#[case::alias_in_a_flow_sequence("[*", "]\n")]
fn an_anchor_or_alias_without_a_name_is_an_error_right_after_its_indicator(
    #[case] before: &str,
    #[case] from_the_error: &str,
) {
    assert_error(before, from_the_error, NO_NAME);
}

// ---------------------------------------------------------------------------
// A tag or a name over its length limit: at its indicator
// ---------------------------------------------------------------------------

#[rstest]
#[case::anchor("a: ", "&", " x\n")]
#[case::anchor_in_a_flow_sequence("[", "&", " x]\n")]
#[case::alias("a: ", "*", "\n")]
#[case::alias_in_a_flow_sequence("[", "*", "]\n")]
fn a_name_over_its_length_limit_is_an_error_at_its_indicator(
    #[case] before: &str,
    #[case] indicator: &str,
    #[case] after: &str,
    #[values("a", "锚")] character: &str,
) {
    let name_of = |bytes: usize| character.repeat(bytes / character.len());
    let at_the_limit = name_of(MAX_ANCHOR_NAME_BYTES);
    let over_the_limit = format!("{at_the_limit}{character}");
    assert!(at_the_limit.len() <= MAX_ANCHOR_NAME_BYTES);
    assert!(over_the_limit.len() > MAX_ANCHOR_NAME_BYTES);
    if indicator == "&" {
        assert!(loads(&format!("{before}{indicator}{at_the_limit}{after}")));
    }
    assert_error(
        before,
        &format!("{indicator}{over_the_limit}{after}"),
        &format!("anchor name exceeds maximum length of {MAX_ANCHOR_NAME_BYTES} bytes"),
    );
}

#[test]
fn an_alias_with_a_name_at_the_length_limit_loads() {
    let name = "a".repeat(MAX_ANCHOR_NAME_BYTES);
    assert!(loads(&format!("- &{name} x\n- *{name}\n")));
}

#[rstest]
#[case::verbatim("!<tag:", ">", 4, "verbatim tag URI exceeds")]
#[case::primary_handle("!", "", 0, "tag exceeds")]
fn a_tag_over_its_length_limit_stays_an_error_at_its_exclamation_mark(
    #[case] open: &str,
    #[case] close: &str,
    #[case] counted_before_the_filler: usize,
    #[case] message_start: &str,
) {
    let tag_of = |bytes: usize| {
        format!(
            "{open}{}{close}",
            "a".repeat(bytes - counted_before_the_filler)
        )
    };
    for bytes in [MAX_TAG_LEN - 1, MAX_TAG_LEN] {
        let input = format!("--- {} x\n", tag_of(bytes));
        assert!(loads(&input), "a tag of {bytes} bytes");
    }
    assert_error(
        "--- ",
        &format!("{} x\n", tag_of(MAX_TAG_LEN + 1)),
        &format!("{message_start} maximum length of {MAX_TAG_LEN} bytes"),
    );
}

// With a handle that resolves to a prefix, the resolved tag reaches its own
// limit first; that error stands at the `!` too.
#[rstest]
#[case::secondary_handle("--- ", "!!", 0)]
#[case::named_handle("%TAG !e! tag:e,\n--- ", "!e!", 2)]
fn a_shorthand_tag_over_its_length_limit_stays_an_error_at_its_exclamation_mark(
    #[case] before: &str,
    #[case] handle: &str,
    #[case] counted_before_the_filler: usize,
) {
    let tag_of =
        |bytes: usize| format!("{handle}{}", "a".repeat(bytes - counted_before_the_filler));
    assert_error(
        before,
        &format!("{} x\n", tag_of(MAX_TAG_LEN)),
        &format!("resolved tag exceeds maximum length of {MAX_RESOLVED_TAG_LEN} bytes"),
    );
    assert_error(
        before,
        &format!("{} x\n", tag_of(MAX_TAG_LEN + 1)),
        &format!("tag exceeds maximum length of {MAX_TAG_LEN} bytes"),
    );
}

// ---------------------------------------------------------------------------
// A resolved tag with a character a URI must not hold: stays at the `!`
// ---------------------------------------------------------------------------

#[rstest]
#[case::secondary_handle("--- ", "!!a%20b x\n")]
#[case::named_handle("%TAG !e! tag:e,\n--- ", "!e!a%20b x\n")]
#[case::primary_handle("%TAG ! tag:e,\n--- ", "!a%20b x\n")]
#[case::named_handle_after_multibyte_text("%TAG !e! tag:e,\n---\nä: ", "!e!a%20b x\n")]
fn a_resolved_tag_with_a_wrong_character_stays_an_error_at_its_exclamation_mark(
    #[case] before: &str,
    #[case] from_the_error: &str,
) {
    assert_error(before, from_the_error, WRONG_RESOLVED);
}

// ---------------------------------------------------------------------------
// Inputs that load stay inputs that load
// ---------------------------------------------------------------------------

#[rstest]
#[case::local_verbatim_tag("a: !<!local> x\n")]
#[case::verbatim_tag_that_starts_with_an_escape("a: !<%41> x\n")]
#[case::verbatim_tag_with_an_escape("a: !<tag:x%2Fy> x\n")]
#[case::non_specific_tag("a: ! x\n")]
#[case::anchor_and_alias("- &a x\n- *a\n")]
fn a_valid_tag_or_anchor_loads(#[case] input: &str) {
    assert!(loads(input));
}
