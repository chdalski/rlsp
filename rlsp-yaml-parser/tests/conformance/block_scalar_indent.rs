// SPDX-License-Identifier: MIT
//
// The content indentation of a block scalar without an indentation indicator
// (YAML 1.2.2 §8.1.1.1): the number of leading spaces of the first non-empty
// line, or, with no non-empty line, the number of spaces of the longest line.
// A line is empty when it holds spaces only ([70] `l-empty` in block context),
// so a line that holds a tab is not empty.  A leading empty line must not hold
// more spaces than the first non-empty line, and a non-empty line with fewer
// spaces than the content indentation is not part of the scalar.  Only the
// detection has that rule: with an indentation indicator, or after the first
// non-empty line, a line of spaces past the content indentation is a text line
// whose text is those spaces ([171], [177]).

use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{Error, Event, ScalarStyle, Span, load, parse_events};
use rstest::rstest;

const fn is_block(style: ScalarStyle) -> bool {
    matches!(style, ScalarStyle::Literal(_) | ScalarStyle::Folded(_))
}

/// The value of each block scalar below `node`, in document order.
fn loaded_block_values(node: &Node<Span>) -> Vec<String> {
    match node {
        Node::Scalar { value, style, .. } if is_block(*style) => vec![value.clone()],
        Node::Scalar { .. } | Node::Alias { .. } => Vec::new(),
        Node::Sequence { items, .. } => items.iter().flat_map(loaded_block_values).collect(),
        Node::Mapping { entries, .. } => entries
            .iter()
            .flat_map(|(key, value)| [key, value])
            .flat_map(loaded_block_values)
            .collect(),
    }
}

/// The value of each block scalar event of `input`, after a check that `load`
/// holds the same values in the same order.
fn block_values(input: &str) -> Vec<String> {
    let events: Vec<String> = parse_events(input)
        .map(Result::unwrap)
        .filter_map(|(event, _)| {
            if let Event::Scalar { value, style, .. } = event
                && is_block(style)
            {
                Some(value.into_owned())
            } else {
                None
            }
        })
        .collect();
    let docs: Vec<Document<Span>> = load(input).unwrap();
    let loaded: Vec<String> = docs
        .iter()
        .flat_map(|doc| loaded_block_values(&doc.root))
        .collect();
    assert_eq!(loaded, events, "{input:?}");
    events
}

/// The first error of the event stream, after a check that `load` fails too.
fn first_error(input: &str) -> Error {
    assert!(load(input).is_err(), "{input:?}");
    parse_events(input).find_map(Result::err).unwrap()
}

#[rstest]
#[case::folded_line_of_spaces_and_a_tab("- >\n    \t\n", "\t\n")]
#[case::literal_line_of_spaces_and_a_tab("- |\n    \t\n", "\t\n")]
#[case::literal_tab_line_after_carriage_return_line_feed("k: |\r\n    \t\r\n", "\t\n")]
#[case::literal_tab_line_then_deeper_text("- |\n    \t\n      a\n", "\t\n  a\n")]
#[case::folded_tab_line_then_deeper_text("- >\n    \t\n      a\n", "\t\n  a\n")]
#[case::literal_tab_line_at_the_least_indentation("k: |\n \t\n  a\n", "\t\n a\n")]
#[case::folded_tab_line_at_the_least_indentation("k: >\n \t\n  a\n", "\t\n a\n")]
#[case::literal_strip_tab_line_with_trailing_spaces("k: |-\n   \t  \n", "\t  ")]
#[case::literal_tab_after_the_indentation_of_text("k: |\n  \t日本\n", "\t日本\n")]
fn a_line_with_a_tab_is_the_first_non_empty_line(#[case] input: &str, #[case] value: &str) {
    assert_eq!(block_values(input), [value]);
}

#[rstest]
#[case::folded_keep_longer_line_first("- >+\n    \n  \n", "\n\n")]
#[case::literal_keep_longer_line_first("- |+\n    \n  \n", "\n\n")]
#[case::folded_keep_longer_line_last("- >+\n  \n    \n", "\n\n")]
#[case::literal_keep_longer_line_last("- |+\n  \n    \n", "\n\n")]
#[case::root_folded_keep(">+\n    \n  \n", "\n\n")]
#[case::literal_clip("k: |\n    \n  \n", "")]
#[case::nested_keep_before_a_less_indented_key("a:\n  b: >+\n\n      \nc: d\n", "\n\n")]
#[case::literal_before_a_comment("k: |+\n    \n# c\n", "\n")]
fn without_a_non_empty_line_the_longest_line_gives_the_indentation(
    #[case] input: &str,
    #[case] value: &str,
) {
    assert_eq!(block_values(input), [value]);
}

#[rstest]
#[case::literal("|+\n  \n    ")]
#[case::folded(">+\n  \n    ")]
fn a_longest_line_without_a_line_break_at_the_end_of_the_input_is_no_error(#[case] input: &str) {
    assert_eq!(block_values(input).len(), 1);
}

#[rstest]
#[case::folded_keep_then_entry("- >+\n    \n  \n- >\n  b\n", &["\n\n", "b\n"])]
#[case::literal_before_directives_end("--- |\n   \n---\n- |\n x\n", &["", "x\n"])]
#[case::folded_keep_before_document_end("--- >+\n  \n...\n", &["\n"])]
fn the_line_that_ends_the_scalar_does_not_give_the_indentation(
    #[case] input: &str,
    #[case] values: &[&str],
) {
    assert_eq!(block_values(input), values);
}

#[rstest]
#[case::mapping_value_keep("k: |+\n    \n  \n", "\n\n")]
#[case::mapping_value_folded_keep("k: >+\n    \n  \n", "\n\n")]
#[case::flow_key_folded("[x]: >\n    \t\n", "\t\n")]
#[case::flow_key_literal("[x]: |\n    \t\n", "\t\n")]
#[case::flow_key_with_multi_byte_text("[é]: |\n  x\n", "x\n")]
#[case::nested_sequence_literal("- - |\n      \t\n", "\t\n")]
#[case::nested_sequence_folded("- - >\n      \t\n", "\t\n")]
#[case::explicit_key_literal("? |\n  x\n: v\n", "x\n")]
#[case::explicit_key_folded("? >\n    \t\n: v\n", "\t\n")]
#[case::multi_byte_first_line("- |\n    é\n", "é\n")]
fn a_header_after_other_text_on_its_line_detects_the_same_indentation(
    #[case] input: &str,
    #[case] value: &str,
) {
    assert_eq!(block_values(input), [value]);
}

#[rstest]
#[case::folded("- >\n    \t\n  x\n", 3, 2)]
#[case::literal("- |\n    \t\n  x\n", 3, 2)]
#[case::literal_one_space_short("- |\n    \t\n   a\n", 3, 3)]
fn text_with_fewer_spaces_than_the_first_non_empty_line_is_outside_the_scalar(
    #[case] input: &str,
    #[case] line: usize,
    #[case] column: usize,
) {
    let error = first_error(input);

    assert_eq!(
        (error.pos.line, error.pos.column),
        (line, column),
        "{input:?}"
    );
    assert_eq!(
        error.message,
        "unexpected indented content after a complete node"
    );
}

// The error is at the first space beyond the content's indentation.
#[rstest]
#[case::literal("- |\n     \n  x\n", 2)]
#[case::folded("- >\n     \n  x\n", 2)]
#[case::literal_before_a_tab_line("k: |\n    \n  \t\n", 2)]
#[case::folded_before_a_tab_line("k: >\n    \n  \t\n", 2)]
#[case::literal_at_the_root("|\n   \n a\n", 1)]
#[case::folded_at_the_root(">\n   \n a\n", 1)]
fn a_leading_empty_line_with_more_spaces_than_the_first_non_empty_line_is_an_error(
    #[case] input: &str,
    #[case] content_indent: usize,
) {
    let error = first_error(input);

    assert_eq!(
        (error.pos.line, error.pos.column),
        (2, content_indent),
        "{input:?}"
    );
    assert_eq!(
        error.message,
        "block scalar blank line has more indentation than the content"
    );
}

// The error is in the first leading empty line with too many spaces.
#[rstest]
#[case::literal_second_leading_line("- |\n  \n     \n  x\n", (3, 2))]
#[case::folded_after_a_longer_line("- >\n  \n     \n    \n  x\n", (3, 2))]
#[case::literal_before_a_longer_line("- |\n   \n     \n  x\n", (2, 2))]
fn the_error_is_at_the_first_leading_empty_line_with_too_many_spaces(
    #[case] input: &str,
    #[case] position: (usize, usize),
) {
    let error = first_error(input);

    assert_eq!((error.pos.line, error.pos.column), position, "{input:?}");
    assert_eq!(
        error.message,
        "block scalar blank line has more indentation than the content"
    );
}

// Without a non-empty line in the scalar, the longest line gives the
// indentation, so no leading line has too many spaces.
#[rstest]
#[case::before_a_less_indented_line(
    "- |\n     \nx\n",
    "invalid content at block sequence indent level: expected '- '",
    (3, 0)
)]
fn a_leading_empty_line_before_a_line_outside_the_scalar_is_no_indentation_error(
    #[case] input: &str,
    #[case] message: &str,
    #[case] position: (usize, usize),
) {
    let error = first_error(input);

    assert_eq!(
        (error.message.as_str(), (error.pos.line, error.pos.column)),
        (message, position),
        "{input:?}"
    );
}

// A line of spaces past the content indentation, after the first non-empty
// line or under an indentation indicator, is a text line ([171], [177]).  In a
// folded scalar it is more indented, so the line breaks around it stay.
#[rstest]
#[case::folded_between_text(">\n a\n   \n b\n", "a\n  \nb\n")]
#[case::folded_with_an_indicator(">1\n a\n   \n b\n", "a\n  \nb\n")]
#[case::folded_in_a_sequence("- >\n  a\n    \n  b\n", "a\n  \nb\n")]
#[case::folded_last_line(">\n a\n   \n", "a\n  \n")]
#[case::folded_last_line_without_a_line_break(">\n a\n   ", "a\n  \n")]
#[case::folded_before_an_empty_line(">\n a\n   \n\n b\n", "a\n  \n\nb\n")]
#[case::folded_two_lines(">\n a\n   \n   \n b\n", "a\n  \n  \nb\n")]
#[case::folded_in_a_mapping("k: >\n  a\n    \n  b\n", "a\n  \nb\n")]
#[case::literal_between_text("|\n a\n   \n b\n", "a\n  \nb\n")]
#[case::literal_first_line_with_an_indicator("|2\n      \n  x\n", "    \nx\n")]
#[case::folded_first_line_with_an_indicator(">2\n      \n  x\n", "    \nx\n")]
#[case::folded_strip_first_line_with_an_indicator(">2-\n      \n  x\n", "    \nx")]
#[case::literal_first_line_with_indicator_one("|1\n   \n a\n", "  \na\n")]
fn a_line_of_spaces_past_the_content_indentation_is_text(#[case] input: &str, #[case] value: &str) {
    assert_eq!(block_values(input), [value], "{input:?}");
}

#[rstest]
#[case::literal_first_line("- |\n\tx\n", 2)]
#[case::folded_first_line("- >\n\tx\n", 2)]
#[case::root_literal_after_an_empty_line("|\n  \n\t\n", 3)]
#[case::root_folded_after_an_empty_line(">\n  \n\t\n", 3)]
fn a_tab_at_the_start_of_the_first_non_empty_line_stays_an_error(
    #[case] input: &str,
    #[case] line: usize,
) {
    let error = first_error(input);

    assert_eq!((error.pos.line, error.pos.column), (line, 0), "{input:?}");
    assert_eq!(
        error.message,
        "tab character is not valid indentation in a block scalar"
    );
}

#[rstest]
#[case::literal('|')]
#[case::folded('>')]
fn many_empty_lines_before_a_less_indented_line_load(#[case] indicator: char) {
    let empty_lines = 100_000;
    let input = format!("k: {indicator}+\n{}j: 1\n", "    \n".repeat(empty_lines));

    assert_eq!(block_values(&input), ["\n".repeat(empty_lines)]);
}

#[rstest]
#[case::literal('|')]
#[case::folded('>')]
fn many_block_scalars_with_leading_empty_lines_load(#[case] indicator: char) {
    let entries = 10_000;
    let input = format!("- {indicator}\n\n  \n\n  x\n").repeat(entries);

    assert_eq!(block_values(&input), vec!["\n\n\nx\n"; entries]);
}
