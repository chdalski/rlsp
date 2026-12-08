// SPDX-License-Identifier: MIT
//
// A byte order mark is no `nb-char` (YAML 1.2.2 [27]), so it is no content of
// a comment ([75] `c-nb-comment-text`), of a block scalar line ([171]
// `l-nb-literal-text`, [175] `s-nb-folded-text`), or of a plain scalar ([34]
// `ns-char`).  A quoted scalar takes `nb-json` ([2]) and keeps it.

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{Error, ErrorKind, load, parse_events};
use rstest::rstest;

const BOM: char = '\u{FEFF}';

/// The first error of `parse_events`, after a check that `load` gives the
/// same one.
fn first_error(input: &str) -> Error {
    let error = parse_events(input).find_map(Result::err).unwrap();
    let load_error = load(input).unwrap_err();
    assert_eq!(load_error.to_string(), error.to_string(), "{input:?}");
    error
}

/// The error's kind, message, and position as (byte offset, line, column).
const fn described(error: &Error) -> (&ErrorKind, &str, (usize, usize, usize)) {
    (
        &error.kind,
        error.message.as_str(),
        (error.pos.byte_offset, error.pos.line, error.pos.column),
    )
}

/// The position of the last BOM of `input` as (byte offset, line, column).
fn last_bom(input: &str) -> (usize, usize, usize) {
    let byte_offset = input.rfind(BOM).unwrap();
    let before = &input[..byte_offset];
    let line_start = before.rfind(['\n', '\r']).map_or(0, |at| at + 1);
    (
        byte_offset,
        1 + before.matches('\n').count(),
        input[line_start..byte_offset].chars().count(),
    )
}

#[rstest]
#[case::comment_line("# c\u{FEFF}d\nk: v\n")]
#[case::comment_after_a_value("k: v # c\u{FEFF}d\n")]
#[case::comment_of_a_yaml_directive("%YAML 1.2 # x\u{FEFF}\n---\nk\n")]
#[case::comment_of_a_directives_end_marker("--- # c\u{FEFF}\nk\n")]
#[case::comment_of_a_document_end_marker("a\n... # c\u{FEFF}\n")]
#[case::comment_in_a_flow_sequence("[a, # c\u{FEFF}\n b]\n")]
#[case::comment_of_a_block_scalar_header("k: | # c\u{FEFF}\n  a\n")]
#[case::comment_after_a_plain_continuation_line("a: b\n  c # x\u{FEFF}\n")]
fn bom_in_a_comment_is_an_error_at_the_bom(#[case] input: &str) {
    assert_eq!(
        described(&first_error(input)),
        (
            &ErrorKind::InvalidCharacter,
            "invalid character U+FEFF in comment",
            last_bom(input)
        ),
        "{input:?}"
    );
}

// The BOM at the stream start is the document prefix; the one in the comment
// is the error.  A column does not count a stripped BOM, as on every line
// that starts with one.
#[test]
fn bom_in_a_comment_after_a_bom_at_the_stream_start_is_an_error_at_the_second_bom() {
    assert_eq!(
        described(&first_error("\u{FEFF}# c\u{FEFF}\n")),
        (
            &ErrorKind::InvalidCharacter,
            "invalid character U+FEFF in comment",
            (6, 1, 3)
        )
    );
}

#[rstest]
#[case::literal("k: |\n  a\u{FEFF}b\n")]
#[case::folded("k: >\n  a\u{FEFF}b\n")]
#[case::literal_line_start("k: |\n  \u{FEFF}b\n")]
#[case::folded_line_start("k: >\n  \u{FEFF}b\n")]
#[case::literal_line_end("k: |\n  a\u{FEFF}\n")]
#[case::literal_second_line("k: |\n  a\n  b\u{FEFF}c\n")]
#[case::folded_more_indented_line("k: >\n  a\n   b\u{FEFF}c\n")]
#[case::literal_at_the_root("|\n a\u{FEFF}b\n")]
#[case::literal_with_crlf("k: |\r\n  a\u{FEFF}b\r\n")]
#[case::literal_at_the_root_after_the_indentation("--- |\na\n  \u{FEFF}---\nb\n")]
fn bom_in_a_block_scalar_line_is_an_error_at_the_bom(#[case] input: &str) {
    assert_eq!(
        described(&first_error(input)),
        (
            &ErrorKind::InvalidCharacter,
            "invalid character U+FEFF in block scalar",
            last_bom(input)
        ),
        "{input:?}"
    );
}

#[rstest]
#[case::inside_a_word("a: b\n  c\u{FEFF}d\n")]
#[case::at_the_line_end("- a\n  b\u{FEFF}\n")]
#[case::after_a_space("a: b\n  c \u{FEFF}d\n")]
#[case::after_a_colon("a: b\n  c:\u{FEFF}d\n")]
#[case::before_a_comment("a: b\n  c\u{FEFF} # x\n")]
#[case::on_the_third_line("a: b\n  c\n  d\u{FEFF}e\n")]
#[case::at_the_root("a\nb\u{FEFF}c\n")]
fn bom_in_a_plain_scalar_continuation_line_is_an_error_at_the_bom(#[case] input: &str) {
    assert_eq!(
        described(&first_error(input)),
        (
            &ErrorKind::InvalidCharacter,
            "invalid character U+FEFF in plain scalar",
            last_bom(input)
        ),
        "{input:?}"
    );
}

// The first line of a plain scalar and a flow collection had their own BOM
// errors before; they keep them.
#[rstest]
#[case::plain_first_line("a: x\u{FEFF}y\n", "invalid character U+FEFF in plain scalar")]
#[case::flow_continuation_line(
    "[a\n b\u{FEFF}c]\n",
    "invalid character '\\u{feff}' inside flow collection"
)]
fn bom_in_other_plain_text_stays_the_error_it_is(#[case] input: &str, #[case] message: &str) {
    let error = first_error(input);

    assert_eq!(
        (error.message.as_str(), error.pos.byte_offset),
        (message, input.find(BOM).unwrap()),
        "{input:?}"
    );
}

#[rstest]
#[case::double_quoted("k: \"a\u{FEFF}b\"\n")]
#[case::single_quoted("k: 'a\u{FEFF}b'\n")]
#[case::double_quoted_second_line("k: \"a\n  b\u{FEFF}c\"\n")]
fn bom_in_a_quoted_scalar_is_part_of_the_value(#[case] input: &str) {
    let docs = load(input).unwrap();

    let [doc] = docs.as_slice() else {
        unreachable!("one document: {docs:?}")
    };
    let Node::Mapping { entries, .. } = &doc.root else {
        unreachable!("a mapping: {:?}", doc.root)
    };
    assert!(
        matches!(entries.as_slice(), [(_, Node::Scalar { value, .. })] if value.contains(BOM)),
        "{entries:?}"
    );
}

// A BOM at the start of the stream or of a line is the prefix of a document,
// not text: these inputs load as they do without the check.
#[rstest]
#[case::stream_start_before_a_comment_and_a_block_scalar("\u{FEFF}# c\nk: |\n  a\n", 1)]
#[case::stream_start_before_a_directive("\u{FEFF}%YAML 1.2\n---\nk\n", 1)]
#[case::line_start_before_a_comment_and_a_marker("a: 1\n\u{FEFF}# c\n---\nb: 2\n", 2)]
#[case::line_start_after_a_document_end_marker("a\n...\n\u{FEFF}# c\nb\n", 2)]
fn bom_in_a_document_prefix_is_no_text(#[case] input: &str, #[case] documents: usize) {
    assert_eq!(load(input).unwrap().len(), documents, "{input:?}");
    assert!(parse_events(input).all(|event| event.is_ok()), "{input:?}");
}
