// SPDX-License-Identifier: MIT
//
// A line at the column of the innermost open block collection: at a block
// sequence's column only an entry may start, at a block mapping's column only
// a key (YAML 1.2.2 [183] `l+block-sequence`, [187] `l+block-mapping`: every
// entry starts with `s-indent(n)`, and a node inside the collection is
// indented further).
//
// A scalar line and a line that starts with a flow collection, an alias or a
// property give the same result but in one place: after a bare `?` a scalar
// line is an error, and a node line is the key's content.

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{Error, Span, load, parse_events};
use rstest::rstest;

use super::loader::shape;

const SEQUENCE_COLUMN: &str = "invalid content at block sequence indent level: expected '- '";
const MAPPING_COLUMN: &str = "invalid content at block mapping indent level: expected mapping key";
const VALUE_AT_MAPPING_COLUMN: &str =
    "a mapping value on a line of its own must be indented more than its key";
const AFTER_EXPLICIT_KEY: &str =
    "invalid content after explicit key: expected ':' or a mapping key";

/// The one error of the event stream, which is its last item, after a check
/// that `load` fails too.
fn only_error(input: &str) -> Error {
    assert!(load(input).is_err(), "{input:?}");
    let mut items: Vec<_> = parse_events(input).collect();
    let error = items.pop().unwrap().unwrap_err();
    assert!(items.iter().all(Result::is_ok), "{input:?}");
    error
}

/// The root of the one document of `input`, after a check that the event
/// stream holds no error.
fn root(input: &str) -> Node<Span> {
    assert!(parse_events(input).all(|item| item.is_ok()), "{input:?}");
    let mut docs = load(input).unwrap();
    assert_eq!(docs.len(), 1, "{input:?}");
    docs.remove(0).root
}

// The error stands at the line's first character that is not a blank,
// whatever the line starts with.
#[rstest]
#[case::plain_at_sequence_column("- - a\n  b\n", SEQUENCE_COLUMN, 2, 2)]
#[case::double_quoted_at_sequence_column("- - a\n  \"b\"\n", SEQUENCE_COLUMN, 2, 2)]
#[case::literal_at_sequence_column("- - a\n  |\n   b\n", SEQUENCE_COLUMN, 2, 2)]
#[case::flow_sequence_at_sequence_column("- - a\n  [b]\n", SEQUENCE_COLUMN, 2, 2)]
#[case::alias_at_sequence_column("- - a\n  *b\n", SEQUENCE_COLUMN, 2, 2)]
#[case::plain_at_mapping_column("a:\n  b: 1\n  c\n", MAPPING_COLUMN, 3, 2)]
#[case::single_quoted_at_mapping_column("a:\n  b: 1\n  'c'\n", MAPPING_COLUMN, 3, 2)]
#[case::flow_sequence_at_mapping_column("a:\n  b: 1\n  [c]\n", MAPPING_COLUMN, 3, 2)]
#[case::anchored_scalar_at_mapping_column("a:\n  b: 1\n  &x c\n", MAPPING_COLUMN, 3, 2)]
#[case::plain_at_sequence_column_without_final_break("- - a\n  b", SEQUENCE_COLUMN, 2, 2)]
#[case::plain_at_sequence_column_after_crlf("- - a\r\n  b\r\n", SEQUENCE_COLUMN, 2, 2)]
fn a_line_that_is_no_entry_at_the_collection_column_is_an_error(
    #[case] input: &str,
    #[case] message: &str,
    #[case] line: usize,
    #[case] column: usize,
) {
    let error = only_error(input);

    assert_eq!(error.message, message, "{input:?}");
    assert_eq!(
        (error.pos.line, error.pos.column),
        (line, column),
        "{input:?}"
    );
}

// After a complete explicit key the message names the explicit key, whatever
// the line starts with.
#[rstest]
#[case::plain("? a\nb\n", AFTER_EXPLICIT_KEY, 0)]
#[case::double_quoted("? a\n\"b\"\n", AFTER_EXPLICIT_KEY, 0)]
#[case::plain_in_a_nested_mapping("a:\n  ? b\n  c\n", AFTER_EXPLICIT_KEY, 2)]
#[case::plain_without_final_break("? a\nb", AFTER_EXPLICIT_KEY, 0)]
#[case::plain_after_crlf("? a\r\nb\r\n", AFTER_EXPLICIT_KEY, 0)]
#[case::flow_sequence("? a\n[b]\n", AFTER_EXPLICIT_KEY, 0)]
#[case::flow_sequence_in_a_nested_mapping("a:\n  ? b\n  [c]\n", AFTER_EXPLICIT_KEY, 2)]
#[case::alias("? a\n*x\n", AFTER_EXPLICIT_KEY, 0)]
#[case::anchored_scalar("? a\n&x b\n", AFTER_EXPLICIT_KEY, 0)]
#[case::tagged_scalar("? a\n!t b\n", AFTER_EXPLICIT_KEY, 0)]
fn a_line_that_is_no_key_after_a_complete_explicit_key_is_an_error(
    #[case] input: &str,
    #[case] message: &str,
    #[case] column: usize,
) {
    let error = only_error(input);

    assert_eq!(error.message, message, "{input:?}");
    assert_eq!(error.pos.column, column, "{input:?}");
}

// The one difference between a scalar line and a node line: at the column of
// a bare `?` a scalar line is an error, a node line is the key's content.
#[rstest]
#[case::plain("?\nx\n", 0)]
#[case::single_quoted("?\n'x'\n", 0)]
#[case::literal("?\n|\n x\n", 0)]
#[case::plain_in_a_nested_mapping("a:\n  ?\n  c\n", 2)]
#[case::plain_without_final_break("?\nx", 0)]
#[case::plain_after_crlf("?\r\nx\r\n", 0)]
fn a_scalar_line_at_the_column_of_a_bare_explicit_key_indicator_is_an_error(
    #[case] input: &str,
    #[case] column: usize,
) {
    let error = only_error(input);

    assert_eq!(error.message, MAPPING_COLUMN, "{input:?}");
    assert_eq!(error.pos.column, column, "{input:?}");
}

#[rstest]
#[case::flow_sequence("?\n[x]\n")]
#[case::flow_sequence_in_a_nested_mapping("a:\n  ?\n  [c]\n")]
#[case::property_line_before_a_key("?\n!!str\nb: 1\n")]
fn a_node_line_at_the_column_of_a_bare_explicit_key_indicator_loads_a_mapping(#[case] input: &str) {
    assert!(matches!(root(input), Node::Mapping { .. }), "{input:?}");
}

#[rstest]
#[case::plain("k:\n- a\nb\n", 0)]
#[case::flow_sequence("k:\n- a\n[b]\n", 0)]
fn a_line_that_is_no_key_after_a_sequence_at_its_mapping_column_is_an_error(
    #[case] input: &str,
    #[case] column: usize,
) {
    let error = only_error(input);

    assert_eq!(error.message, SEQUENCE_COLUMN, "{input:?}");
    assert_eq!((error.pos.line, error.pos.column), (3, column), "{input:?}");
}

#[rstest]
#[case::plain_key("k:\n- a\nb: 1\n")]
#[case::flow_sequence_key("k:\n- a\n[b]: 1\n")]
#[case::anchored_key("k:\n- a\n&x b: 1\n")]
fn a_key_after_a_sequence_at_its_mapping_column_is_the_next_entry(#[case] input: &str) {
    let Node::Mapping { entries, .. } = root(input) else {
        panic!("{input:?} loads no mapping");
    };

    assert_eq!(entries.len(), 2, "{input:?}");
}

// A value on a line of its own is indented more than its mapping (YAML 1.2.2
// [194] → [196] → [197] `s-l+flow-in-block` and [199] with
// `s-separate(n+1,c)`); only a block sequence may sit at the mapping's column
// ([201] `seq-space`).
#[rstest]
#[case::plain("a:\nw\n", 2, 0)]
#[case::double_quoted("a:\n\"w\"\n", 2, 0)]
#[case::single_quoted("a:\n'w'\n", 2, 0)]
#[case::flow_sequence("a:\n[w]\n", 2, 0)]
#[case::flow_mapping("a:\n{w: 1}\n", 2, 0)]
#[case::anchored_scalar("a:\n&x w\n", 2, 0)]
#[case::tagged_scalar("a:\n!t w\n", 2, 0)]
#[case::alias("a:\n*x\n", 2, 0)]
#[case::literal("a:\n|\n x\n", 2, 0)]
#[case::literal_without_content("a:\n|\n", 2, 0)]
#[case::folded("a:\n>\n x\n", 2, 0)]
#[case::after_an_explicit_value_indicator("? a\n:\nw\n", 3, 0)]
#[case::double_quoted_after_an_explicit_value_indicator("? a\n:\n\"w\"\n", 3, 0)]
#[case::in_a_nested_mapping("k:\n  a:\n  w\n", 3, 2)]
#[case::in_a_mapping_of_a_sequence_entry("- a:\n  w\n", 2, 2)]
#[case::flow_sequence_in_a_nested_mapping("k:\n  a:\n  [w]\n", 3, 2)]
#[case::after_an_anchor_on_the_key_line("a: &x\nw\n", 2, 0)]
#[case::flow_sequence_after_an_anchor_on_the_key_line("a: &x\n[w]\n", 2, 0)]
#[case::flow_sequence_after_a_tag_on_the_key_line("a: !!str\n[w]\n", 2, 0)]
#[case::tagged_flow_sequence_after_an_anchor_on_the_key_line("a: &y\n!!seq [x]\n", 2, 0)]
#[case::anchored_flow_sequence_after_a_tag_on_the_key_line("a: !!str\n&k [x]\n", 2, 0)]
#[case::after_an_anchor_on_a_deeper_line("a:\n  &x\nw\n", 3, 0)]
#[case::after_a_tag_on_a_deeper_line("a:\n  !t\nw\n", 3, 0)]
#[case::after_a_deeper_comment("a:\n  # c\nw\n", 3, 0)]
#[case::after_an_empty_line("a:\n\nw\n", 3, 0)]
#[case::after_a_comment_on_the_key_line("a: # c\nw\n", 2, 0)]
#[case::plain_that_starts_with_a_dash("a:\n-w\n", 2, 0)]
#[case::plain_that_starts_with_a_colon("[x]:\n:v\n", 2, 0)]
#[case::double_quoted_over_two_lines("a:\n\"w\n x\"\n", 2, 0)]
#[case::plain_over_two_lines("a:\nw\n x\n", 2, 0)]
#[case::two_properties_without_a_node("a:\n&x !t\n", 2, 0)]
#[case::flow_key("[a]:\nw\n", 2, 0)]
#[case::without_final_break("a:\nw", 2, 0)]
#[case::after_crlf("a:\r\nw\r\n", 2, 0)]
#[case::before_a_further_key("a:\nw\nb: 1\n", 2, 0)]
#[case::flow_sequence_before_a_further_key("a:\n[w]\nb: 1\n", 2, 0)]
fn a_value_at_the_column_of_its_mapping_is_an_error(
    #[case] input: &str,
    #[case] line: usize,
    #[case] column: usize,
) {
    let error = only_error(input);

    assert_eq!(error.message, VALUE_AT_MAPPING_COLUMN, "{input:?}");
    assert_eq!(
        (error.pos.line, error.pos.column),
        (line, column),
        "{input:?}"
    );
}

#[rstest]
#[case::block_sequence_at_the_column("a:\n- w\n", "{a: [w]}")]
#[case::empty_sequence_entry_at_the_column("a:\n-\n", "{a: [~]}")]
#[case::anchored_block_sequence_at_the_column("a: &x\n- w\n", "{a: [w]}")]
#[case::tagged_block_sequence_at_the_column("a: !t\n- w\n", "{a: [w]}")]
#[case::block_sequence_after_an_explicit_value_indicator("? a\n: \n- w\n", "{a: [w]}")]
#[case::block_sequence_in_a_nested_mapping("k:\n  a:\n  - w\n", "{k: {a: [w]}}")]
#[case::value_one_space_deeper("a:\n w\n", "{a: w}")]
#[case::value_one_space_deeper_in_a_nested_mapping("k:\n  a:\n   w\n", "{k: {a: w}}")]
#[case::value_after_a_space_and_a_tab("a:\n \tw\n", "{a: w}")]
#[case::next_key("a:\nb: 1\n", "{a: ~, b: 1}")]
#[case::next_key_after_an_anchor_on_the_key_line("a: &x\nb: 1\n", "{a: ~, b: 1}")]
#[case::flow_sequence_key("a:\n[x]: 1\n", "{a: ~, [x]: 1}")]
#[case::double_quoted_key("a:\n\"w\": 1\n", "{a: ~, w: 1}")]
#[case::tagged_key("a:\n!t b: 1\n", "{a: ~, b: 1}")]
#[case::anchored_key("a:\n&x b: 1\n", "{a: ~, b: 1}")]
#[case::alias_key("x: &x k\na:\n*x : 1\n", "{x: k, a: ~, *x: 1}")]
#[case::explicit_key("a:\n? b\n", "{a: ~, b: ~}")]
fn a_sequence_or_a_key_at_the_column_of_the_mapping_and_a_deeper_value_load(
    #[case] input: &str,
    #[case] expected: &str,
) {
    assert_eq!(shape(&root(input)), expected, "{input:?}");
}

#[rstest]
#[case::directives_end("a:\n---\nb\n", &["{a: ~}", "b"])]
#[case::document_end("a:\n...\nw\n", &["{a: ~}", "w"])]
fn a_document_marker_after_a_key_without_value_ends_the_document(
    #[case] input: &str,
    #[case] expected: &[&str],
) {
    assert!(parse_events(input).all(|item| item.is_ok()), "{input:?}");
    let docs = load(input).unwrap();

    let shapes: Vec<String> = docs.iter().map(|doc| shape(&doc.root)).collect();
    assert_eq!(shapes, expected, "{input:?}");
}
