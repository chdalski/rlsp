// SPDX-License-Identifier: MIT
//
// An anchor on a line before an alias in block context (YAML 1.2.2 §7.1,
// [104], [161]).  An alias node has no properties: "an alias node must not
// specify any properties or content" (§7.1), and [161] puts `c-ns-properties`
// only before content or an empty node.  The anchor is valid where another
// node takes it: the empty node it follows, or the mapping that the alias
// opens as its first key.  Where no node takes it, it would annotate the
// alias, and `parse_events` reports the error at the `*`.
//
// The expected events are in the notation of `fy-tool --testsuite`
// (`libfyaml_events`), written from the productions.

use rlsp_yaml_parser::{LoadError, load, parse_events};
use rstest::rstest;

use super::libfyaml_events::render_events;

const ANCHOR: &str = "alias node cannot have an anchor property";
const TAG: &str = "alias node cannot have a tag property";

/// The message and byte offset of the error `parse_events` ends with, and
/// whether the iterator yields nothing after it.
fn error_then_end(input: &str) -> Option<(String, usize, bool)> {
    let mut events = parse_events(input);
    let error = events.find_map(Result::err)?;
    Some((
        error.message,
        error.pos.byte_offset,
        events.next().is_none(),
    ))
}

/// The message and byte offset of the error `load` reports.
fn load_error(input: &str) -> Option<(String, usize)> {
    match load(input) {
        Err(LoadError::Parse { pos, message, .. }) => Some((message, pos.byte_offset)),
        _ => None,
    }
}

#[rstest]
#[case::anchor_line_then_alias("&k\n*a\n", ANCHOR, 3)]
#[case::anchor_on_the_marker_line_then_alias("--- &k\n*a\n", ANCHOR, 7)]
#[case::anchor_after_the_marker_then_alias("---\n&k\n*a\n", ANCHOR, 7)]
#[case::anchor_and_comment_then_alias("&k # c\n*a\n", ANCHOR, 7)]
#[case::mapping_value_anchor_then_indented_alias("x: &k\n  *a\n", ANCHOR, 8)]
#[case::anchor_line_then_alias_in_a_mapping_value("a:\n  &k\n  *b\n", ANCHOR, 10)]
#[case::sequence_item_anchor_then_indented_alias("- &k\n  *a\n", ANCHOR, 7)]
#[case::sequence_item_anchor_then_alias_after_a_blank_line("- &k\n\n  *a\n", ANCHOR, 8)]
#[case::explicit_key_anchor_then_indented_alias("? &k\n  *a\n", ANCHOR, 7)]
#[case::tag_and_anchor_then_alias("!t &k\n*a\n", ANCHOR, 6)]
#[case::anchor_and_tag_then_alias("&k !t\n*a\n", TAG, 6)]
fn an_anchor_that_no_other_node_takes_is_an_error_at_the_alias(
    #[case] input: &str,
    #[case] message: &str,
    #[case] byte_offset: usize,
) {
    assert_eq!(
        error_then_end(input),
        Some((message.to_owned(), byte_offset, true)),
        "parse_events for {input:?}"
    );
    assert_eq!(
        load_error(input),
        Some((message.to_owned(), byte_offset)),
        "load for {input:?}"
    );
}

/// The alias at the column of the key is no value of that key ([185]); the
/// error for that stands, at the `*`.
#[test]
fn an_alias_at_the_column_of_the_key_keeps_its_indentation_error() {
    assert_eq!(
        error_then_end("x: &k\n*a\n"),
        Some((
            "a mapping value on a line of its own must be indented more than its key".to_owned(),
            6,
            true
        ))
    );
}

#[rstest]
#[case::alias_key_opens_the_anchored_root_mapping(
    "&k\n*a : v\n",
    "+STR\n+DOC\n+MAP &k\n=ALI *a\n=VAL :v\n-MAP\n-DOC\n-STR\n"
)]
#[case::empty_value_takes_the_anchor_before_an_alias_key(
    "a: &k\n*y : 1\n",
    "+STR\n+DOC\n+MAP\n=VAL :a\n=VAL &k :\n=ALI *y\n=VAL :1\n-MAP\n-DOC\n-STR\n"
)]
#[case::empty_item_takes_the_anchor_before_an_alias_item(
    "- &k\n- *a\n",
    "+STR\n+DOC\n+SEQ\n=VAL &k :\n=ALI *a\n-SEQ\n-DOC\n-STR\n"
)]
#[case::empty_explicit_key_takes_the_anchor_before_an_alias_value(
    "? &k\n: *a\n",
    "+STR\n+DOC\n+MAP\n=VAL &k :\n=ALI *a\n-MAP\n-DOC\n-STR\n"
)]
#[case::sequence_takes_the_anchor_before_an_alias_item(
    "&k\n- *a\n",
    "+STR\n+DOC\n+SEQ &k\n=ALI *a\n-SEQ\n-DOC\n-STR\n"
)]
#[case::nested_sequence_takes_the_anchor_before_an_alias_item(
    "- &k\n  - *a\n",
    "+STR\n+DOC\n+SEQ\n+SEQ &k\n=ALI *a\n-SEQ\n-SEQ\n-DOC\n-STR\n"
)]
#[case::empty_value_takes_the_anchor_before_the_next_key(
    "a: &k\nb: *c\n",
    "+STR\n+DOC\n+MAP\n=VAL :a\n=VAL &k :\n=VAL :b\n=ALI *c\n-MAP\n-DOC\n-STR\n"
)]
#[case::empty_root_takes_the_anchor_before_a_marker(
    "&k\n---\n*a\n",
    "+STR\n+DOC\n=VAL &k :\n-DOC\n+DOC ---\n=ALI *a\n-DOC\n-STR\n"
)]
#[case::empty_root_takes_the_anchor_before_a_document_end(
    "&k\n...\n*a\n",
    "+STR\n+DOC\n=VAL &k :\n-DOC ...\n+DOC\n=ALI *a\n-DOC\n-STR\n"
)]
#[case::alias_key_opens_the_anchored_mapping_value(
    "x: &k\n  *a : v\n",
    "+STR\n+DOC\n+MAP\n=VAL :x\n+MAP &k\n=ALI *a\n=VAL :v\n-MAP\n-MAP\n-DOC\n-STR\n"
)]
#[case::alias_key_opens_the_anchored_mapping_item(
    "- &k\n  *a : v\n",
    "+STR\n+DOC\n+SEQ\n+MAP &k\n=ALI *a\n=VAL :v\n-MAP\n-SEQ\n-DOC\n-STR\n"
)]
#[case::alias_key_opens_the_anchored_mapping_in_an_explicit_key(
    "? &k\n  *a : v\n",
    "+STR\n+DOC\n+MAP\n+MAP &k\n=ALI *a\n=VAL :v\n-MAP\n=VAL :\n-MAP\n-DOC\n-STR\n"
)]
#[case::alias_key_opens_the_tagged_and_anchored_mapping(
    "!t &k\n*a : v\n",
    "+STR\n+DOC\n+MAP &k <!t>\n=ALI *a\n=VAL :v\n-MAP\n-DOC\n-STR\n"
)]
#[case::alias_key_opens_the_anchored_and_tagged_mapping(
    "&k !t\n*a : v\n",
    "+STR\n+DOC\n+MAP &k <!t>\n=ALI *a\n=VAL :v\n-MAP\n-DOC\n-STR\n"
)]
fn an_anchor_that_another_node_takes_is_valid(#[case] input: &str, #[case] expected: &str) {
    assert_eq!(
        render_events(input).as_deref(),
        Ok(expected),
        "input: {input:?}"
    );
}
