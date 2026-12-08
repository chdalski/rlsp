// SPDX-License-Identifier: MIT
//
// A white-space line with a tab below the content indentation of a literal or
// folded block scalar (YAML 1.2.2 [70] `l-empty(n,block-in)`: `s-indent(n)` or
// `s-indent-less-than(n)` before the line break, spaces only).  Such a line is
// no empty line of the scalar, so the scalar ends before it.  After the
// scalar the line is skipped as a blank line, as before (plan
// `2026-11-27-parser-conformance-bug-fixes`, Decisions entry "White-space line
// after a block scalar").

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{Error, Event, Span, load, parse_events};
use rstest::rstest;

use super::loader::shape;

/// The values of the scalar events before the one error of the event stream,
/// which is its last item, and that error, after a check that `load` fails
/// too.
fn scalars_and_error(input: &str) -> (Vec<String>, Error) {
    assert!(load(input).is_err(), "{input:?}");
    let mut items: Vec<_> = parse_events(input).collect();
    let error = items.pop().unwrap().unwrap_err();
    let values = items
        .into_iter()
        .map(Result::unwrap)
        .filter_map(|(event, _)| {
            if let Event::Scalar { value, .. } = event {
                Some(value.into_owned())
            } else {
                None
            }
        })
        .collect();
    (values, error)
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

/// The span of each scalar event whose value is `value`.
fn scalar_spans(input: &str, value: &str) -> Vec<Span> {
    parse_events(input)
        .map(Result::unwrap)
        .filter(|(event, _)| matches!(event, Event::Scalar { value: v, .. } if v == value))
        .map(|(_, span)| span)
        .collect()
}

// The scalar is `a\n`; the more indented line after the tab line is content
// after a complete node.
#[rstest]
#[case::literal("- |\n  a\n \t\n  b\n", &["a\n"], (4, 2))]
#[case::folded("- >\n  a\n \t\n  b\n", &["a\n"], (4, 2))]
#[case::empty_literal_before_its_first_line("k:\n  - |\n \t\n     a\n", &["k", ""], (4, 5))]
fn tab_line_below_the_indentation_ends_the_scalar_before_more_text(
    #[case] input: &str,
    #[case] scalars: &[&str],
    #[case] position: (usize, usize),
) {
    let (values, error) = scalars_and_error(input);

    assert_eq!(values, scalars, "{input:?}");
    assert_eq!(
        error.message, "unexpected indented content after a complete node",
        "{input:?}"
    );
    assert_eq!((error.pos.line, error.pos.column), position, "{input:?}");
}

// The tab line is no trailing empty line, so a keep scalar does not keep it,
// and the scalar's span ends after its last line `  a`, before the tab line.
#[rstest]
#[case::literal_keep("- |+\n  a\n \t\n", "[a\n]", 2, 9)]
#[case::folded_keep("- >+\n  a\n \t\n", "[a\n]", 2, 9)]
#[case::literal_clip("- |\n  a\n \t\n", "[a\n]", 2, 8)]
#[case::literal_keep_at_the_end_of_the_input("- |+\n  a\n \t", "[a\n]", 2, 9)]
#[case::literal_clip_at_the_end_of_the_input("- |\n  a\n \t", "[a\n]", 2, 8)]
fn tab_line_below_the_indentation_is_no_trailing_empty_line(
    #[case] input: &str,
    #[case] expected: &str,
    #[case] start: u32,
    #[case] end: u32,
) {
    assert_eq!(loaded_shape(input), expected, "{input:?}");
    assert_eq!(
        scalar_spans(input, "a\n"),
        [Span { start, end }],
        "{input:?}"
    );
    let documents = load(input).unwrap();
    let [document] = documents.as_slice() else {
        panic!("{input:?}: one document expected");
    };
    let Node::Sequence { loc, .. } = &document.root else {
        panic!("{input:?}: a sequence expected");
    };
    assert!(loc.end as usize <= input.len(), "{input:?}: {loc:?}");
}

// Decisions entry "White-space line after a block scalar": between the scalar
// and the next entry the tab line is skipped as a blank line.
#[rstest]
#[case::before_a_sequence_entry("- |\n  a\n \t\n- b\n", "[a\n, b]")]
#[case::before_a_mapping_entry("k: |\n  a\n \t\nl: b\n", "{k: a\n, l: b}")]
#[case::in_a_nested_mapping("k:\n  j: |\n    a\n \t\n  l: b\n", "{k: {j: a\n, l: b}}")]
#[case::in_a_sequence_in_a_mapping("k:\n  - |\n    a\n \t\n  - b\n", "{k: [a\n, b]}")]
#[case::in_a_nested_sequence("- - |\n    a\n \t\n  - b\n", "[[a\n, b]]")]
#[case::several_tab_lines_and_an_empty_line("k: |\n  a\n \t\n \t\n\nl: b\n", "{k: a\n, l: b}")]
#[case::with_crlf_line_breaks("- |\n  a\n \t\r\n- b\r\n", "[a\n, b]")]
fn white_space_line_after_a_block_scalar_stays_a_blank_line(
    #[case] input: &str,
    #[case] expected: &str,
) {
    assert_eq!(loaded_shape(input), expected, "{input:?}");
}

// Lines that keep their result: a line of spaces below the indentation is an
// empty line, a tab after the indentation is text, and a tab at the start of
// the line is the tab error.
#[rstest]
#[case::line_of_one_space("- |\n  a\n \n  b\n", "[a\n\nb\n]")]
#[case::tab_after_the_indentation("- |\n  a\n  \t\n  b\n", "[a\n\t\nb\n]")]
fn line_of_spaces_or_text_after_the_indentation_keeps_its_value(
    #[case] input: &str,
    #[case] expected: &str,
) {
    assert_eq!(loaded_shape(input), expected, "{input:?}");
}

#[rstest]
#[case::in_a_sequence("- |\n  a\n\t\n  b\n", (3, 0))]
#[case::at_the_root("|\n a\n\t\n", (3, 0))]
fn tab_at_the_start_of_a_line_stays_the_tab_error(
    #[case] input: &str,
    #[case] position: (usize, usize),
) {
    let (_, error) = scalars_and_error(input);

    assert_eq!(
        error.message, "tab character is not valid indentation in a block scalar",
        "{input:?}"
    );
    assert_eq!((error.pos.line, error.pos.column), position, "{input:?}");
}
