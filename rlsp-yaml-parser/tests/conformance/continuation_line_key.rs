// SPDX-License-Identifier: MIT
//
// The key of a single pair in a flow sequence on a continuation line (YAML
// 1.2.2 §7.4.2).  An implicit key stands on the line of its `:` ([154], [155]),
// and a line break may precede the entry ([137], [138]).  The rule holds for
// a key that is an alias or consists of properties only ([152], [159]) as it
// holds for a scalar.  An entry with an empty key ([151], [146]) has no
// implicit key and so no such rule.
//
// The expected events are in the notation of `fy-tool --testsuite`
// (`libfyaml_events`).  Where a table says that libfyaml yields them, they are
// its output for the input (1.0.0-rc2), recorded once.

use rlsp_yaml_parser::loader::LoaderBuilder;
use rlsp_yaml_parser::{Error, LoadError, load, parse_events};
use rstest::rstest;

use super::libfyaml_events::render_events;

const SINGLE_LINE: &str = "single-pair mapping key in a flow sequence must be on a single line";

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

// The key stands on the line of its `:`, after a line break that precedes the
// entry.  libfyaml yields these events.
#[rstest]
#[case::alias_key_without_a_value(
    "[\n  *a :\n]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=ALI *a\n=VAL :\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::alias_key_in_a_value(
    "k: [\n  *a :\n  ]\n",
    "+STR\n+DOC\n+MAP\n=VAL :k\n+SEQ []\n+MAP {}\n=ALI *a\n=VAL :\n-MAP\n-SEQ\n-MAP\n-DOC\n-STR\n"
)]
#[case::alias_key(
    "[\n  *a : b\n]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=ALI *a\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::alias_key_after_an_entry(
    "[x,\n  *a : 1]\n",
    "+STR\n+DOC\n+SEQ []\n=VAL :x\n+MAP {}\n=ALI *a\n=VAL :1\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::alias_key_after_a_comment(
    "[ # c\n  *a : b]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=ALI *a\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::alias_key_in_an_item(
    "- [\n  *a : b\n  ]\n",
    "+STR\n+DOC\n+SEQ\n+SEQ []\n+MAP {}\n=ALI *a\n=VAL :b\n-MAP\n-SEQ\n-SEQ\n-DOC\n-STR\n"
)]
#[case::alias_keys_on_two_lines(
    "[\n *a : b,\n *c : d\n]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=ALI *a\n=VAL :b\n-MAP\n+MAP {}\n=ALI *c\n=VAL :d\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::anchor_alone_as_key(
    "[\n  &x : b\n]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL &x :\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::anchor_alone_as_key_after_an_entry(
    "[x,\n  &x : b]\n",
    "+STR\n+DOC\n+SEQ []\n=VAL :x\n+MAP {}\n=VAL &x :\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::tag_alone_as_key(
    "[\n  !t : b\n]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL <!t> :\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::anchor_and_tag_as_key(
    "[\n &x !t : b]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL &x <!t> :\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::tag_and_anchor_as_key(
    "[\n !t &x : b]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL &x <!t> :\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::property_keys_on_two_lines(
    "[\n !!str : b,\n !t &x : c]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL <tag:yaml.org,2002:str> :\n=VAL :b\n-MAP\n+MAP {}\n=VAL &x <!t> :\n=VAL :c\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::empty_key(
    "[\n  : b\n]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL :\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::empty_key_after_an_entry(
    "[x,\n  : b]\n",
    "+STR\n+DOC\n+SEQ []\n=VAL :x\n+MAP {}\n=VAL :\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::empty_key_without_a_value(
    "[\n :\n]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL :\n=VAL :\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::empty_key_after_a_comment(
    "[ # c\n : b]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL :\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::empty_key_after_an_empty_line(
    "[\n\n : b]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL :\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::empty_key_after_an_entry_and_an_empty_line(
    "[a,\n\n : b]\n",
    "+STR\n+DOC\n+SEQ []\n=VAL :a\n+MAP {}\n=VAL :\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::empty_key_after_an_explicit_entry(
    "[ ? a\n : b,\n : c]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL :a\n=VAL :b\n-MAP\n+MAP {}\n=VAL :\n=VAL :c\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::alias_key_after_an_explicit_entry(
    "[ ? a\n : b,\n *a : c]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL :a\n=VAL :b\n-MAP\n+MAP {}\n=ALI *a\n=VAL :c\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
fn alias_property_or_empty_key_on_a_continuation_line_is_a_single_pair(
    #[case] input: &str,
    #[case] expected: &str,
) {
    assert_events(input, expected);
}

// The key, or the first of its properties, stands on a line before the `:`
// ([154]), or the entry has another error.
#[rstest]
#[case::alias_key_on_the_line_before_the_colon(
    "[\n  *a\n  : b]\n",
    "single-pair mapping key in a flow sequence must be on a single line",
    9
)]
#[case::alias_key_on_the_first_line(
    "[*a\n : b]\n",
    "single-pair mapping key in a flow sequence must be on a single line",
    5
)]
#[case::plain_key_on_the_line_before_the_colon(
    "[\n  a\n  : b]\n",
    "single-pair mapping key in a flow sequence must be on a single line",
    8
)]
#[case::flow_key_on_the_line_before_the_colon(
    "[[a]\n : b]\n",
    "single-pair mapping key in a flow sequence must be on a single line",
    6
)]
#[case::flow_mapping_key_on_the_line_before_the_colon(
    "[{a: 1}\n : b]\n",
    "single-pair mapping key in a flow sequence must be on a single line",
    9
)]
#[case::anchor_on_the_line_before_the_colon(
    "[\n &x\n : b]\n",
    "single-pair mapping key in a flow sequence must be on a single line",
    7
)]
#[case::tag_on_the_line_before_the_colon(
    "[\n !t\n : b]\n",
    "single-pair mapping key in a flow sequence must be on a single line",
    7
)]
#[case::anchor_on_the_first_line_and_tag_on_the_colon_line(
    "[&x\n !t : b]\n",
    "single-pair mapping key in a flow sequence must be on a single line",
    8
)]
#[case::anchor_on_the_line_before_a_tag_and_the_colon(
    "[\n &x\n !t : b]\n",
    "single-pair mapping key in a flow sequence must be on a single line",
    10
)]
#[case::tag_on_the_line_before_an_anchor_and_the_colon(
    "[\n !t\n &x : b]\n",
    "single-pair mapping key in a flow sequence must be on a single line",
    10
)]
#[case::properties_on_the_line_before_the_colon(
    "[\n &x !t\n : b]\n",
    "single-pair mapping key in a flow sequence must be on a single line",
    10
)]
#[case::second_colon_on_the_line_after_an_empty_key(
    "[ :\n : b]\n",
    "single-pair mapping key in a flow sequence must be on a single line",
    5
)]
#[case::colon_on_the_line_after_the_value_of_an_empty_key(
    "[ : a\n : b]\n",
    "single-pair mapping key in a flow sequence must be on a single line",
    7
)]
#[case::tag_before_an_alias_key("[\n !t\n *a : b]\n", "alias node cannot have a tag property", 7)]
#[case::anchor_before_an_alias_key(
    "[\n &x *a : b]\n",
    "alias node cannot have an anchor property",
    6
)]
fn key_that_starts_on_a_line_before_its_colon_is_an_error(
    #[case] input: &str,
    #[case] message: &str,
    #[case] byte_offset: usize,
) {
    assert_error(input, message, byte_offset);
}

// The rows named `kept_deviation_*` load though [154] or [155] excludes them;
// see "Kept deviations" in the plan's decisions and
// `docs/conformance/design-decisions.md`.
#[rstest]
#[case::plain_key_on_a_continuation_line(
    "[\n  a :\n]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL :a\n=VAL :\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::quoted_key_on_a_continuation_line(
    "[\n  \"a\" :\n]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL \"a\n=VAL :\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::flow_key_on_a_continuation_line(
    "[\n  [a] : b]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :a\n-SEQ\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::anchored_plain_key_on_a_continuation_line(
    "[\n  &x a : b]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL &x :a\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::alias_key_in_a_flow_mapping(
    "{\n  *a : b\n}\n",
    "+STR\n+DOC\n+MAP {}\n=ALI *a\n=VAL :b\n-MAP\n-DOC\n-STR\n"
)]
#[case::empty_key_in_a_flow_mapping(
    "{\n : b\n}\n",
    "+STR\n+DOC\n+MAP {}\n=VAL :\n=VAL :b\n-MAP\n-DOC\n-STR\n"
)]
#[case::alias_as_an_entry_of_its_own(
    "[\n *a\n]\n",
    "+STR\n+DOC\n+SEQ []\n=ALI *a\n-SEQ\n-DOC\n-STR\n"
)]
#[case::anchor_as_an_entry_of_its_own(
    "[\n &x\n]\n",
    "+STR\n+DOC\n+SEQ []\n=VAL &x :\n-SEQ\n-DOC\n-STR\n"
)]
#[case::explicit_empty_key(
    "[?\n : b]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL :\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::kept_deviation_flow_key_that_spans_lines(
    "[ [a,\n b] : v ]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n+SEQ []\n=VAL :a\n=VAL :b\n-SEQ\n=VAL :v\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::kept_deviation_quoted_key_that_spans_lines(
    "[\n \"a\n b\" : c]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL \"a b\n=VAL :c\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::kept_deviation_quoted_key_on_the_line_before_the_colon(
    "[\"a\"\n : b]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL \"a\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::kept_deviation_anchor_on_the_line_before_a_plain_key(
    "[\n &x\n a : b]\n",
    "+STR\n+DOC\n+SEQ []\n+MAP {}\n=VAL &x :a\n=VAL :b\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
fn other_keys_on_a_continuation_line_stay_as_they_are(#[case] input: &str, #[case] expected: &str) {
    assert_events(input, expected);
}

// An entry with a second error reports the error of its form on one line, at
// its own position.
#[rstest]
#[case::second_colon_after_the_value_of_an_alias_key(
    "[\n *a : b : c]\n",
    "[*a : b : c]\n",
    "missing comma in flow sequence",
    10
)]
#[case::colon_on_the_line_after_the_value_of_an_alias_key(
    "[\n *a : b\n : c]\n",
    "[*a : b\n : c]\n",
    "single-pair mapping key in a flow sequence must be on a single line",
    11
)]
#[case::second_colon_after_an_empty_key(
    "[\n : : b]\n",
    "[ : : b]\n",
    "missing comma in flow sequence",
    5
)]
#[case::colon_on_the_line_after_a_flow_key_that_holds_an_empty_key(
    "[ [\n : b]\n : c]\n",
    "[ [ : b]\n : c]\n",
    "single-pair mapping key in a flow sequence must be on a single line",
    11
)]
fn error_after_the_key_is_the_one_of_the_form_on_one_line(
    #[case] input: &str,
    #[case] sibling: &str,
    #[case] message: &str,
    #[case] byte_offset: usize,
) {
    assert_error(input, message, byte_offset);
    let sibling_error = first_error(sibling).unwrap();
    assert_eq!(sibling_error.message, message, "sibling: {sibling:?}");
}

// The limits on the names of a key hold on a continuation line as on the
// first line.
#[rstest]
#[case::alias_name("*", 1025)]
#[case::anchor_name("&", 1025)]
#[case::tag("!", 4097)]
fn over_long_alias_or_property_reports_its_length_on_a_continuation_line(
    #[case] indicator: &str,
    #[case] length: usize,
) {
    let key = format!("{indicator}{}", "a".repeat(length));
    let on_one_line = first_error(&format!("[{key} : b]\n")).unwrap();
    let on_a_continuation_line = first_error(&format!("[\n {key} : b]\n")).unwrap();

    assert_ne!(on_one_line.message, SINGLE_LINE);
    assert_eq!(on_a_continuation_line.message, on_one_line.message);
}

#[test]
fn alias_key_on_a_continuation_line_is_resolved_by_the_loader() {
    let loader = LoaderBuilder::new().resolved().build();

    assert!(loader.load("- &a x\n- [\n  *a : b\n  ]\n").is_ok());
    assert!(matches!(
        loader.load("[\n  *a : b\n]\n"),
        Err(LoadError::UndefinedAlias { .. })
    ));
}
