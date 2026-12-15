// SPDX-License-Identifier: MIT
//
// The white space at the end of a `%YAML` directive line (YAML 1.2.2 [82]
// `l-directive ::= … s-l-comments`; [77] `s-b-comment` takes [66] `s-white`
// — space and tab — before the line break, with or without a comment).  The
// parameter check ([85] `ns-directive-parameter ::= ns-char+`) tests the
// parameters, not the white space around them.

use rlsp_yaml_parser::{Event, load, parse_events};
use rstest::rstest;

/// The version of each `DocumentStart` event of `input`.
fn versions(input: &str) -> Vec<Option<(u8, u8)>> {
    parse_events(input)
        .map(Result::unwrap)
        .filter_map(|(event, _)| match event {
            Event::DocumentStart { version, .. } => Some(version),
            Event::StreamStart
            | Event::StreamEnd
            | Event::DocumentEnd { .. }
            | Event::Comment { .. }
            | Event::Scalar { .. }
            | Event::Alias { .. }
            | Event::SequenceStart { .. }
            | Event::SequenceEnd
            | Event::MappingStart { .. }
            | Event::MappingEnd => None,
        })
        .collect()
}

/// The first error of `input`: its message and its byte offset.
fn first_error(input: &str) -> (String, usize) {
    let error = parse_events(input).find_map(Result::err).unwrap();
    assert!(load(input).is_err(), "load of {input:?}");
    (error.message, error.pos.byte_offset)
}

#[rstest]
#[case::space("%YAML 1.2 \n---\nk\n")]
#[case::tab("%YAML 1.2\t\n---\nk\n")]
#[case::spaces_and_tabs("%YAML 1.2  \t \n---\nk\n")]
#[case::space_before_crlf("%YAML 1.2 \r\n---\r\nk\r\n")]
#[case::comment("%YAML 1.2 # c\n---\nk\n")]
#[case::comment_after_a_tab("%YAML 1.2 \t# c\n---\nk\n")]
#[case::nothing("%YAML 1.2\n---\nk\n")]
fn yaml_directive_line_may_end_in_white_space(#[case] input: &str) {
    assert_eq!(versions(input), [Some((1, 2))], "{input:?}");
    let documents = load(input).unwrap();
    assert_eq!(documents.len(), 1, "{input:?}");
    assert_eq!(
        documents.first().unwrap().version,
        Some((1, 2)),
        "{input:?}"
    );
}

#[test]
fn white_space_at_the_end_of_a_yaml_directive_line_keeps_its_comment() {
    let comments = parse_events("%YAML 1.2 \t# c\n---\nk\n")
        .map(Result::unwrap)
        .filter(|(event, _)| matches!(event, Event::Comment { text } if *text == " c"))
        .count();

    assert_eq!(comments, 1);
}

#[test]
fn white_space_at_the_end_of_a_yaml_directive_line_may_be_long() {
    let input = format!("%YAML 1.2{}\n---\nk\n", " \t".repeat(500_000));

    assert_eq!(versions(&input), [Some((1, 2))]);
}

// A character after the version that is no white space is content: an
// `ns-char` is a parameter too many, anything else is no parameter character.
// U+00A0 and U+0085 are `ns-char` ([34]), so they are content, not white
// space; U+000C, U+0001 and the BOM are none.
#[rstest]
#[case::letter("%YAML 1.2 x\n---\nk\n", "x")]
#[case::no_break_space("%YAML 1.2 \u{A0}\n---\nk\n", "\u{a0}")]
#[case::next_line("%YAML 1.2 \u{85}\n---\nk\n", "\u{85}")]
fn content_after_the_version_is_reported_as_trailing_content(
    #[case] input: &str,
    #[case] content: &str,
) {
    assert_eq!(
        first_error(input),
        (
            format!("malformed %YAML directive: unexpected trailing content {content:?}"),
            input.find(content).unwrap()
        )
    );
}

#[rstest]
#[case::control_character("%YAML 1.2 \x01\n---\nk\n", "U+0001", 10)]
#[case::control_character_before_white_space("%YAML 1.2 \x01 \n---\nk\n", "U+0001", 10)]
#[case::form_feed_after_white_space("%YAML 1.2 \x0C\n---\nk\n", "U+000C", 10)]
#[case::form_feed_after_the_version("%YAML 1.2\x0C\n---\nk\n", "U+000C", 9)]
#[case::byte_order_mark("%YAML 1.2 \u{FEFF}\n---\nk\n", "U+FEFF", 10)]
#[case::control_character_before_the_version("%YAML \x01 1.2\n---\nk\n", "U+0001", 6)]
fn character_that_is_no_parameter_character_is_reported_with_its_code_point(
    #[case] input: &str,
    #[case] code_point: &str,
    #[case] byte_offset: usize,
) {
    assert_eq!(
        first_error(input),
        (
            format!("directive parameter contains non-printable character {code_point}"),
            byte_offset
        )
    );
}

#[rstest]
#[case::comment_without_white_space_before_it(
    "%YAML 1.2#c\n---\nk\n",
    "malformed %YAML minor version: \"2#c\"",
    9
)]
#[case::no_marker_after_the_directive(
    "%YAML 1.2 \n",
    "directives must be followed by a '---' document-start marker",
    11
)]
#[case::second_yaml_directive(
    "%YAML 1.2 \n%YAML 1.2\n---\nk\n",
    "duplicate %YAML directive in the same document",
    11
)]
fn yaml_directive_error_that_white_space_does_not_change(
    #[case] input: &str,
    #[case] message: &str,
    #[case] byte_offset: usize,
) {
    assert_eq!(first_error(input), (message.to_owned(), byte_offset));
}

#[test]
fn comment_after_white_space_on_a_yaml_directive_line_is_still_checked() {
    let (message, _) = first_error("%YAML 1.2  # c\x01\n---\nk\n");

    assert!(message.contains("comment"), "{message}");
}

// The white space at the end of the other directive lines loads as before.
#[rstest]
#[case::tag_directive("%TAG ! tag:x \n---\n!a k\n")]
#[case::reserved_directive("%FOO a b \n---\nk\n")]
fn other_directive_line_may_end_in_white_space(#[case] input: &str) {
    assert_eq!(versions(input), [None], "{input:?}");
    assert_eq!(load(input).unwrap().len(), 1, "{input:?}");
}
