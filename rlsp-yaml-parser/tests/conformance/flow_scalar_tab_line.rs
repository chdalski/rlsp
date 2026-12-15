// SPDX-License-Identifier: MIT
//
// A white-space line between the lines of a quoted or plain scalar (YAML
// 1.2.2 [70] `l-empty(n,c)`: `s-line-prefix(n,c)` or `s-indent-less-than(n)`
// before the line break).  A line of spaces alone is an empty line at any
// indentation.  A line with a tab is one only after the indentation of a text
// line: with fewer spaces it is no empty line, and the reader treats it as it
// treats a text line there.

use rlsp_yaml_parser::{Error, Event, load, parse_events};
use rstest::rstest;

use super::loader::shape;

/// The one error of the event stream, which is its last item, after a check
/// that `load` fails too.
fn only_error(input: &str) -> Error {
    assert!(load(input).is_err(), "{input:?}");
    let mut items: Vec<_> = parse_events(input).collect();
    let error = items.pop().unwrap().unwrap_err();
    assert!(items.iter().all(Result::is_ok), "{input:?}");
    error
}

fn loaded_shape(input: &str) -> String {
    let documents = load(input).unwrap();
    let shapes: Vec<String> = documents
        .iter()
        .map(|document| shape(&document.root))
        .collect();
    assert_eq!(shapes.len(), 1, "{input:?}");
    shapes.concat()
}

// A quoted scalar: the tab line gets the indentation check of a text line.
// The error stands at its first tab, after any spaces before it.
#[rstest]
#[case::double_quoted("k: \"a\n\t\n  b\"\n", (2, 0), 1, 0)]
#[case::double_quoted_after_an_escaped_line_break("k: \"a\\\n\t\n  b\"\n", (2, 0), 1, 0)]
#[case::double_quoted_in_a_nested_mapping("k:\n  j: \"a\n \t\n    b\"\n", (3, 1), 3, 1)]
#[case::double_quoted_with_crlf_line_breaks("k: \"a\r\n\t\r\n  b\"\r\n", (2, 0), 1, 0)]
#[case::double_quoted_with_cr_line_breaks("k: \"a\r\t\r  b\"\r", (2, 0), 1, 0)]
#[case::double_quoted_at_the_end_of_the_input("k:\n  j: \"a\n\t", (3, 0), 3, 0)]
#[case::single_quoted_in_a_nested_mapping_after_a_space("k:\n  j: 'a\n \t\n    b'\n", (3, 1), 2, 1)]
#[case::single_quoted_in_a_nested_mapping("k:\n  j: 'a\n\t\n    b'\n", (3, 0), 2, 0)]
#[case::single_quoted_with_crlf_line_breaks("k:\r\n  j: 'a\r\n\t\r\n    b'\r\n", (3, 0), 2, 0)]
#[case::single_quoted_with_cr_line_breaks("k:\r  j: 'a\r\t\r    b'\r", (3, 0), 2, 0)]
fn tab_line_with_too_little_indentation_in_a_quoted_scalar_is_an_error(
    #[case] input: &str,
    #[case] position: (usize, usize),
    #[case] expected: usize,
    #[case] found: usize,
) {
    let error = only_error(input);

    assert_eq!(
        error.message,
        format!(
            "continuation line does not have enough indentation \
             (expected at least {expected} spaces, found {found})"
        ),
        "{input:?}"
    );
    assert_eq!((error.pos.line, error.pos.column), position, "{input:?}");
}

// A plain scalar ends before the tab line; the more indented line after it is
// then content after a complete node.  The scalar ends at its last text, not
// after the empty lines it read.
#[rstest]
#[case::after_a_space("k:\n  j: a\n \t\n    b\n", (4, 4), 9)]
#[case::alone("k:\n  j: a\n\t\n    b\n", (4, 4), 9)]
#[case::after_empty_lines("k:\n  j: a\n\n  \n\t\n    b\n", (6, 4), 9)]
fn tab_line_with_too_little_indentation_ends_a_plain_scalar(
    #[case] input: &str,
    #[case] position: (usize, usize),
    #[case] scalar_end: u32,
) {
    let error = only_error(input);

    assert_eq!(
        error.message, "unexpected indented content after a complete node",
        "{input:?}"
    );
    assert_eq!((error.pos.line, error.pos.column), position, "{input:?}");
    let scalar_ends: Vec<u32> = parse_events(input)
        .map_while(Result::ok)
        .filter(|(event, _)| matches!(event, Event::Scalar { value, .. } if value == "a"))
        .map(|(_, span)| span.end)
        .collect();
    assert_eq!(scalar_ends, [scalar_end], "{input:?}");
}

// What loads before the change keeps loading with the same value: a tab line
// with the indentation of a text line, a line of spaces alone, a tab line
// after the scalar has ended, and the kept deviations of the plan's
// "Limits of Task 28" (a single-quoted line at its parent's column, a tab-led
// plain line under a mapping at column 0, a line inside a flow collection).
#[rstest]
#[case::double_quoted_after_a_space("k: \"a\n \t\n  b\"\n", "{k: a\nb}")]
#[case::double_quoted_after_two_spaces("k: \"a\n  \t\n  b\"\n", "{k: a\nb}")]
#[case::double_quoted_in_a_nested_mapping("k:\n  j: \"a\n   \t\n    b\"\n", "{k: {j: a\nb}}")]
#[case::double_quoted_at_the_root("\"a\n\t\nb\"\n", "a\nb")]
#[case::double_quoted_after_an_empty_line("k: \"a\n\n  b\"\n", "{k: a\nb}")]
#[case::double_quoted_after_a_line_of_one_space("k: \"a\n \n  b\"\n", "{k: a\nb}")]
#[case::plain_after_an_empty_line("k:\n  j: a\n\n    b\n", "{k: {j: a\nb}}")]
#[case::plain_before_the_next_sequence_entry("- a\n \t\n- b\n", "[a, b]")]
#[case::plain_before_the_next_mapping_entry("k:\n  j: a\n \t\n  l: b\n", "{k: {j: a, l: b}}")]
#[case::plain_at_the_end_of_the_input("k:\n  j: a\n\t", "{k: {j: a}}")]
#[case::plain_at_the_end_of_the_input_after_a_space("k:\n  j: a\n \t", "{k: {j: a}}")]
#[case::single_quoted_at_the_column_of_its_parent("k: 'a\n\t\n  b'\n", "{k: a\nb}")]
#[case::plain_under_a_mapping_at_column_0("k: a\n\t\n  b\n", "{k: a\nb}")]
#[case::plain_in_a_flow_sequence("k: [a\n\t\n  b]\n", "{k: [a\nb]}")]
fn white_space_line_that_is_an_empty_line_or_follows_the_scalar_keeps_its_value(
    #[case] input: &str,
    #[case] expected: &str,
) {
    assert_eq!(loaded_shape(input), expected, "{input:?}");
}
