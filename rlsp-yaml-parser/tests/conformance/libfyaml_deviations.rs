// SPDX-License-Identifier: MIT
//
// Inputs on which the parser and libfyaml 1.0.0-rc2 differ and the
// specification decides for the parser.  Each case names its entry under
// "Deviations from libfyaml" in `docs/conformance/design-decisions.md`; the
// inputs of the other entries there are pinned by the tests those entries name.

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{Error, load, parse_events};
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

// libfyaml loads each of these.
#[rstest]
// [126], [142]: a `?` before `}` or `]` starts no plain scalar and no explicit
// entry.
#[case::question_mark_alone_in_a_flow_mapping(
    "{?}\n",
    "invalid character '?' inside flow collection",
    (1, 1)
)]
#[case::question_mark_alone_in_a_flow_sequence(
    "[?]\n",
    "invalid character '?' inside flow collection",
    (1, 1)
)]
// [69]: a continuation line of a flow collection in a block mapping value is
// indented more than the mapping.
#[case::flow_sequence_continued_at_the_column_of_its_key(
    "k: [a\nb]\n",
    "flow collection continuation line is not indented enough",
    (2, 0)
)]
// [70]: a line with a tab and fewer spaces than the indentation of a text
// line is no empty line, so it ends a plain scalar.
#[case::tab_line_below_a_plain_scalar_and_a_more_indented_line(
    "k:\n  j: a\n \t\n    b\n",
    "unexpected indented content after a complete node",
    (4, 4)
)]
#[case::tab_alone_below_a_plain_scalar_and_a_more_indented_line(
    "k:\n  j: a\n\t\n    b\n",
    "unexpected indented content after a complete node",
    (4, 4)
)]
fn the_specification_rejects_what_libfyaml_loads(
    #[case] input: &str,
    #[case] message: &str,
    #[case] position: (usize, usize),
) {
    let error = only_error(input);

    assert_eq!(error.message, message, "{input:?}");
    assert_eq!((error.pos.line, error.pos.column), position, "{input:?}");
}

// libfyaml reports an error for each of these.
#[rstest]
// [190], [191], [197]: the separation after `?` and `:` may hold tabs.
#[case::tab_after_the_blank_of_an_explicit_key_and_value("? \ta\n: \tb\n", "{a: b}")]
// [146], [148]: the key of a flow mapping entry may span lines.
#[case::flow_sequence_key_over_two_lines_in_a_flow_mapping("{ [a,\n b] : v }\n", "{[a, b]: v}")]
fn the_specification_loads_what_libfyaml_rejects(#[case] input: &str, #[case] expected: &str) {
    assert!(parse_events(input).all(|item| item.is_ok()), "{input:?}");
    let docs = load(input).unwrap();

    assert_eq!(docs.len(), 1, "{input:?}");
    assert_eq!(shape(&docs[0].root), expected, "{input:?}");
}

// [93], [95], [39]: a `,` is an `ns-uri-char`, so it may end a tag prefix.
// libfyaml reports "garbage after tag directive".
#[test]
fn a_tag_prefix_may_end_in_a_comma() {
    let input = "%TAG ! tag:x,\n--- !a b\n";
    assert!(parse_events(input).all(|item| item.is_ok()), "{input:?}");

    let docs = load(input).unwrap();

    let Node::Scalar { tag, value, .. } = &docs[0].root else {
        panic!("expected a scalar root, got {:?}", docs[0].root);
    };
    assert_eq!(value, "b");
    assert_eq!(tag.as_deref(), Some("tag:x,a"));
}
