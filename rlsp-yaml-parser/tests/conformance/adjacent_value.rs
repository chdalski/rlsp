// SPDX-License-Identifier: MIT
//
// A value adjacent to its `:` in a flow collection (YAML 1.2.2 §7.4.2).  Only a
// JSON-like key takes one ([148], [149], [153]): a quoted scalar or a flow
// collection, with or without properties ([157], [160]).  After a plain scalar
// or an alias the `:` needs a separation before its value ([147]).  The key of
// a single pair in a flow sequence stands on the line of its `:` ([155]),
// unless a `?` introduces it ([150], [143]).
//
// The expected events are in the notation of `fy-tool --testsuite`
// (`libfyaml_events`).  Where a table says that libfyaml yields them, they are
// its output for the input (1.0.0-rc2), recorded once.

use rlsp_yaml_parser::{Error, Event, Span, load, parse_events};
use rstest::rstest;

use super::libfyaml_events::render_events;

fn first_error(input: &str) -> Option<Error> {
    parse_events(input).find_map(Result::err)
}

/// `parse_events` reports `message` at `byte_offset`, and `load` reports an
/// error too.
fn assert_error(input: &str, message: &str, byte_offset: usize) {
    let error = first_error(input);
    assert!(error.is_some(), "no error for {input:?}");
    let error = error.unwrap();
    assert_eq!(
        (error.message.as_str(), error.pos.byte_offset),
        (message, byte_offset),
        "input: {input:?}"
    );
    assert!(load(input).is_err(), "the loader reads {input:?}");
}

/// `parse_events` yields `expected`, and `load` reads the input.
fn assert_events(input: &str, expected: &str) {
    assert_eq!(
        render_events(input).as_deref(),
        Ok(expected),
        "input: {input:?}"
    );
    assert!(load(input).is_ok(), "the loader rejects {input:?}");
}

// A plain scalar and an alias are no JSON-like nodes ([159]): the `:` after
// them needs a separation before its value ([147], with [145] and [152]).
// libfyaml loads these inputs; see "Deviations from libfyaml" in
// `docs/conformance/design-decisions.md`.
#[rstest]
#[case::plain_key_in_a_value("x: [a:[b]]\n", "invalid character ':' inside flow collection", 5)]
#[case::plain_key_in_an_item("- [a:[b]]\n", "invalid character ':' inside flow collection", 4)]
#[case::plain_key_and_a_flow_mapping(
    "x: [a:{b: 1}]\n",
    "invalid character ':' inside flow collection",
    5
)]
#[case::plain_key_on_the_marker_line(
    "--- [a:[b]]\n",
    "invalid character ':' inside flow collection",
    6
)]
#[case::plain_key_after_a_tag("x: !t [a:[b]]\n", "invalid character ':' inside flow collection", 8)]
#[case::plain_key_after_a_quoted_item(
    "[\"q\", a:[b]]\n",
    "invalid character ':' inside flow collection",
    7
)]
#[case::plain_key_and_a_tab_before_the_colon(
    "x: [a\t:[b]]\n",
    "invalid character ':' inside flow collection",
    6
)]
#[case::plain_key_and_a_comment_after_the_sequence(
    "x: [a:[b]] # c\n",
    "invalid character ':' inside flow collection",
    5
)]
#[case::multi_byte_plain_key("x: [é:[b]]\n", "invalid character ':' inside flow collection", 6)]
#[case::alias_key_and_a_flow_sequence(
    "x: [*a :[b]]\n",
    "invalid character ':' inside flow collection",
    7
)]
#[case::alias_key_in_a_flow_mapping_and_a_flow_sequence(
    "{*a :[b]}\n",
    "invalid character ':' inside flow collection",
    4
)]
#[case::alias_key_and_a_scalar("x: [*a :b]\n", "missing comma in flow sequence", 7)]
#[case::alias_key_at_the_root_and_a_scalar("[*a :b]\n", "missing comma in flow sequence", 4)]
#[case::alias_key_in_a_flow_mapping("{*a :b}\n", "missing comma in flow mapping", 4)]
#[case::alias_key_in_a_flow_mapping_in_a_value("x: {*a :b}\n", "missing comma in flow mapping", 7)]
fn value_glued_to_the_colon_of_a_plain_or_alias_key_is_an_error(
    #[case] input: &str,
    #[case] message: &str,
    #[case] byte_offset: usize,
) {
    assert_error(input, message, byte_offset);
}

// A flow collection is a JSON-like key ([157], [160]), so a single pair takes
// its value adjacent to the `:` ([153]), wherever the pair stands.  An explicit
// key may span lines ([150], [143], [148]).  libfyaml yields these events.
#[rstest]
#[case::flow_sequence_key(
    "[[x]:2]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::flow_mapping_key(
    "[{a: 1}:2]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+MAP {}\n=VAL :a\n=VAL :1\n-MAP\n=VAL :2\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::flow_mapping_key_in_a_later_entry(
    "[x, {a: b}:c]\n",
    "+STR\n+DOC\n+SEQ []\n=VAL :x\n+MAP {}\n+MAP {}\n=VAL :a\n=VAL :b\n-MAP\n=VAL :c\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::flow_sequence_as_value(
    "[[x]:[y]]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :x\n-SEQ\n+SEQ []\n=VAL :y\n-SEQ\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::quoted_scalar_as_value(
    "[[x]:\"y\"]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :x\n-SEQ\n=VAL \"y\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::two_pairs(
    "[[x]:2, [y]:3]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n+MAP {}\n+SEQ []\n=VAL :y\n-SEQ\n=VAL :3\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::anchored_key(
    "[&a [x]:2]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ [] &a\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::anchor_with_a_multi_byte_name(
    "[&ä [x]:2]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ [] &ä\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::tagged_key(
    "[!t [x]:2]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ [] <!t>\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::explicit_key(
    "[? [x]:2]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::blank_before_the_colon(
    "[ [x] :2 ]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::tab_before_the_colon(
    "[[x]\t:2]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::pair_on_the_second_line(
    "[\n[x]:2]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::pair_on_the_second_line_of_a_value(
    "x: [\n [x]:2]\n",
    "+STR\n+DOC\n+MAP\n=VAL :x\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n-SEQ\n-MAP\n-DOC\n-STR\n"
)]
#[case::pair_on_its_own_line_of_a_value(
    "k: [\n  [x]:2\n  ]\n",
    "+STR\n+DOC\n+MAP\n=VAL :k\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n-SEQ\n-MAP\n-DOC\n-STR\n"
)]
#[case::comment_after_the_value(
    "[[x]:2 # c\n]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::explicit_key_that_spans_lines(
    "[? [a,\n b]:v]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :a\n=VAL :b\n-SEQ\n=VAL :v\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::explicit_key_on_the_next_line(
    "[?\n [a,\n b]:v]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :a\n=VAL :b\n-SEQ\n=VAL :v\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::explicit_key_with_its_anchor_on_the_line_before(
    "[? &a\n [x]:2]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ [] &a\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::explicit_quoted_key_and_the_colon_on_the_next_line(
    "[? \"a\"\n:b]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL \"a\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::explicit_key_that_holds_a_pair_and_spans_lines(
    "[? [a: 1,\n b]:v]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n+MAP {}\n=VAL :a\n=VAL :1\n-MAP\n=VAL :b\n-SEQ\n=VAL :v\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
fn single_pair_with_a_json_like_key_takes_a_glued_value(
    #[case] input: &str,
    #[case] expected: &str,
) {
    assert_events(input, expected);
}

// [155] `c-s-implicit-json-key`: the key of a single pair, with its
// properties, stands on the line of its `:`.  libfyaml rejects these too.
#[rstest]
#[case::flow_sequence_key_that_ends_after_a_quoted_item(
    "[ [a,\n \"b\"]:v ]\n",
    "missing comma in flow sequence",
    11
)]
#[case::the_same_in_a_value("x: [ [a,\n \"b\"]:v ]\n", "missing comma in flow sequence", 14)]
#[case::flow_mapping_key_that_ends_after_a_quoted_value(
    "[ {a: 1,\n \"b\": 2}:v ]\n",
    "missing comma in flow sequence",
    17
)]
#[case::key_broken_by_a_crlf("[ [a,\r\n \"b\"]:v ]\n", "missing comma in flow sequence", 12)]
#[case::key_broken_by_a_cr("[ [a,\r \"b\"]:v ]\n", "missing comma in flow sequence", 11)]
fn value_glued_to_a_flow_key_that_starts_on_an_earlier_line_is_an_error(
    #[case] input: &str,
    #[case] message: &str,
    #[case] byte_offset: usize,
) {
    assert_error(input, message, byte_offset);
}

// Errors that the test for an adjacent value leaves as they are.  The root
// forms `[a:[b]]`, `{a:[b]}`, and `[a:{b: 1}]` are in `tests/error_reporting.rs`
// (`a_colon_that_is_no_scalar_content_is_named_by_the_flow_error`).
#[rstest]
#[case::plain_key_in_a_flow_mapping_in_a_value(
    "x: {a:[b]}\n",
    "invalid character ':' inside flow collection",
    5
)]
#[case::colon_on_the_line_after_a_flow_key("[[x]\n:2]\n", "missing comma in flow sequence", 5)]
#[case::colon_on_the_line_after_a_quoted_key("[\"a\"\n:b]\n", "missing comma in flow sequence", 5)]
#[case::colon_on_the_line_after_a_quoted_key_in_a_value(
    "x: [\"a\"\n :b]\n",
    "missing comma in flow sequence",
    9
)]
#[case::colon_after_a_crlf_after_a_quoted_key(
    "[\"a\"\r\n:b]\n",
    "missing comma in flow sequence",
    6
)]
#[case::colon_after_a_comment_after_a_quoted_key(
    "[\"a\" #c\n:b]\n",
    "missing comma in flow sequence",
    8
)]
#[case::flow_key_that_spans_lines("[ [a,\n b]:v ]\n", "missing comma in flow sequence", 9)]
#[case::flow_key_that_spans_lines_in_a_value(
    "x: [ [a,\n b]:v ]\n",
    "missing comma in flow sequence",
    12
)]
#[case::anchor_on_the_line_before_a_flow_key("[&a\n [x]:2]\n", "missing comma in flow sequence", 8)]
#[case::tag_on_the_line_before_a_flow_key("[!t\n [x]:2]\n", "missing comma in flow sequence", 8)]
#[case::anchor_on_the_line_before_a_flow_key_in_a_value(
    "x: [&a\n [x]:2]\n",
    "missing comma in flow sequence",
    11
)]
#[case::anchor_and_a_cr_before_a_flow_key("[&a\r [x]:2]\n", "missing comma in flow sequence", 8)]
#[case::anchor_and_a_crlf_before_a_flow_key(
    "[&a\r\n [x]:2]\n",
    "missing comma in flow sequence",
    9
)]
#[case::comment_glued_to_the_colon_of_a_quoted_key(
    "[\"a\":#c\n]\n",
    "invalid character '#' inside flow collection",
    5
)]
#[case::anchor_after_a_quoted_item("[\"a\" &x :b]\n", "missing comma in flow sequence", 5)]
#[case::anchor_after_a_quoted_key_in_a_flow_mapping(
    "{\"a\" &x :b}\n",
    "missing comma in flow mapping",
    5
)]
#[case::second_glued_colon_in_a_pair("[a: [x]:2]\n", "missing comma in flow sequence", 7)]
#[case::second_glued_colon_in_a_flow_mapping("{a: [x]:2}\n", "missing comma in flow mapping", 7)]
#[case::glued_colon_after_a_quoted_value("{\"a\": \"b\":c}\n", "missing comma in flow mapping", 9)]
fn other_errors_keep_their_message_and_position(
    #[case] input: &str,
    #[case] message: &str,
    #[case] byte_offset: usize,
) {
    assert_error(input, message, byte_offset);
}

// Results that the test for an adjacent value leaves as they are; `{"a":b}`,
// `{[x]:2}`, and `a: [[x]:2]` are in `libfyaml_events`.  A flow
// mapping has no single-line rule for its keys ([148]).  The cases named
// `kept_deviation` load though [155] forbids them: the plan
// `2026-11-27-parser-conformance-bug-fixes` keeps them under "Kept deviations"
// and "Adjacent values" until the user decides on multi-line implicit keys.
#[rstest]
#[case::plain_scalar_with_a_colon(
    "x: [a:b]\n",
    "+STR\n+DOC\n+MAP\n=VAL :x\n+SEQ []\n=VAL :a:b\n-SEQ\n-MAP\n-DOC\n-STR\n"
)]
#[case::plain_scalar_with_a_colon_before_a_quote(
    "[a:\"b\"]\n",
    "+STR\n+DOC\n+SEQ []\n=VAL :a:\"b\"\n-SEQ\n-DOC\n-STR\n"
)]
#[case::quoted_key(
    "[\"a\":b]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL \"a\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::multi_byte_quoted_key(
    "[\"é\":b]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL \"é\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::flow_key_that_holds_a_multi_byte_quoted_item(
    "[[\"é\"]:b]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL \"é\n-SEQ\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::quoted_key_and_a_flow_sequence(
    "x: [\"a\":[b]]\n",
    "+STR\n+DOC\n+MAP\n=VAL :x\n+SEQ []\n+MAP {}\n=VAL \"a\n+SEQ []\n=VAL :b\n-SEQ\n-MAP\n-SEQ\n-MAP\n-DOC\n-STR\n"
)]
#[case::alias_key_with_a_separated_value_in_a_flow_mapping(
    "{*a : b}\n",
    "+STR\n+DOC\n+MAP {}\n=ALI *a\n=VAL :b\n-MAP\n-DOC\n-STR\n"
)]
#[case::alias_key_with_a_separated_value(
    "[*a : b]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=ALI *a\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::anchor_before_a_plain_scalar_that_starts_with_a_colon(
    "[&x :b]\n",
    "+STR\n+DOC\n+SEQ []\n=VAL &x ::b\n-SEQ\n-DOC\n-STR\n"
)]
#[case::the_same_in_a_flow_mapping(
    "{&x :b}\n",
    "+STR\n+DOC\n+MAP {}\n=VAL &x ::b\n=VAL :\n-MAP\n-DOC\n-STR\n"
)]
#[case::anchor_after_an_entry_before_such_a_scalar(
    "{\"a\": \"b\", &x :c}\n",
    "+STR\n+DOC\n+MAP {}\n=VAL \"a\n=VAL \"b\n=VAL &x ::c\n=VAL :\n-MAP\n-DOC\n-STR\n"
)]
#[case::explicit_key_after_an_entry_before_such_a_scalar(
    "{\"a\": \"b\", ? :c}\n",
    "+STR\n+DOC\n+MAP {}\n=VAL \"a\n=VAL \"b\n=VAL ::c\n=VAL :\n-MAP\n-DOC\n-STR\n"
)]
#[case::anchor_after_a_quoted_item_and_a_comma(
    "[\"a\", &x :c]\n",
    "+STR\n+DOC\n+SEQ []\n=VAL \"a\n=VAL &x ::c\n-SEQ\n-DOC\n-STR\n"
)]
#[case::explicit_key_after_a_flow_key_entry(
    "{[x]: \"b\", ? :c}\n",
    "+STR\n+DOC\n+MAP {}\n+SEQ []\n=VAL :x\n-SEQ\n=VAL \"b\n=VAL ::c\n=VAL :\n-MAP\n-DOC\n-STR\n"
)]
#[case::value_on_the_line_after_the_colon(
    "[a:\n[b]]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL :a\n+SEQ []\n=VAL :b\n-SEQ\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::colon_on_the_line_after_a_quoted_key_in_a_flow_mapping(
    "{\"a\"\n:b}\n",
    "+STR\n+DOC\n+MAP {}\n=VAL \"a\n=VAL :b\n-MAP\n-DOC\n-STR\n"
)]
#[case::colon_after_comment_lines_in_a_flow_mapping(
    "{\"a\" #c\n#c\n:b}\n",
    "+STR\n+DOC\n+MAP {}\n=VAL \"a\n=VAL :b\n-MAP\n-DOC\n-STR\n"
)]
#[case::colon_after_a_comment_after_a_flow_key_in_a_flow_mapping(
    "{[x] # c\n:2}\n",
    "+STR\n+DOC\n+MAP {}\n+SEQ []\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n-DOC\n-STR\n"
)]
#[case::comment_after_the_colon_of_a_flow_key(
    "[[x]: #c\n 2]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::flow_mapping_key_that_spans_lines(
    "{ [a,\n b]:v }\n",
    "+STR\n+DOC\n+MAP {}\n+SEQ []\n=VAL :a\n=VAL :b\n-SEQ\n=VAL :v\n-MAP\n-DOC\n-STR\n"
)]
#[case::flow_mapping_key_that_spans_lines_in_a_value(
    "x: { [a,\n b]:v }\n",
    "+STR\n+DOC\n+MAP\n=VAL :x\n+MAP {}\n+SEQ []\n=VAL :a\n=VAL :b\n-SEQ\n=VAL :v\n-MAP\n-MAP\n-DOC\n-STR\n"
)]
#[case::flow_mapping_key_that_spans_lines_in_a_flow_sequence(
    "[{ [a,\n b]:v }]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :a\n=VAL :b\n-SEQ\n=VAL :v\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::anchor_on_the_line_before_a_flow_mapping_key(
    "{&a\n [x]:2}\n",
    "+STR\n+DOC\n+MAP {}\n+SEQ [] &a\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n-DOC\n-STR\n"
)]
#[case::explicit_key_that_ends_after_a_quoted_item(
    "[? [a,\n \"b\"]:v]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :a\n=VAL \"b\n-SEQ\n=VAL :v\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::kept_deviation_spaced_colon_after_a_key_that_spans_lines(
    "[ [a,\n b] : v ]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :a\n=VAL :b\n-SEQ\n=VAL :v\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::kept_deviation_spaced_colon_after_a_key_that_ends_after_a_quoted_item(
    "[ [a,\n \"b\"] : v ]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :a\n=VAL \"b\n-SEQ\n=VAL :v\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::kept_deviation_spaced_colon_after_an_anchor_on_the_line_before(
    "[&a\n [x] : 2]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ [] &a\n=VAL :x\n-SEQ\n=VAL :2\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::kept_deviation_quoted_key_that_spans_lines(
    "[\"a\n b\":v]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL \"a b\n=VAL :v\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::kept_deviation_anchor_on_the_line_before_a_quoted_key(
    "[&a\n \"q\":v]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL &a \"q\n=VAL :v\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
fn other_results_stay_as_they_are(#[case] input: &str, #[case] expected: &str) {
    assert_events(input, expected);
}

// The glued `:` of these inputs is read as it is in the sibling form, so the
// error of the sibling form shows.
#[rstest]
#[case::comment_glued_to_the_colon_of_a_flow_key(
    "[[x]:#c\n 2]\n",
    "x: [[x]:#c\n 2]\n",
    "invalid character '#' inside flow collection",
    5
)]
#[case::control_byte_after_the_colon_of_a_plain_key(
    "x: [a:\x01[b]]\n",
    "[a:\x01b]\n",
    "invalid character ':' inside flow collection",
    5
)]
fn error_after_the_glued_colon_is_the_one_of_the_sibling_form(
    #[case] input: &str,
    #[case] sibling: &str,
    #[case] message: &str,
    #[case] byte_offset: usize,
) {
    assert_error(input, message, byte_offset);
    let sibling_error = first_error(sibling).unwrap();
    assert_eq!(sibling_error.message, message, "sibling: {sibling:?}");
}

/// A flow sequence of `length` characters on one line.
fn flow_sequence_of(length: usize) -> String {
    format!("[{}]", "a,".repeat((length - 3) / 2) + "a")
}

#[test]
fn over_long_flow_key_at_the_root_reports_the_length_error_of_the_form_in_a_value() {
    let key = flow_sequence_of(1_101);
    assert_eq!(key.chars().count(), 1_101);
    let message = "implicit flow key exceeds 1024 Unicode characters (YAML 1.2 §7.4.3)";
    assert_error(&format!("[{key}:2]\n"), message, 1 + key.len());
    assert_error(&format!("x: [{key}:2]\n"), message, 4 + key.len());
}

/// A flow sequence whose items stand on `lines` lines.
fn flow_sequence_over_lines(lines: usize) -> String {
    format!("[{}a]", "a,\n ".repeat(lines - 1))
}

#[test]
fn flow_key_over_thousands_of_lines_is_an_error_at_the_colon_before_its_length_counts() {
    let key = flow_sequence_over_lines(3_000);
    let input = format!("[ {key}:v ]\n");
    assert_error(&input, "missing comma in flow sequence", 2 + key.len());
}

#[test]
fn explicit_flow_key_over_thousands_of_lines_takes_a_glued_value() {
    let key = flow_sequence_over_lines(3_000);
    let input = format!("[? {key}:v]\n");
    assert!(first_error(&input).is_none());
    assert!(load(&input).is_ok());
}

/// The events of the first flow sequence of `input`, which holds one pair with
/// a flow sequence of one item as key, with their spans moved back by `shift`
/// bytes.
fn flow_sequence_events(input: &str, shift: u32) -> Vec<(String, u32, u32)> {
    parse_events(input)
        .map(Result::unwrap)
        .skip_while(|(event, _)| !matches!(event, Event::SequenceStart { .. }))
        .take(8)
        .map(|(event, Span { start, end })| (format!("{event:?}"), start - shift, end - shift))
        .collect()
}

#[test]
fn pair_at_the_root_has_the_positions_of_the_pair_in_a_value() {
    let at_the_root = flow_sequence_events("[[x]:2]\n", 0);
    assert_eq!(at_the_root.len(), 8, "{at_the_root:?}");
    assert!(
        at_the_root
            .last()
            .is_some_and(|(event, _, _)| event == "SequenceEnd")
    );
    assert_eq!(at_the_root, flow_sequence_events("x: [[x]:2]\n", 3));
}
