// SPDX-License-Identifier: MIT
//
// In a double-quoted scalar, the empty lines after an escaped line break are
// line feeds of the value: YAML 1.2.2 [112] `s-double-escaped` is the white
// space before the `\`, the escape, the break, `l-empty(n,FLOW-IN)*`, and the
// prefix of the next line, and [70] `l-empty` ends in `b-as-line-feed`.  The
// escaped break itself is no content.

use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{Event, MAX_SCALAR_LEN, ScalarStyle, Span, load, parse_events};
use rstest::rstest;

/// The value of each double-quoted scalar below `node`, in document order.
fn double_quoted_values(node: &Node<Span>) -> Vec<String> {
    match node {
        Node::Scalar {
            value,
            style: ScalarStyle::DoubleQuoted,
            ..
        } => vec![value.clone()],
        Node::Scalar { .. } | Node::Alias { .. } => Vec::new(),
        Node::Sequence { items, .. } => items.iter().flat_map(double_quoted_values).collect(),
        Node::Mapping { entries, .. } => entries
            .iter()
            .flat_map(|(key, value)| [key, value])
            .flat_map(double_quoted_values)
            .collect(),
    }
}

/// The value and span of each double-quoted scalar event of `input`, after a
/// check that `load` holds the same values in the same order.
fn double_quoted(input: &str) -> Vec<(String, Span)> {
    let events: Vec<(String, Span)> = parse_events(input)
        .map(Result::unwrap)
        .filter_map(|(event, span)| {
            if let Event::Scalar {
                value,
                style: ScalarStyle::DoubleQuoted,
                ..
            } = event
            {
                Some((value.into_owned(), span))
            } else {
                None
            }
        })
        .collect();
    let docs: Vec<Document<Span>> = load(input).unwrap();
    let loaded: Vec<String> = docs
        .iter()
        .flat_map(|doc| double_quoted_values(&doc.root))
        .collect();
    assert_eq!(
        loaded,
        events
            .iter()
            .map(|(value, _)| value.clone())
            .collect::<Vec<_>>(),
        "{input:?}"
    );
    events
}

/// The first error of `input`: its message and byte offset.
fn first_error(input: &str) -> (String, usize) {
    let error = parse_events(input).find_map(Result::err).unwrap();
    assert!(load(input).is_err(), "load of {input:?}");
    (error.message, error.pos.byte_offset)
}

// The span runs from the opening to the closing quote, as it does whatever
// the value is.
#[rstest]
#[case::one_empty_line("k: \"a\\\n\n  b\"\n", "a\nb", 3, 12)]
#[case::two_empty_lines("k: \"a\\\n\n\n  b\"\n", "a\n\nb", 3, 13)]
#[case::empty_line_of_two_blanks("k: \"a\\\n  \n  b\"\n", "a\nb", 3, 14)]
#[case::empty_line_of_blanks_and_a_tab("k: \"a\\\n  \t\n  b\"\n", "a\nb", 3, 15)]
#[case::crlf_line_breaks("k: \"a\\\r\n\r\n  b\"\r\n", "a\nb", 3, 14)]
#[case::white_space_before_the_escape_is_kept("k: \"a  \\\n\n  b\"\n", "a  \nb", 3, 14)]
#[case::nothing_before_the_escape("k: \"\\\n\n  b\"\n", "\nb", 3, 11)]
#[case::escaped_blank_after_the_empty_line("k: \"a\\\n\n   \\ b\"\n", "a\n b", 3, 15)]
#[case::two_escaped_breaks_each_with_an_empty_line("k: \"a\\\n\n  \\\n\n  b\"\n", "a\n\nb", 3, 17)]
#[case::second_escaped_break_without_an_empty_line("k: \"a\\\n\n  \\\n  b\"\n", "a\nb", 3, 16)]
#[case::escaped_then_folded("k: \"a\\\n\n  b\n\n  c\"\n", "a\nb\nc", 3, 17)]
#[case::folded_then_escaped_without_an_empty_line("k: \"a\n\n  b\\\n  c\"\n", "a\nbc", 3, 16)]
#[case::empty_lines_up_to_the_closing_quote("\"a\\\n\n\n\n\"\n", "a\n\n\n", 0, 8)]
#[case::closing_quote_after_blanks("k: \"a\\\n\n  \"\n", "a\n", 3, 11)]
#[case::at_the_root_without_indentation("\"a\\\n\nb\"\n", "a\nb", 0, 7)]
#[case::sequence_item("- \"a\\\n\n  b\"\n", "a\nb", 2, 11)]
#[case::explicit_key("? \"a\\\n\n  b\"\n: v\n", "a\nb", 2, 11)]
#[case::before_a_comment("k: \"a\\\n\n  b\" # c\n", "a\nb", 3, 12)]
fn empty_lines_after_an_escaped_line_break_are_line_feeds(
    #[case] input: &str,
    #[case] value: &str,
    #[case] start: u32,
    #[case] end: u32,
) {
    assert_eq!(
        double_quoted(input),
        [(value.to_owned(), Span { start, end })],
        "{input:?}"
    );
}

#[rstest]
#[case::escaped_break_alone("k: \"a\\\n  b\"\n", "ab", 3, 11)]
#[case::folded_break_with_an_empty_line("k: \"a\n\n  b\"\n", "a\nb", 3, 11)]
#[case::folded_break_alone("k: \"a\n  b\"\n", "a b", 3, 10)]
fn other_line_breaks_in_a_double_quoted_scalar_keep_their_value(
    #[case] input: &str,
    #[case] value: &str,
    #[case] start: u32,
    #[case] end: u32,
) {
    assert_eq!(
        double_quoted(input),
        [(value.to_owned(), Span { start, end })],
        "{input:?}"
    );
}

// The rest of the line after the closing quote is read as before.
#[test]
fn flow_sequence_goes_on_after_a_scalar_with_an_escaped_line_break() {
    let input = "[ \"a\\\n\n  b\", c ]\n";

    assert_eq!(
        double_quoted(input),
        [("a\nb".to_owned(), Span { start: 2, end: 11 })]
    );
    let docs = load(input).unwrap();
    assert!(
        matches!(
            docs.as_slice(),
            [Document { root: Node::Sequence { items, .. }, .. }]
                if matches!(items.as_slice(), [_, Node::Scalar { value, .. }] if value == "c")
        ),
        "{docs:?}"
    );
}

#[test]
fn flow_mapping_key_with_an_escaped_line_break_keeps_the_empty_line() {
    assert_eq!(
        double_quoted("{ \"a\\\n\n  b\": 1 }\n"),
        [("a\nb".to_owned(), Span { start: 2, end: 11 })]
    );
}

#[rstest]
#[case::end_of_input_after_an_empty_line("\"a\\\n\n", "unterminated double-quoted scalar", 5)]
#[case::end_of_input_after_two_empty_lines("\"a\\\n\n\n", "unterminated double-quoted scalar", 6)]
#[case::directives_end_marker(
    "k: \"a\\\n\n---\nb\n",
    "document marker '...' or '---' is not allowed inside a quoted scalar",
    8
)]
#[case::document_end_marker(
    "k: \"a\\\n\n...\n",
    "document marker '...' or '---' is not allowed inside a quoted scalar",
    8
)]
#[case::line_at_the_column_of_the_key(
    "k: \"a\\\n\nb\"\n",
    "continuation line does not have enough indentation (expected at least 1 spaces, found 0)",
    8
)]
#[case::line_left_of_the_nested_key(
    "- k: \"a\\\n\nb\"\n",
    "continuation line does not have enough indentation (expected at least 3 spaces, found 0)",
    10
)]
#[case::implicit_key_over_several_lines(
    "\"a\\\n\n  b\": v\n",
    "unexpected content after quoted scalar",
    9
)]
fn errors_after_an_escaped_line_break_and_empty_lines_stay_as_they_are(
    #[case] input: &str,
    #[case] message: &str,
    #[case] byte_offset: usize,
) {
    assert_eq!(first_error(input), (message.to_owned(), byte_offset));
}

// The line feeds of the empty lines count towards the scalar length limit.
#[rstest]
#[case::one_below_the_limit(MAX_SCALAR_LEN - 1)]
#[case::at_the_limit(MAX_SCALAR_LEN)]
fn empty_lines_after_an_escaped_line_break_load_up_to_the_scalar_length_limit(
    #[case] empty_lines: usize,
) {
    let input = format!("\"\\\n{}\"\n", "\n".repeat(empty_lines));

    let values = double_quoted(&input);

    assert!(
        matches!(values.as_slice(), [(value, _)]
            if value.len() == empty_lines && value.bytes().all(|byte| byte == b'\n')),
        "{} values, first of {} bytes",
        values.len(),
        values.first().map_or(0, |(value, _)| value.len())
    );
}

#[test]
fn empty_lines_after_an_escaped_line_break_over_the_scalar_length_limit_are_an_error() {
    let input = format!("\"\\\n{}\"\n", "\n".repeat(MAX_SCALAR_LEN + 1));

    let (message, _) = first_error(&input);

    assert_eq!(message, "scalar exceeds maximum allowed length (1 MiB)");
}
