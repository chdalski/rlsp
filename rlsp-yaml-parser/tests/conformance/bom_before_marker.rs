// SPDX-License-Identifier: MIT
//
// A BOM at the start of a line of an open document, followed on that line or
// after blank and comment lines by a `---` marker, ends the document (YAML
// 1.2.2 [211] `l-yaml-stream`: after a document, a `c-byte-order-mark`,
// `l-comment` lines, and an `l-explicit-document` follow without a `...`).
// A BOM before anything else is no content ([27] `nb-char` excludes it) and
// stays an error.

use rlsp_yaml_parser::loader::LoaderBuilder;
use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{Event, Span, load, parse_events};
use rstest::rstest;

const BOM: char = '\u{FEFF}';

fn events(input: &str) -> Vec<(Event<'_>, Span)> {
    parse_events(input).map(Result::unwrap).collect()
}

/// The first error of `input`: its message and its byte offset.
fn first_error(input: &str) -> (String, usize) {
    let error = parse_events(input).find_map(Result::err).unwrap();
    assert!(load(input).is_err(), "load of {input:?}");
    (error.message, error.pos.byte_offset)
}

/// What `load` made of each document, without the spans: the root's shape and
/// values, then the comments of each document field.
fn loaded_shape(docs: &[Document<Span>]) -> Vec<String> {
    fn shape(node: &Node<Span>) -> String {
        match node {
            Node::Scalar { value, .. } => format!("{value:?}"),
            Node::Alias { name, .. } => format!("*{name}"),
            Node::Sequence { items, .. } => {
                format!(
                    "[{}]",
                    items.iter().map(shape).collect::<Vec<_>>().join(", ")
                )
            }
            Node::Mapping { entries, .. } => format!(
                "{{{}}}",
                entries
                    .iter()
                    .map(|(key, value)| format!("{}: {}", shape(key), shape(value)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    docs.iter()
        .map(|doc| {
            format!(
                "{} prefix={:?} comments={:?} end={:?} after_end={:?}",
                shape(&doc.root),
                doc.prefix_comments,
                doc.comments,
                doc.end_comments,
                doc.after_end_comments
            )
        })
        .collect()
}

/// `offset` of `input` as an offset of the input without its BOMs.  An
/// offset before a BOM and the offset after it are the same place there.
fn without_boms(input: &str, offset: u32) -> usize {
    let offset = offset as usize;
    let boms_before = input
        .match_indices(BOM)
        .filter(|(at, _)| *at < offset)
        .count();
    offset - boms_before * BOM.len_utf8()
}

#[rstest]
#[case::before_the_marker_after_a_mapping("a: 1\n\u{FEFF}---\nb: 2\n")]
#[case::on_a_line_of_its_own("a\n\u{FEFF}\n---\nb\n")]
#[case::before_a_comment("a: 1\n\u{FEFF}# c\n---\nb: 2\n")]
#[case::before_the_marker_after_a_scalar("a\n\u{FEFF}---\nb\n")]
#[case::after_a_plain_scalar_of_two_lines("a: b\n  c\n\u{FEFF}---\nd\n")]
#[case::after_nested_collections("a:\n  - b\n\u{FEFF}---\nc\n")]
#[case::after_an_explicit_key("? a\n\u{FEFF}---\nb\n")]
#[case::after_a_block_scalar("k: |\n  x\n\u{FEFF}---\nb\n")]
#[case::before_a_comment_after_a_tab("a\n\u{FEFF}\t# c\n---\nb\n")]
#[case::before_blank_and_comment_lines("a\n\u{FEFF}  \n\n# c\n---\nb\n")]
#[case::before_a_marker_with_content("a\n\u{FEFF}--- x\n")]
#[case::after_a_comment_line("a\n# c\n\u{FEFF}---\nb\n")]
#[case::after_a_root_of_properties("&x\n\u{FEFF}---\nb\n")]
#[case::before_each_of_two_markers("a\n\u{FEFF}---\n\u{FEFF}---\nb\n")]
#[case::after_a_marker_alone("---\n\u{FEFF}---\nb\n")]
#[case::after_a_marker_and_a_comment("--- # c\n\u{FEFF}---\nb\n")]
#[case::with_crlf_line_breaks("a\r\n\u{FEFF}---\r\nb\r\n")]
#[case::with_cr_line_breaks("a\r\u{FEFF}---\rb\r")]
// A block scalar at the root reads lines at column 0; a line that starts with
// a BOM is none of its lines ([27]).
#[case::after_a_literal_scalar_at_the_root("--- |\na\n\u{FEFF}---\nb\n")]
#[case::after_a_folded_scalar_at_the_root("--- >\na\n\u{FEFF}---\nb\n")]
#[case::after_a_literal_scalar_of_a_bare_document("|\na\n\u{FEFF}---\nb\n")]
#[case::after_the_empty_lines_of_a_keep_scalar("--- |+\na\n\n\u{FEFF}---\nb\n")]
#[case::after_a_literal_scalar_without_lines("--- |\n\u{FEFF}---\nb\n")]
#[case::after_a_literal_scalar_of_spaces("--- |\n   \n\u{FEFF}---\nb\n")]
#[case::after_two_literal_scalars("--- |\na\n\u{FEFF}--- |\nb\n\u{FEFF}---\nc\n")]
#[case::after_a_literal_scalar_at_the_end_of_the_input("|\n\u{FEFF}---\n")]
#[case::after_a_literal_scalar_with_crlf_line_breaks("--- |\r\na\r\n\u{FEFF}---\r\nb\r\n")]
fn bom_before_the_directives_end_marker_ends_the_open_document(#[case] input: &str) {
    let plain = input.replace(BOM, "");

    let actual = events(input);
    let expected = events(&plain);

    assert_eq!(
        actual.iter().map(|(event, _)| event).collect::<Vec<_>>(),
        expected.iter().map(|(event, _)| event).collect::<Vec<_>>(),
        "{input:?}"
    );
    for ((event, span), (_, plain_span)) in actual.iter().zip(&expected) {
        assert_eq!(
            (
                without_boms(input, span.start),
                without_boms(input, span.end)
            ),
            (plain_span.start as usize, plain_span.end as usize),
            "{input:?}: {event:?} at {span:?}"
        );
        assert!(
            input.is_char_boundary(span.start as usize)
                && input.is_char_boundary(span.end as usize),
            "{input:?}: {event:?} at {span:?}"
        );
    }
    let loaded = load(input).unwrap();
    assert!(loaded.len() >= 2, "{input:?}");
    assert_eq!(
        loaded_shape(&loaded),
        loaded_shape(&load(&plain).unwrap()),
        "{input:?}"
    );
}

#[rstest]
#[case::before_the_marker(
    "a: 1\n\u{FEFF}---\nb: 2\n",
    &[
        r#"{"a": "1"} prefix=[] comments=[] end=[] after_end=[]"#,
        r#"{"b": "2"} prefix=[] comments=[] end=[] after_end=[]"#,
    ]
)]
#[case::on_a_line_of_its_own(
    "a\n\u{FEFF}\n---\nb\n",
    &[
        r#""a" prefix=[] comments=[] end=[] after_end=[]"#,
        r#""b" prefix=[] comments=[] end=[] after_end=[]"#,
    ]
)]
#[case::before_a_comment(
    "a: 1\n\u{FEFF}# c\n---\nb: 2\n",
    &[
        r##"{"a": "1"} prefix=[] comments=[] end=["# c"] after_end=[]"##,
        r#"{"b": "2"} prefix=[] comments=[] end=[] after_end=[]"#,
    ]
)]
// Without the BOM, `# c` and the empty line would be lines of the scalar, so
// these compare with the documents the BOM line ends, not with the input
// without the BOM.
#[case::before_a_comment_after_a_literal_scalar_at_the_root(
    "--- |\na\n\u{FEFF}# c\n---\nb\n",
    &[
        r##""a\n" prefix=[] comments=[] end=["# c"] after_end=[]"##,
        r#""b" prefix=[] comments=[] end=[] after_end=[]"#,
    ]
)]
#[case::on_a_line_of_its_own_after_a_literal_scalar_at_the_root(
    "--- |\na\n\u{FEFF}\n---\nb\n",
    &[
        r#""a\n" prefix=[] comments=[] end=[] after_end=[]"#,
        r#""b" prefix=[] comments=[] end=[] after_end=[]"#,
    ]
)]
fn documents_around_a_bom_load_with_their_values_and_comments(
    #[case] input: &str,
    #[case] expected: &[&str],
) {
    assert_eq!(loaded_shape(&load(input).unwrap()), expected, "{input:?}");
}

#[rstest]
#[case::after_a_mapping("a: 1\n\u{FEFF}---\nb: 2\n", 8)]
#[case::on_a_line_of_its_own("a\n\u{FEFF}\n---\nb\n", 6)]
#[case::before_a_comment("a: 1\n\u{FEFF}# c\n---\nb: 2\n", 12)]
fn document_after_a_bom_starts_at_its_marker(#[case] input: &str, #[case] marker: u32) {
    let starts: Vec<Span> = events(input)
        .into_iter()
        .filter(|(event, _)| matches!(event, Event::DocumentStart { explicit: true, .. }))
        .map(|(_, span)| span)
        .collect();

    assert_eq!(
        starts,
        [Span {
            start: marker,
            end: marker + 3
        }],
        "{input:?}"
    );
    assert_eq!(
        &input[marker as usize..marker as usize + 3],
        "---",
        "{input:?}"
    );
}

#[rstest]
#[case::before_a_mapping_entry("a: 1\n\u{FEFF}b: 2\n")]
#[case::on_a_line_before_a_mapping_entry("a: 1\n\u{FEFF}\nb: 2\n")]
#[case::before_the_document_end_marker("a\n\u{FEFF}...\n")]
#[case::on_the_last_line("a\n\u{FEFF}\n")]
#[case::at_the_end_of_the_input("a\n\u{FEFF}")]
#[case::before_a_comment_at_the_end_of_the_input("a\n\u{FEFF}# c\n")]
#[case::two_before_the_marker("a\n\u{FEFF}\u{FEFF}---\n")]
#[case::second_on_the_marker_line("a\n\u{FEFF}\n\u{FEFF}---\nb\n")]
#[case::second_before_a_comment("a\n\u{FEFF}\n  \u{FEFF}# c\n---\n")]
#[case::before_an_indented_marker("a\n\u{FEFF} ---\n")]
#[case::before_three_dashes_that_are_no_marker("a\n\u{FEFF}---x\n")]
#[case::before_a_directive("a\n\u{FEFF}%YAML 1.2\n---\nb\n")]
// After a block scalar the BOM line is the error it is after any other node,
// at the root and in a mapping alike.
#[case::before_text_after_a_literal_scalar_at_the_root("--- |\na\n\u{FEFF}b\n")]
#[case::before_text_after_a_literal_scalar_in_a_mapping("k: |\n  a\n\u{FEFF}b\n")]
#[case::before_text_after_a_folded_scalar_at_the_root("--- >\na\n\u{FEFF}b\n")]
#[case::before_the_document_end_marker_after_a_literal_scalar_at_the_root(
    "--- |\na\n\u{FEFF}...\n"
)]
#[case::before_the_document_end_marker_after_a_literal_scalar_in_a_mapping(
    "k: |\n  a\n\u{FEFF}...\n"
)]
#[case::before_a_directive_after_a_literal_scalar_at_the_root(
    "--- |\na\n\u{FEFF}%YAML 1.2\n---\nb\n"
)]
#[case::before_a_directive_after_a_literal_scalar_in_a_mapping(
    "k: |\n  a\n\u{FEFF}%YAML 1.2\n---\nb\n"
)]
#[case::two_before_the_marker_after_a_literal_scalar("--- |\na\n\u{FEFF}\u{FEFF}---\nb\n")]
#[case::before_comments_and_text_after_a_literal_scalar("--- |\na\n\u{FEFF}# c\n# c\nb\n")]
fn bom_before_anything_else_in_a_document_is_an_error_at_the_bom(#[case] input: &str) {
    assert_eq!(
        first_error(input),
        (
            "invalid character U+FEFF in document".to_owned(),
            input.find(BOM).unwrap()
        ),
        "{input:?}"
    );
}

// A second BOM in a document prefix opens no document that the marker could
// end: it stays the error it is.
#[rstest]
#[case::two_at_the_start_of_the_stream("\u{FEFF}\u{FEFF}---\nk\n", 3)]
#[case::second_on_a_line_of_its_own("\u{FEFF}\u{FEFF}\n---\nk\n", 3)]
fn second_bom_in_a_document_prefix_is_an_error_at_that_bom(
    #[case] input: &str,
    #[case] byte_offset: usize,
) {
    assert_eq!(
        first_error(input),
        (
            "invalid character U+FEFF in document".to_owned(),
            byte_offset
        )
    );
    assert!(
        !parse_events(input)
            .map_while(Result::ok)
            .any(|(event, _)| matches!(event, Event::DocumentEnd { .. } | Event::Scalar { .. })),
        "{input:?}"
    );
}

// The text after `- `, `k: `, or `? ` is no start of a line.
#[rstest]
#[case::after_a_sequence_entry_indicator("- \u{FEFF}---\n", 2)]
#[case::after_a_mapping_key("k: \u{FEFF}---\n", 3)]
#[case::after_an_explicit_key_indicator("? \u{FEFF}---\n", 2)]
fn bom_inside_a_line_is_an_error_at_the_bom(#[case] input: &str, #[case] byte_offset: usize) {
    assert_eq!(
        first_error(input),
        (
            "invalid character U+FEFF in document".to_owned(),
            byte_offset
        )
    );
}

// Inside a flow collection or a quoted scalar the document is not complete,
// and the line is a continuation line.
#[rstest]
#[case::in_a_flow_collection(
    "a: [1,\n\u{FEFF}---\n",
    "flow collection continuation line is not indented enough",
    7
)]
#[case::in_a_double_quoted_scalar(
    "k: \"a\n\u{FEFF}---\n b\"\n",
    "continuation line does not have enough indentation (expected at least 1 spaces, found 0)",
    6
)]
fn bom_line_inside_an_open_node_stays_the_error_of_that_node(
    #[case] input: &str,
    #[case] message: &str,
    #[case] byte_offset: usize,
) {
    assert_eq!(first_error(input), (message.to_owned(), byte_offset));
}

#[test]
fn tag_handle_of_the_document_before_the_bom_is_not_defined_after_it() {
    let (message, byte_offset) = first_error("%TAG !x! tag:a,\n---\na\n\u{FEFF}---\n!x!b c\n");

    assert_eq!(
        (message.as_str(), byte_offset),
        ("undefined tag handle: !x!", 29)
    );
}

#[test]
fn anchor_of_the_document_before_the_bom_is_not_defined_after_it() {
    let loader = LoaderBuilder::new().resolved().build();

    let with_bom = loader.load("a: &x 1\n\u{FEFF}---\nb: *x\n");
    let without_bom = loader.load("a: &x 1\n---\nb: *x\n");

    // The same error, three bytes later.
    assert_eq!(
        without_bom.map_err(|error| error.to_string()),
        Err("undefined alias at Pos { byte_offset: 15, line: 3, column: 3 }: 'x'".to_owned())
    );
    assert_eq!(
        with_bom.map_err(|error| error.to_string()),
        Err("undefined alias at Pos { byte_offset: 18, line: 3, column: 3 }: 'x'".to_owned())
    );
}

#[test]
fn many_documents_that_end_at_a_bom_load() {
    let documents = 20_000;
    let input = format!("{}x\n", "x\n\u{FEFF}# c\n\n---\n".repeat(documents));

    assert_eq!(load(&input).unwrap().len(), documents + 1);
}

#[test]
fn bom_before_many_blank_lines_and_content_is_an_error_at_the_bom() {
    let input = format!("a\n\u{FEFF}{}b\n", "\n".repeat(200_000));

    assert_eq!(
        first_error(&input),
        ("invalid character U+FEFF in document".to_owned(), 2)
    );
}
