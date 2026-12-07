// SPDX-License-Identifier: MIT
//
// A line at the column of the innermost open block collection: at a block
// sequence's column only an entry may start, at a block mapping's column only
// a key (YAML 1.2.2 [183] `l+block-sequence`, [187] `l+block-mapping`: every
// entry starts with `s-indent(n)`, and a node inside the collection is
// indented further).
//
// A scalar line and a line that starts with a flow collection, an alias or a
// property give different results in three places.  Each is pinned here as it
// is; `.ai/backlog.md` (Open decisions) holds the question whether they should
// be one behavior.

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{Error, Span, load, parse_events};
use rstest::rstest;

const SEQUENCE_COLUMN: &str = "invalid content at block sequence indent level: expected '- '";
const MAPPING_COLUMN: &str = "invalid content at block mapping indent level: expected mapping key";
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

// Open decision "error position of a scalar line at a collection's column":
// the scalar line's error sits at the start of the line, the node line's at
// its first character.
#[rstest]
#[case::plain_at_sequence_column("- - a\n  b\n", SEQUENCE_COLUMN, 2, 0)]
#[case::double_quoted_at_sequence_column("- - a\n  \"b\"\n", SEQUENCE_COLUMN, 2, 0)]
#[case::literal_at_sequence_column("- - a\n  |\n   b\n", SEQUENCE_COLUMN, 2, 0)]
#[case::flow_sequence_at_sequence_column("- - a\n  [b]\n", SEQUENCE_COLUMN, 2, 2)]
#[case::alias_at_sequence_column("- - a\n  *b\n", SEQUENCE_COLUMN, 2, 2)]
#[case::plain_at_mapping_column("a:\n  b: 1\n  c\n", MAPPING_COLUMN, 3, 0)]
#[case::single_quoted_at_mapping_column("a:\n  b: 1\n  'c'\n", MAPPING_COLUMN, 3, 0)]
#[case::flow_sequence_at_mapping_column("a:\n  b: 1\n  [c]\n", MAPPING_COLUMN, 3, 2)]
#[case::anchored_scalar_at_mapping_column("a:\n  b: 1\n  &x c\n", MAPPING_COLUMN, 3, 2)]
#[case::plain_at_sequence_column_without_final_break("- - a\n  b", SEQUENCE_COLUMN, 2, 0)]
#[case::plain_at_sequence_column_after_crlf("- - a\r\n  b\r\n", SEQUENCE_COLUMN, 2, 0)]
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

// Open decision "message after a complete explicit key": a scalar line names
// the explicit key, a node line the mapping column.
#[rstest]
#[case::plain("? a\nb\n", AFTER_EXPLICIT_KEY, 0)]
#[case::double_quoted("? a\n\"b\"\n", AFTER_EXPLICIT_KEY, 0)]
#[case::plain_in_a_nested_mapping("a:\n  ? b\n  c\n", AFTER_EXPLICIT_KEY, 2)]
#[case::plain_without_final_break("? a\nb", AFTER_EXPLICIT_KEY, 0)]
#[case::plain_after_crlf("? a\r\nb\r\n", AFTER_EXPLICIT_KEY, 0)]
#[case::flow_sequence("? a\n[b]\n", MAPPING_COLUMN, 0)]
#[case::flow_sequence_in_a_nested_mapping("a:\n  ? b\n  [c]\n", MAPPING_COLUMN, 2)]
#[case::alias("? a\n*x\n", MAPPING_COLUMN, 0)]
fn a_line_that_is_no_key_after_a_complete_explicit_key_is_an_error(
    #[case] input: &str,
    #[case] message: &str,
    #[case] column: usize,
) {
    let error = only_error(input);

    assert_eq!(error.message, message, "{input:?}");
    assert_eq!(error.pos.column, column, "{input:?}");
}

// Open decision "a line at the column of an explicit key's `?`" and the
// plan's kept deviation for it: a scalar line is an error, a node line is the
// key's content.
#[rstest]
#[case::plain("?\nx\n")]
#[case::single_quoted("?\n'x'\n")]
#[case::literal("?\n|\n x\n")]
#[case::plain_in_a_nested_mapping("a:\n  ?\n  c\n")]
#[case::plain_without_final_break("?\nx")]
#[case::plain_after_crlf("?\r\nx\r\n")]
fn a_scalar_line_at_the_column_of_a_bare_explicit_key_indicator_is_an_error(#[case] input: &str) {
    let error = only_error(input);

    assert_eq!(error.message, MAPPING_COLUMN, "{input:?}");
    assert_eq!(error.pos.column, 0, "{input:?}");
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
