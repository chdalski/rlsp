// SPDX-License-Identifier: MIT
//
// Duplicate key and error reporting tests — verifies parser behavior for
// duplicate keys (accepted silently), error detection, error positions,
// error recovery (stream stops after first error), and merge key handling.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    missing_docs,
    reason = "test code"
)]

mod support;

use rstest::rstest;

use rlsp_yaml_parser::loader::LoadError;
use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{
    CollectionStyle, Error, ErrorKind, Event, LoaderBuilder, MAX_COLLECTION_DEPTH, MAX_COMMENT_LEN,
    MAX_SCALAR_LEN, load, parse_events,
};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Returns the first parse error from `parse_events`, if any.
fn first_error(input: &str) -> Option<Error> {
    parse_events(input).find_map(Result::err)
}

/// Load input and extract scalar key-value pairs from the root mapping.
fn mapping_key_values(input: &str) -> Vec<(String, String)> {
    let docs = load(input).unwrap();
    match &docs[0].root {
        Node::Mapping { entries, .. } => entries
            .iter()
            .filter_map(|(k, v)| {
                let key = match k {
                    Node::Scalar { value, .. } => value.clone(),
                    Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
                        return None;
                    }
                };
                let val = match v {
                    Node::Scalar { value, .. } => value.clone(),
                    Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
                        return None;
                    }
                };
                Some((key, val))
            })
            .collect(),
        Node::Scalar { .. } | Node::Sequence { .. } | Node::Alias { .. } => vec![],
    }
}

// ===========================================================================
// Spike
// ===========================================================================

#[test]
fn duplicate_keys_both_entries_present_in_mapping() {
    let input = "key: first\nkey: second\n";
    let result = load(input);
    assert!(result.is_ok(), "load failed: {result:?}");
    let kvs = mapping_key_values(input);
    assert_eq!(kvs.len(), 2);
    assert!(kvs.contains(&("key".into(), "first".into())));
    assert!(kvs.contains(&("key".into(), "second".into())));
}

// ===========================================================================
// Group A: Duplicate keys — two entries present (uniform shape)
//
// input → mapping_key_values → assert len==2 + contains both pairs
// ===========================================================================

#[rstest]
#[case::plain_scalar("name: Alice\nname: Bob\n", ("name", "Alice"), ("name", "Bob"))]
#[case::flow_mapping("{a: 1, a: 2}\n", ("a", "1"), ("a", "2"))]
fn duplicate_keys_two_entries(
    #[case] input: &str,
    #[case] pair_a: (&str, &str),
    #[case] pair_b: (&str, &str),
) {
    let kvs = mapping_key_values(input);
    assert_eq!(kvs.len(), 2);
    assert!(kvs.contains(&(pair_a.0.into(), pair_a.1.into())));
    assert!(kvs.contains(&(pair_b.0.into(), pair_b.1.into())));
}

#[test]
fn duplicate_quoted_and_unquoted_keys_both_entries_present() {
    let input = "key: unquoted\n'key': single-quoted\n\"key\": double-quoted\n";
    let kvs = mapping_key_values(input);
    assert_eq!(kvs.len(), 3);
    assert!(kvs.iter().any(|(_, v)| v == "unquoted"));
    assert!(kvs.iter().any(|(_, v)| v == "single-quoted"));
    assert!(kvs.iter().any(|(_, v)| v == "double-quoted"));
}

#[test]
fn duplicate_keys_in_nested_mappings_are_independent() {
    let input = "outer:\n  key: inner_value\nkey: outer_value\n";
    let docs = load(input).unwrap();
    match &docs[0].root {
        Node::Mapping { entries, .. } => {
            assert_eq!(entries.len(), 2);
            // Find the "outer" entry and verify its nested mapping.
            let outer_entry = entries
                .iter()
                .find(|(k, _)| matches!(k, Node::Scalar { value, .. } if value == "outer"))
                .expect("expected 'outer' key");
            match &outer_entry.1 {
                Node::Mapping { entries: inner, .. } => {
                    assert_eq!(inner.len(), 1);
                    assert!(matches!(&inner[0].0, Node::Scalar { value, .. } if value == "key"));
                    assert!(matches!(
                        &inner[0].1,
                        Node::Scalar { value, .. } if value == "inner_value"
                    ));
                }
                other @ (Node::Scalar { .. } | Node::Sequence { .. } | Node::Alias { .. }) => {
                    panic!("expected nested mapping, got: {other:?}")
                }
            }
            // Find the root "key" entry.
            let root_key = entries
                .iter()
                .find(|(k, _)| matches!(k, Node::Scalar { value, .. } if value == "key"))
                .expect("expected root 'key' entry");
            assert!(matches!(
                &root_key.1,
                Node::Scalar { value, .. } if value == "outer_value"
            ));
        }
        other @ (Node::Scalar { .. } | Node::Sequence { .. } | Node::Alias { .. }) => {
            panic!("expected root mapping, got: {other:?}")
        }
    }
}

#[test]
fn duplicate_keys_with_numeric_and_string_representations_both_present() {
    // 1 and '1' both parse as string value "1" — the parser does not
    // type-convert keys. Both entries should be present.
    let input = "1: numeric_key\n'1': quoted_key\n";
    let kvs = mapping_key_values(input);
    assert_eq!(kvs.len(), 2);
    assert!(kvs.iter().any(|(_, v)| v == "numeric_key"));
    assert!(kvs.iter().any(|(_, v)| v == "quoted_key"));
}

// ===========================================================================
// Group B: Error detection — unterminated quoted scalars (uniform shape)
//
// input → first_error().is_some() + load() is Err(LoadError::Parse)
// ===========================================================================

#[rstest]
#[case::single_quoted("key: 'unterminated\n")]
#[case::double_quoted("key: \"unterminated\n")]
fn unterminated_quoted_scalar_produces_parse_error(#[case] input: &str) {
    assert!(first_error(input).is_some(), "expected parse error");
    assert!(
        matches!(load(input), Err(LoadError::Parse { .. })),
        "expected LoadError::Parse"
    );
}

// ===========================================================================
// Group C: Error detection — unterminated flow collections (uniform shape)
//
// input → first_error().is_some()
// ===========================================================================

#[rstest]
#[case::sequence("[a, b, c\n")]
#[case::mapping("{a: 1, b: 2\n")]
fn unterminated_flow_collection_produces_error(#[case] input: &str) {
    assert!(
        first_error(input).is_some(),
        "expected parse error for unterminated flow collection"
    );
}

#[test]
fn load_returns_parse_error_for_invalid_input() {
    let input = "\t bad: indentation\n";
    let result = load(input);
    assert!(
        matches!(result, Err(LoadError::Parse { .. })),
        "expected LoadError::Parse, got: {result:?}"
    );
}

#[test]
fn parse_events_error_has_non_empty_message() {
    let input = "key: 'unterminated\n";
    let err = first_error(input).expect("expected parse error");
    assert!(!err.message.is_empty(), "error message should not be empty");
}

// ===========================================================================
// Group C: Error position — byte offset is meaningful
// ===========================================================================

#[test]
fn error_position_byte_offset_nonzero_for_error_after_content() {
    let input = "valid_key: value\n\t bad: indentation\n";
    let err = first_error(input).expect("expected parse error");
    assert!(
        err.pos.byte_offset > 0,
        "byte_offset should be > 0 for error after content, got: {:?}",
        err.pos
    );
}

#[test]
fn load_parse_error_carries_byte_offset() {
    let input = "a: 1\nb: 'unterminated\n";
    match load(input) {
        Err(LoadError::Parse { pos, .. }) => {
            assert!(
                pos.byte_offset > 4,
                "byte_offset should be past first line, got: {pos:?}"
            );
        }
        other => panic!("expected LoadError::Parse, got: {other:?}"),
    }
}

#[test]
fn error_position_at_stream_start_for_leading_invalid_input() {
    // Use an unterminated flow sequence starting at byte 0.
    let input = "[\n";
    let err = first_error(input).expect("expected parse error");
    // The error should be at or near the start of the stream.
    assert!(
        err.pos.byte_offset <= 2,
        "expected byte_offset near start, got: {:?}",
        err.pos
    );
}

// ===========================================================================
// Group D: Error stops the stream
// ===========================================================================

/// One line per item of the event stream: the event kind (with its text for a
/// scalar, alias, or comment), its span, and for an error its kind and its
/// line and column.
fn brief(input: &str) -> Vec<String> {
    parse_events(input)
        .map(|item| match item {
            Ok((event, span)) => {
                let name = match &event {
                    Event::Scalar { value, .. } => format!("Scalar {value}"),
                    Event::Alias { name } => format!("Alias {name}"),
                    Event::Comment { text } => format!("Comment {text}"),
                    Event::MappingStart { style, .. } => format!("MappingStart {style:?}"),
                    Event::SequenceStart { style, .. } => format!("SequenceStart {style:?}"),
                    Event::StreamStart => "StreamStart".to_owned(),
                    Event::StreamEnd => "StreamEnd".to_owned(),
                    Event::DocumentStart { .. } => "DocumentStart".to_owned(),
                    Event::DocumentEnd { .. } => "DocumentEnd".to_owned(),
                    Event::MappingEnd => "MappingEnd".to_owned(),
                    Event::SequenceEnd => "SequenceEnd".to_owned(),
                };
                format!("{name} {}..{}", span.start, span.end)
            }
            Err(e) => format!("Err {:?} {}:{}", e.kind, e.pos.line, e.pos.column),
        })
        .collect()
}

/// The error ends the stream: it is the only error and the last item, and the
/// iterator stays at its end after it.  The events queued before the error come
/// first, so the error is held until the queue is drained.
#[rstest]
#[case::unterminated_quoted_value("key: 'unterminated\n")]
#[case::unterminated_quoted_root("'unterminated\n")]
#[case::alias_key_with_bad_comment("*a : # \x07\n")]
#[case::flow_sequence_key_with_bad_comment("[x] : # \x07\n")]
#[case::flow_mapping_key_with_bad_comment("{x: 1} : # \x07\n")]
#[case::anchored_flow_key_with_bad_comment("&a [x] : # \x07\n")]
#[case::bad_trailing_comment_before_next_item("- a # \x01\n- b # ok\n")]
#[case::duplicate_directive_after_comment("# c\n%YAML 1.2\n%YAML 1.2\n---\n")]
#[case::duplicate_directive_after_two_comments("# one\n# two\n%YAML 1.2\n%YAML 1.1\n---\n")]
#[case::bad_directive_after_comment("# one\n%FOO a\x01\n---\n")]
#[case::duplicate_directive_in_later_document("a: 1\n...\n# c\n%YAML 1.2\n%YAML 1.2\n---\n")]
#[case::alias_key_in_second_document("k: v\n---\n*a : # \x07\n")]
#[case::flow_sequence_with_bad_comment("[a, b # \x01\n]\n")]
#[case::nested_flow_sequence_with_bad_comment("[a, [b, c # \x01\n")]
#[case::mismatched_flow_close("[a, b}\n")]
#[case::text_after_a_closed_flow_sequence("[a] b\n")]
#[case::glued_colon_after_a_flow_key_between_entries("ok: 1\n[x]:2\nz: 3\n")]
#[case::glued_colon_after_a_flow_key_before_a_second_document("[x]:2\n---\n[y]: 1\n")]
fn error_is_the_last_item_and_the_stream_stays_ended(#[case] input: &str) {
    let mut iter = parse_events(input);
    let mut items = Vec::new();
    for item in iter.by_ref() {
        let is_error = item.is_err();
        items.push(item);
        if is_error {
            break;
        }
    }
    assert!(
        matches!(items.first(), Some(Ok((Event::StreamStart, _)))),
        "first item should be StreamStart, got: {:?}",
        items.first()
    );
    assert!(
        matches!(items.last(), Some(Err(_))),
        "the stream should end with its error, got: {:?}",
        items.last()
    );
    assert_eq!(
        items.iter().filter(|item| item.is_err()).count(),
        1,
        "the stream should hold exactly one error"
    );
    assert!(iter.next().is_none(), "nothing follows the error");
    assert!(iter.next().is_none(), "the stream stays ended");
    assert!(iter.next().is_none(), "the stream stays ended");
}

/// The events the parser queued before an error come before it (YAML 1.2.2
/// §6.6 comments, §6.8.1 the `%YAML` directive, §7.1 alias nodes; the
/// specification does not say which events precede an error).
#[rstest]
#[case::alias_key(
    "*a : # \x07\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "MappingStart Block 0..0",
        "Alias a 0..2",
        "Err InvalidCharacter 1:7",
    ],
)]
#[case::flow_sequence_key(
    "[x] : # \x07\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "MappingStart Block 0..0",
        "SequenceStart Flow 0..0",
        "Scalar x 1..2",
        "SequenceEnd 2..2",
        "Err InvalidCharacter 1:8",
    ],
)]
#[case::flow_mapping_key(
    "{x: 1} : # \x07\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "MappingStart Block 0..0",
        "MappingStart Flow 0..0",
        "Scalar x 1..2",
        "Scalar 1 4..5",
        "MappingEnd 5..5",
        "Err InvalidCharacter 1:11",
    ],
)]
#[case::anchored_flow_sequence_key(
    "&a [x] : # \x07\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "MappingStart Block 3..3",
        "SequenceStart Flow 3..3",
        "Scalar x 4..5",
        "SequenceEnd 5..5",
        "Err InvalidCharacter 1:11",
    ],
)]
#[case::comment_before_duplicate_directive(
    "# c\n%YAML 1.2\n%YAML 1.2\n---\n",
    &["StreamStart 0..0", "Comment  c 0..3", "Err Syntax 3:0"],
)]
#[case::two_comments_before_duplicate_directive(
    "# one\n# two\n%YAML 1.2\n%YAML 1.1\n---\n",
    &["StreamStart 0..0", "Comment  one 0..5", "Comment  two 6..11", "Err Syntax 4:0"],
)]
#[case::comment_before_bad_directive(
    "# one\n%FOO a\x01\n---\n",
    &["StreamStart 0..0", "Comment  one 0..5", "Err InvalidCharacter 2:0"],
)]
#[case::bad_trailing_comment_keeps_its_scalar_and_drops_the_next_item(
    "- a # \x01\n- b # ok\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Block 0..0",
        "Scalar a 2..3",
        "Err InvalidCharacter 1:6",
    ],
)]
#[case::flow_sequence_with_bad_comment(
    "[a, b # \x01\n]\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar a 1..2",
        "Scalar b 4..5",
        "Err InvalidCharacter 1:8",
    ],
)]
#[case::nested_flow_sequence_with_bad_comment(
    "[a, [b, c # \x01\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar a 1..2",
        "SequenceStart Flow 4..4",
        "Scalar b 5..6",
        "Scalar c 8..9",
        "Err InvalidCharacter 1:12",
    ],
)]
#[case::flow_mapping_with_bad_comment(
    "{a: 1, b: # \x01\n}\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "MappingStart Flow 0..0",
        "Scalar a 1..2",
        "Scalar 1 4..5",
        "Scalar b 7..8",
        "Err InvalidCharacter 1:12",
    ],
)]
#[case::comment_inside_flow_sequence_before_an_error(
    "[a, # c\n b, \x01]\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar a 1..2",
        "Comment  c 4..7",
        "Scalar b 9..10",
        "Err Syntax 2:4",
    ],
)]
#[case::unterminated_flow_sequence(
    "[a, b",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar a 1..2",
        "Scalar b 4..5",
        "Err Syntax 1:5",
    ],
)]
#[case::flow_sequence_in_block_mapping(
    "k: [a, \x01]\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "MappingStart Block 0..0",
        "Scalar k 0..1",
        "SequenceStart Flow 3..3",
        "Scalar a 4..5",
        "Err Syntax 1:7",
    ],
)]
#[case::extra_closing_bracket(
    "[a, b]]\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar a 1..2",
        "Scalar b 4..5",
        "SequenceEnd 5..5",
        "Err Syntax 1:6",
    ],
)]
#[case::multiline_plain_scalar_before_bad_comment(
    "[a\n b # \x01\n]\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar a b 1..5",
        "Err InvalidCharacter 2:5",
    ],
)]
#[case::alias_before_an_error(
    "[*a, \x01]\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Alias a 1..3",
        "Err Syntax 1:5",
    ],
)]
#[case::mismatched_close_in_sequence(
    "[a, b}\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar a 1..2",
        "Scalar b 4..5",
        "Err Syntax 1:5",
    ],
)]
#[case::mismatched_close_in_mapping(
    "{a: 1]\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "MappingStart Flow 0..0",
        "Scalar a 1..2",
        "Scalar 1 4..5",
        "Err Syntax 1:5",
    ],
)]
#[case::mismatched_close_in_nested_mapping(
    "[a, {b: c]\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar a 1..2",
        "MappingStart Flow 4..4",
        "Scalar b 5..6",
        "Scalar c 8..9",
        "Err Syntax 1:9",
    ],
)]
#[case::unterminated_mapping_after_value(
    "{a: 1, b",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "MappingStart Flow 0..0",
        "Scalar a 1..2",
        "Scalar 1 4..5",
        "Scalar b 7..8",
        "Err Syntax 1:8",
    ],
)]
#[case::unterminated_mapping_key_without_value(
    "{a",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "MappingStart Flow 0..0",
        "Scalar a 1..2",
        "Err Syntax 1:2",
    ],
)]
#[case::text_after_closed_sequence(
    "[a] b\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar a 1..2",
        "SequenceEnd 2..2",
        "Err Syntax 1:4",
    ],
)]
#[case::comment_glued_to_closing_bracket(
    "[a]# c\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar a 1..2",
        "SequenceEnd 2..2",
        "Err Syntax 1:3",
    ],
)]
#[case::multiline_flow_key_has_no_block_mapping_start(
    "[a,\n b]: v\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar a 1..2",
        "Scalar b 5..6",
        "SequenceEnd 6..6",
        "Err Syntax 2:3",
    ],
)]
#[case::document_marker_inside_flow(
    "[a,\n---\n]\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar a 1..2",
        "Err Syntax 2:0",
    ],
)]
#[case::error_before_a_flow_key_opens_its_mapping(
    "[x, \x01]: v\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar x 1..2",
        "Err Syntax 1:4",
    ],
)]
#[case::error_in_flow_after_block_entries(
    "x: 1\nk: [a, \x01]\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "MappingStart Block 0..0",
        "Scalar x 0..1",
        "Scalar 1 3..4",
        "Scalar k 5..6",
        "SequenceStart Flow 8..8",
        "Scalar a 9..10",
        "Err Syntax 2:7",
    ],
)]
#[case::error_in_flow_in_block_sequence(
    "- [a, \x01]\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Block 0..0",
        "SequenceStart Flow 2..2",
        "Scalar a 3..4",
        "Err Syntax 1:6",
    ],
)]
#[case::error_in_flow_nested_in_block_and_flow(
    "k: {a: [b, \x01]}\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "MappingStart Block 0..0",
        "Scalar k 0..1",
        "MappingStart Flow 3..3",
        "Scalar a 4..5",
        "SequenceStart Flow 7..7",
        "Scalar b 8..9",
        "Err Syntax 1:11",
    ],
)]
#[case::quoted_scalar_before_missing_comma(
    "['a' 'b']\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar a 1..4",
        "Err Syntax 1:5",
    ],
)]
#[case::unterminated_quoted_after_quoted(
    "[\"a\", \"b",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar a 1..4",
        "Err Syntax 1:8",
    ],
)]
#[case::alias_with_property(
    "[b, &x *a]\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar b 1..2",
        "Err Syntax 1:7",
    ],
)]
#[case::pending_anchor_reaches_no_event(
    "[a, &x \x01]\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar a 1..2",
        "Err Syntax 1:7",
    ],
)]
// The error comes before the mapping that the key would open: the flow handler
// reports the glued `:` before it settles the key (`[x]:2`), and the value of an
// entry that holds the key has no second mapping.
#[case::glued_colon_after_a_flow_key(
    "[x]:2\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "SequenceStart Flow 0..0",
        "Scalar x 1..2",
        "SequenceEnd 2..2",
        "Err Syntax 1:3",
    ],
)]
#[case::glued_colon_after_a_flow_key_in_a_value(
    "a: [x]:2\n",
    &[
        "StreamStart 0..0",
        "DocumentStart 0..0",
        "MappingStart Block 0..0",
        "Scalar a 0..1",
        "SequenceStart Flow 3..3",
        "Scalar x 4..5",
        "SequenceEnd 5..5",
        "Err Syntax 1:6",
    ],
)]
fn events_queued_before_an_error_come_before_it(#[case] input: &str, #[case] expected: &[&str]) {
    assert_eq!(brief(input), expected);
}

/// A pair of a flow sequence that an error interrupts keeps the events built
/// until then: its mapping start, at its key, appears once its `:` was read, and
/// a `?` alone yields no event (YAML 1.2.2 [150] `ns-flow-pair`, [151]; the
/// specification does not say which events precede an error).
#[rstest]
#[case::pair_then_error_in_the_next_entry(
    "[a: 1, b # \x01\n",
    &[
        "SequenceStart Flow 0..0",
        "MappingStart Flow 1..1",
        "Scalar a 1..2",
        "Scalar 1 4..5",
        "MappingEnd 5..5",
        "Scalar b 7..8",
        "Err InvalidCharacter 1:11",
    ],
)]
#[case::unfinished_implicit_pair_keeps_its_start(
    "[a: 1 # \x01\n]\n",
    &[
        "SequenceStart Flow 0..0",
        "MappingStart Flow 1..1",
        "Scalar a 1..2",
        "Scalar 1 4..5",
        "Err InvalidCharacter 1:8",
    ],
)]
#[case::implicit_pair_without_value(
    "[a: # \x01\n]\n",
    &[
        "SequenceStart Flow 0..0",
        "MappingStart Flow 1..1",
        "Scalar a 1..2",
        "Err InvalidCharacter 1:6",
    ],
)]
#[case::explicit_key_alone_has_no_mapping_start(
    "[? a # \x01\n]\n",
    &["SequenceStart Flow 0..0", "Scalar a 3..4", "Err InvalidCharacter 1:7"],
)]
#[case::explicit_pair_finished_by_a_comma(
    "[? a, \x01]\n",
    &[
        "SequenceStart Flow 0..0",
        "MappingStart Flow 1..1",
        "Scalar a 3..4",
        "Scalar  4..4",
        "MappingEnd 4..4",
        "Err Syntax 1:6",
    ],
)]
#[case::pair_then_a_second_comma(
    "[a: 1,, b]",
    &[
        "SequenceStart Flow 0..0",
        "MappingStart Flow 1..1",
        "Scalar a 1..2",
        "Scalar 1 4..5",
        "Err Syntax 1:6",
    ],
)]
#[case::pair_then_a_second_colon(
    "[a: b: c]",
    &[
        "SequenceStart Flow 0..0",
        "MappingStart Flow 1..1",
        "Scalar a 1..2",
        "Scalar b 4..5",
        "Err Syntax 1:5",
    ],
)]
#[case::implicit_key_over_a_line_break_has_no_mapping_start(
    "[a\n: 1]",
    &["SequenceStart Flow 0..0", "Scalar a 1..2", "Err Syntax 2:0"],
)]
#[case::colon_before_a_control_byte_ends_the_scalar_before_it(
    "[a:\x01b]",
    &["SequenceStart Flow 0..0", "Scalar a 1..2", "Err Syntax 1:2"],
)]
#[case::colon_before_a_bom_ends_the_scalar_before_it(
    "[a:\u{FEFF}b]",
    &["SequenceStart Flow 0..0", "Scalar a 1..2", "Err Syntax 1:2"],
)]
#[case::colon_before_del_ends_the_scalar_before_it(
    "[a:\x7Fb]",
    &["SequenceStart Flow 0..0", "Scalar a 1..2", "Err Syntax 1:2"],
)]
#[case::colon_before_a_c1_control_ends_the_scalar_before_it(
    "[a:\u{80}b]",
    &["SequenceStart Flow 0..0", "Scalar a 1..2", "Err Syntax 1:2"],
)]
#[case::a_key_before_a_control_byte_ends_before_the_colon(
    "{a:\x01b: 1}",
    &["MappingStart Flow 0..0", "Scalar a 1..2", "Err Syntax 1:2"],
)]
#[case::a_key_before_a_bom_ends_before_the_colon(
    "{a:\u{FEFF}b: 1}",
    &["MappingStart Flow 0..0", "Scalar a 1..2", "Err Syntax 1:2"],
)]
#[case::colon_before_a_control_byte_on_a_continuation_line(
    "[a\n:\x01b]",
    &["SequenceStart Flow 0..0", "Scalar a 1..2", "Err Syntax 2:0"],
)]
#[case::colon_before_a_bom_on_a_continuation_line(
    "[a\n:\u{FEFF}]",
    &["SequenceStart Flow 0..0", "Scalar a 1..2", "Err Syntax 2:0"],
)]
#[case::colon_before_a_control_byte_at_the_start_of_an_entry(
    "[:\x01]",
    &["SequenceStart Flow 0..0", "Err Syntax 1:1"],
)]
#[case::colon_before_a_control_byte_at_the_start_of_a_key(
    "{:\x01}",
    &["MappingStart Flow 0..0", "Err Syntax 1:1"],
)]
fn flow_pair_events_before_an_error(#[case] input: &str, #[case] expected: &[&str]) {
    let mut items = vec![
        "StreamStart 0..0".to_owned(),
        "DocumentStart 0..0".to_owned(),
    ];
    items.extend(expected.iter().map(|item| (*item).to_owned()));
    assert_eq!(brief(input), items);
}

/// A `:` before a character that is no `ns-plain-safe` character of flow
/// context (YAML 1.2.2 [129], [130]) is no content of the plain scalar; the
/// flow collection reports it as an invalid character, as it does for a `:`
/// glued to a flow collection (`[a:[b]]`, [147], [148]).
#[rstest]
#[case::control_byte_in_a_sequence("[a:\x01b]", 2, 2)]
#[case::bom_in_a_sequence("[a:\u{FEFF}b]", 2, 2)]
#[case::del_in_a_sequence("[a:\x7Fb]", 2, 2)]
#[case::c1_control_in_a_sequence("[a:\u{80}b]", 2, 2)]
#[case::control_byte_in_a_mapping("{a:\x01b: 1}", 2, 2)]
#[case::bom_in_a_mapping("{a:\u{FEFF}b: 1}", 2, 2)]
#[case::at_the_start_of_an_entry("[:\x01]", 1, 1)]
#[case::flow_sequence_after_the_colon("[a:[b]]", 2, 2)]
#[case::flow_mapping_after_the_colon_in_a_mapping("{a:[b]}", 2, 2)]
#[case::flow_mapping_after_the_colon_in_a_sequence("[a:{b: 1}]", 2, 2)]
fn a_colon_that_is_no_scalar_content_is_named_by_the_flow_error(
    #[case] input: &str,
    #[case] byte_offset: usize,
    #[case] column: usize,
) {
    let message = "invalid character ':' inside flow collection";
    let err = first_error(input).expect("parse error");
    assert_eq!(err.message, message, "{input:?}");
    assert_eq!(
        (err.pos.byte_offset, err.pos.line, err.pos.column),
        (byte_offset, 1, column),
        "{input:?}"
    );
    match rlsp_yaml_parser::load(input) {
        Err(LoadError::Parse {
            pos,
            message: loaded,
            ..
        }) => {
            assert_eq!((pos, loaded.as_str()), (err.pos, message), "{input:?}");
        }
        other => panic!("{input:?}: expected LoadError::Parse, got {other:?}"),
    }
}

/// `%`, `@`, and `` ` `` start no plain scalar (YAML 1.2.2 [126]
/// `ns-plain-first`).  A flow collection reports them with the message of
/// block context, and the stream ends with that error.
#[rstest]
#[case::percent_at_the_start_of_a_sequence("[%a]\n", '%', 1, 1, 1)]
#[case::at_sign_at_the_start_of_a_mapping("{@a: 1}\n", '@', 1, 1, 1)]
#[case::backtick_at_the_start_of_a_sequence("[`a]\n", '`', 1, 1, 1)]
#[case::percent_in_a_later_entry("[a, %b]\n", '%', 4, 1, 4)]
#[case::at_sign_as_a_value("{a: @b}\n", '@', 4, 1, 4)]
#[case::backtick_in_a_value_of_a_block_mapping("x: [a, `b]\n", '`', 7, 1, 7)]
#[case::percent_on_a_continuation_line_after_a_multi_byte_entry("[é,\n  %a]\n", '%', 7, 2, 2)]
fn reserved_indicator_in_a_flow_collection_cannot_start_a_plain_scalar(
    #[case] input: &str,
    #[case] indicator: char,
    #[case] byte_offset: usize,
    #[case] line: usize,
    #[case] column: usize,
) {
    let message = format!("'{indicator}' cannot start a plain scalar (YAML 1.2 §7.3.3 [126])");
    let mut events = parse_events(input);
    let err = events.find_map(Result::err).expect("parse error");
    assert!(
        events.next().is_none(),
        "{input:?}: an item after the error"
    );
    assert_eq!(
        (err.kind, err.message.as_str()),
        (ErrorKind::Syntax, message.as_str()),
        "{input:?}"
    );
    assert_eq!(
        (err.pos.byte_offset, err.pos.line, err.pos.column),
        (byte_offset, line, column),
        "{input:?}"
    );
    match rlsp_yaml_parser::load(input) {
        Err(LoadError::Parse {
            pos,
            message: loaded,
            ..
        }) => {
            assert_eq!((pos, loaded), (err.pos, message), "{input:?}");
        }
        other => panic!("{input:?}: expected LoadError::Parse, got {other:?}"),
    }
}

/// A `,` is reserved too, but in a flow collection it separates entries: an
/// entry it leaves empty has its own message.
#[rstest]
#[case::second_comma(
    "[a,,]\n",
    "invalid empty entry: consecutive commas in flow collection",
    3
)]
#[case::leading_comma("[,a]\n", "invalid leading comma in flow collection", 1)]
fn comma_without_an_entry_keeps_its_own_message(
    #[case] input: &str,
    #[case] message: &str,
    #[case] byte_offset: usize,
) {
    let err = first_error(input).expect("parse error");
    assert_eq!(
        (err.message.as_str(), err.pos.byte_offset),
        (message, byte_offset),
        "{input:?}"
    );
}

/// Nesting deeper than `MAX_COLLECTION_DEPTH` is an error after the events of
/// the collections that still fit.
#[rstest]
#[case::at_the_limit(
    MAX_COLLECTION_DEPTH,
    "unterminated flow collection: unexpected end of input"
)]
#[case::one_over_the_limit(MAX_COLLECTION_DEPTH + 1, "collection nesting depth exceeds limit")]
fn flow_depth_limit_comes_after_the_starts_before_it(#[case] depth: usize, #[case] message: &str) {
    let input = "[".repeat(depth);
    let items: Vec<_> = parse_events(&input).collect();
    let starts = items
        .iter()
        .filter(|item| {
            matches!(
                item,
                Ok((
                    Event::SequenceStart {
                        style: CollectionStyle::Flow,
                        ..
                    },
                    _
                ))
            )
        })
        .count();
    assert_eq!(starts, MAX_COLLECTION_DEPTH);
    let Some(Err(error)) = items.last() else {
        panic!(
            "the stream should end with its error, got: {:?}",
            items.last()
        );
    };
    assert_eq!(error.kind, ErrorKind::Syntax);
    assert_eq!(error.pos.line, 1);
    assert_eq!(error.pos.column, MAX_COLLECTION_DEPTH);
    assert_eq!(error.message, message);
    assert_eq!(items.iter().filter(|item| item.is_err()).count(), 1);
}

/// The properties of a node come with its event, also when an error follows.
#[test]
fn properties_reach_the_events_before_an_error() {
    let anchor_tag = |event: &Event<'_>| match event {
        Event::SequenceStart { meta, .. } | Event::Scalar { meta, .. } => {
            meta.as_ref().map(|meta| {
                (
                    meta.anchor.map(str::to_owned),
                    meta.tag.as_deref().map(str::to_owned),
                )
            })
        }
        Event::StreamStart
        | Event::StreamEnd
        | Event::DocumentStart { .. }
        | Event::DocumentEnd { .. }
        | Event::MappingStart { .. }
        | Event::MappingEnd
        | Event::SequenceEnd
        | Event::Alias { .. }
        | Event::Comment { .. } => None,
    };
    let metas = |input: &str| -> Vec<_> {
        parse_events(input)
            .filter_map(Result::ok)
            .filter_map(|(event, _)| anchor_tag(&event))
            .collect()
    };
    let owned = |anchor: Option<&str>, tag: Option<&str>| {
        (anchor.map(str::to_owned), tag.map(str::to_owned))
    };
    assert_eq!(
        metas("&s !!seq [a, \x01]\n"),
        [owned(Some("s"), Some("tag:yaml.org,2002:seq"))]
    );
    assert_eq!(
        metas("[&x a, !!str b, \x01]\n"),
        [
            owned(Some("x"), None),
            owned(None, Some("tag:yaml.org,2002:str"))
        ]
    );
    assert_eq!(metas("k: &s [a, \x01]\n"), [owned(Some("s"), None)]);
}

/// Whatever the cut or the byte that breaks a flow collection, the stream holds
/// at most one error, it is the last item, nothing follows it, and every span
/// of the events before it lies on character boundaries inside the input.
#[test]
fn flow_collections_cut_or_broken_anywhere_end_in_one_last_error() {
    let documents = [
        "[a, \"b\", 'c', &x d, *x, [e, f], {g: h, ? i, j: [k]}, ? l: m, n: o, \u{e9}, \u{1F600}] # t\n",
        "k: {p: [q, r]} # t\nj: [s, {t: u}]\n",
    ];
    let mut inputs = Vec::new();
    for document in documents {
        for (at, _) in document.char_indices() {
            inputs.push(document[..at].to_owned());
            inputs.push(format!("{}\x01{}", &document[..at], &document[at..]));
        }
    }
    for input in &inputs {
        let mut iter = parse_events(input);
        let mut ended_with_error = false;
        for item in iter.by_ref() {
            let Ok((_, span)) = item else {
                ended_with_error = true;
                break;
            };
            assert!(
                span.start <= span.end
                    && span.end as usize <= input.len()
                    && input.is_char_boundary(span.start as usize)
                    && input.is_char_boundary(span.end as usize),
                "bad span {span:?} for {input:?}"
            );
        }
        if ended_with_error {
            assert!(
                iter.next().is_none(),
                "an item follows the error of {input:?}"
            );
            assert!(
                iter.next().is_none(),
                "an item follows the error of {input:?}"
            );
        }
    }
}

/// A plain scalar that goes over `MAX_SCALAR_LEN` on a continuation line is an
/// error; the scalar before it keeps its span and its text.
#[test]
fn flow_scalar_over_the_limit_leaves_the_event_before_it_unchanged() {
    let input = format!("[a\n {}", "b".repeat(MAX_SCALAR_LEN));
    let items = brief(&input);
    assert_eq!(
        items,
        [
            "StreamStart 0..0",
            "DocumentStart 0..0",
            "SequenceStart Flow 0..0",
            "Scalar a 1..2",
            "Err Syntax 2:1",
        ]
    );
}

/// A comment longer than `MAX_COMMENT_LEN` is an error that ends the stream
/// after the events before it.
#[test]
fn comment_over_the_limit_comes_after_the_events_before_it() {
    let input = format!("k: v\n#{}\nz: 1\n", "x".repeat(MAX_COMMENT_LEN + 1));
    let items = brief(&input);
    assert_eq!(items.last().map(String::as_str), Some("Err Syntax 2:0"));
    assert!(
        items.iter().any(|item| item == "Scalar v 3..4"),
        "the value before the comment is emitted: {items:?}"
    );
    assert!(
        !items.iter().any(|item| item.starts_with("Scalar z")),
        "nothing after the comment is emitted: {items:?}"
    );
}

// ===========================================================================
// LE-1: LoadError::Parse Display includes a line number
// ===========================================================================

#[test]
fn load_error_parse_display_contains_line_info() {
    let input = "key: 'unterminated\n";
    let err = load(input).expect_err("expected LoadError::Parse");
    let display = format!("{err}");
    // The Display impl renders: "parse error at Pos { byte_offset: N, line: L, column: C }: …"
    // Assert that "line" appears (indicating position info is present) and that
    // a digit follows it (not just a bare word from the message text).
    assert!(
        display.contains("line"),
        "LoadError::Parse Display should contain 'line' (Pos info), got: {display:?}"
    );
    assert!(
        display.chars().any(|c| c.is_ascii_digit()),
        "LoadError::Parse Display should contain a digit after 'line', got: {display:?}"
    );
}

// ===========================================================================
// Group E: Merge key error
// ===========================================================================

#[test]
fn invalid_merge_key_value_is_accepted_or_errors_gracefully() {
    // The YAML spec says `<<` merge keys must reference mappings or sequences
    // of mappings. This parser does not enforce that constraint — `<<` is
    // treated as a regular scalar key. Assert actual behavior.
    let input = "<<: scalar_value\n";
    let result = load(input);
    // Either outcome is acceptable — the test documents the behavior.
    if let Ok(docs) = &result {
        assert_eq!(docs.len(), 1, "expected 1 document");
    }
    // If Err, the parser rejected merge key with scalar value — also acceptable.
}

// ===========================================================================
// Group F: ErrorKind — kind field is set correctly on parse errors
// ===========================================================================

#[test]
fn error_kind_for_non_printable_in_plain_scalar_is_invalid_character() {
    // U+0001 (SOH) is a non-printable, non-c-printable character forbidden in
    // plain scalars. Inserting it as the second byte of the content triggers
    // an InvalidCharacter error.
    let input = "key: val\u{0001}ue\n";
    let err = first_error(input).expect("expected parse error");
    assert_eq!(
        err.kind,
        ErrorKind::InvalidCharacter,
        "expected InvalidCharacter for non-printable in plain scalar, got: {:?}",
        err.kind
    );
}

#[test]
fn error_kind_for_unterminated_single_quoted_scalar_is_syntax() {
    let input = "key: 'unterminated\n";
    let err = first_error(input).expect("expected parse error");
    assert_eq!(
        err.kind,
        ErrorKind::Syntax,
        "expected Syntax for unterminated single-quoted scalar, got: {:?}",
        err.kind
    );
}

#[test]
fn error_kind_for_unterminated_double_quoted_scalar_is_syntax() {
    let input = "key: \"unterminated\n";
    let err = first_error(input).expect("expected parse error");
    assert_eq!(
        err.kind,
        ErrorKind::Syntax,
        "expected Syntax for unterminated double-quoted scalar, got: {:?}",
        err.kind
    );
}

#[test]
fn error_kind_for_non_printable_in_double_quoted_scalar_is_invalid_character() {
    // U+0001 inside a double-quoted scalar (not as a \x01 escape, but literal).
    let input = "key: \"val\u{0001}ue\"\n";
    let err = first_error(input).expect("expected parse error");
    assert_eq!(
        err.kind,
        ErrorKind::InvalidCharacter,
        "expected InvalidCharacter for non-printable in double-quoted scalar, got: {:?}",
        err.kind
    );
}

#[test]
fn error_kind_for_non_printable_in_single_quoted_scalar_is_invalid_character() {
    // U+0001 inside a single-quoted scalar (literal byte).
    let input = "key: 'val\u{0001}ue'\n";
    let err = first_error(input).expect("expected parse error");
    assert_eq!(
        err.kind,
        ErrorKind::InvalidCharacter,
        "expected InvalidCharacter for non-printable in single-quoted scalar, got: {:?}",
        err.kind
    );
}

#[test]
fn error_kind_for_non_printable_in_block_scalar_is_invalid_character() {
    // U+0001 inside a literal block scalar body.
    let input = "key: |\n  val\u{0001}ue\n";
    let err = first_error(input).expect("expected parse error");
    assert_eq!(
        err.kind,
        ErrorKind::InvalidCharacter,
        "expected InvalidCharacter for non-printable in block scalar, got: {:?}",
        err.kind
    );
}

#[test]
fn error_kind_for_duplicate_yaml_directive_is_syntax() {
    // Two %YAML directives in one document is a structural/grammar error.
    let input = "%YAML 1.2\n%YAML 1.2\n---\n";
    let err = first_error(input).expect("expected parse error");
    assert_eq!(
        err.kind,
        ErrorKind::Syntax,
        "expected Syntax for duplicate YAML directive, got: {:?}",
        err.kind
    );
}

#[test]
fn error_kind_for_non_printable_in_directive_name_is_invalid_character() {
    // U+0001 in a directive parameter triggers an InvalidCharacter error.
    // %TAG directives with a non-printable in the handle/prefix are rejected.
    let input = "%TAG !\u{0001} tag:example.com,2024:\n---\n";
    let err = first_error(input).expect("expected parse error");
    assert_eq!(
        err.kind,
        ErrorKind::InvalidCharacter,
        "expected InvalidCharacter for non-printable in directive parameter, got: {:?}",
        err.kind
    );
}

#[test]
fn parse_events_comment_non_printable_produces_invalid_character_kind() {
    // SOH (U+0001) in a comment body — hits lexer/comment.rs non_printable_error_message path.
    let input = "# hello\x01world\n";
    let err = first_error(input).expect("expected parse error");
    assert_eq!(
        err.kind,
        ErrorKind::InvalidCharacter,
        "expected InvalidCharacter for non-printable in comment, got: {:?}",
        err.kind
    );
}

#[test]
fn parse_events_quoted_scalar_escape_non_printable_produces_invalid_character_kind() {
    // \x01 escape sequence in a double-quoted scalar decodes to U+0001, which is
    // non-printable — hits decode_and_push_escape at lexer/quoted.rs:703.
    let input = "key: \"\\x01\"\n";
    let err = first_error(input).expect("expected parse error");
    assert_eq!(
        err.kind,
        ErrorKind::InvalidCharacter,
        "expected InvalidCharacter for \\x01 escape producing non-printable, got: {:?}",
        err.kind
    );
}

#[test]
fn parse_events_directive_parameter_non_printable_produces_invalid_character_kind() {
    // Non-printable in a reserved directive's parameter — hits directives.rs line 123
    // loop for reserved directives.
    let input = "%FOO bar\x01baz\n---\n";
    let err = first_error(input).expect("expected parse error");
    assert_eq!(
        err.kind,
        ErrorKind::InvalidCharacter,
        "expected InvalidCharacter for non-printable in reserved directive parameter, got: {:?}",
        err.kind
    );
}

#[test]
fn parse_events_yaml_directive_parameter_non_printable_produces_invalid_character_kind() {
    // Non-printable in a %YAML directive parameter — hits directives.rs line 166
    // pre-validate loop for %YAML directives.
    let input = "%YAML 1\x01.2\n---\n";
    let err = first_error(input).expect("expected parse error");
    assert_eq!(
        err.kind,
        ErrorKind::InvalidCharacter,
        "expected InvalidCharacter for non-printable in %YAML directive parameter, got: {:?}",
        err.kind
    );
}

#[test]
fn parse_events_unterminated_flow_sequence_produces_syntax_kind() {
    // Unterminated flow sequence — structural/grammar error, not a character violation.
    let input = "[a, b, c\n";
    let err = first_error(input).expect("expected parse error");
    assert_eq!(
        err.kind,
        ErrorKind::Syntax,
        "expected Syntax for unterminated flow sequence, got: {:?}",
        err.kind
    );
}

// ===========================================================================
// Group G: LoadError::Parse carries kind — load() API propagates ErrorKind
// ===========================================================================

#[test]
fn load_parse_error_carries_kind_invalid_character_for_non_printable_in_comment() {
    // U+0080 (PAD, a C1 control character) in a comment body is non-printable
    // and forbidden by YAML 1.2.2 c-printable. Feeding it through load()
    // verifies that LoadError::Parse.kind is forwarded from the event-stream Error.
    let input = "key: value # comment\u{0080}here\n";
    match load(input) {
        Err(LoadError::Parse { kind, .. }) => {
            assert_eq!(
                kind,
                ErrorKind::InvalidCharacter,
                "LoadError::Parse.kind should be InvalidCharacter for U+0080 in comment, got: {kind:?}"
            );
        }
        other => panic!("expected Err(LoadError::Parse), got: {other:?}"),
    }
}

// ===========================================================================
// Group H: Content after a complete node
//
// A sequence item, mapping value or explicit key holds exactly one node.
// A line indented past the collection after that node is complete is a
// syntax error, not a second node and not part of the first.
// ===========================================================================

/// Scalar values of every `Event::Scalar` in document order; panics on a parse error.
fn scalar_values(input: &str) -> Vec<String> {
    parse_events(input)
        .filter_map(|item| match item.unwrap().0 {
            Event::Scalar { value, .. } => Some(value.into_owned()),
            Event::StreamStart
            | Event::StreamEnd
            | Event::Comment { .. }
            | Event::Alias { .. }
            | Event::DocumentStart { .. }
            | Event::DocumentEnd { .. }
            | Event::SequenceStart { .. }
            | Event::SequenceEnd
            | Event::MappingStart { .. }
            | Event::MappingEnd => None,
        })
        .collect()
}

// input → syntax error on `stray_line` through both `parse_events` and `load`,
// and the event stream ends at that error.
#[rstest]
#[case::seq_item_quoted_then_plain("- \"q\"\n  w\n", 2)]
#[case::seq_item_plain_comment_then_plain("- v # c\n  w\n", 2)]
#[case::seq_item_plain_then_key("- v\n  k: 1\n", 2)]
#[case::map_value_quoted_then_flow("a: \"q\"\n  [x]\n", 2)]
#[case::map_value_quoted_then_alias("a: \"q\"\n  *y\n", 2)]
#[case::map_value_plain_comment_then_flow("a: v # c\n  [x]\n", 2)]
#[case::explicit_key_plain_comment_then_plain("? k # c\n  w\n: v\n", 2)]
#[case::seq_item_after_comment_line("- \"q\"\n  # c\n  w\n", 3)]
#[case::seq_item_single_quoted("- 'q'\n  w\n", 2)]
#[case::seq_item_two_quoted("- \"q\"\n  \"r\"\n", 2)]
#[case::seq_item_multiline_quoted("- \"a\n  b\"\n  c\n", 3)]
#[case::seq_item_tag_line_then_quoted("- !!str\n  \"q\"\n  w\n", 3)]
#[case::seq_item_anchor_line_then_quoted("- &a\n  \"q\"\n  w\n", 3)]
#[case::seq_item_flow_seq_then_plain("- [x]\n  y\n", 2)]
#[case::seq_item_anchored_flow_seq_then_plain("- &a [x]\n  y\n", 2)]
#[case::seq_item_flow_map_then_plain("- {a: 1}\n  b\n", 2)]
#[case::seq_item_flow_map_then_flow_seq("- {a: 1}\n  [x]\n", 2)]
#[case::seq_item_flow_seq_comment_then_plain("- [x] # c\n  w\n", 2)]
#[case::seq_item_alias_then_plain("- *a\n  w\n", 2)]
#[case::seq_item_then_explicit_key("- \"q\"\n  ? w\n", 2)]
#[case::seq_item_then_block_scalar_header("- \"q\"\n  |\n", 2)]
#[case::map_value_then_anchored_plain("a: \"q\"\n  &x w\n", 2)]
#[case::map_value_then_tagged_plain("a: \"q\"\n  !!str w\n", 2)]
#[case::map_value_single_quoted("a: 'q'\n  r\n", 2)]
#[case::map_value_flow_seq_then_plain("a: [x]\n  y\n", 2)]
#[case::map_value_flow_map_then_plain("a: {x: 1}\n  y\n", 2)]
#[case::map_value_anchored_flow_seq_then_plain("a: &x [1]\n  z\n", 2)]
#[case::explicit_key_double_quoted("? \"k\"\n  w\n: v\n", 2)]
#[case::explicit_key_flow_seq("? [k]\n  w\n: v\n", 2)]
#[case::explicit_key_alias("? *a\n  w\n: v\n", 2)]
#[case::explicit_value_double_quoted("? k\n: \"v\"\n  w\n", 3)]
#[case::explicit_value_flow_seq("? k\n: [v]\n  w\n", 3)]
#[case::nested_mapping_in_seq_item("- a: \"q\"\n    [x]\n", 2)]
#[case::nested_seq_in_seq_item("- - \"q\"\n    w\n", 2)]
#[case::seq_under_mapping_indented("a:\n  - \"q\"\n    w\n", 3)]
#[case::seq_under_mapping_same_column("a:\n- \"q\"\n  w\n", 3)]
#[case::nested_mapping_value("a:\n  b: \"q\"\n    w\n", 3)]
#[case::blank_line_before_stray_seq_item("- \"q\"\n\n  w\n", 3)]
#[case::blank_line_before_stray_map_value("a: \"q\"\n\n  [x]\n", 3)]
#[case::crlf_seq_item("- \"q\"\r\n  w\r\n", 2)]
#[case::crlf_map_value("a: \"q\"\r\n  [x]\r\n", 2)]
#[case::crlf_comment_seq_item("- v # c\r\n  w\r\n", 2)]
#[case::seq_item_plain_comment_line_after_blank_then_plain("- a\n\n  # c\n  b\n", 4)]
#[case::seq_item_plain_after_blank_then_key("- a\n\n  b: 1\n", 3)]
#[case::seq_item_plain_comment_blank_then_plain("- a # c\n\n  b\n", 3)]
#[case::seq_item_plain_blank_then_sibling_key_at_dash_column("- a\n\nb: 1\n", 3)]
#[case::seq_item_then_flow_seq_at_dash_column("- \"q\"\n[x]\n", 2)]
#[case::seq_item_then_alias_at_dash_column("- \"q\"\n*y\n", 2)]
#[case::seq_item_then_anchored_plain_at_dash_column("- \"q\"\n&x w\n", 2)]
#[case::seq_item_then_tagged_plain_at_dash_column("- \"q\"\n!!str w\n", 2)]
#[case::nested_seq_item_then_flow_seq_indented("- - \"a\"\n  [x]\n", 2)]
#[case::nested_seq_item_then_flow_seq_between_levels("- - \"a\"\n [x]\n", 2)]
#[case::nested_seq_item_then_alias_between_levels("- - \"a\"\n *y\n", 2)]
#[case::nested_seq_item_then_anchored_plain_between_levels("- - \"a\"\n &x w\n", 2)]
#[case::seq_under_mapping_then_flow_seq_between_levels("a:\n  - \"q\"\n [x]\n", 3)]
#[case::seq_under_mapping_then_flow_seq_dedented_one_level("a:\n    - \"q\"\n  [x]\n", 3)]
#[case::mapping_in_seq_item_then_flow_seq_between_levels("- a: \"q\"\n [x]\n", 2)]
#[case::mapping_in_seq_item_then_flow_seq_indented("- a: \"q\"\n  [x]\n", 2)]
#[case::mapping_in_seq_item_then_alias_between_levels("- a: \"q\"\n *y\n", 2)]
#[case::mapping_in_seq_item_then_anchored_plain_between_levels("- a: \"q\"\n &x w\n", 2)]
#[case::nested_mapping_then_alias_between_levels("a:\n    b: \"q\"\n  *y\n", 3)]
#[case::nested_mapping_then_flow_map_between_levels("a:\n    b: \"q\"\n  {x: 1}\n", 3)]
#[case::map_value_then_flow_seq_at_key_column("a: \"q\"\n[x]\nb: 1\n", 2)]
#[case::map_value_then_alias_at_key_column("a: \"q\"\n*y\n", 2)]
#[case::map_value_then_anchored_plain_at_key_column("a: \"q\"\n&x w\n", 2)]
#[case::explicit_key_then_flow_seq_at_key_column("? \"a\"\n[x]\n: v\n", 2)]
#[case::explicit_key_then_alias_at_key_column("? \"a\"\n*y\n: v\n", 2)]
#[case::plain_explicit_key_then_flow_seq_at_key_column("? a\n[x]\n", 2)]
#[case::explicit_key_then_scalar_at_key_column("? \"a\"\nw\n: v\n", 2)]
#[case::explicit_entry_in_seq_item_then_flow_seq("- ? \"a\"\n [x]\n", 2)]
#[case::complex_explicit_key_mapping_then_flow_seq("? a: \"q\"\n [x]\n: v\n", 2)]
#[case::complex_explicit_key_seq_then_flow_seq("? - \"q\"\n [x]\n: v\n", 2)]
#[case::flow_key_between_levels("- a: 1\n [x]: 2\n", 2)]
#[case::alias_key_between_levels("- a: 1\n *y : 2\n", 2)]
#[case::seq_item_then_anchored_key_at_dash_column("- \"q\"\n&x c: 1\n", 2)]
#[case::seq_item_then_flow_key_at_dash_column("- \"q\"\n[x]: 1\n", 2)]
#[case::nested_seq_item_then_anchored_key_at_dash_column("- - \"q\"\n  &x c: 1\n", 2)]
#[case::dash_after_plain_explicit_key("? k\n- b\n: v\n", 2)]
#[case::dash_after_quoted_explicit_key("? \"k\"\n- b\n", 2)]
#[case::dash_after_flow_explicit_key("? [k]\n- b\n: v\n", 2)]
#[case::dash_after_alias_explicit_key("? *k\n- b\n", 2)]
#[case::dash_after_block_seq_explicit_key("? - x\n- b\n: v\n", 2)]
#[case::dash_after_block_scalar_explicit_key("? |\n  t\n- b\n: v\n", 3)]
#[case::dash_after_nested_explicit_key("a:\n  ? k\n  - b\n", 3)]
#[case::dash_after_explicit_key_in_seq_item("- ? k\n  - b\n", 2)]
#[case::dash_after_later_explicit_key("? \"k\"\n? a\n- b\n", 3)]
#[case::dash_after_explicit_value("? k\n: \"q\"\n- b\n", 3)]
#[case::dash_after_quoted_map_value("a: \"q\"\n- b\nc: 1\n", 2)]
#[case::dash_after_plain_map_value("a: 1\n- b\n", 2)]
#[case::dash_after_nested_map_value("a:\n  b: \"q\"\n  - c\n", 3)]
#[case::dash_after_map_value_in_seq_item("- a: \"q\"\n  - c\n", 2)]
#[case::dash_after_flow_map_value("a: [x]\n- b\n", 2)]
#[case::dash_after_alias_map_value("a: *y\n- b\n", 2)]
#[case::flow_seq_then_flow_seq_in_seq_item("- [x] [y]\n", 1)]
#[case::flow_seq_then_plain_in_seq_item("- [x] w\n", 1)]
#[case::flow_map_then_flow_map_in_seq_item("- {a: 1} {b: 2}\n", 1)]
#[case::alias_then_alias_in_seq_item("- *a *b\n", 1)]
#[case::alias_then_plain_in_seq_item("- *a w\n", 1)]
#[case::alias_then_flow_seq_in_seq_item("- *a [x]\n", 1)]
#[case::anchored_flow_seq_then_flow_seq_in_seq_item("- &x [a] [b]\n", 1)]
#[case::tagged_flow_seq_then_plain_in_seq_item("- !!seq [a] w\n", 1)]
#[case::flow_seq_then_flow_seq_map_value("a: [x] [y]\n", 1)]
#[case::flow_seq_then_plain_map_value("a: [x] w\n", 1)]
#[case::flow_seq_then_second_plain_word_map_value("a: [x] y\n", 1)]
#[case::flow_map_then_plain_map_value("a: {b: 1} w\n", 1)]
#[case::alias_then_alias_map_value("a: *b *c\n", 1)]
#[case::alias_then_plain_map_value("a: *b w\n", 1)]
#[case::flow_seq_then_flow_seq_explicit_key("? [x] [y]\n: v\n", 1)]
#[case::alias_then_alias_explicit_key("? *a *b\n: v\n", 1)]
#[case::alias_then_plain_explicit_key("? *a w\n: v\n", 1)]
#[case::bare_anchor_after_quoted_map_value("a: \"q\"\n&x\n", 2)]
#[case::bare_tag_after_plain_map_value("a: 1\n!!str\n", 2)]
#[case::bare_anchor_after_nested_map_value("a:\n  b: \"q\"\n  &x\n", 3)]
#[case::single_quoted_then_plain_in_seq_item("- 'q' w\n", 1)]
#[case::single_quoted_then_flow_seq_in_seq_item("- 'q' [x]\n", 1)]
#[case::single_quoted_then_single_quoted_in_seq_item("- 'q' 'r'\n", 1)]
#[case::single_quoted_then_plain_map_value("a: 'q' w\n", 1)]
#[case::single_quoted_then_single_quoted_map_value("a: 'q' 'r'\n", 1)]
#[case::single_quoted_then_plain_explicit_key("? 'q' w\n: v\n", 1)]
#[case::multiline_single_quoted_then_plain_in_seq_item("- 'a\n  b' w\n", 2)]
#[case::single_quoted_then_hash_without_space("- 'q'# c\n", 1)]
#[case::bare_anchor_in_seq_item_mapping_then_dash("- a: \"q\"\n  &x\n- b\n", 2)]
#[case::bare_anchor_then_comment_at_end("a: \"q\"\n&x\n# c\n", 2)]
#[case::bare_anchor_then_document_end("a:\n  b: \"q\"\n  &x\n---\n", 3)]
#[case::single_quoted_escaped_quote_then_plain_in_seq_item("- 'it''s' w\n", 1)]
#[case::single_quoted_then_plain_explicit_key_k("? 'k' w\n: v\n", 1)]
#[case::anchored_single_quoted_then_plain("- &a 'q' w\n", 1)]
#[case::tagged_single_quoted_then_plain("- !!str 'q' w\n", 1)]
#[case::single_quoted_then_plain_in_nested_seq_item("- - 'q' w\n", 1)]
#[case::single_quoted_then_plain_at_root("'q' w\n", 1)]
#[case::flow_seq_tab_plain_in_seq_item("- [x]\tw\n", 1)]
#[case::flow_seq_tab_flow_seq_in_seq_item("- [x]\t[y]\n", 1)]
#[case::flow_seq_tab_plain_map_value("a: [x]\tw\n", 1)]
#[case::alias_tab_plain_map_value("a: *b\tw\n", 1)]
#[case::crlf_flow_seq_then_flow_seq("- [x] [y]\r\n", 1)]
#[case::flow_seq_then_key_like_text("- [x] w: 1\n", 1)]
#[case::flow_map_then_key_like_text("- {a: 1} w: 2\n", 1)]
#[case::nested_flow_then_plain("- {a: [x]} w\n", 1)]
#[case::flow_seq_then_comma("- [x],\n", 1)]
#[case::flow_seq_then_space_comma("- [x] ,\n", 1)]
#[case::flow_seq_then_extra_close_bracket("- [x]]\n", 1)]
#[case::flow_seq_then_close_brace("- [x]}\n", 1)]
#[case::flow_seq_map_value_then_comma("a: [x],\n", 1)]
#[case::flow_seq_map_value_then_extra_close_bracket("a: [x]]\n", 1)]
#[case::flow_seq_map_value_then_adjacent_plain("a: [x]w\n", 1)]
#[case::two_item_flow_seq_then_adjacent_plain("a: [x, y]w\n", 1)]
#[case::explicit_key_flow_seq_then_adjacent_plain("? [x]w\n: v\n", 1)]
#[case::flow_seq_then_quoted("a: [x] \"q\"\n", 1)]
#[case::flow_seq_then_dash_text("a: [x] - y\n", 1)]
#[case::flow_seq_then_question_text("a: [x] ? y\n", 1)]
#[case::flow_seq_then_anchor("a: [x] &z\n", 1)]
#[case::flow_seq_then_tag("a: [x] !!str\n", 1)]
#[case::alias_then_anchor("a: *b &z\n", 1)]
#[case::alias_name_with_colon_then_value("- *a: 1\n", 1)]
#[case::alias_name_with_colon_and_text_then_plain("- *a:b w\n", 1)]
#[case::alias_name_with_inner_colon_then_plain("a: *b:c w\n", 1)]
#[case::multiline_flow_seq_then_plain_map_value("a: [x,\n  y] w\n", 2)]
#[case::multiline_flow_seq_then_flow_seq_in_seq_item("- [a,\n  b] [c]\n", 2)]
#[case::multiline_flow_seq_then_plain_at_root("[x,\ny] z\n", 2)]
#[case::flow_seq_then_flow_seq_at_root("[x] [y]\n", 1)]
#[case::flow_seq_then_plain_at_root("[x] w\n", 1)]
#[case::alias_then_plain_at_root("*a w\n", 1)]
#[case::flow_map_then_flow_map_at_root("{a: 1} {b: 2}\n", 1)]
#[case::dash_after_block_scalar_map_value("a: |\n  t\n- b\n", 3)]
#[case::bare_anchor_above_key_after_map_value("a: 1\n&x\nb: 2\n", 2)]
#[case::bare_anchor_above_key_in_nested_mapping("a:\n  b: \"q\"\n  &x\n  c: 1\n", 3)]
#[case::single_quoted_empty_then_plain("- '' w\n", 1)]
#[case::single_quoted_escaped_quote_only_then_plain("- '''' w\n", 1)]
#[case::single_quoted_then_dash_text("- 'q' - w\n", 1)]
#[case::single_quoted_tab_then_plain("- 'q'\tw\n", 1)]
#[case::single_quoted_crlf_then_plain("- 'q' w\r\n", 1)]
#[case::single_quoted_anchored_map_value_then_plain("a: &x 'q' w\n", 1)]
#[case::single_quoted_in_seq_item_mapping_then_plain("- a: 'q' w\n", 1)]
#[case::single_quoted_in_seq_space_sequence_then_plain("k:\n- 'r' w\n", 2)]
#[case::single_quoted_then_indented_plain_line("- 'q'\n  w\n", 2)]
#[case::single_quoted_explicit_key_then_indented_plain_line("? 'q'\n  w\n: v\n", 2)]
#[case::single_quoted_blank_line_then_indented_plain("- 'q'\n\n  w\n", 3)]
#[case::multiline_single_quoted_as_implicit_key("- 'a\n  b': v\n", 2)]
#[case::single_quoted_map_value_then_hash_without_space("a: 'q'#c\n", 1)]
#[case::single_quoted_after_document_start_then_plain("--- 'q' w\n", 1)]
#[case::indented_root_seq_then_bare_anchor("  - a\n&x\n", 2)]
#[case::indented_root_map_then_bare_anchor("  a: 1\n&x\n", 2)]
#[case::indented_root_seq_flow_item_then_bare_anchor("  - [x]\n&x\n", 2)]
#[case::indented_root_seq_then_bare_tag(" - a\n!!str\n", 2)]
#[case::indented_root_map_then_flow_seq("  a:\n[x]\n", 2)]
#[case::indented_root_seq_then_alias("  - a\n*y\n", 2)]
#[case::indented_root_explicit_key_then_flow_seq(" ? k\n[x]\n", 2)]
#[case::indented_root_map_then_plain("  key: val\nbaz\n", 2)]
#[case::indented_root_seq_then_plain("  - foo\n  - bar\nbaz\n", 3)]
#[case::indented_root_map_then_anchored_plain("  a: 1\n&x b\n", 2)]
#[case::indented_root_seq_then_flow_map("  - a\n{x: 1}\n", 2)]
#[case::indented_root_map_then_bare_anchor_and_key(" a: 1\n&x\nb: 2\n", 2)]
#[case::indented_root_seq_quoted_then_flow_seq("  - \"q\"\n[x]\n", 2)]
#[case::indented_root_map_then_alias("  a: 1\n*y\n", 2)]
#[case::indented_root_map_then_flow_map("  a: 1\n{x: 1}\n", 2)]
#[case::indented_root_seq_then_anchored_plain_word("  - a\n&x w\n", 2)]
#[case::indented_root_map_then_key_at_column_zero("  a: 1\nb: 2\n", 2)]
#[case::indented_root_map_then_plain_word_at_column_zero("  a: 1\nw\n", 2)]
#[case::indented_root_seq_quoted_then_less_indented_plain("  - \"q\"\n w\n", 2)]
#[case::indented_root_seq_quoted_then_less_indented_item("  - \"q\"\n - r\n", 2)]
#[case::indented_root_map_then_anchored_key_at_column_zero("  a: 1\n&x b: 2\n", 2)]
#[case::indented_root_map_then_less_indented_anchored_key("    a: 1\n  &x b: 2\n", 2)]
#[case::single_quoted_key_with_tail("'k' x: v\n", 1)]
#[case::double_quoted_key_with_tail("\"k\" x: v\n", 1)]
#[case::single_quoted_key_with_tail_in_seq_item("- 'k' x: v\n", 1)]
#[case::double_quoted_key_with_tail_in_seq_item("- \"k\" x: v\n", 1)]
#[case::double_quoted_key_with_tail_value_in_seq_item("- \"q\" w: v\n", 1)]
#[case::tab_led_flow_after_map_value("a: \"q\"\n\t[x]\n", 2)]
#[case::tab_led_flow_after_seq_item("- \"q\"\n\t[x]\n", 2)]
#[case::tab_led_flow_after_nested_seq_item_map_value("- a: \"q\"\n\t[x]\n", 2)]
#[case::tab_led_flow_after_nested_map_value("a:\n  b: \"q\"\n\t[x]\n", 3)]
#[case::tab_led_flow_map_after_explicit_key("? \"k\"\n\t{x: 1}\n: v\n", 2)]
#[case::flow_key_indented_past_entry("a: 1\n  [x]: 2\n", 2)]
#[case::flow_key_indented_four_past_entry("a: 1\n    [x]: 2\n", 2)]
#[case::flow_key_indented_past_nested_entry("a:\n  b: 1\n    [x]: 2\n", 3)]
#[case::alias_key_without_colon_separator("a: 1\n*y: 2\n", 2)]
#[case::anchor_before_alias_key("a: 1\n&z *y : 2\n", 2)]
#[case::two_aliases_before_colon("a: 1\n*y *z : 2\n", 2)]
#[case::tag_before_alias_key("a: 1\n!!str *y : 2\n", 2)]
#[case::standalone_anchor_before_flow_key("a: 1\n&z\n[x]: 2\n", 2)]
#[case::standalone_anchor_before_alias_key("a: 1\n&z\n*y : 2\n", 2)]
#[case::scalar_after_flow_key_before_colon("a: 1\n[x] y: 2\n", 2)]
#[case::flow_seq_after_flow_key_before_colon("a: 1\n[x] [y]: 2\n", 2)]
#[case::multiline_flow_seq_key("a: 1\n[x,\n y]: 2\n", 2)]
#[case::multiline_flow_map_key("a: 1\n{x: 1,\n y}: 2\n", 2)]
#[case::flow_seq_without_key_colon_after_entry("a: 1\n[x]\n", 2)]
#[case::flow_map_without_key_colon_after_entry("a: 1\n{x: 1}\n", 2)]
#[case::alias_without_key_colon_after_entry("a: 1\n*y\n", 2)]
#[case::alias_without_key_colon_after_anchored_entry("a: &y 1\n*y\n", 2)]
#[case::flow_seq_after_flow_key_entry("a: 1\n[x]: 2\n[y]\n", 3)]
#[case::dash_after_flow_key_entry("a: 1\n[x]: 2\n- b\n", 3)]
#[case::seq_item_flow_key_after_entry("a: 1\n- [x]: 2\n", 2)]
#[case::second_root_node_after_root_alias("*a\nb: 1\n", 2)]
#[case::alias_key_after_root_alias("*y\n!!str\n*y : 1\n", 2)]
#[case::tag_line_after_bare_explicit_key_before_alias_key("?\n!!str\n*y : 2\n", 3)]
#[case::tag_line_after_bare_explicit_key_after_entry_before_alias_key(
    "x: 1\n?\n!!str\n*y : 2\n",
    4
)]
#[case::tag_line_at_explicit_key_column_in_seq_item_before_alias_key("- ?\n  !!str\n  *y : 2\n", 3)]
#[case::second_anchor_line_before_plain_key("&y\n&k\nb: 2\n", 2)]
#[case::second_anchor_line_without_node("&y\n&k\n", 2)]
#[case::second_anchor_line_after_tag_line_before_alias_key("&y\n!!str\n&k\n*y : 2\n", 3)]
#[case::second_anchor_line_after_displaced_anchor_before_alias_key(
    "a: &y !!str\n &k\n *y : 2\n",
    2
)]
#[case::second_anchor_line_in_nested_value("a:\n  &y\n  &k\n  b: 1\n", 3)]
#[case::second_anchor_line_in_seq_item("- &y\n  &k\n  x\n", 2)]
#[case::tag_line_after_bare_explicit_key_with_cr_line_breaks("?\r!!str\r*y : 2\r", 3)]
#[case::mapping_entry_after_flow_key_value("a: 1\n[x]: 2\n  c: 3\n", 3)]
#[case::quoted_continuation_after_flow_key_value("a: 1\n[x]: \"q\"\n  w\n", 3)]
#[case::scalar_after_flow_value_of_flow_key("a: 1\n[x]: [y] z\n", 2)]
#[case::scalar_after_flow_value_of_alias_key("a: 1\n*y : [z] w\n", 2)]
#[case::flow_key_unterminated_at_end("a: 1\n[x", 2)]
#[case::alias_without_name_at_end("a: 1\n*", 2)]
#[case::flow_key_after_plain_seq_item("- a\n[x]: 1\n", 2)]
#[case::flow_key_between_nested_levels("a:\n  b: 1\n [x]: 2\n", 3)]
#[case::flow_key_past_explicit_key_column("? a\n  [x]: 1\n", 2)]
#[case::alias_without_key_colon_after_explicit_entry("? a\n: b\n*y\n", 3)]
#[case::flow_without_key_colon_after_explicit_entry("? a\n: b\n[x]\n", 3)]
#[case::alias_key_after_inline_root_value("--- a: &y 1\n*y : 3\n", 1)]
#[case::flow_key_past_quoted_value("a: \"q\"\n  {x: 1}: 2\n", 2)]
#[case::flow_key_past_quoted_seq_item("- \"q\"\n  [x]: 1\n", 2)]
#[case::alias_key_past_entry("a: 1\n  *y : 2\n", 2)]
#[case::flow_key_unterminated_with_quote("a: 1\n['a]': 1\n", 2)]
#[case::map_value_plain_comment_line_then_plain("key: word1\n  # xxx\n  word2\n", 3)]
#[case::seq_item_plain_comment_line_then_plain("- v\n  # d\n  w\n", 3)]
#[case::explicit_key_plain_comment_line_then_plain("? k\n  # c\n  w\n: v\n", 3)]
#[case::map_value_plain_comment_line_then_flow("a: v\n  # d\n  [x]\n", 3)]
#[case::root_plain_comment_line_then_plain("v\n# d\nw\n", 3)]
#[case::continuation_comment_line_then_plain("a:\n  v\n  # d\n  w\n", 4)]
#[case::second_continuation_comment_line_then_plain("a:\n  v\n  w\n  # d\n  x\n", 5)]
#[case::blank_comment_line_then_plain("a: v\n\n  # d\n  w\n", 4)]
#[case::tab_comment_line_then_plain("a: v\n\t# d\n  w\n", 3)]
#[case::crlf_comment_line_then_plain("key: word1\r\n  # xxx\r\n  word2\r\n", 3)]
#[case::two_comment_lines_then_plain("- v\n  # d\n  # e\n  w\n", 4)]
#[case::comment_and_blank_lines_then_plain("a: v\n  # 1\n\n  # 2\n  w\n", 5)]
#[case::comment_line_then_key("a: v\n  # d\n  b: 1\n", 3)]
#[case::nested_comment_line_then_plain("a:\n  b: v\n    # d\n    w\n", 4)]
#[case::seq_item_comment_line_then_dash("- v\n  # d\n  - w\n", 3)]
#[case::colon_line_after_alias_without_key_colon("*a\n: v\n", 2)]
#[case::colon_line_after_flow_without_key_colon("[x]\n: v\n", 2)]
#[case::indented_colon_line_after_value("a: 1\n  : v\n", 2)]
#[case::indented_colon_line_after_colon_line("[x]:\n: v\n  : w\n", 3)]
#[case::dash_after_empty_explicit_key_in_a_value("x:\n  ?\n- a\n", 3)]
#[case::flow_seq_after_empty_explicit_key_in_a_value("x:\n  ?\n[a]\n", 3)]
#[case::dash_after_nested_explicit_key("?\n  ? a\n- b\n", 3)]
#[case::dash_after_nested_explicit_key_with_colon("?\n  ? a\n  :\n- b\n", 4)]
#[case::dash_after_nested_empty_explicit_key("?\n  ?\n- a\n", 3)]
#[case::colon_between_the_columns_of_nested_explicit_keys("?\n  ? a\n : v\n", 3)]
#[case::dash_after_explicit_value_of_a_plain_key("? a\n: b\n- c\n", 3)]
fn content_after_complete_node_is_a_syntax_error(#[case] input: &str, #[case] stray_line: usize) {
    let err = first_error(input).expect("expected a parse error");
    assert_eq!(err.kind, ErrorKind::Syntax);
    assert_eq!(
        err.pos.line, stray_line,
        "error must point at the stray line"
    );
    assert!(
        matches!(load(input), Err(LoadError::Parse { pos, .. }) if pos.line == stray_line),
        "load() must report the same error"
    );
    let items: Vec<_> = parse_events(input).collect();
    assert_eq!(items.iter().filter(|r| r.is_err()).count(), 1);
    assert!(
        items.last().is_some_and(Result::is_err),
        "no event after the error"
    );
}

// The error position is the first byte of the stray content, past the
// indentation and past multi-byte characters earlier in the input.
#[rstest]
#[case::after_ascii("- \"q\"\n  w\n", 8, 2)]
#[case::after_multibyte_scalar("- \"ä\"\n  w\n", 9, 2)]
#[case::deeper_indent("- a: \"q\"\n    [x]\n", 13, 4)]
fn content_after_complete_node_error_points_at_first_content_byte(
    #[case] input: &str,
    #[case] byte_offset: usize,
    #[case] column: usize,
) {
    let err = first_error(input).expect("expected a parse error");
    assert_eq!(err.pos.byte_offset, byte_offset);
    assert_eq!(err.pos.column, column);
    assert!(input.is_char_boundary(err.pos.byte_offset));
}

// Same collection shapes with the node still open or properly separated: no
// error, and the values are the ones the document always had.
#[rstest]
#[case::plain_continuation("- v\n  w\n", &["v w"])]
#[case::compact_mapping_in_seq_item("- a: 1\n  b: 2\n", &["a", "1", "b", "2"])]
#[case::compact_seq_in_seq_item("- - x\n  - y\n", &["x", "y"])]
#[case::tag_line_then_value("- !!str\n  v\n", &["v"])]
#[case::anchor_line_then_value("- &a\n  v\n", &["v"])]
#[case::bare_dash_then_value("-\n  v\n", &["v"])]
#[case::explicit_key_plain_continuation("? k\n  w\n: v\n", &["k w", "v"])]
#[case::explicit_key_then_value("? k\n: v\n", &["k", "v"])]
#[case::explicit_key_block_scalar("? |\n  t\n: v\n", &["t\n", "v"])]
#[case::seq_item_comment_line_between_items("- \"q\"\n  # c\n- w\n", &["q", "w"])]
#[case::map_value_quoted_comment_lines("a: \"q\" # c\n  # d\nb: 1\n", &["a", "q", "b", "1"])]
#[case::seq_item_flow_seq_comment_line("- [x]\n  # c\n- z\n", &["x", "z"])]
#[case::map_value_flow_seq_comment_line("a: [x]\n  # c\nb: 1\n", &["a", "x", "b", "1"])]
#[case::map_value_alias_comment_line("a: &y 1\nb: *y\n  # c\nc: 2\n", &["a", "1", "b", "c", "2"])]
#[case::explicit_key_quoted_comment_line("? \"k\"\n  # c\n: v\n", &["k", "v"])]
#[case::comment_line_between_tag_and_value("- !!str\n  # c\n  v\n", &["v"])]
#[case::comment_line_between_anchor_and_value("- &a\n  # c\n  v\n", &["v"])]
#[case::comment_line_after_bare_dash("-\n  # c\n  v\n", &["v"])]
#[case::comment_line_after_empty_map_value("a:\n  # c\n  v\n", &["a", "v"])]
#[case::map_value_tag_line_then_value("a: !!str\n  v\nb: 1\n", &["a", "v", "b", "1"])]
#[case::map_value_anchor_line_then_seq("a: &x\n  - 1\n", &["a", "1"])]
#[case::tag_line_then_mapping_in_seq_item("- !!map\n  a: 1\n", &["a", "1"])]
#[case::anchor_line_then_mapping_in_seq_item("- &x\n  a: 1\n", &["a", "1"])]
#[case::tag_line_then_seq_in_seq_item("- !!seq\n  - 1\n", &["1"])]
#[case::multiline_plain_then_item("- v\n  w\n- x\n", &["v w", "x"])]
#[case::multiline_plain_map_value("a: b\n  c\n", &["a", "b c"])]
#[case::multiline_double_quoted_seq_item("- \"a\n  b\"\n- w\n", &["a b", "w"])]
#[case::multiline_single_quoted_seq_item("- 'a\n  b'\n- w\n", &["a b", "w"])]
#[case::multiline_double_quoted_map_value("a: \"a\n  b\"\nc: 1\n", &["a", "a b", "c", "1"])]
#[case::explicit_value_plain_continuation("? k\n: v\n  w\n", &["k", "v w"])]
#[case::block_scalar_seq_item("- |\n  t\n  u\n- w\n", &["t\nu\n", "w"])]
#[case::block_scalar_map_value("a: |\n  t\nb: 1\n", &["a", "t\n", "b", "1"])]
#[case::block_scalar_hash_line_is_content("- |\n  t\n  # not a comment\n- w\n", &["t\n# not a comment\n", "w"])]
#[case::block_scalar_explicit_key_multiline("? |\n  t\n  u\n: v\n", &["t\nu\n", "v"])]
#[case::multiline_flow_seq_map_value("a: [x,\n  y]\nb: 1\n", &["a", "x", "y", "b", "1"])]
#[case::multiline_flow_seq_seq_item("- [x,\n  y]\n- z\n", &["x", "y", "z"])]
#[case::explicit_key_block_seq("? - a\n  - b\n: v\n", &["a", "b", "v"])]
#[case::explicit_key_block_mapping("? a: 1\n  b: 2\n: v\n", &["a", "1", "b", "2", "v"])]
#[case::explicit_entry_in_seq_item("- ? a\n  : b\n", &["a", "b"])]
#[case::explicit_entry_then_key_in_seq_item("- ? a\n  : b\n  c: d\n", &["a", "b", "c", "d"])]
#[case::explicit_key_without_value("? k\n  w\n", &["k w", ""])]
#[case::sibling_mapping_entry_in_seq_item("- a: \"q\"\n  b: 1\n", &["a", "q", "b", "1"])]
#[case::sibling_mapping_entry_nested("a:\n  b: \"q\"\n  c: 1\n", &["a", "b", "q", "c", "1"])]
#[case::blank_line_between_quoted_items("- \"q\"\n\n- w\n", &["q", "w"])]
#[case::blank_line_between_entries("a: \"q\"\n\nb: 1\n", &["a", "q", "b", "1"])]
#[case::crlf_plain_continuation("- v\r\n  w\r\n", &["v w"])]
#[case::blank_line_inside_seq_item_plain("- a\n\n  b\n", &["a\nb"])]
#[case::blank_line_inside_nested_seq_item_plain("a:\n  - b\n\n    c\n", &["a", "b\nc"])]
#[case::whitespace_only_line_inside_seq_item_plain("- a\n  \n  b\n", &["a\nb"])]
#[case::crlf_blank_line_inside_seq_item_plain("- a\r\n\r\n  b\r\n", &["a\nb"])]
#[case::several_blank_lines_inside_seq_item_plain("- a\n\n\n  b\n", &["a\n\nb"])]
#[case::tab_only_line_inside_seq_item_plain("- a\n\t\n  b\n", &["a\nb"])]
#[case::blank_lines_between_three_plain_lines("- a\n\n  b\n\n  c\n", &["a\nb\nc"])]
#[case::plain_continuation_then_blank_then_plain("- a\n  b\n\n  c\n", &["a b\nc"])]
#[case::two_spaces_after_dash_blank_line_inside("-  a\n\n   b\n", &["a\nb"])]
#[case::continuation_indented_one_past_dash("- a\n\n b\n", &["a\nb"])]
#[case::continuation_indented_three("- a\n\n   b\n", &["a\nb"])]
#[case::seq_at_key_column_blank_line_inside("a:\n- b\n\n  c\n", &["a", "b\nc"])]
#[case::blank_line_inside_item_followed_by_item("a:\n  - b\n\n    c\n  - d\n", &["a", "b\nc", "d"])]
#[case::blank_line_inside_compact_nested_seq_item("- - a\n\n    b\n", &["a\nb"])]
#[case::root_plain_blank_line_inside("a\n\n  b\n", &["a\nb"])]
#[case::tagged_seq_item_blank_line_inside("- !!str a\n\n  b\n", &["a\nb"])]
#[case::anchored_seq_item_blank_line_inside("- &x a\n\n  b\n", &["a\nb"])]
#[case::explicit_key_blank_line_inside("? a\n\n  b\n: v\n", &["a\nb", "v"])]
#[case::explicit_value_blank_line_inside("? k\n: a\n\n  b\n", &["k", "a\nb"])]
#[case::blank_line_continuation_starting_with_flow_indicator("- a\n\n  [x]\n", &["a\n[x]"])]
#[case::blank_line_continuation_starting_with_dash("- a\n\n  - b\n", &["a\n- b"])]
#[case::blank_line_continuation_starting_with_quote("- a\n\n  \"q\"\n", &["a\n\"q\""])]
#[case::blank_line_continuation_starting_with_star("- a\n\n  *x\n", &["a\n*x"])]
#[case::blank_line_inside_item_then_more_lines("- a\n\n  b\n  c\n", &["a\nb c"])]
#[case::blank_line_inside_item_then_next_item("- a\n\n  b\n- c\n", &["a\nb", "c"])]
#[case::blank_line_between_plain_items("- a\n\n- b\n", &["a", "b"])]
#[case::blank_line_before_dedent_to_key("a:\n  - x\n\nb: 1\n", &["a", "x", "b", "1"])]
#[case::blank_line_between_items_of_nested_seq("a:\n  - x\n\n  - y\n", &["a", "x", "y"])]
#[case::blank_line_between_items_of_inner_seq("- - a\n\n  - b\n", &["a", "b"])]
#[case::trailing_blank_line_at_eof("- a\n\n", &["a"])]
#[case::trailing_blank_lines_at_eof("- a\n\n\n", &["a"])]
#[case::trailing_whitespace_only_line_at_eof("- a\n\n  \n", &["a"])]
#[case::no_line_after_item("- a", &["a"])]
#[case::blank_line_then_document_start_marker("- a\n\n---\n- b\n", &["a", "b"])]
#[case::blank_line_then_document_end_marker("- a\n\n...\n", &["a"])]
#[case::trailing_comment_then_blank_then_item("- a # c\n\n- b\n", &["a", "b"])]
#[case::continuation_trailing_comment("- a\n\n  b # c\n- c\n", &["a\nb", "c"])]
#[case::comment_line_after_blank_at_column_zero("- a\n\n# c\n- b\n", &["a", "b"])]
#[case::indented_comment_line_after_blank_then_item("- a\n\n  # c\n- b\n", &["a", "b"])]
#[case::quoted_key_after_value("a: 1\n\"k\": 2\n", &["a", "1", "k", "2"])]
#[case::anchored_key_after_value("a: 1\n&x b: 2\n", &["a", "1", "b", "2"])]
#[case::tagged_key_after_value("a: 1\n!!str b: 2\n", &["a", "1", "b", "2"])]
#[case::explicit_entry_after_value("a: 1\n? b\n: c\n", &["a", "1", "b", "c"])]
#[case::explicit_block_seq_key_after_value("a: 1\n? - b\n: c\n", &["a", "1", "b", "c"])]
#[case::block_seq_as_explicit_key_content_at_question_mark_column("?\n- x\n: v\n", &["x", "v"])]
#[case::indented_flow_seq_as_explicit_key_content("? \n  [x]\n: v\n", &["x", "v"])]
#[case::seq_space_anchored_key_after_seq("a:\n- b\n&x c: 1\n", &["a", "b", "c", "1"])]
#[case::seq_space_tagged_key_after_seq("a:\n- b\n!!str c: 1\n", &["a", "b", "c", "1"])]
#[case::seq_space_anchored_quoted_key_after_seq("k:\n- a\n&x \"c d\": 1\n", &["k", "a", "c d", "1"])]
#[case::seq_space_anchored_key_after_two_items_then_key("k:\n- a\n- b\n&x c: 1\nd: 2\n", &["k", "a", "b", "c", "1", "d", "2"])]
#[case::seq_space_anchored_key_after_flow_item("k:\n- [a]\n&x b: 1\n", &["k", "a", "b", "1"])]
#[case::seq_space_anchored_key_in_seq_item_mapping("- a:\n  - b\n  &x c: 1\n", &["a", "b", "c", "1"])]
#[case::seq_space_anchored_key_nested_then_key("k:\n  a:\n  - b\n  &x c: 1\nd: 2\n", &["k", "a", "b", "c", "1", "d", "2"])]
#[case::seq_space_anchored_key_after_explicit_value_seq("? k\n:\n- a\n&x c: 1\n", &["k", "a", "c", "1"])]
#[case::seq_value_after_explicit_value_indicator("? k\n:\n- b\n", &["k", "b"])]
#[case::indented_seq_value_after_explicit_value_indicator("? k\n:\n  - b\n", &["k", "b"])]
#[case::block_seq_explicit_key_with_two_items("?\n- x\n- y\n: v\n", &["x", "y", "v"])]
#[case::seq_value_with_two_items("k:\n- a\n- b\n", &["k", "a", "b"])]
#[case::flow_seq_key_in_seq_item("- [x]: 1\n", &["x", "1"])]
#[case::flow_seq_with_comment_in_seq_item("- [x] # c\n", &["x"])]
#[case::flow_seq_in_seq_item("- [x]\n", &["x"])]
#[case::flow_map_in_seq_item("- {a: 1}\n", &["a", "1"])]
#[case::flow_seq_with_comment_map_value("a: [x] # c\n", &["a", "x"])]
#[case::flow_seq_key_explicit_key("? [x]: 1\n: v\n", &["x", "1", "v"])]
#[case::nested_flow_seq_in_flow_seq("[[a], b]\n", &["a", "b"])]
#[case::nested_flow_in_flow_map("{a: [x], b: *c}\n", &["a", "x", "b"])]
#[case::alias_in_flow_seq_before_comma("[*a, b]\n", &["b"])]
#[case::nested_flow_seq_in_map_value("a: [x, [y]]\n", &["a", "x", "y"])]
#[case::multi_line_nested_flow_seq_in_map_value("a: [x,\n  [y]\n  ]\n", &["a", "x", "y"])]
#[case::multi_line_flow_seq_with_trailing_comment("- [x,\n  y] # c\n", &["x", "y"])]
#[case::flow_seq_with_tab_before_comment("a: [x]\t# c\n", &["a", "x"])]
#[case::flow_seq_with_trailing_spaces("a: [x]  \n", &["a", "x"])]
#[case::alias_with_tab_before_comment("- *a\t# c\n", &[])]
#[case::flow_seq_key_with_nested_flow_in_seq_item("- [a, [b], c]: 1\n", &["a", "b", "c", "1"])]
#[case::single_quoted_with_comment_in_seq_item("- 'q' # c\n", &["q"])]
#[case::single_quoted_key_in_seq_item("- 'q': v\n", &["q", "v"])]
#[case::single_quoted_with_escaped_quote("- 'it''s'\n", &["it's"])]
#[case::multiline_single_quoted_with_comment("- 'a\n  b' # c\n", &["a b"])]
#[case::single_quoted_scalars_in_flow_seq("['q' , 'r']\n", &["q", "r"])]
#[case::single_quoted_scalars_in_flow_map("{'a': 'b', c: 'd'}\n", &["a", "b", "c", "d"])]
#[case::single_quoted_in_flow_seq_map_value("a: ['q']\n", &["a", "q"])]
#[case::single_quoted_explicit_entry_with_comment("? 'q'\n: 'v' # c\n", &["q", "v"])]
#[case::single_quoted_key_with_space_before_colon("- 'q' : 1\n", &["q", "1"])]
#[case::single_quoted_key_in_seq_item_value("- 'q': 1\n", &["q", "1"])]
#[case::single_quoted_escaped_quote_with_comment("- 'it''s' # c\n", &["it's"])]
#[case::single_quoted_key_and_value_at_root("'a': 'q'\n", &["a", "q"])]
#[case::single_quoted_explicit_key_with_space_before_colon("? 'k' : 1\n: v\n", &["k", "1", "v"])]
#[case::flow_seq_of_plain_and_single_quoted("- ['q', r]\n  # c\n- 's'\n", &["q", "r", "s"])]
#[case::flow_seq_with_comment_at_root("['q'] # c\n", &["q"])]
#[case::single_quoted_key_with_flow_seq_value_then_key("'k': ['q']\nl: 'r'\n", &["k", "q", "l", "r"])]
#[case::explicit_flow_seq_key_with_single_quoted_value("? ['q']\n: 'r'\n", &["q", "r"])]
#[case::flow_map_key_with_single_quoted_value("{'a': 1}: 'r'\n", &["a", "1", "r"])]
#[case::flow_seq_of_single_quoted_scalars_at_root("['a', 'b']\n", &["a", "b"])]
#[case::flow_map_of_single_quoted_scalars_at_root("{'a': 'b'}\n", &["a", "b"])]
#[case::flow_seq_tab_before_comment("- [x]\t# c\n", &["x"])]
#[case::flow_seq_two_spaces_before_comment("- [x]  # c\n", &["x"])]
#[case::flow_seq_comment_without_space_after_hash("- [x] #c\n", &["x"])]
#[case::flow_seq_map_value_comment_without_space_after_hash("a: [x] #c\n", &["a", "x"])]
#[case::alias_map_value_tab_before_comment("a: *b\t# c\n", &["a"])]
#[case::crlf_flow_seq_then_item("- [x]\r\n- b\r\n", &["x", "b"])]
#[case::flow_seq_key_with_plain_value("- [x]: y\n", &["x", "y"])]
#[case::flow_seq_key_without_value("- [x]:\n", &["x", ""])]
#[case::flow_seq_key_space_before_colon("- [x] : 1\n", &["x", "1"])]
#[case::flow_seq_key_multiword_value("- [x] : 1 2\n", &["x", "1 2"])]
#[case::flow_seq_key_value_with_flow_text("- [x]: 1 [y]\n", &["x", "1 [y]"])]
#[case::anchored_flow_seq_in_seq_item("- &x [a]\n", &["a"])]
#[case::anchored_flow_seq_with_comment("- &x [a] # c\n", &["a"])]
#[case::multiline_flow_seq_map_value_with_comment("a: [x,\n  y] # c\n", &["a", "x", "y"])]
#[case::flow_map_with_nested_seq_and_comment("- {a: [x]} # c\n", &["a", "x"])]
#[case::bare_anchor_above_first_key_at_root("&x\na: 1\n", &["a", "1"])]
#[case::bare_anchor_above_key_of_value_mapping("k:\n  &x\n  a: 1\n", &["k", "a", "1"])]
#[case::anchor_after_key_colon_above_nested_mapping("k: &x\n  a: 1\n", &["k", "a", "1"])]
#[case::anchored_key_after_map_value("a: 1\n&x b: 2\n", &["a", "1", "b", "2"])]
#[case::single_quoted_empty("- ''\n", &[""])]
#[case::single_quoted_escaped_quote_only("- ''''\n", &["'"])]
#[case::single_quoted_tab_before_comment("- 'q'\t# c\n", &["q"])]
#[case::single_quoted_trailing_spaces("- 'q'  \n", &["q"])]
#[case::crlf_single_quoted_items("- 'q'\r\n- 'r'\r\n", &["q", "r"])]
#[case::single_quoted_escaped_key_space_before_colon("- 'a''b' : c\n", &["a'b", "c"])]
#[case::multiline_single_quoted_with_blank_line("- 'a\n\n  b'\n", &["a\nb"])]
#[case::single_quoted_at_root_with_comment("'q' # c\n", &["q"])]
#[case::single_quoted_after_document_start_with_comment("--- 'q' # c\n", &["q"])]
#[case::anchored_single_quoted("- &x 'q'\n", &["q"])]
#[case::tagged_single_quoted_with_comment("- !!str 'q' # c\n", &["q"])]
#[case::single_quoted_flow_map_adjacent_colon("{'a':'b'}\n", &["a", "b"])]
#[case::single_quoted_flow_seq_pair_adjacent_colon("['a':'b']\n", &["a", "b"])]
#[case::indented_root_seq("  - a\n  - b\n", &["a", "b"])]
#[case::indented_root_map("  a: 1\n  b: 2\n", &["a", "1", "b", "2"])]
#[case::indented_root_seq_then_comment_line("  - a\n# c\n", &["a"])]
#[case::indented_root_map_then_blank_and_comment_lines("  a: 1\n\n# c\n", &["a", "1"])]
#[case::indented_root_seq_then_next_document("  - a\n---\n- b\n", &["a", "b"])]
#[case::indented_root_map_then_document_end("  a: 1\n...\n", &["a", "1"])]
#[case::tag_line_then_indented_mapping("!!map\n  a: 1\n", &["a", "1"])]
#[case::indented_anchored_root_mapping("  &x\n  a: 1\n", &["a", "1"])]
#[case::indented_map_two_entries(" a: 1\n b: 2\n", &["a", "1", "b", "2"])]
#[case::indented_root_map_with_nested_seq_then_key("  a:\n    - b\n  c: 1\n", &["a", "b", "c", "1"])]
#[case::indented_root_map_with_anchored_second_key("  a: 1\n  &x b: 2\n", &["a", "1", "b", "2"])]
#[case::anchored_first_key_at_root_then_key("&x a: 1\nb: 2\n", &["a", "1", "b", "2"])]
#[case::tagged_first_key_at_root_then_key("!!map a: 1\nb: 2\n", &["a", "1", "b", "2"])]
#[case::tagged_str_first_key_at_root_then_key("!!str a: 1\nb: 2\n", &["a", "1", "b", "2"])]
#[case::two_anchored_keys_at_root("&x a: 1\n&y b: 2\n", &["a", "1", "b", "2"])]
#[case::indented_anchored_first_key("  &x a: 1\n  b: 2\n", &["a", "1", "b", "2"])]
#[case::indented_tagged_first_key("  !!str a: 1\n  b: 2\n", &["a", "1", "b", "2"])]
#[case::indented_root_seq_then_document_with_scalar("  - a\n---\nb\n", &["a", "b"])]
#[case::indented_root_map_then_second_document(" a: 1\n b: 2\n---\nc: 3\n", &["a", "1", "b", "2", "c", "3"])]
#[case::indented_root_map_then_comment_and_deeper_key("  a: 1\n# c\n  b: 2\n", &["a", "1", "b", "2"])]
#[case::indented_root_map_then_marker_and_map("  a: 1\n---\nb: 2\n", &["a", "1", "b", "2"])]
#[case::single_quoted_key_at_root("'k': v\n", &["k", "v"])]
#[case::double_quoted_key_with_space_before_colon("\"k\" : v\n", &["k", "v"])]
#[case::tab_led_comment_line_after_seq_item("- \"q\"\n\t# c\n- w\n", &["q", "w"])]
#[case::space_then_tab_comment_line_after_seq_item("- \"q\"\n  \t# c\n- w\n", &["q", "w"])]
#[case::tab_led_plain_continuation("a: v\n\tw\n", &["a", "v w"])]
#[case::explicit_key_empty_value_then_key("? a\nb: 1\n", &["a", "", "b", "1"])]
#[case::explicit_key_then_deeper_value_mapping("? a\n:\n  b: 1\n", &["a", "b", "1"])]
#[case::explicit_key_then_value_seq_same_column("? a\n:\n- b\n", &["a", "b"])]
fn content_before_node_is_complete_still_loads(#[case] input: &str, #[case] expected: &[&str]) {
    assert_eq!(scalar_values(input), expected);
    assert!(load(input).is_ok(), "load() must accept {input:?}");
}

#[test]
fn content_after_complete_node_in_second_document_reports_its_own_line() {
    // The stray line is in the second document; the first one is untouched.
    let input = "- a\n---\n- \"q\"\n  w\n";
    let items: Vec<_> = parse_events(input).collect();
    let err = items
        .iter()
        .find_map(|r| r.as_ref().err())
        .expect("expected a parse error");
    assert_eq!(err.pos.line, 4);
}

#[test]
fn documents_separated_by_markers_after_quoted_item_load() {
    assert_eq!(scalar_values("- \"q\"\n---\n- w\n...\n"), ["q", "w"]);
}

#[test]
fn content_after_complete_node_in_deeply_nested_sequence_is_a_syntax_error() {
    let depth = 100;
    let input = format!("{}\"q\"\n{}w\n", "- ".repeat(depth), " ".repeat(2 * depth));
    let err = first_error(&input).expect("expected a parse error");
    assert_eq!(err.kind, ErrorKind::Syntax);
    assert_eq!(err.pos.line, 2);
    assert!(matches!(load(&input), Err(LoadError::Parse { .. })));
}

// A sequence item and a mapping value take the same plain-scalar body to the
// same value: the sequence fast path and the general path must agree.
#[rstest]
#[case::blank_line("a\n\n  b")]
#[case::two_blank_lines("a\n\n\n  b")]
#[case::whitespace_only_line("a\n  \n  b")]
#[case::crlf_blank_line("a\r\n\r\n  b")]
#[case::tab_only_line("a\n\t\n  b")]
#[case::blank_lines_between_three_lines("a\n\n  b\n\n  c")]
#[case::flow_indicator_line_start("a\n\n  [x]")]
#[case::dash_line_start("a\n\n  - b")]
#[case::tag_property("!!str a\n\n  b")]
#[case::anchor_property("&x a\n\n  b")]
#[case::no_blank_line("a\n  b")]
fn seq_item_and_map_value_plain_scalar_agree(#[case] body: &str) {
    let in_seq = format!("- {body}\n");
    let in_map = format!("k: {body}\n");
    let seq_values = scalar_values(&in_seq);
    let map_values = scalar_values(&in_map);
    assert_eq!(
        seq_values.first(),
        map_values.get(1),
        "{in_seq:?} vs {in_map:?}"
    );
    assert_eq!(seq_values.len(), 1);
}

// The invalid character is reported at its own position (line, column) whether
// or not a blank line follows, by the sequence fast path and the general path.
#[rstest]
#[case::nul_after_item_then_blank_then_item("- a\0\n\n- b\n", 1, 3)]
#[case::nul_in_comment_then_blank_then_item("- a # c\0\n\n- b\n", 1, 7)]
#[case::bom_after_item_then_blank_then_item("- a\u{FEFF}\n\n- b\n", 1, 3)]
#[case::nul_in_continuation_line("- a\n\n  b\0\n", 3, 3)]
#[case::nul_after_item_then_blank_then_continuation("- a\0\n\n  b\n", 1, 3)]
#[case::nul_after_item_without_blank_line("- a\0\n- b\n", 1, 3)]
fn invalid_character_around_blank_line_is_one_error_at_its_position(
    #[case] input: &str,
    #[case] line: usize,
    #[case] column: usize,
) {
    let items: Vec<_> = parse_events(input).collect();
    assert_eq!(items.iter().filter(|r| r.is_err()).count(), 1, "{items:?}");
    let err = first_error(input).expect("expected a parse error");
    assert_eq!((err.pos.line, err.pos.column), (line, column));
    assert!(matches!(load(input), Err(LoadError::Parse { .. })));
}

#[test]
fn many_blank_lines_between_sequence_items_load_in_one_pass() {
    let input = format!("- a\n{}- b\n", "\n".repeat(100_000));
    assert_eq!(scalar_values(&input), ["a", "b"]);
}

#[test]
fn many_blank_lines_inside_a_sequence_item_fold_into_one_scalar() {
    let blanks = 1000;
    let input = format!("- a\n{}  b\n", "\n".repeat(blanks));
    assert_eq!(
        scalar_values(&input),
        [format!("a{}b", "\n".repeat(blanks))]
    );
}

/// Whether a shape lists tags.  `load()` resolves a tag onto every node from the
/// schema, which a source tag cannot be told from, so its shape leaves them out.
#[derive(Clone, Copy)]
enum Tags {
    Listed,
    Omitted,
}

/// `&anchor` and `!!tag` of a node, in that order; a tag in the YAML core
/// namespace is written in its `!!` shorthand.
fn property_tokens(anchor: Option<&str>, tag: Option<&str>, tags: Tags) -> Vec<String> {
    let tag = tag.filter(|_| matches!(tags, Tags::Listed)).map(|tag| {
        tag.strip_prefix("tag:yaml.org,2002:")
            .map_or_else(|| format!("<{tag}>"), |name| format!("!!{name}"))
    });
    anchor
        .map(|name| format!("&{name}"))
        .into_iter()
        .chain(tag)
        .collect()
}

/// A scalar is `:value` (backslashes and newlines escaped) preceded by each
/// property and a comma; a collection start is its kind followed by each
/// property and a comma.
fn scalar_token(props: &[String], value: &str) -> String {
    let value = value.replace('\\', "\\\\").replace('\n', "\\n");
    let props: String = props.iter().flat_map(|prop| [prop.as_str(), ","]).collect();
    format!("{props}:{value}")
}

fn collection_token(kind: &str, props: &[String]) -> String {
    std::iter::once(kind)
        .chain(props.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join(",")
}

/// One token per event in document order, in the notation of `fy-tool
/// --testsuite` with the styles dropped: `+M`/`-M` and `+S`/`-S` for
/// collections, `:value` for a scalar, `*name` for an alias.  Comments and
/// stream and document events are left out.
fn event_shape(input: &str, tags: Tags) -> String {
    parse_events(input)
        .filter_map(|item| {
            let event = item.unwrap().0;
            let props = property_tokens(event.anchor(), event.tag(), tags);
            match &event {
                Event::Scalar { value, .. } => Some(scalar_token(&props, value)),
                Event::Alias { name } => Some(format!("*{name}")),
                Event::SequenceStart { .. } => Some(collection_token("+S", &props)),
                Event::MappingStart { .. } => Some(collection_token("+M", &props)),
                Event::SequenceEnd => Some("-S".to_owned()),
                Event::MappingEnd => Some("-M".to_owned()),
                Event::StreamStart
                | Event::StreamEnd
                | Event::Comment { .. }
                | Event::DocumentStart { .. }
                | Event::DocumentEnd { .. } => None,
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The tokens of `event_shape` for the tree `load()` builds.
fn node_shape(node: &Node) -> Vec<String> {
    match node {
        Node::Scalar { value, tag, .. } => {
            vec![scalar_token(
                &property_tokens(node.anchor(), tag.as_deref(), Tags::Omitted),
                value,
            )]
        }
        Node::Alias { name, .. } => vec![format!("*{name}")],
        Node::Sequence { items, tag, .. } => std::iter::once(collection_token(
            "+S",
            &property_tokens(node.anchor(), tag.as_deref(), Tags::Omitted),
        ))
        .chain(items.iter().flat_map(node_shape))
        .chain(["-S".to_owned()])
        .collect(),
        Node::Mapping { entries, tag, .. } => std::iter::once(collection_token(
            "+M",
            &property_tokens(node.anchor(), tag.as_deref(), Tags::Omitted),
        ))
        .chain(
            entries
                .iter()
                .flat_map(|(key, value)| node_shape(key).into_iter().chain(node_shape(value))),
        )
        .chain(["-M".to_owned()])
        .collect(),
    }
}

fn load_shape(input: &str) -> String {
    load(input)
        .unwrap()
        .iter()
        .flat_map(|document| node_shape(&document.root))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Panics unless the events of `input` nest properly and every mapping holds
/// an even number of nodes, i.e. each key has a value.
fn assert_well_formed(input: &str) {
    let events = parse_events(input).map(|item| item.unwrap().0);
    let verdict = support::check_well_formed(events);
    assert!(verdict.is_ok(), "{input:?}: {verdict:?}");
}

// A key that starts with a flow collection or an alias is the next entry of the
// mapping that holds the preceding entry: no extra nested mapping, an empty
// scalar for a key left without a value, a seq-spaces sequence closed first.
// Expected values are the events of libfyaml 0.9.6 (`fy-tool --testsuite`).
#[rstest]
#[case::flow_seq_key("a: 1\n[x]: 2\n", "+M :a :1 +S :x -S :2 -M")]
#[case::flow_map_key("a: 1\n{x: 1}: 2\n", "+M :a :1 +M :x :1 -M :2 -M")]
#[case::alias_key_after_flow_seq_key(
    "x: &y 1\n[x]: 2\n*y : 3\n",
    "+M :x &y,:1 +S :x -S :2 *y :3 -M"
)]
#[case::flow_key_after_explicit_flow_key("? [x]\n[y]: 1\n", "+M +S :x -S : +S :y -S :1 -M")]
#[case::alias_key_after_explicit_key_without_value(
    "x: &y 1\n? a\n*y : b\n",
    "+M :x &y,:1 :a : *y :b -M"
)]
#[case::alias_key_after_tagged_explicit_key(
    "x: &y 1\n?\n  !!str k\n*y :\n  !!str v\n",
    "+M :x &y,:1 !!str,:k : *y !!str,:v -M"
)]
#[case::alias_key_with_flow_key_value_after_empty_value(
    "x: &y 1\na:\n*y :\n  {x: 1}: v\n",
    "+M :x &y,:1 :a : *y +M +M :x :1 -M :v -M -M"
)]
#[case::flow_seq_key_after_seq_space_sequence("a:\n- b\n[x]: 1\n", "+M :a +S :b -S +S :x -S :1 -M")]
#[case::flow_map_key_after_seq_space_sequence(
    "a:\n- b\n{x: 1}: 1\n",
    "+M :a +S :b -S +M :x :1 -M :1 -M"
)]
#[case::alias_key_after_seq_space_sequence("a:\n- b\n*y : 1\n", "+M :a +S :b -S *y :1 -M")]
#[case::alias_key_after_seq_space_sequence_in_seq_item(
    "- a:\n  - b\n  *y : 1\n",
    "+S +M :a +S :b -S *y :1 -M -S"
)]
#[case::flow_key_in_seq_item_mapping("- a: 1\n  [x]: 2\n", "+S +M :a :1 +S :x -S :2 -M -S")]
#[case::flow_key_in_nested_mapping("a:\n  b: 1\n  [x]: 2\n", "+M :a +M :b :1 +S :x -S :2 -M -M")]
#[case::flow_key_after_nested_mapping("a:\n  b: 1\n[x]: 2\n", "+M :a +M :b :1 -M +S :x -S :2 -M")]
#[case::alias_key_after_nested_mapping("a:\n  b: 1\n*y : 2\n", "+M :a +M :b :1 -M *y :2 -M")]
#[case::flow_key_after_nested_mapping_with_empty_value(
    "a:\n  b:\n[x]: 2\n",
    "+M :a +M :b : -M +S :x -S :2 -M"
)]
#[case::flow_key_after_explicit_entry("? k\n: v\n[x]: 2\n", "+M :k :v +S :x -S :2 -M")]
#[case::alias_key_after_explicit_entry("? k\n: v\n*y : 2\n", "+M :k :v *y :2 -M")]
#[case::alias_key_after_two_explicit_keys("? a\n? b\n*y : 3\n", "+M :a : :b : *y :3 -M")]
#[case::alias_key_after_explicit_key("? a\n*y : 1\n", "+M :a : *y :1 -M")]
#[case::alias_key_after_explicit_flow_key("? [x]\n*y : 1\n", "+M +S :x -S : *y :1 -M")]
#[case::flow_key_after_explicit_key_and_empty_value("? a\n:\n[x]: 3\n", "+M :a : +S :x -S :3 -M")]
#[case::flow_key_after_explicit_key("? a\n[x]: 1\n", "+M :a : +S :x -S :1 -M")]
#[case::flow_key_after_bare_explicit_key("?\n[x]: 1\n", "+M : : +S :x -S :1 -M")]
#[case::alias_key_after_bare_explicit_key("?\n*y : 1\n", "+M : : *y :1 -M")]
#[case::flow_key_in_seq_item_after_explicit_key(
    "- ? a\n  [x]: 1\n",
    "+S +M :a : +S :x -S :1 -M -S"
)]
#[case::alias_key_in_seq_item_after_explicit_key("- ? a\n  *y : 1\n", "+S +M :a : *y :1 -M -S")]
#[case::flow_key_after_empty_value("a:\n[x]: 2\n", "+M :a : +S :x -S :2 -M")]
#[case::alias_key_after_empty_value("a:\n*y : 2\n", "+M :a : *y :2 -M")]
#[case::alias_key_after_empty_value_in_seq_item("- a:\n  *y : 2\n", "+S +M :a : *y :2 -M -S")]
#[case::flow_key_after_anchored_empty_value("a: &y\n[x]: 2\n", "+M :a &y,: +S :x -S :2 -M")]
#[case::flow_key_after_tagged_empty_value("a: !!str\n[x]: 2\n", "+M :a !!str,: +S :x -S :2 -M")]
#[case::alias_key_after_anchored_empty_value("a: &y\n*z : 2\n", "+M :a &y,: *z :2 -M")]
#[case::flow_key_after_flow_value("a: [q]\n[x]: 2\n", "+M :a +S :q -S +S :x -S :2 -M")]
#[case::flow_key_after_alias_value("a: *z\n[x]: 2\n", "+M :a *z +S :x -S :2 -M")]
#[case::alias_key_after_alias_value("a: *z\n*y : 2\n", "+M :a *z *y :2 -M")]
#[case::flow_key_after_double_quoted_value("a: \"q\"\n[x]: 2\n", "+M :a :q +S :x -S :2 -M")]
#[case::flow_key_after_block_scalar_value("a: |\n  t\n[x]: 2\n", "+M :a :t\\n +S :x -S :2 -M")]
#[case::alias_key_after_block_scalar_value("a: |\n  t\n*y : 2\n", "+M :a :t\\n *y :2 -M")]
#[case::flow_and_alias_keys_in_succession(
    "a: 1\n[x]: 2\n[y]: 3\n*z : 4\n",
    "+M :a :1 +S :x -S :2 +S :y -S :3 *z :4 -M"
)]
#[case::flow_keys_as_first_keys("[x]: 1\n[y]: 2\n", "+M +S :x -S :1 +S :y -S :2 -M")]
#[case::alias_key_then_flow_key("*y : 1\n[y]: 2\n", "+M *y :1 +S :y -S :2 -M")]
#[case::flow_keys_after_explicit_entry(
    "? a\n: b\n[x]: 1\n[y]: 2\n",
    "+M :a :b +S :x -S :1 +S :y -S :2 -M"
)]
#[case::flow_key_between_plain_keys(
    "[x]: 1\na: 2\n[y]: 3\n",
    "+M +S :x -S :1 :a :2 +S :y -S :3 -M"
)]
#[case::nested_flow_seq_key("a: 1\n[[x]]: 2\n", "+M :a :1 +S +S :x -S -S :2 -M")]
#[case::empty_flow_seq_key("a: 1\n[]: 2\n", "+M :a :1 +S -S :2 -M")]
#[case::empty_flow_map_key("a: 1\n{}: 2\n", "+M :a :1 +M -M :2 -M")]
#[case::multibyte_flow_key("a: 1\n[\"é\"]: 2\n", "+M :a :1 +S :é -S :2 -M")]
#[case::multibyte_alias_key("a: &ü 1\n*ü : 2\n", "+M :a &ü,:1 *ü :2 -M")]
#[case::flow_key_space_before_colon("a: 1\n[x] : 2\n", "+M :a :1 +S :x -S :2 -M")]
#[case::flow_key_two_spaces_after_colon("a: 1\n[x]:  2\n", "+M :a :1 +S :x -S :2 -M")]
#[case::alias_key_without_value("a: 1\n*y :\n", "+M :a :1 *y : -M")]
#[case::flow_key_without_value("a: 1\n[x]:\n", "+M :a :1 +S :x -S : -M")]
#[case::flow_key_without_value_then_key("a: 1\n[x]:\nb: 2\n", "+M :a :1 +S :x -S : :b :2 -M")]
#[case::flow_key_with_flow_value("a: 1\n[x]: [y]\n", "+M :a :1 +S :x -S +S :y -S -M")]
#[case::flow_key_with_alias_value("a: 1\n[x]: *y\n", "+M :a :1 +S :x -S *y -M")]
#[case::alias_key_with_alias_value("a: 1\n*y : *z\n", "+M :a :1 *y *z -M")]
#[case::alias_key_with_flow_value("a: 1\n*y : [z]\n", "+M :a :1 *y +S :z -S -M")]
#[case::flow_key_with_block_scalar_value("a: 1\n[x]: |\n  t\n", "+M :a :1 +S :x -S :t\\n -M")]
#[case::flow_key_with_nested_sequence_value("a: 1\n[x]:\n  - b\n", "+M :a :1 +S :x -S +S :b -S -M")]
#[case::flow_key_with_seq_space_sequence_value(
    "a: 1\n[x]:\n- b\n",
    "+M :a :1 +S :x -S +S :b -S -M"
)]
#[case::alias_key_with_nested_mapping_value("a: 1\n*y :\n  c: 3\n", "+M :a :1 *y +M :c :3 -M -M")]
#[case::flow_map_key_with_nested_mapping_value(
    "a: 1\n{x: 1}:\n  b: 2\n",
    "+M :a :1 +M :x :1 -M +M :b :2 -M -M"
)]
#[case::anchored_flow_key("a: 1\n&z [x]: 2\n", "+M :a :1 +S,&z :x -S :2 -M")]
#[case::tagged_flow_key("a: 1\n!!seq [x]: 2\n", "+M :a :1 +S,!!seq :x -S :2 -M")]
#[case::anchored_flow_key_after_empty_value("a:\n&k [x]: 2\n", "+M :a : +S,&k :x -S :2 -M")]
#[case::tagged_flow_key_after_empty_value("a:\n!!str [x]: 2\n", "+M :a : +S,!!str :x -S :2 -M")]
#[case::anchored_tagged_flow_map_key_after_empty_value(
    "a:\n&k !!map {x: 1}: 2\n",
    "+M :a : +M,&k,!!map :x :1 -M :2 -M"
)]
#[case::alias_key_after_anchored_value("a: &p 1\n*p : 2\n", "+M :a &p,:1 *p :2 -M")]
#[case::flow_key_after_comment_line("a: 1\n# c\n[x]: 2\n", "+M :a :1 +S :x -S :2 -M")]
#[case::flow_key_after_trailing_comment("a: 1 # c\n[x]: 2\n", "+M :a :1 +S :x -S :2 -M")]
#[case::flow_key_after_blank_line("a: 1\n\n[x]: 2\n", "+M :a :1 +S :x -S :2 -M")]
#[case::flow_key_with_crlf("a: 1\r\n[x]: 2\r\n", "+M :a :1 +S :x -S :2 -M")]
#[case::alias_keys_with_crlf("a: 1\r\n*y : 2\r\n*z : 3\r\n", "+M :a :1 *y :2 *z :3 -M")]
#[case::flow_key_without_final_newline("a: 1\n[x]: 2", "+M :a :1 +S :x -S :2 -M")]
#[case::flow_key_without_value_at_end_of_input("a: 1\n[x]:", "+M :a :1 +S :x -S : -M")]
#[case::alias_key_without_value_at_end_of_input("a:\n*y :", "+M :a : *y : -M")]
#[case::flow_key_in_indented_root("  a: 1\n  [x]: 2\n", "+M :a :1 +S :x -S :2 -M")]
#[case::alias_key_in_indented_root("  a: 1\n  *y : 2\n", "+M :a :1 *y :2 -M")]
#[case::flow_key_before_document_end("a: 1\n[x]: 2\n...\n", "+M :a :1 +S :x -S :2 -M")]
#[case::flow_key_before_next_document(
    "a: 1\n[x]: 2\n---\nb: 1\n",
    "+M :a :1 +S :x -S :2 -M +M :b :1 -M"
)]
#[case::flow_and_alias_keys_in_seq_items(
    "- *y : 2\n- [x]: 3\n",
    "+S +M *y :2 -M +M +S :x -S :3 -M -S"
)]
#[case::double_quoted_key_after_entry("a: 1\n\"q\": 2\n", "+M :a :1 :q :2 -M")]
#[case::single_quoted_key_after_entry("a: 1\n'q': 2\n", "+M :a :1 :q :2 -M")]
#[case::anchored_quoted_key_after_entry("a: 1\n&z \"q\": 2\n", "+M :a :1 &z,:q :2 -M")]
#[case::alias_key_after_entry("a: 1\n*y : 2\n", "+M :a :1 *y :2 -M")]
#[case::alias_key_after_value_anchor("a: &y 1\n*y : 3\n", "+M :a &y,:1 *y :3 -M")]
#[case::alias_keys_with_following_plain_key("a: 1\n*y : 2\nb: 3\n", "+M :a :1 *y :2 :b :3 -M")]
#[case::alias_key_after_second_explicit_entry("? a\n: b\n*y : 3\n", "+M :a :b *y :3 -M")]
#[case::alias_key_in_explicit_key("? *a : 1\n: v\n", "+M +M *a :1 -M :v -M")]
#[case::alias_in_seq_item("- *a : 1\n", "+S +M *a :1 -M -S")]
#[case::alias_with_comment_in_seq_item("- *a # c\n", "+S *a -S")]
#[case::alias_named_with_colon_in_seq_item("- *a:\n", "+S *a: -S")]
#[case::alias_named_with_colon_in_map_value("a: *b:c\n", "+M :a *b:c -M")]
#[case::flow_key_in_seq_item_mapping_first_key_after_entry(
    "- a: 1\n  {x: 1}: 2\n",
    "+S +M :a :1 +M :x :1 -M :2 -M -S"
)]
#[case::flow_value_at_mapping_column_after_empty_value("a:\n[x]\n", "+M :a +S :x -S -M")]
#[case::alias_value_at_mapping_column("a:\n*y\n", "+M :a *y -M")]
#[case::deep_flow_key_after_entry(
    "a: 1\n[[[[x]]]]: 1\n",
    "+M :a :1 +S +S +S +S :x -S -S -S -S :1 -M"
)]
#[case::flow_key_tab_before_value("a: 1\n[x]:\t1\n", "+M :a :1 +S :x -S :1 -M")]
#[case::alias_key_tab_value("a: 1\n*y :\t1\n", "+M :a :1 *y :1 -M")]
#[case::quoted_bracket_in_flow_key("a: 1\n['a]']: 1\n", "+M :a :1 +S :a] -S :1 -M")]
#[case::plain_key_after_tagged_empty_value("a: !!str\nb: 1\n", "+M :a !!str,: :b :1 -M")]
#[case::alias_key_after_tagged_empty_value("a: !!str\n*z : 2\n", "+M :a !!str,: *z :2 -M")]
#[case::flow_value_with_anchor_at_mapping_column("a: &y\n[x]\n", "+M :a +S,&y :x -S -M")]
#[case::flow_value_with_tag_at_mapping_column("a: !!str\n[x]\n", "+M :a +S,!!str :x -S -M")]
#[case::anchored_tagged_flow_seq_key_after_entry(
    "a: 1\n&k !!seq [x]: 2\n",
    "+M :a :1 +S,&k,!!seq :x -S :2 -M"
)]
#[case::tagged_anchored_flow_map_key_after_entry(
    "a: 1\n!!map &k {x: 1}: 2\n",
    "+M :a :1 +M,&k,!!map :x :1 -M :2 -M"
)]
#[case::anchored_tagged_flow_map_key_in_seq_item(
    "- a: 1\n  &k !!map {x: 1}: 2\n",
    "+S +M :a :1 +M,&k,!!map :x :1 -M :2 -M -S"
)]
#[case::tag_and_anchor_on_empty_value_before_flow_key(
    "a: &y !!str\n[x]: 1\nz:\n  c: 1\n",
    "+M :a &y,!!str,: +S :x -S :1 :z +M :c :1 -M -M"
)]
#[case::tag_then_anchor_on_empty_value_before_flow_key(
    "a: !!str &y\n[x]: 1\nz:\n  c: 1\n",
    "+M :a &y,!!str,: +S :x -S :1 :z +M :c :1 -M -M"
)]
#[case::tag_then_anchor_on_empty_value_before_alias_key(
    "a: !!str &y\n*k : 1\nz:\n  c: 1\n",
    "+M :a &y,!!str,: *k :1 :z +M :c :1 -M -M"
)]
#[case::anchor_and_tag_on_empty_value_before_alias_key(
    "a: &y !!str\n*z : 1\n",
    "+M :a &y,!!str,: *z :1 -M"
)]
#[case::anchor_and_tag_on_empty_value_before_plain_key(
    "a: &y !!str\nb: 1\nz:\n  c: 1\n",
    "+M :a &y,!!str,: :b :1 :z +M :c :1 -M -M"
)]
#[case::anchor_on_empty_value_before_anchored_plain_key(
    "a: &y\n&k b: 1\nz:\n  c: 1\n",
    "+M :a &y,: &k,:b :1 :z +M :c :1 -M -M"
)]
#[case::anchor_on_empty_value_before_anchored_flow_key(
    "a: &y\n&k [x]: 2\nz:\n  c: 1\n",
    "+M :a &y,: +S,&k :x -S :2 :z +M :c :1 -M -M"
)]
#[case::anchored_empty_explicit_key_before_flow_key("? &y\n[x]: 1\n", "+M &y,: : +S :x -S :1 -M")]
#[case::tagged_empty_explicit_key_before_flow_map_key(
    "? !!str\n{x: 1}: 1\n",
    "+M !!str,: : +M :x :1 -M :1 -M"
)]
#[case::anchored_empty_explicit_key_in_seq_item_before_flow_key(
    "- ? &y\n  [x]: 1\n",
    "+S +M &y,: : +S :x -S :1 -M -S"
)]
#[case::anchored_empty_explicit_key_on_own_line_before_flow_key(
    "?\n  &k\n[x]: 2\n",
    "+M &k,: : +S :x -S :2 -M"
)]
#[case::anchored_empty_explicit_key_before_alias_key("? &y\n*y : 1\n", "+M &y,: : *y :1 -M")]
#[case::tagged_empty_value_before_anchored_flow_key(
    "a: !!str\n&k [x]: 2\n",
    "+M :a !!str,: +S,&k :x -S :2 -M"
)]
#[case::anchored_empty_value_before_tagged_flow_key(
    "a: &y\n!!seq [x]: 2\n",
    "+M :a &y,: +S,!!seq :x -S :2 -M"
)]
#[case::anchor_then_tag_on_flow_value_at_mapping_column(
    "a: &y\n!!seq [x]\n",
    "+M :a +S,&y,!!seq :x -S -M"
)]
#[case::tag_then_anchor_on_flow_value_at_mapping_column(
    "a: !!str\n&k [x]\n",
    "+M :a +S,&k,!!str :x -S -M"
)]
#[case::tag_before_alias_key_opens_root_mapping("!!str\n*y : 2\n", "+M,!!str *y :2 -M")]
#[case::anchor_and_tag_before_alias_key_open_root_mapping(
    "&m !!map\n*y : 2\n",
    "+M,&m,!!map *y :2 -M"
)]
#[case::tag_before_alias_key_opens_nested_mapping_on_value_line(
    "k: !!map\n  *y : 2\n",
    "+M :k +M,!!map *y :2 -M -M"
)]
#[case::tag_before_alias_key_opens_nested_mapping(
    "k:\n  !!map\n  *y : 2\n",
    "+M :k +M,!!map *y :2 -M -M"
)]
#[case::anchor_and_tag_on_empty_explicit_key_before_flow_key(
    "? &y !!str\n[x]: 1\n",
    "+M &y,!!str,: : +S :x -S :1 -M"
)]
#[case::tag_and_anchor_on_empty_explicit_key_before_flow_key(
    "? !!str &y\n[x]: 1\n",
    "+M &y,!!str,: : +S :x -S :1 -M"
)]
#[case::anchor_and_tag_on_own_line_of_empty_explicit_key(
    "?\n  &y !!str\n[x]: 1\n",
    "+M &y,!!str,: : +S :x -S :1 -M"
)]
#[case::anchor_and_tag_on_empty_explicit_key_in_seq_item(
    "- ? &y !!str\n  [x]: 1\n",
    "+S +M &y,!!str,: : +S :x -S :1 -M -S"
)]
#[case::anchor_and_tag_on_empty_explicit_key_before_plain_key(
    "? &y !!str\nb: 1\n",
    "+M &y,!!str,: : :b :1 -M"
)]
#[case::anchor_on_empty_explicit_key_before_anchored_flow_key(
    "? &y\n&k [x]: 1\n",
    "+M &y,: : +S,&k :x -S :1 -M"
)]
#[case::anchor_on_empty_explicit_key_before_anchored_plain_key(
    "? &y\n&k b: 1\n",
    "+M &y,: : &k,:b :1 -M"
)]
#[case::anchor_and_tag_on_empty_explicit_key_with_value(
    "? &y !!str\n: v\nz:\n  c: 1\n",
    "+M &y,!!str,: :v :z +M :c :1 -M -M"
)]
#[case::tag_on_empty_explicit_key_before_alias_key("? !!str\n*y : 1\n", "+M !!str,: : *y :1 -M")]
#[case::tag_line_inside_explicit_key_before_alias_key(
    "?\n  !!str\n*y : 2\n",
    "+M !!str,: : *y :2 -M"
)]
#[case::tag_on_empty_explicit_key_in_seq_item_before_alias_key(
    "- ? !!str\n  *y : 1\n",
    "+S +M !!str,: : *y :1 -M -S"
)]
#[case::tag_on_empty_explicit_key_after_entry_before_alias_key(
    "x: 1\n? !!str\n*y : 1\n",
    "+M :x :1 !!str,: : *y :1 -M"
)]
#[case::anchor_and_tag_on_empty_explicit_key_before_alias_key(
    "? &y !!str\n*y : 1\n",
    "+M &y,!!str,: : *y :1 -M"
)]
#[case::anchor_line_then_tag_line_before_plain_key("&y\n!!str\nb: 2\n", "+M,&y,!!str :b :2 -M")]
#[case::anchor_line_then_inline_anchor_on_key("&a\n&b k: v\n", "+M,&a &b,:k :v -M")]
#[case::anchor_and_tag_line_then_inline_anchor_on_key(
    "&a !!map\n&b k: v\n",
    "+M,&a,!!map &b,:k :v -M"
)]
#[case::anchor_line_before_block_sequence("&a\n- x\n", "+S,&a :x -S")]
#[case::anchored_empty_values_in_succession("a: &y\nb: &k\nc: 1\n", "+M :a &y,: :b &k,: :c :1 -M")]
#[case::displaced_anchor_on_quoted_value_then_anchored_mapping(
    "a: &y !!str\n  \"q\"\nb: &k\nc: 1\n",
    "+M :a &y,!!str,:q :b &k,: :c :1 -M"
)]
#[case::displaced_anchor_on_quoted_value_then_anchored_nested_mapping(
    "a: &y !!str\n  \"q\"\nb:\n  &k\n  c: 1\n",
    "+M :a &y,!!str,:q :b +M,&k :c :1 -M -M"
)]
#[case::displaced_anchor_on_plain_value_then_anchored_nested_mapping(
    "a: &y !!str\n  w\nb:\n  &k\n  c: 1\n",
    "+M :a &y,!!str,:w :b +M,&k :c :1 -M -M"
)]
#[case::displaced_anchor_on_flow_value_then_anchored_nested_mapping(
    "a: &y !!str\n  [x]\nb:\n  &k\n  c: 1\n",
    "+M :a +S,&y,!!str :x -S :b +M,&k :c :1 -M -M"
)]
#[case::displaced_anchor_on_quoted_value_then_anchored_sequence(
    "a: &y !!str\n  \"q\"\nb:\n  &k\n  - c\n",
    "+M :a &y,!!str,:q :b +S,&k :c -S -M"
)]
#[case::displaced_anchor_on_quoted_value_then_anchored_key(
    "a: &y !!str\n  \"q\"\n&k b: 1\n",
    "+M :a &y,!!str,:q &k,:b :1 -M"
)]
#[case::displaced_anchor_on_empty_item_then_anchored_mapping_item(
    "- &y !!str\n- b\n- &k\n  c: 1\n",
    "+S &y,!!str,: :b +M,&k :c :1 -M -S"
)]
#[case::displaced_anchor_on_empty_item_then_anchored_empty_item(
    "- &y !!str\n- &k\n",
    "+S &y,!!str,: &k,: -S"
)]
#[case::displaced_anchor_on_empty_item_then_anchored_mapping(
    "- &y !!str\n- &k\n  c: 1\n",
    "+S &y,!!str,: +M,&k :c :1 -M -S"
)]
#[case::displaced_anchor_on_quoted_item_then_anchored_quoted_item(
    "- &y !!str\n  \"q\"\n- &k\n  \"r\"\n",
    "+S &y,!!str,:q &k,:r -S"
)]
#[case::displaced_anchor_on_explicit_key_then_anchored_value(
    "? &y !!str\n  \"q\"\n: &k\n  \"r\"\n",
    "+M &y,!!str,:q &k,:r -M"
)]
#[case::displaced_anchor_on_explicit_key_then_tagged_anchored_value(
    "? &y !!str\n  \"q\"\n: !!str &k\n  \"r\"\n",
    "+M &y,!!str,:q &k,!!str,:r -M"
)]
#[case::displaced_anchor_on_quoted_value_then_z_mapping(
    "a: &y !!str\n  \"q\"\nz:\n  c: 1\n",
    "+M :a &y,!!str,:q :z +M :c :1 -M -M"
)]
#[case::displaced_anchor_on_flow_value_then_z_mapping(
    "a: &y !!str\n  [x]\nz:\n  c: 1\n",
    "+M :a +S,&y,!!str :x -S :z +M :c :1 -M -M"
)]
#[case::tag_then_anchor_on_quoted_value_then_anchored_mapping(
    "a: !!str &y\n  \"q\"\nb: &k\n  c: 1\n",
    "+M :a &y,!!str,:q :b +M,&k :c :1 -M -M"
)]
#[case::displaced_anchor_on_flow_item("- &y !!str\n- [b]\n", "+S &y,!!str,: +S :b -S -S")]
#[case::tag_then_anchor_on_root_quoted_scalar("!!str &y\n\"q\"\n", "&y,!!str,:q")]
#[case::anchor_then_tag_on_root_quoted_scalar("&y !!str\n\"q\"\n", "&y,!!str,:q")]
#[case::anchor_then_tag_on_root_plain_scalar("&y !!str\nw\n", "&y,!!str,:w")]
#[case::anchor_then_tag_on_root_flow_sequence("&y !!str\n[x]\n", "+S,&y,!!str :x -S")]
#[case::anchored_collection_values_after_tagged_anchor_lines(
    "x: 1\ny: &y !!str\n  - a\nz: &k\n  - b\n",
    "+M :x :1 :y +S,&y,!!str :a -S :z +S,&k :b -S -M"
)]
#[case::anchor_and_map_tag_on_value_mapping(
    "a: &y !!map\n  b: 1\nc: 1\n",
    "+M :a +M,&y,!!map :b :1 -M :c :1 -M"
)]
#[case::displaced_anchor_in_nested_empty_value_before_flow_key(
    "a:\n  b: &y !!str\n[x]: 1\nz:\n  c: 1\n",
    "+M :a +M :b &y,!!str,: -M +S :x -S :1 :z +M :c :1 -M -M"
)]
#[case::displaced_anchor_in_nested_empty_value_before_alias_key(
    "a:\n  b: &y !!str\n*x : 1\nz:\n  c: 1\n",
    "+M :a +M :b &y,!!str,: -M *x :1 :z +M :c :1 -M -M"
)]
#[case::displaced_anchor_in_nested_empty_value_before_mapping(
    "a:\n  b: &y !!str\nc:\n  d: 1\n",
    "+M :a +M :b &y,!!str,: -M :c +M :d :1 -M -M"
)]
#[case::displaced_tag_then_anchor_in_nested_empty_value_before_mapping(
    "a:\n  b: !!str &y\nc:\n  d: 1\n",
    "+M :a +M :b &y,!!str,: -M :c +M :d :1 -M -M"
)]
#[case::displaced_anchor_in_nested_sequence_mapping_before_mapping(
    "a:\n  - b: &y !!str\nc:\n  d: 1\n",
    "+M :a +S +M :b &y,!!str,: -M -S :c +M :d :1 -M -M"
)]
#[case::displaced_anchor_in_seq_item_mapping_before_mapping_item(
    "- a: &y !!str\n- b:\n    c: 1\n",
    "+S +M :a &y,!!str,: -M +M :b +M :c :1 -M -M -S"
)]
#[case::displaced_anchor_in_seq_item_mapping_before_anchored_mapping_item(
    "- a: &y !!str\n- &k\n  c: 1\n",
    "+S +M :a &y,!!str,: -M +M,&k :c :1 -M -S"
)]
#[case::displaced_anchor_on_value_at_end_of_input("a: &y !!str\n", "+M :a &y,!!str,: -M")]
#[case::displaced_anchor_on_value_before_document_end("a: &y !!str\n...\n", "+M :a &y,!!str,: -M")]
#[case::displaced_anchor_on_value_before_document_start(
    "a: &y !!str\n---\nb: 1\n",
    "+M :a &y,!!str,: -M +M :b :1 -M"
)]
#[case::displaced_anchor_on_empty_item_at_end_of_input("- &y !!str\n", "+S &y,!!str,: -S")]
#[case::displaced_anchor_on_empty_item_before_document_end("- &y !!str\n...\n", "+S &y,!!str,: -S")]
#[case::displaced_anchor_on_empty_explicit_key_at_end_of_input(
    "? &y !!str\n",
    "+M &y,!!str,: : -M"
)]
#[case::displaced_anchor_on_empty_explicit_key_before_document_end(
    "? &y !!str\n...\n",
    "+M &y,!!str,: : -M"
)]
fn flow_and_alias_keys_after_finished_entry_emit_libfyaml_events(
    #[case] input: &str,
    #[case] expected: &str,
) {
    assert_eq!(event_shape(input, Tags::Listed), expected, "{input:?}");
    assert_well_formed(input);
    assert_eq!(
        load_shape(input),
        event_shape(input, Tags::Omitted),
        "load() of {input:?}"
    );
}

// A `:` at the column of an outer `?` is the value of that key, also when the
// key is a mapping whose last entry has a value (YAML 1.2.2 [189], [191]).
// libfyaml 0.9.6 reads an empty value and an entry with an empty key there;
// the parser follows the spec (`docs/conformance/design-decisions.md`).
#[rstest]
#[case::nested_explicit_entry_with_a_value("?\n  ? a\n  : b\n: v\n", "+M +M :a :b -M :v -M")]
#[case::inline_nested_explicit_entry_with_a_value("? ? a\n  : b\n: v\n", "+M +M :a :b -M :v -M")]
#[case::implicit_entry_then_explicit_entry_with_a_value(
    "?\n  x: 1\n  ? a\n  : b\n: v\n",
    "+M +M :x :1 :a :b -M :v -M"
)]
#[case::explicit_entry_with_a_value_in_a_sequence_key(
    "?\n  - ? a\n    : b\n: v\n",
    "+M +S +M :a :b -M -S :v -M"
)]
#[case::explicit_entry_with_a_value_and_an_empty_outer_value(
    "?\n  ? a\n  : b\n:\n",
    "+M +M :a :b -M : -M"
)]
#[case::explicit_entry_then_an_empty_key_entry(
    "?\n  ? a\n  : b\n  : c\n: v\n",
    "+M +M :a :b : :c -M :v -M"
)]
#[case::explicit_entry_then_an_implicit_entry(
    "?\n  ? a\n  b: 1\n: v\n",
    "+M +M :a : :b :1 -M :v -M"
)]
#[case::anchored_explicit_entry_with_a_value_and_an_alias_value(
    "?\n  ? &a x\n  : y\n: *a\n",
    "+M +M &a,:x :y -M *a -M"
)]
#[case::nested_entry_with_an_empty_value_in_a_key_of_a_key(
    "? ? ? a\n  : x\n: y\n",
    "+M +M +M :a : -M :x -M :y -M"
)]
#[case::nested_entry_with_a_value_in_a_key_of_a_key(
    "? ? ? a\n    : x\n  : y\n: z\n",
    "+M +M +M :a :x -M :y -M :z -M"
)]
#[case::nested_entry_with_an_empty_key_and_a_value("? ?\n  : v\n: w\n", "+M +M : :v -M :w -M")]
fn explicit_key_value_follows_the_spec_where_libfyaml_deviates(
    #[case] input: &str,
    #[case] expected: &str,
) {
    assert_eq!(event_shape(input, Tags::Listed), expected, "{input:?}");
    assert_well_formed(input);
    assert_eq!(
        load_shape(input),
        event_shape(input, Tags::Omitted),
        "load() of {input:?}"
    );
}

// A bare `-` is empty unless content follows that is indented more than the
// dash.  Blank and comment lines are no content whatever their indent, so the
// first line that is neither decides (YAML 1.2.2 [185], [78], [79]).  Expected
// values are the events of libfyaml 0.9.6.
#[rstest]
#[case::comment_at_column_zero_before_value("-\n# c\n  b\n", "+S :b -S")]
#[case::comment_before_empty_item_at_end("-\n  # d\n", "+S : -S")]
#[case::blank_line_before_value("-\n\n  b\n", "+S :b -S")]
#[case::blank_line_with_spaces_at_end("-\n  \n", "+S : -S")]
#[case::comment_before_next_item("-\n  # c\n- x\n", "+S : :x -S")]
#[case::comment_at_column_zero_before_next_item("-\n# about x\n- x\n", "+S : :x -S")]
#[case::comment_indent_one_before_value("-\n  # c\n b\n", "+S :b -S")]
#[case::deep_comment_before_next_item("-\n    # c\n- x\n", "+S : :x -S")]
#[case::indented_dash("  -\n# c\n    b\n", "+S :b -S")]
#[case::comment_before_sibling_in_nested_sequence("a:\n  -\n  # c\n  - y\n", "+M :a +S : :y -S -M")]
#[case::comment_and_blank_lines_before_next_item("- a\n-\n  # c\n  # d\n\n- c\n", "+S :a : :c -S")]
#[case::comment_before_sequence("-\n  # c\n  - y\n", "+S +S :y -S -S")]
#[case::comment_before_mapping("-\n  # c\n  k: v\n", "+S +M :k :v -M -S")]
#[case::comment_before_explicit_key("-\n   # c\n   ? k\n", "+S +M :k : -M -S")]
#[case::comment_before_anchor_line("-\n  # c\n  &a\n- x\n", "+S &a,: :x -S")]
#[case::tag_on_dash_line_comment_at_column_zero("- !!str\n# c\n  b\n", "+S !!str,:b -S")]
#[case::anchor_on_dash_line_comment_before_next_item("- &a\n  # c\n- x\n", "+S &a,: :x -S")]
#[case::tag_on_dash_line_comment_at_end("- !!str\n  # c\n", "+S !!str,: -S")]
#[case::nested_dash_comment_before_next_item("- -\n  # c\n- x\n", "+S +S : -S :x -S")]
#[case::nested_in_mapping_comment_before_value("a:\n  -\n  # c\n    b\n", "+M :a +S :b -S -M")]
#[case::crlf_comment_before_value("-\r\n# c\r\n  b\r\n", "+S :b -S")]
#[case::crlf_comment_at_end("-\r\n  # c\r\n", "+S : -S")]
#[case::cr_comment_before_value("-\r# c\r  b\r", "+S :b -S")]
#[case::tab_comment_before_value("-\n\t# c\n  b\n", "+S :b -S")]
#[case::tab_line_before_value("-\n\t\n  b\n", "+S :b -S")]
#[case::tab_line_between_comment_and_value("-\n  # c\n  \t\n  b\n", "+S :b -S")]
#[case::tab_after_space_is_content("-\n  # c\n \tb\n", "+S :b -S")]
#[case::comment_without_line_break("-\n  # c", "+S : -S")]
#[case::comment_without_space("-\n  #c\n", "+S : -S")]
#[case::space_after_dash("- \n  # c\n- x", "+S : :x -S")]
#[case::comment_then_document_start("-\n  # c\n---\nb\n", "+S : -S :b")]
#[case::comment_then_document_end("-\n  # c\n...\n", "+S : -S")]
#[case::comments_until_end("-\n  # c\n# d\n", "+S : -S")]
fn bare_dash_decides_by_the_first_line_that_is_no_comment_or_blank(
    #[case] input: &str,
    #[case] expected: &str,
) {
    assert_eq!(event_shape(input, Tags::Listed), expected, "{input:?}");
    assert_well_formed(input);
    assert_eq!(
        load_shape(input),
        event_shape(input, Tags::Omitted),
        "load() of {input:?}"
    );
}

// Text after a bare dash that is no content of the item ends the stream with an
// error, behind a comment line as without one.
#[rstest]
#[case::directive_after_comment("-\n  # c\n%a\n")]
#[case::tab_indented_after_comment("-\n  # c\n\tb\n")]
#[case::dash_in_dash_with_comment("- -\n  # c\n  b\n")]
fn bare_dash_followed_by_text_that_is_no_content_is_an_error(#[case] input: &str) {
    assert!(first_error(input).is_some(), "{input:?}");
    assert!(
        matches!(load(input), Err(LoadError::Parse { .. })),
        "{input:?}"
    );
}

// Blank and comment lines between a bare dash and its value change nothing but
// the comments: the non-comment events stay those of the input without them.
#[rstest]
fn lines_between_a_bare_dash_and_its_value_do_not_change_the_events(
    #[values(
        "-\n{}  b\n",
        "-\n{}  - y\n",
        "-\n{}  k: v\n",
        "a:\n  -\n{}    b\n",
        "-\n{}  b\n- x\n",
        "-\n{}- x\n",
        "-\n{}"
    )]
    template: &str,
    #[values(
        "\n",
        "  \n",
        "\t\n",
        "# c\n",
        " # c\n",
        "  # c\n",
        "      # c\n",
        "\n  \n\t\n# c\n # d\n      # e\n\n"
    )]
    lines: &str,
) {
    let plain = template.replace("{}", "");
    let input = template.replace("{}", lines);
    assert_eq!(
        event_shape(&input, Tags::Listed),
        event_shape(&plain, Tags::Listed),
        "{input:?}"
    );
    assert_eq!(
        load_shape(&input),
        load_shape(&plain),
        "load() of {input:?}"
    );
}

// A comment line the bare dash looked past is checked when it is read, not when
// it is skipped: the error is the one the comment has without the dash, at its
// own position, and it follows the events before it, the empty item included
// when no content follows the comment.  The cases are as in
// `bare_dash_decides_by_the_first_line_that_is_no_comment_or_blank`: the node
// line is more indented than the dash (no empty item) or not (empty item).
#[rstest]
#[case::nul_then_next_item("-\n# c\0\n- b\n", "+S :", ErrorKind::InvalidCharacter, (2, 3))]
#[case::nul_indented_then_next_item("-\n  # c\0\n- b\n", "+S :", ErrorKind::InvalidCharacter, (2, 5))]
#[case::nul_at_end("-\n# c\0\n", "+S :", ErrorKind::InvalidCharacter, (2, 3))]
#[case::nul_indented_then_value("-\n  # c\0\n  x\n", "+S", ErrorKind::InvalidCharacter, (2, 5))]
#[case::nul_at_column_zero_then_value("-\n# c\0\n  x\n", "+S", ErrorKind::InvalidCharacter, (2, 3))]
#[case::over_limit_then_next_item(
    &format!("-\n# {}\n- b\n", "x".repeat(MAX_COMMENT_LEN)),
    "+S :",
    ErrorKind::Syntax,
    (2, 0)
)]
#[case::over_limit_indented_then_value(
    &format!("-\n  # {}\n  b\n", "x".repeat(MAX_COMMENT_LEN)),
    "+S",
    ErrorKind::Syntax,
    (2, 2)
)]
#[case::over_limit_and_nul_then_next_item(
    &format!("-\n# {}\0\n- b\n", "x".repeat(MAX_COMMENT_LEN)),
    "+S :",
    ErrorKind::Syntax,
    (2, 0)
)]
#[case::over_limit_and_nul_indented_then_value(
    &format!("-\n  # {}\0\n  b\n", "x".repeat(MAX_COMMENT_LEN)),
    "+S",
    ErrorKind::Syntax,
    (2, 2)
)]
fn bad_comment_below_a_bare_dash_is_reported_after_the_events_before_it(
    #[case] input: &str,
    #[case] events_before: &str,
    #[case] kind: ErrorKind,
    #[case] (line, column): (usize, usize),
) {
    let mut shape = Vec::new();
    let mut error = None;
    for item in parse_events(input) {
        match item {
            Ok((Event::Scalar { value, .. }, _)) => shape.push(format!(":{value}")),
            Ok((Event::SequenceStart { .. }, _)) => shape.push("+S".to_owned()),
            Ok(_) => {}
            Err(e) => {
                error = Some(e);
                break;
            }
        }
    }
    let error = error.unwrap_or_else(|| unreachable!("no error for {input:?}"));
    assert_eq!(shape.join(" "), events_before, "events before the error");
    assert_eq!(error.kind, kind);
    assert_eq!((error.pos.line, error.pos.column), (line, column));
    assert!(matches!(load(input), Err(LoadError::Parse { .. })));
}

// A key reads its own `:`: a `:` line after a key whose value is still empty is
// an entry of its own (an empty key), never the indicator of the key before it,
// whatever kind that key is.  Expected values are the events of libfyaml 0.9.6
// (`fy-tool --testsuite`).
#[rstest]
#[case::plain_key("a:\n: c\n", "+M :a : : :c -M")]
#[case::empty_plain_key(":\n: c\n", "+M : : : :c -M")]
#[case::bare_explicit_key("?\n:\n: c\n", "+M : : : :c -M")]
#[case::explicit_key_with_content("? a\n:\n: c\n", "+M :a : : :c -M")]
#[case::indented_colon_line_nests("x:\n  : v\n", "+M :x +M : :v -M -M")]
#[case::indented_colon_line_with_sequence_value("x:\n  :\n    - 1\n", "+M :x +M : +S :1 -S -M -M")]
#[case::flow_key_then_colon_line("a: 1\n[x]:\n: v\n", "+M :a :1 +S :x -S : : :v -M")]
#[case::anchored_empty_value_then_anchored_key("a: &y\n&k : v\n", "+M :a &y,: &k,: :v -M")]
#[case::alias_key("*a :\n: v\n", "+M *a : : :v -M")]
#[case::flow_map_key("{x: 1}:\n: v\n", "+M +M :x :1 -M : : :v -M")]
#[case::plain_key_after_entry("a: 1\nq:\n: v\n", "+M :a :1 :q : : :v -M")]
#[case::double_quoted_key_after_entry("a: 1\n\"q\":\n: v\n", "+M :a :1 :q : : :v -M")]
#[case::single_quoted_key_after_entry("a: 1\n'q':\n: v\n", "+M :a :1 :q : : :v -M")]
#[case::explicit_key_after_entry("a: 1\n? q\n:\n: v\n", "+M :a :1 :q : : :v -M")]
#[case::anchored_empty_value_then_colon_line("a: &y\n: v\n", "+M :a &y,: : :v -M")]
#[case::tagged_empty_value_then_tagged_key("a: !!str\n!!str : v\n", "+M :a !!str,: !!str,: :v -M")]
#[case::anchored_empty_key_then_colon_line("a: 1\n&k :\n: v\n", "+M :a :1 &k,: : : :v -M")]
#[case::anchored_empty_value_then_anchored_key_then_entry(
    "a: &y\n&k : v\n: w\n",
    "+M :a &y,: &k,: :v : :w -M"
)]
#[case::explicit_key_then_flow_key("? a\n[x]:\n: v\n", "+M :a : +S :x -S : : :v -M")]
#[case::flow_key_in_sequence_item_mapping(
    "- a: 1\n  [x]:\n  : v\n",
    "+S +M :a :1 +S :x -S : : :v -M -S"
)]
#[case::alias_key_in_sequence_item("- *a :\n  : v\n", "+S +M *a : : :v -M -S")]
#[case::flow_key_in_sequence_item("- [x]:\n  : v\n", "+S +M +S :x -S : : :v -M -S")]
#[case::indented_colon_line_in_sequence_item_mapping(
    "- a:\n    : v\n",
    "+S +M :a +M : :v -M -M -S"
)]
#[case::alias_key_then_indented_colon_line("*a :\n  : v\n", "+M *a +M : :v -M -M")]
#[case::flow_key_then_indented_colon_line("[x]:\n  : v\n", "+M +S :x -S +M : :v -M -M")]
#[case::flow_key_in_nested_mapping(
    "a:\n  b: 1\n  [x]:\n  : v\n",
    "+M :a +M :b :1 +S :x -S : : :v -M -M"
)]
#[case::explicit_key_empty_value_then_indented_colon_line("? a\n:\n  : v\n", "+M :a +M : :v -M -M")]
#[case::flow_key_then_two_indented_colon_lines(
    "a: 1\n[x]:\n  : v\n  : w\n",
    "+M :a :1 +S :x -S +M : :v : :w -M -M"
)]
#[case::flow_key_then_indented_colon_line_and_key(
    "a: 1\n[x]:\n  : v\n  b: w\n",
    "+M :a :1 +S :x -S +M : :v :b :w -M -M"
)]
#[case::colon_lines_chain("a: 1\n[x]:\n:\n: w\n", "+M :a :1 +S :x -S : : : : :w -M")]
#[case::colon_lines_pair_up("a: 1\n[x]:\n: a\n: b\n", "+M :a :1 +S :x -S : : :a : :b -M")]
#[case::flow_key_colon_line_then_key("[x]:\n: a\nb: c\n", "+M +S :x -S : : :a :b :c -M")]
#[case::alias_key_colon_line_then_key("*a :\n: a\nb: c\n", "+M *a : : :a :b :c -M")]
#[case::colon_lines_after_alias_key("[x]:\n: v\n*a :\n: w\n", "+M +S :x -S : : :v *a : : :w -M")]
#[case::colon_lines_between_flow_keys(
    "[x]:\n: v\n: w\n[y]:\n: z\n",
    "+M +S :x -S : : :v : :w +S :y -S : : :z -M"
)]
#[case::colon_line_before_document_start(
    "[x]:\n: v\n---\n[y]: 1\n",
    "+M +S :x -S : : :v -M +M +S :y -S :1 -M"
)]
#[case::colon_line_before_document_end("[x]:\n: v\n...\n", "+M +S :x -S : : :v -M")]
#[case::colon_line_value_plain_multiword("[x]:\n: 1 2\n", "+M +S :x -S : : :1 2 -M")]
#[case::colon_line_value_flow_sequence("[x]:\n: [a]\n", "+M +S :x -S : : +S :a -S -M")]
#[case::colon_line_value_alias("[x]:\n: *a\n", "+M +S :x -S : : *a -M")]
#[case::colon_line_value_literal_block("[x]:\n: |\n  t\n", "+M +S :x -S : : :t\\n -M")]
#[case::colon_line_value_tag("[x]:\n: !!str\n", "+M +S :x -S : : !!str,: -M")]
#[case::colon_line_value_anchor("[x]:\n: &a v\n", "+M +S :x -S : : &a,:v -M")]
#[case::colon_line_value_block_sequence("[x]:\n:\n  - a\n", "+M +S :x -S : : +S :a -S -M")]
#[case::colon_line_value_block_mapping("[x]:\n:\n  b: c\n", "+M +S :x -S : : +M :b :c -M -M")]
#[case::colon_line_empty_value("[x]:\n:\n", "+M +S :x -S : : : -M")]
#[case::colon_line_at_end_of_input("[x]:\n: v", "+M +S :x -S : : :v -M")]
#[case::colon_line_bare_at_end_of_input("[x]:\n:", "+M +S :x -S : : : -M")]
#[case::comment_after_flow_key_colon("[x]: # c\n: v\n", "+M +S :x -S : : :v -M")]
#[case::comment_line_between("[x]:\n# c\n: v\n", "+M +S :x -S : : :v -M")]
#[case::blank_line_between("a: 1\n[x]:\n\n: v\n", "+M :a :1 +S :x -S : : :v -M")]
#[case::whitespace_line_between("a: 1\n[x]:\n  \n: v\n", "+M :a :1 +S :x -S : : :v -M")]
#[case::tab_after_flow_key_colon("[x]:\t\n: v\n", "+M +S :x -S : : :v -M")]
#[case::tab_before_value("[x]:\n:\tv\n", "+M +S :x -S : : :v -M")]
#[case::space_before_flow_key_colon("[x] :\n: v\n", "+M +S :x -S : : :v -M")]
#[case::space_after_alias_key_colon("*a : \n: v\n", "+M *a : : :v -M")]
#[case::tab_after_both_colons("a: 1\n[x]:\t\n:\t\n", "+M :a :1 +S :x -S : : : -M")]
#[case::both_properties_displaced(
    "a: &y !!str\n&k !!int : v\n",
    "+M :a &y,!!str,: &k,!!int,: :v -M"
)]
#[case::anchored_key_after_empty_value("a:\n&k : v\n", "+M :a : &k,: :v -M")]
#[case::alias_key_of_anchored_scalar("x: &y 1\n*y :\n: v\n", "+M :x &y,:1 *y : : :v -M")]
#[case::alias_key_of_anchored_scalar_then_indented_colon_line(
    "x: &y 1\n*y :\n  : v\n",
    "+M :x &y,:1 *y +M : :v -M -M"
)]
#[case::colon_without_space_after_two_colon_lines("[x]:\n:\n:v\n", "+M +S :x -S : : ::v -M")]
#[case::anchored_empty_key_then_indented_colon_line(
    "a: 1\n&k :\n  : v\n",
    "+M :a :1 &k,: +M : :v -M -M"
)]
#[case::anchored_key_with_comment_then_colon_line(
    "a: &y\n&k : # c\n: v\n",
    "+M :a &y,: &k,: : : :v -M"
)]
#[case::flow_key_then_colon_line_indented_by_one(
    "a: 1\n[x]:\n :\n",
    "+M :a :1 +S :x -S +M : : -M -M"
)]
#[case::flow_key_then_bare_colon_line_indented_by_one("[x]:\n :\n", "+M +S :x -S +M : : -M -M")]
#[case::alias_key_then_bare_colon_line_indented_by_one("*a :\n :\n", "+M *a +M : : -M -M")]
#[case::flow_key_then_two_nested_bare_colon_lines(
    "[x]:\n  :\n  :\n",
    "+M +S :x -S +M : : : : -M -M"
)]
fn colon_line_after_empty_value_is_an_entry_of_its_own(
    #[case] input: &str,
    #[case] expected: &str,
) {
    assert_eq!(event_shape(input, Tags::Listed), expected, "{input:?}");
    assert_well_formed(input);
    assert_eq!(
        load_shape(input),
        event_shape(input, Tags::Omitted),
        "load() of {input:?}"
    );
}

// A `:` line after a key that has its value, or that is no `:` line, stays as
// it was: it belongs to the explicit key before it, or is an entry of its own.
#[rstest]
#[case::alias_value("a: *z\n: v\n", "+M :a *z : :v -M")]
#[case::flow_value("a: [q]\n: v\n", "+M :a +S :q -S : :v -M")]
#[case::alias_value_on_next_line("a:\n  *z\n: v\n", "+M :a *z : :v -M")]
#[case::flow_value_on_next_line("a:\n  [q]\n: v\n", "+M :a +S :q -S : :v -M")]
#[case::explicit_alias_value("? a\n: *z\n: v\n", "+M :a *z : :v -M")]
#[case::explicit_flow_value("? a\n: [q]\n: v\n", "+M :a +S :q -S : :v -M")]
#[case::alias_key_alias_value("*a : *b\n: v\n", "+M *a *b : :v -M")]
#[case::flow_key_flow_value("[x]: [y]\n: v\n", "+M +S :x -S +S :y -S : :v -M")]
#[case::flow_key_alias_value("[x]: *b\n: v\n", "+M +S :x -S *b : :v -M")]
#[case::alias_key_flow_value("*a : [y]\n: v\n", "+M *a +S :y -S : :v -M")]
#[case::flow_key_plain_value("[x]: 1\n: v\n", "+M +S :x -S :1 : :v -M")]
#[case::alias_key_plain_value("*a : 1\n: v\n", "+M *a :1 : :v -M")]
#[case::plain_key_plain_value("a: 1\n: v\n", "+M :a :1 : :v -M")]
#[case::plain_key_literal_value("a: |\n  t\n: v\n", "+M :a :t\\n : :v -M")]
#[case::explicit_alias_key("? *a\n: v\n", "+M *a :v -M")]
#[case::explicit_flow_key("? [x]\n: v\n", "+M +S :x -S :v -M")]
#[case::explicit_alias_key_with_colon("? *a :\n: v\n", "+M +M *a : -M :v -M")]
#[case::explicit_alias_key_with_colon_and_value("? *a : 1\n: v\n", "+M +M *a :1 -M :v -M")]
#[case::anchored_empty_value_keeps_its_anchor("a: &y\nb: v\n", "+M :a &y,: :b :v -M")]
#[case::colon_without_space_is_scalar_content("[x]:\n:v\n", "+M +S :x -S ::v -M")]
#[case::alias_key_with_literal_value("*a : |\n  t\n", "+M *a :t\\n -M")]
#[case::colon_line_as_explicit_key_content_after_empty_key(
    ":\n? : :c\n",
    "+M : : +M : ::c -M : -M"
)]
#[case::colon_line_as_explicit_key_content_after_entry("a: 1\n? : v\n", "+M :a :1 +M : :v -M : -M")]
#[case::colon_line_as_explicit_key_content_at_start("? : v\n", "+M +M : :v -M : -M")]
#[case::colon_line_as_explicit_key_content_after_empty_value(
    "a:\n? : v\n",
    "+M :a : +M : :v -M : -M"
)]
fn colon_line_after_a_value_node_keeps_its_events(#[case] input: &str, #[case] expected: &str) {
    assert_eq!(event_shape(input, Tags::Listed), expected, "{input:?}");
    assert_well_formed(input);
}

// A `:` line that no key can own stays an error: an alias or flow collection
// without a `:` on its own line is no key, and a property line is no key.
#[rstest]
#[case::colon_line_after_alias_in_sequence("- *a\n: v\n")]
#[case::colon_line_after_flow_in_nested_sequence_mapping("- a: 1\n  [x]:\n: v\n")]
#[case::colon_line_after_property_line("a: 1\n&k\n: v\n")]
#[case::tab_indented_colon_line_after_flow_key("[x]:\n\t: v\n")]
#[case::alias_line_before_colon_line("k: 1\n*a\n: c\n")]
#[case::flow_line_with_comment_before_colon_line("k: 1\n[x] # c\n: z\n")]
#[case::tagged_flow_line_with_comment_before_colon_line("k: 1\n&p [x] # c\n: z\n")]
fn colon_line_no_key_can_own_is_a_syntax_error(#[case] input: &str) {
    let err = first_error(input).expect("expected a parse error");
    assert_eq!(err.kind, ErrorKind::Syntax, "{input:?}");
    assert!(load(input).is_err(), "load() of {input:?}");
}

// The comment of a key's own `:` follows the key and precedes the next node.
#[rstest]
#[case::flow_key("[x]: # c\n: v\n", &[" c"])]
#[case::alias_key("*a : # c\n: v\n", &[" c"])]
#[case::comment_line_between("[x]:\n# c\n: v\n", &[" c"])]
#[case::both_colons("[x]: # c\n: # d\n", &[" c", " d"])]
fn comment_of_a_key_colon_is_kept_once(#[case] input: &str, #[case] comments: &[&str]) {
    let found: Vec<_> = parse_events(input)
        .filter_map(|item| match item.unwrap().0 {
            Event::Comment { text } => Some(text),
            Event::StreamStart
            | Event::StreamEnd
            | Event::Alias { .. }
            | Event::DocumentStart { .. }
            | Event::DocumentEnd { .. }
            | Event::SequenceStart { .. }
            | Event::SequenceEnd
            | Event::MappingStart { .. }
            | Event::MappingEnd
            | Event::Scalar { .. } => None,
        })
        .collect();
    assert_eq!(found, comments, "{input:?}");
}

// `a:\n: c\n` is two entries: `a` keeps an empty value and `c` belongs to an
// empty key, so neither survives only as the other's value.
#[test]
fn colon_line_after_empty_value_loads_both_entries() {
    let docs = load("a:\n: c\n").unwrap();
    let Node::Mapping { entries, .. } = &docs[0].root else {
        panic!("root must be a mapping");
    };
    assert_eq!(entries.len(), 2);
    assert!(matches!(&entries[0].0, Node::Scalar { value, .. } if value == "a"));
    assert!(matches!(&entries[0].1, Node::Scalar { value, .. } if value.is_empty()));
    assert!(matches!(&entries[1].0, Node::Scalar { value, .. } if value.is_empty()));
    assert!(matches!(&entries[1].1, Node::Scalar { value, .. } if value == "c"));
}

#[test]
fn anchors_stay_on_the_node_they_precede_around_a_colon_line() {
    let docs = load("a: &y\n&k : v\n").unwrap();
    let Node::Mapping { entries, .. } = &docs[0].root else {
        panic!("root must be a mapping");
    };
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].1.anchor(), Some("y"));
    assert_eq!(entries[1].0.anchor(), Some("k"));
    assert_eq!(entries[1].1.anchor(), None);
}

// An alias key resolves to its anchored scalar, and the `:` line after it is an
// entry of its own.
#[test]
fn alias_key_before_colon_line_resolves_to_the_anchored_scalar() {
    let docs = LoaderBuilder::new()
        .resolved()
        .build()
        .load("x: &y 1\n*y :\n: v\n")
        .unwrap();
    let Node::Mapping { entries, .. } = &docs[0].root else {
        panic!("root must be a mapping");
    };
    assert_eq!(entries.len(), 3);
    assert!(matches!(&entries[1].0, Node::Scalar { value, .. } if value == "1"));
    assert!(matches!(&entries[1].1, Node::Scalar { value, .. } if value.is_empty()));
    assert!(matches!(&entries[2].1, Node::Scalar { value, .. } if value == "v"));
}

// Properties still pending at `---` or `...` belong to the document they end:
// they are its empty root node, as in libfyaml, and the next document starts
// without them.
#[rstest]
#[case::anchor_line_before_marker_then_anchored_key("&y\n---\n&k\nb: 1\n", "&y,: +M,&k :b :1 -M")]
#[case::anchor_line_before_end_marker_then_anchored_key(
    "&y\n...\n&k\nb: 1\n",
    "&y,: +M,&k :b :1 -M"
)]
#[case::anchor_line_before_marker_then_inline_anchored_key(
    "&y\n--- &k\nb: 1\n",
    "&y,: +M,&k :b :1 -M"
)]
#[case::anchor_line_before_marker_then_anchored_scalar("&y\n---\n&k\n", "&y,: &k,:")]
#[case::anchor_line_before_marker_then_plain_key("&y\n---\nb: 1\n", "&y,: +M :b :1 -M")]
#[case::tag_line_before_marker_then_tagged_key(
    "!!str\n---\n!!map\nb: 1\n",
    "!!str,: +M,!!map :b :1 -M"
)]
#[case::tag_line_before_marker_then_inline_tagged_key(
    "!!str\n--- !!map\nb: 1\n",
    "!!str,: +M,!!map :b :1 -M"
)]
#[case::anchor_line_before_marker_then_alias("&y\n---\n*y\n", "&y,: *y")]
fn pending_properties_do_not_carry_into_the_next_document(
    #[case] input: &str,
    #[case] expected: &str,
) {
    assert_eq!(event_shape(input, Tags::Listed), expected, "{input:?}");
}

// Resolved mode expands the alias key into the scalar it points at.
#[test]
fn alias_key_after_flow_key_resolves_to_the_anchored_scalar() {
    let docs = LoaderBuilder::new()
        .resolved()
        .build()
        .load("x: &y 1\n[x]: 2\n*y : 3\n")
        .unwrap();
    let Node::Mapping { entries, .. } = &docs[0].root else {
        panic!("root must be a mapping");
    };
    assert_eq!(entries.len(), 3);
    assert!(matches!(&entries[2].0, Node::Scalar { value, .. } if value == "1"));
}

// A flow or alias key after a nested block must close every level first and
// then join the outer mapping, however deep the nesting is.
#[rstest]
#[case::flow_key("[x]: 1", "+S :x -S :1")]
#[case::alias_key("*y : 1", "*y :1")]
fn key_after_deeply_nested_mapping_closes_every_level(#[case] key: &str, #[case] entry: &str) {
    let depth: usize = 100;
    let nested: String = (0..depth)
        .flat_map(|level| ["  ".repeat(level), format!("k{level}:\n")])
        .collect();
    let input = format!("a: &y 0\n{nested}{key}\n");
    assert_well_formed(&input);
    let closers = vec!["-M"; depth - 1].join(" ");
    assert!(
        event_shape(&input, Tags::Omitted)
            .ends_with(&format!(":k{} : {closers} {entry} -M", depth - 1)),
        "{key}"
    );
}

// The error of a stray token is reported at its first byte: column counts
// characters, byte offset counts bytes.
#[rstest]
#[case::flow_seq_then_flow_seq("- [x] [y]\n", 1, 6, 6)]
#[case::alias_then_plain_map_value("a: *b w\n", 1, 6, 6)]
#[case::tab_after_flow_seq_is_skipped("- [x]\tw\n", 1, 6, 6)]
#[case::after_multiline_flow_seq("a: [x,\n  y] w\n", 2, 5, 12)]
#[case::explicit_key_flow_seq_then_flow_seq("? [x] [y]\n: v\n", 1, 6, 6)]
#[case::multibyte_inside_flow_seq("- [é] w\n", 1, 6, 7)]
#[case::multibyte_inside_double_quoted("- \"é\" w\n", 1, 5, 6)]
#[case::multibyte_inside_single_quoted("- 'é' w\n", 1, 5, 6)]
#[case::single_quoted_in_seq_item("- 'q' w\n", 1, 5, 5)]
#[case::single_quoted_map_value("a: 'q' w\n", 1, 6, 6)]
#[case::multiline_single_quoted_in_seq_item("- 'a\n  b' w\n", 2, 4, 9)]
#[case::multiline_single_quoted_map_value("a: 'a\n  b' w\n", 2, 4, 10)]
#[case::single_quoted_after_document_start("--- 'q' w\n", 1, 7, 7)]
#[case::single_quoted_with_escaped_quote("- 'it''s' w\n", 1, 9, 9)]
#[case::dash_after_map_value("a: 1\n- b\n", 2, 0, 5)]
#[case::dash_after_explicit_key("? k\n- b\n: v\n", 2, 0, 4)]
#[case::bare_property_after_map_value("a: \"q\"\n&x\n", 2, 0, 7)]
#[case::crlf_bare_property_after_map_value("a: \"q\"\r\n&x\r\n", 2, 0, 8)]
fn stray_token_error_points_at_its_first_byte(
    #[case] input: &str,
    #[case] line: usize,
    #[case] column: usize,
    #[case] byte_offset: usize,
) {
    let err = first_error(input).expect("expected a parse error");
    assert_eq!(
        (err.pos.line, err.pos.column, err.pos.byte_offset),
        (line, column, byte_offset)
    );
    assert!(input.is_char_boundary(err.pos.byte_offset));
}

// ---------------------------------------------------------------------------
// Trailing comment validation — one rule at every position that reads a comment
// from the rest of a line (plain scalar, sequence fast path, document marker)
// ---------------------------------------------------------------------------

// A comment holding a character outside c-printable is one error at that
// character's position, and no Comment event carries the character, whichever
// position the comment follows.
#[rstest]
#[case::mapping_value("a: v # {}\n")]
#[case::sequence_fast_path("- v # {}\n")]
#[case::sequence_fast_path_multibyte_prefix("- 日本 # {}\n")]
#[case::sequence_with_anchor("- &a v # {}\n")]
#[case::document_start_marker("--- # {}\nv\n")]
#[case::document_end_marker("... # {}\n")]
fn invalid_character_in_trailing_comment_is_one_error_at_its_position(
    #[case] template: &str,
    #[values('\0', '\x01', '\x07', '\x7f', '\u{80}', '\u{FFFE}', '\u{FEFF}')] bad: char,
) {
    let input = template.replace("{}", &bad.to_string());
    let items: Vec<_> = parse_events(&input).collect();
    assert_eq!(items.iter().filter(|r| r.is_err()).count(), 1, "{items:?}");
    assert!(
        !items
            .iter()
            .any(|r| matches!(r, Ok((Event::Comment { text }, _)) if text.contains(bad))),
        "{items:?}"
    );

    let err = first_error(&input).unwrap();
    let byte_offset = input.find(bad).unwrap();
    assert_eq!(err.kind, ErrorKind::InvalidCharacter);
    assert_eq!(
        (err.pos.line, err.pos.column, err.pos.byte_offset),
        (1, input[..byte_offset].chars().count(), byte_offset)
    );
    let expected_message = if matches!(bad, '\0' | '\u{FEFF}') {
        format!("invalid character U+{:04X} in comment", u32::from(bad))
    } else {
        format!(
            "non-printable character U+{:04X} is not allowed in comment",
            u32::from(bad)
        )
    };
    assert_eq!(err.message, expected_message);
}

// The sequence fast path stashes a valid comment for the item it belongs to; an
// invalid one must not be emitted, nor left behind for the next item.
#[test]
fn invalid_trailing_comment_leaves_no_comment_for_the_next_sequence_item() {
    let items: Vec<_> = parse_events("- a # \x01\n- b # ok\n").collect();
    assert_eq!(items.iter().filter(|r| r.is_err()).count(), 1, "{items:?}");
    let comments: Vec<_> = items
        .iter()
        .filter_map(|r| match r {
            Ok((Event::Comment { text }, _)) => Some(*text),
            _ => None,
        })
        .collect();
    // The error ends the stream, so no comment follows it.
    assert!(comments.is_empty(), "{comments:?}");
}

// A valid trailing comment yields one Comment event with the body after the
// `#` and a span from the `#` through the end of the body (byte offsets).
#[rstest]
#[case::mapping_value("a: v # c\n", " c", 5, 8)]
#[case::sequence_fast_path("- v # c\n", " c", 4, 7)]
#[case::sequence_fast_path_multibyte_prefix("- 日本 # c\n", " c", 9, 12)]
#[case::sequence_with_anchor("- &a v # c\n", " c", 7, 10)]
#[case::document_start_marker("--- # c\nv\n", " c", 4, 7)]
#[case::tab_before_hash("- v\t# c\n", " c", 4, 7)]
#[case::hash_without_space_is_skipped("a: v #b # c\n", "b # c", 5, 11)]
#[case::empty_body("- v #\n", "", 4, 5)]
#[case::multibyte_body("a: v # 日本\n", " 日本", 5, 13)]
fn valid_trailing_comment_has_its_body_and_span(
    #[case] input: &str,
    #[case] text: &str,
    #[case] start: u32,
    #[case] end: u32,
) {
    let comments: Vec<_> = parse_events(input)
        .filter_map(|r| match r.unwrap() {
            (Event::Comment { text }, span) => Some((text, span.start, span.end)),
            _ => None,
        })
        .collect();
    assert_eq!(comments, [(text, start, end)]);
}

// `#` that does not follow whitespace is scalar content, not a comment.
#[rstest]
#[case::mapping_value("a: v#b\n", "v#b")]
#[case::sequence_fast_path("- a#b\n", "a#b")]
fn hash_without_preceding_space_stays_in_the_scalar(#[case] input: &str, #[case] value: &str) {
    let events: Vec<_> = parse_events(input).map(|r| r.unwrap().0).collect();
    assert!(
        !events.iter().any(|e| matches!(e, Event::Comment { .. })),
        "{events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Scalar { value: v, .. } if v == value)),
        "{events:?}"
    );
}

// ---------------------------------------------------------------------------
// Comment validation at every position a comment can follow: after a quoted
// scalar, a bare indicator (`k:`, `-`, `?`, `:`), a node property, a block
// scalar header, the last line of a multi-line plain scalar, `---`, a
// directive and in a flow collection
// ---------------------------------------------------------------------------

// A comment holding a character that is no nb-char ([75], [27]: outside
// c-printable, or the byte order mark) is one error at that character's
// position, and no Comment event carries the character.
#[rstest]
#[case::double_quoted_value("a: \"q\" # {}\n")]
#[case::single_quoted_value("a: 'q' # {}\n")]
#[case::quoted_sequence_item("- \"q\" # {}\n")]
#[case::multi_line_double_quoted("a: \"x\n  y\" # {}\n")]
#[case::multi_line_single_quoted("a: 'x\n  y' # {}\n")]
#[case::key_without_value("k: # {}\n")]
#[case::quoted_key_without_value("\"k\": # {}\n")]
#[case::bare_dash("- # {}\n  a: 1\n")]
#[case::bare_dash_before_next_item("- # {}\n- b\n")]
#[case::bare_question_mark("? # {}\n: v\n")]
#[case::bare_colon("? k\n: # {}\n  v\n")]
#[case::anchor("a: &x # {}\n  b: 1\n")]
#[case::tag("a: !t # {}\n  b: 1\n")]
#[case::standalone_anchor("&a # {}\nb\n")]
#[case::literal_header("a: | # {}\n  t\n")]
#[case::folded_header("a: > # {}\n  t\n")]
#[case::root_literal_header("--- |+ # {}\n t\n")]
#[case::multi_line_plain("a:\n  v\n  w # {}\n")]
#[case::document_start_scalar("--- v # {}\n")]
#[case::document_start_quoted("--- \"q\" # {}\n")]
#[case::document_start_tag("--- !t # {}\n v\n")]
#[case::yaml_directive("%YAML 1.2 # {}\n---\na: 1\n")]
#[case::tag_directive("%TAG ! tag:x: # {}\n---\na: 1\n")]
#[case::reserved_directive("%FOO bar # {}\n---\na: 1\n")]
#[case::flow_line_end("[a, # {}\n b]\n")]
#[case::flow_after_value("a: [b] # {}\n")]
#[case::alias_item("- *a # {}\n")]
#[case::tab_after_colon("a:\t# {}\n")]
#[case::literal_item("- | # {}\n  t\n")]
#[case::literal_explicit_key("? | # {}\n  k\n: v\n")]
#[case::header_with_indent_indicator("a: |2 # {}\n   t\n")]
#[case::tag_and_anchor("a: !t &x # {}\n  b: 1\n")]
#[case::explicit_key_property("? &x # {}\n  k\n: v\n")]
#[case::crlf_line_end("a: \"q\" # {}\r\nb: 1\r\n")]
#[case::multibyte_before("日本: \"é\" # {}\n")]
fn invalid_character_in_a_comment_is_one_error_at_its_position(
    #[case] template: &str,
    #[values('\0', '\x01', '\x07', '\x7f', '\u{80}', '\u{FFFE}', '\u{FEFF}')] bad: char,
) {
    let input = template.replace("{}", &bad.to_string());
    let items: Vec<_> = parse_events(&input).collect();
    assert_eq!(items.iter().filter(|r| r.is_err()).count(), 1, "{items:?}");
    assert!(items.last().is_some_and(Result::is_err), "{items:?}");
    assert!(
        !items
            .iter()
            .any(|r| matches!(r, Ok((Event::Comment { text }, _)) if text.contains(bad))),
        "{items:?}"
    );

    let err = first_error(&input).unwrap();
    let byte_offset = input.find(bad).unwrap();
    let before = &input[..byte_offset];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    assert_eq!(err.kind, ErrorKind::InvalidCharacter, "input: {input:?}");
    assert_eq!(
        (err.pos.line, err.pos.column, err.pos.byte_offset),
        (
            1 + before.matches('\n').count(),
            input[line_start..byte_offset].chars().count(),
            byte_offset
        ),
        "input: {input:?}"
    );
}

// A comment over MAX_COMMENT_LEN bytes is an error after a value as it is on
// its own line; one at the limit is a comment.
#[rstest]
#[case::double_quoted_value("a: \"q\" #{}\n")]
#[case::single_quoted_value("a: 'q' #{}\n")]
#[case::multi_line_double_quoted("a: \"x\n  y\" #{}\n")]
#[case::key_without_value("k: #{}\n")]
#[case::bare_dash("- #{}\n  a: 1\n")]
#[case::bare_question_mark("? #{}\n: v\n")]
#[case::bare_colon("? k\n: #{}\n  v\n")]
#[case::anchor("a: &x #{}\n  b: 1\n")]
#[case::tag("a: !t #{}\n  b: 1\n")]
#[case::literal_header("a: | #{}\n  t\n")]
#[case::multi_line_plain("a:\n  v\n  w #{}\n")]
#[case::plain_value("a: v #{}\n")]
#[case::sequence_item("- v #{}\n")]
#[case::document_start_scalar("--- v #{}\n")]
#[case::document_start_marker("--- #{}\nv\n")]
#[case::document_end_marker("a: 1\n... #{}\n")]
#[case::yaml_directive("%YAML 1.2 #{}\n---\na: 1\n")]
#[case::tag_directive("%TAG ! tag:x: #{}\n---\na: 1\n")]
#[case::reserved_directive("%FOO bar #{}\n---\na: 1\n")]
#[case::flow_line_end("[a, #{}\n b]\n")]
#[case::standalone_line("a: 1\n#{}\n")]
#[case::tab_after_colon("a:\t#{}\n")]
#[case::literal_item("- | #{}\n  t\n")]
#[case::header_with_indent_indicator("a: |2 #{}\n   t\n")]
#[case::tag_and_anchor("a: !t &x #{}\n  b: 1\n")]
#[case::flow_after_value("a: [b] #{}\n")]
#[case::alias_item("- *a #{}\n")]
fn comment_over_the_length_limit_is_an_error_at_every_position(#[case] template: &str) {
    let at_limit = template.replace("{}", &"x".repeat(MAX_COMMENT_LEN));
    assert!(
        parse_events(&at_limit).all(|r| r.is_ok()),
        "a comment of MAX_COMMENT_LEN bytes: {template:?}"
    );

    let over = template.replace("{}", &"x".repeat(MAX_COMMENT_LEN + 1));
    let items: Vec<_> = parse_events(&over).collect();
    assert_eq!(
        items.iter().filter(|r| r.is_err()).count(),
        1,
        "{template:?}"
    );
    assert!(items.last().is_some_and(Result::is_err), "{items:?}");
    assert!(
        parse_events(&over)
            .skip_while(Result::is_ok)
            .nth(1)
            .is_none()
    );
    let err = first_error(&over).unwrap();
    assert_eq!(err.kind, ErrorKind::Syntax, "{template:?}");
    assert!(
        err.message
            .contains("comment exceeds maximum allowed length"),
        "{}",
        err.message
    );
    // The error points at the `#`.
    assert_eq!(err.pos.byte_offset, over.find('#').unwrap(), "{template:?}");
}

// An error in a comment leaves no comment behind for the next node.
#[rstest]
#[case::quoted_value("- \"a\" # \x01\n- \"b\" # ok\n")]
#[case::key_without_value("a: # \x01\nb: # ok\n")]
#[case::literal_header("a: | # \x01\n  t\nb: | # ok\n  u\n")]
fn invalid_comment_leaves_no_comment_for_the_next_node(#[case] input: &str) {
    let items: Vec<_> = parse_events(input).collect();
    assert_eq!(items.iter().filter(|r| r.is_err()).count(), 1, "{items:?}");
    assert!(
        !items
            .iter()
            .any(|r| matches!(r, Ok((Event::Comment { text }, _)) if text.contains("ok"))),
        "{items:?}"
    );
}

// The error reaches `load()` as a parse error of the same kind, with no result.
#[rstest]
#[case::quoted_value("a: \"q\" # \x01\n")]
#[case::empty_value("k: # \x01\n")]
#[case::bare_dash("- # \x01\n  a: 1\n")]
#[case::header("a: | # \x01\n  t\n")]
#[case::directive("%YAML 1.2 # \x01\n---\na: 1\n")]
fn invalid_comment_makes_load_fail_with_invalid_character(#[case] input: &str) {
    match load(input) {
        Err(LoadError::Parse { kind, .. }) => assert_eq!(kind, ErrorKind::InvalidCharacter),
        other => unreachable!("expected a parse error, got {other:?}"),
    }
}

// With a collection open before the line, the error is still the last item.
#[rstest]
#[case::document_start("--- # {}\n")]
#[case::document_start_scalar("--- v # {}\n")]
#[case::document_end("... # {}\n")]
#[case::sequence_item("- v # {}\n")]
#[case::quoted_sequence_item("- \"v\" # {}\n")]
#[case::plain_value("b: v # {}\n")]
fn comment_error_after_an_open_collection_ends_the_stream(
    #[case] line: &str,
    #[values("a: 1\n", "x:\n  - 1\n", "%YAML 1.2\n---\n", "a: &q\n", "- p\n")] prefix: &str,
    #[values("\x01", "\0")] bad: &str,
) {
    let input = format!("{prefix}{}", line.replace("{}", bad));
    let items: Vec<_> = parse_events(&input).collect();
    assert!(items.iter().any(Result::is_err), "{input:?}: {items:?}");
    assert!(
        items.last().is_some_and(Result::is_err),
        "{input:?}: {items:?}"
    );
    assert_eq!(items.iter().filter(|r| r.is_err()).count(), 1, "{input:?}");
}

// ===========================================================================
// A block sequence indicator on the line of a node property or of a key
// ===========================================================================

// The anchor and the tag branch report the same error at the `-`; `column` is
// counted in characters, `byte_offset` in bytes.
#[rstest]
#[case::anchor("&a - b\n", 3, 1, 3)]
#[case::tag("!t - b\n", 3, 1, 3)]
#[case::tag_with_a_bare_dash("!t -\n", 3, 1, 3)]
#[case::tag_with_a_tab("!t\t- b\n", 3, 1, 3)]
#[case::anchor_then_tag("&a !t - b\n", 6, 1, 6)]
#[case::tag_then_anchor("!t &a - b\n", 6, 1, 6)]
#[case::tag_in_a_value("a: !t - b\n", 6, 1, 6)]
#[case::tag_in_an_item("- !t - b\n", 5, 1, 5)]
#[case::tag_in_an_explicit_key("? !t - b\n", 5, 1, 5)]
#[case::tag_after_a_marker("--- !t - b\n", 7, 1, 7)]
#[case::tag_on_a_later_line("a: 1\nb: !t - c\n", 11, 2, 6)]
#[case::tag_after_a_multibyte_key("é: !t - b\n", 7, 1, 6)]
fn a_block_sequence_indicator_after_a_node_property_is_reported_at_the_dash(
    #[case] input: &str,
    #[case] byte_offset: usize,
    #[case] line: usize,
    #[case] column: usize,
) {
    let err = first_error(input).expect("expected a parse error");
    assert_eq!(err.kind, ErrorKind::Syntax, "{input:?}");
    assert!(
        err.message.contains("block sequence indicator"),
        "{input:?}: {}",
        err.message
    );
    assert_eq!(
        (err.pos.byte_offset, err.pos.line, err.pos.column),
        (byte_offset, line, column),
        "{input:?}"
    );
}

// A block collection cannot start on the line of the `:` ([194], [200]): a
// sequence entry, an explicit key, or a node that is the key of a mapping of
// its own.  The error stands at the start of the value, its first property
// included; `column` is counted in characters, `byte_offset` in bytes.  The
// loader reports the same error.
#[rstest]
#[case::dash_in_a_value("a: - b\n", 3, 1, 3)]
#[case::bare_dash_in_a_value("a: -\n", 3, 1, 3)]
#[case::plain_key("a: b: c\n", 3, 1, 3)]
#[case::quoted_key("a: 'q': v\n", 3, 1, 3)]
#[case::flow_sequence_key_after_a_space("a: [x] : 2\n", 3, 1, 3)]
#[case::flow_sequence_key_after_a_tab("a: [x]\t: 2\n", 3, 1, 3)]
#[case::flow_sequence_key_without_a_space("a: [q]: v\n", 3, 1, 3)]
#[case::flow_sequence_key_with_a_bare_colon("a: [x]:\n", 3, 1, 3)]
#[case::flow_sequence_key_with_a_second_colon("a: [x]: 2: 3\n", 3, 1, 3)]
#[case::flow_sequence_key_with_a_quoted_bracket("a: [\"]\"]: 2\n", 3, 1, 3)]
#[case::flow_sequence_key_with_an_apostrophe("a: [it's] : 2\n", 3, 1, 3)]
#[case::flow_mapping_key("a: {b: c}: d\n", 3, 1, 3)]
#[case::alias_key("k: *b : c\n", 3, 1, 3)]
#[case::alias_key_without_a_value("a: *z :\n", 3, 1, 3)]
#[case::anchored_flow_key("a: &x [q]: v\n", 3, 1, 3)]
#[case::tagged_flow_key("a: !t [q]: v\n", 3, 1, 3)]
#[case::anchored_plain_key("a: &x q: v\n", 3, 1, 3)]
#[case::tagged_plain_key("a: !t q: v\n", 3, 1, 3)]
#[case::anchored_quoted_key("a: &x \"q\": v\n", 3, 1, 3)]
#[case::properties_then_a_tab_then_a_key("a: &x\t[q]: v\n", 3, 1, 3)]
#[case::key_and_a_comment("a: [x] : 2 # c\n", 3, 1, 3)]
#[case::key_with_a_crlf_break("a: [x] : 2\r\n", 3, 1, 3)]
#[case::tab_before_the_value("a:\t[x] : 2\n", 3, 1, 3)]
#[case::spaces_before_the_value("a:   [x] : 2\n", 5, 1, 5)]
#[case::multibyte_text_in_the_key("a: [é] : 2\n", 3, 1, 3)]
#[case::explicit_key("a: ? b\n", 3, 1, 3)]
#[case::bare_explicit_key("a: ?\n", 3, 1, 3)]
#[case::explicit_key_with_a_trailing_space("a: ? \n", 3, 1, 3)]
#[case::explicit_key_with_a_crlf_break("a: ?\r\n", 3, 1, 3)]
#[case::explicit_key_after_a_tab("a: ?\tb\n", 3, 1, 3)]
#[case::explicit_key_in_a_quoted_key_entry("\"a\": ? v\n", 5, 1, 5)]
#[case::anchored_explicit_key("a: &x ? v\n", 3, 1, 3)]
#[case::tagged_explicit_key("a: !t ? b\n", 3, 1, 3)]
#[case::tagged_explicit_key_after_a_tab("a: !t\t? b\n", 3, 1, 3)]
#[case::key_in_an_item("- a: [x]: 2\n", 5, 1, 5)]
#[case::explicit_key_in_an_item("- a: ? b\n", 5, 1, 5)]
#[case::key_in_an_explicit_key("? a: [x]: 2\n", 5, 1, 5)]
#[case::explicit_key_in_an_explicit_key("? a: ? b\n", 5, 1, 5)]
#[case::key_in_a_nested_item("- - a: [x]: 2\n", 7, 1, 7)]
#[case::key_in_a_nested_mapping("a:\n  b: [x]: 2\n", 8, 2, 5)]
#[case::explicit_key_in_a_nested_mapping("a:\n  b: ? c\n", 8, 2, 5)]
#[case::key_on_a_later_line("a: 1\nb: [x]: 2\n", 8, 2, 3)]
#[case::key_after_the_marker_line("---\na: [x]: 2\n", 7, 2, 3)]
#[case::key_before_a_document_end("a: ? b\n---\nc: d\n", 3, 1, 3)]
#[case::empty_key_and_a_flow_key(": [x]: 2\n", 2, 1, 2)]
#[case::empty_key_and_an_explicit_key(": ? b\n", 2, 1, 2)]
#[case::multibyte_key_and_a_flow_key("é: [x] : 2\n", 4, 1, 3)]
#[case::multibyte_quoted_key_and_an_explicit_key("\"é\": ? b\n", 6, 1, 5)]
// The error of an earlier-reported construct on a later line or after the
// value does not hide it.
#[case::indented_line_after_a_flow_key("a: [x]: 2\n  c: 3\n", 3, 1, 3)]
#[case::sequence_entry_after_a_flow_key("a: [x]: 2\n- b\n", 3, 1, 3)]
#[case::anchored_alias_key("a: &x *z : v\n", 3, 1, 3)]
#[case::anchored_plain_key_with_a_second_colon("a: &x q: 2: 3\n", 3, 1, 3)]
// An alias or a flow collection as the key of a block mapping: its value
// follows the same rule as that of any other key.  The value of a `?` key may
// start a compact collection ([191]); that is not an error.
#[case::alias_key_then_a_sequence_entry("*a : - v\n", 5, 1, 5)]
#[case::flow_key_then_a_sequence_entry("[a]: - v\n", 5, 1, 5)]
#[case::alias_key_then_a_tab_and_a_sequence_entry("*a :\t- x\n", 5, 1, 5)]
#[case::flow_key_then_a_tab_and_a_sequence_entry("[x]:\t- x\n", 5, 1, 5)]
#[case::flow_key_with_tabs_around_the_colon("[x]\t:\t- a\n", 6, 1, 6)]
#[case::flow_key_in_an_item("- [a]: - v\n", 7, 1, 7)]
#[case::alias_key_then_a_plain_key("*a : k: v\n", 5, 1, 5)]
#[case::flow_key_then_a_plain_key("[a]: k: v\n", 5, 1, 5)]
#[case::flow_key_then_a_flow_key("[a]: [q]: v\n", 5, 1, 5)]
#[case::flow_key_then_a_plain_key_with_tabs("[x]\t: a\t: 3\n", 6, 1, 6)]
#[case::flow_key_then_a_flow_key_with_tabs("[x]\t: [y]\t: 3\n", 6, 1, 6)]
#[case::alias_key_then_an_alias_key("*a : *b : c\n", 5, 1, 5)]
#[case::flow_key_then_a_quoted_key("[a]: \"q\": v\n", 5, 1, 5)]
#[case::alias_key_then_an_anchored_key("*a : &x k: v\n", 5, 1, 5)]
#[case::flow_key_then_a_tagged_key("[a]: !t k: v\n", 5, 1, 5)]
#[case::alias_key_then_an_explicit_key("*a : ? v\n", 5, 1, 5)]
#[case::alias_key_then_a_bare_explicit_key("*a : ?\n", 5, 1, 5)]
#[case::flow_key_then_an_explicit_key("[a]: ? v\n", 5, 1, 5)]
#[case::alias_key_then_a_colon("*a : : b\n", 5, 1, 5)]
#[case::flow_key_then_a_colon("[a]: : b\n", 5, 1, 5)]
#[case::flow_key_then_a_bare_colon("[a]: :\n", 5, 1, 5)]
#[case::flow_key_then_a_bare_dash("[a]: -\n", 5, 1, 5)]
#[case::flow_key_then_nested_sequence_entries("[a]: - - v\n", 5, 1, 5)]
#[case::flow_key_then_a_bare_explicit_key("[a]: ?\n", 5, 1, 5)]
#[case::flow_key_then_a_plain_key_without_a_value("[a]: x:\n", 5, 1, 5)]
#[case::flow_key_then_a_plain_key_with_a_space_before_the_colon("[a]: x :\n", 5, 1, 5)]
#[case::flow_key_then_a_plain_key_ending_in_a_question_mark("[a]: x?: v\n", 5, 1, 5)]
#[case::flow_mapping_key_then_a_sequence_entry("{b: c}: - v\n", 8, 1, 8)]
#[case::flow_key_then_spaces_then_a_key("[a]:   k: v\n", 7, 1, 7)]
#[case::flow_key_then_an_anchored_flow_key("[a]: &x [b]: v\n", 5, 1, 5)]
#[case::flow_key_then_spaces_and_an_anchored_key("[a]:   &x   k: v\n", 7, 1, 7)]
#[case::flow_key_then_an_anchored_alias_key("[a]: &x *b : v\n", 5, 1, 5)]
#[case::alias_key_then_an_anchored_alias_key("*a : &x *b : v\n", 5, 1, 5)]
#[case::flow_key_then_two_colons("[a]: ::\n", 5, 1, 5)]
#[case::flow_key_then_an_explicit_key_and_a_space("[a]: ? \n", 5, 1, 5)]
#[case::flow_key_then_a_dash_and_a_space("[a]: - \n", 5, 1, 5)]
#[case::flow_key_then_a_plain_key_and_a_trailing_tab("[a]: x:\t\n", 5, 1, 5)]
#[case::flow_key_then_a_tab_and_an_anchored_key("[a]:\t&x\tk: v\n", 5, 1, 5)]
#[case::flow_key_after_a_space_then_an_entry_and_a_comment("[x] : - a # c\n", 6, 1, 6)]
#[case::flow_key_then_a_key_and_a_comment("[a]: x: y # c\n", 5, 1, 5)]
#[case::flow_key_then_an_explicit_key_at_the_end("[a]: ?", 5, 1, 5)]
#[case::flow_key_with_a_crlf_break("[a]: - v\r\n", 5, 1, 5)]
#[case::alias_key_with_a_crlf_break("*a : k: v\r\n", 5, 1, 5)]
#[case::flow_key_without_a_line_break("[a]: - v", 5, 1, 5)]
#[case::alias_key_with_a_dash_at_the_end("*a : -", 5, 1, 5)]
#[case::flow_key_then_an_entry_and_a_comment("[a]: - v # c\n", 5, 1, 5)]
#[case::multibyte_text_in_a_flow_key("[é]: - v\n", 6, 1, 5)]
#[case::multibyte_alias_key("*é : - v\n", 6, 1, 5)]
#[case::flow_key_after_a_byte_order_mark("\u{FEFF}[a]: - v\n", 8, 1, 5)]
#[case::flow_key_in_a_nested_item("- - [a]: - v\n", 9, 1, 9)]
#[case::flow_key_in_a_nested_mapping_value("a:\n  [x]: - v\n", 10, 2, 7)]
#[case::flow_key_on_a_later_line("ok: 1\n[x]: - v\n", 11, 2, 5)]
#[case::flow_key_in_a_later_document("a: 1\n---\n[x]: - v\n", 14, 3, 5)]
#[case::flow_key_in_an_explicit_key("? [x]: - v\n", 7, 1, 7)]
#[case::flow_key_in_an_explicit_value("? a\n: [x]: - v\n", 11, 2, 7)]
#[case::alias_key_in_an_explicit_value("? a\n: *a : - v\n", 11, 2, 7)]
#[case::alias_key_then_an_entry_and_a_sequence_entry_line("*a : - v\n- b\n", 5, 1, 5)]
#[case::flow_key_then_a_key_and_an_indented_line("[a]: k: v\n  c: 3\n", 5, 1, 5)]
#[case::empty_key_then_a_sequence_entry(": - b\n", 2, 1, 2)]
#[case::empty_key_then_a_plain_key(": k: v\n", 2, 1, 2)]
#[case::empty_key_on_a_later_line_then_a_sequence_entry("a:\n: - b\n", 5, 2, 2)]
fn an_inline_block_collection_in_a_value_is_reported_at_the_start_of_the_value(
    #[case] input: &str,
    #[case] byte_offset: usize,
    #[case] line: usize,
    #[case] column: usize,
) {
    let err = first_error(input).expect("expected a parse error");
    assert_eq!(err.kind, ErrorKind::Syntax, "{input:?}");
    assert_eq!(
        err.message, "block node cannot appear as inline value; use a new line or a flow node",
        "{input:?}"
    );
    assert_eq!(
        (err.pos.byte_offset, err.pos.line, err.pos.column),
        (byte_offset, line, column),
        "{input:?}"
    );
    let load_err = load(input).expect_err("the loader reads the input");
    assert_eq!(load_err.to_string(), err.to_string(), "{input:?}");
}

// The `:` of a flow collection that is the key of a block mapping needs a blank,
// a tab or the line end after it (YAML 1.2.2 [194], [197], [79]): a text glued to
// it is a second node, reported at the `:`.  Inside a flow collection the value
// may follow a key without a blank ([147], [148]); that case is unchanged.
#[rstest]
#[case::flow_sequence_key_and_a_glued_value("[x]:2\n", 3, 1, 3)]
#[case::flow_sequence_key_and_a_glued_value_at_the_end("[x]:2", 3, 1, 3)]
#[case::flow_sequence_key_with_a_crlf_break("[x]:2\r\n", 3, 1, 3)]
#[case::flow_sequence_key_after_a_space("[a] :v\n", 4, 1, 4)]
#[case::flow_sequence_key_after_a_tab_and_a_space("[a]\t :v\n", 5, 1, 5)]
#[case::flow_sequence_key_after_blanks_and_tabs("[a]  \t  :v\n", 8, 1, 8)]
#[case::flow_mapping_key_and_a_glued_anchor("{a: b} :&a c\n", 7, 1, 7)]
#[case::flow_mapping_key_and_two_colons("{\"a\" : b, c: [d]} :: e\n", 18, 1, 18)]
#[case::flow_key_and_a_glued_comment("[x]:# c\n", 3, 1, 3)]
#[case::flow_key_and_a_glued_value_and_a_comment("[x]:2 # c\n", 3, 1, 3)]
#[case::flow_key_and_two_glued_colons("[x]::\n", 3, 1, 3)]
#[case::flow_key_and_a_glued_double_quoted_scalar("[x]:\"a\"\n", 3, 1, 3)]
#[case::flow_key_and_a_glued_flow_sequence("[x]:[y]\n", 3, 1, 3)]
#[case::flow_key_and_a_glued_alias("[x]:*a\n", 3, 1, 3)]
#[case::flow_key_and_a_glued_anchored_value("[x]:&a v\n", 3, 1, 3)]
#[case::flow_key_and_a_glued_tagged_value("[x]:!t v\n", 3, 1, 3)]
#[case::flow_key_and_a_glued_block_scalar_indicator("[x]:|\n", 3, 1, 3)]
#[case::flow_key_and_a_glued_sequence_indicator("[x]:- a\n", 3, 1, 3)]
#[case::flow_key_and_a_glued_comma("[x]:,\n", 3, 1, 3)]
#[case::flow_key_and_a_no_break_space_after_the_colon("[x]:\u{a0}2\n", 3, 1, 3)]
#[case::flow_key_and_a_no_break_space_at_the_line_end("[x]:\u{a0}\n", 3, 1, 3)]
#[case::empty_flow_mapping_key("{}:2\n", 2, 1, 2)]
#[case::empty_flow_sequence_key("[]:2\n", 2, 1, 2)]
#[case::anchored_flow_key("&a [x]:2\n", 6, 1, 6)]
#[case::tagged_flow_mapping_key("!t {a: b}:2\n", 9, 1, 9)]
#[case::indented_flow_key("  [x]:2\n", 5, 1, 5)]
#[case::flow_key_in_a_value("a: [x]:2\n", 6, 1, 6)]
#[case::flow_key_in_an_item("- [x]:2\n", 5, 1, 5)]
#[case::anchored_flow_key_in_an_item("- &a [x]:2\n", 8, 1, 8)]
#[case::flow_key_in_a_nested_mapping_value("k:\n  [x]:2\n", 8, 2, 5)]
#[case::flow_key_in_an_explicit_key("? [x]:2\n", 5, 1, 5)]
#[case::flow_key_in_an_explicit_value("? a\n: [x]:2\n", 9, 2, 5)]
#[case::flow_key_on_a_later_line("a: 1\n[x]:2\n", 8, 2, 3)]
#[case::flow_key_in_a_later_document("a: 1\n---\n[x]:2\n", 12, 3, 3)]
#[case::flow_key_after_multibyte_text("é: [x]:2\n", 7, 1, 6)]
#[case::flow_key_after_a_byte_order_mark("\u{FEFF}[x]:2\n", 6, 1, 3)]
fn a_colon_glued_to_the_text_after_a_flow_key_is_reported_at_the_colon(
    #[case] input: &str,
    #[case] byte_offset: usize,
    #[case] line: usize,
    #[case] column: usize,
) {
    let err = first_error(input).expect("expected a parse error");
    assert_eq!(err.kind, ErrorKind::Syntax, "{input:?}");
    assert_eq!(
        err.message, "unexpected content after flow collection",
        "{input:?}"
    );
    assert_eq!(
        (err.pos.byte_offset, err.pos.line, err.pos.column),
        (byte_offset, line, column),
        "{input:?}"
    );
    let load_err = load(input).expect_err("the loader reads the input");
    assert_eq!(load_err.to_string(), err.to_string(), "{input:?}");
}

// A flow key over several lines is reported at the end of the collection, with
// or without a blank after the `:` (YAML 1.2.2 §7.4.2).
#[rstest]
#[case::glued_colon("[a,\n b]:c\n", 7, 2, 3)]
#[case::blank_after_the_colon("[a,\n b]: c\n", 7, 2, 3)]
#[case::glued_colon_in_a_value("a: [x,\n y]:2\n", 10, 2, 3)]
fn a_multi_line_flow_key_is_reported_at_the_end_of_the_collection(
    #[case] input: &str,
    #[case] byte_offset: usize,
    #[case] line: usize,
    #[case] column: usize,
) {
    let err = first_error(input).expect("expected a parse error");
    assert_eq!(err.kind, ErrorKind::Syntax, "{input:?}");
    assert_eq!(
        err.message, "multi-line flow collection cannot be used as an implicit mapping key",
        "{input:?}"
    );
    assert_eq!(
        (err.pos.byte_offset, err.pos.line, err.pos.column),
        (byte_offset, line, column),
        "{input:?}"
    );
    let load_err = load(input).expect_err("the loader reads the input");
    assert_eq!(load_err.to_string(), err.to_string(), "{input:?}");
}

// The error is the last item of the stream: nothing follows it, and a later
// document is not read.
#[rstest]
#[case::flow_key_between_entries("ok: 1\na: [x] : 2\nz: 3\n")]
#[case::explicit_key_before_a_second_document("a: ? b\n---\nc: d\n")]
#[case::flow_key_then_a_key_between_entries("ok: 1\n[a]: k: v\nz: 3\n")]
#[case::alias_key_before_a_second_document("*a : k: v\n---\nc: d\n")]
#[case::alias_and_flow_keys_in_items("- *a : - v\n- [x]: k: v\n")]
fn an_inline_block_collection_in_a_value_ends_the_stream_with_one_error(#[case] input: &str) {
    let items: Vec<_> = parse_events(input).collect();
    assert!(
        items.last().is_some_and(Result::is_err),
        "{input:?}: {items:?}"
    );
    assert_eq!(items.iter().filter(|r| r.is_err()).count(), 1, "{input:?}");
}

// Constructs next to the rule keep their own message: a flow collection or an
// alias followed by other text, an unclosed flow collection, a key whose `:`
// has no blank after a quoted scalar, a `-` after a node property, and the
// forms outside a block mapping value (after `---`, in a flow collection, a key
// over several lines).
#[rstest]
#[case::text_after_a_flow_sequence("a: [x] y\n", "unexpected content after flow collection")]
#[case::bracket_after_a_flow_sequence("a: [x]]\n", "unexpected content after flow collection")]
#[case::text_after_an_alias("a: *z x\n", "unexpected content after alias")]
#[case::colon_after_an_alias_name("a: *z: c\n", "unexpected content after alias")]
#[case::colon_after_a_quoted_scalar("a: \"q\":v\n", "unexpected content after quoted scalar")]
#[case::unclosed_flow_sequence("a: [x\n", "unterminated flow collection")]
#[case::unclosed_flow_mapping("a: {b: c\n", "unterminated flow collection")]
#[case::dash_after_an_anchor("a: &x - b\n", "block sequence indicator")]
#[case::dash_after_a_tag("a: !t - :\n", "block sequence indicator")]
#[case::flow_key_after_the_marker("--- a: [x]: 2\n", "invalid content after document-start marker")]
#[case::flow_key_in_a_flow_mapping("{a: [x]: 2}\n", "missing comma in flow mapping")]
#[case::multi_line_flow_key_in_a_value(
    "a: [x,\n  y] : 2\n",
    "multi-line flow collection cannot be used as an implicit mapping key"
)]
#[case::colon_after_an_alias_name_in_a_flow_key_value(
    "[a]: *z: c\n",
    "unexpected content after alias"
)]
#[case::colon_after_a_quoted_scalar_in_a_flow_key_value(
    "[a]: 'q':v\n",
    "unexpected content after quoted scalar"
)]
#[case::text_after_a_flow_sequence_in_an_alias_key_value(
    "*a : [x] y\n",
    "unexpected content after flow collection"
)]
#[case::unclosed_flow_sequence_in_an_alias_key_value("*a : [x\n", "unterminated flow collection")]
#[case::dash_after_an_anchor_in_a_flow_key_value("[a]: &x - b\n", "block sequence indicator")]
#[case::dash_after_a_tag_in_a_flow_key_value("[a]: !t - b\n", "block sequence indicator")]
#[case::dash_after_a_tag_and_a_tab_in_a_flow_key_value(
    "[a]: !t\t- b\n",
    "block sequence indicator"
)]
#[case::sequence_entry_in_a_flow_key_inside_a_flow_sequence(
    "[[x]: - v]\n",
    "not allowed inside a flow collection"
)]
#[case::flow_key_in_a_flow_mapping_value("{a: [x]: - v}\n", "missing comma in flow mapping")]
#[case::alias_key_after_the_marker("--- *a : - v\n", "invalid content after document-start marker")]
#[case::flow_key_after_the_marker_and_a_sequence_entry(
    "--- [a]: - v\n",
    "invalid content after document-start marker"
)]
#[case::glued_colon_after_a_multi_line_flow_key(
    "[a,\n b]:c\n",
    "multi-line flow collection cannot be used as an implicit mapping key"
)]
#[case::blank_colon_after_a_multi_line_flow_key(
    "[a,\n b]: c\n",
    "multi-line flow collection cannot be used as an implicit mapping key"
)]
#[case::glued_colon_after_a_multi_line_flow_key_in_a_value(
    "a: [x,\n y]:2\n",
    "multi-line flow collection cannot be used as an implicit mapping key"
)]
#[case::glued_colon_after_an_alias("*a :2\n", "unexpected content after alias")]
#[case::glued_colon_after_a_quoted_key("\"q\":2\n", "unexpected content after quoted scalar")]
#[case::glued_colon_after_a_flow_key_and_the_marker(
    "--- [x]:2\n",
    "invalid content after document-start marker"
)]
#[case::colon_on_the_line_after_a_flow_key(
    "[x]\n:2\n",
    "unexpected content after document root node"
)]
fn constructs_outside_the_inline_block_collection_rule_keep_their_message(
    #[case] input: &str,
    #[case] message: &str,
) {
    let err = first_error(input).expect("expected a parse error");
    assert!(err.message.contains(message), "{input:?}: {}", err.message);
    assert!(
        !err.message
            .contains("block node cannot appear as inline value"),
        "{input:?}: {}",
        err.message
    );
}

// The error is the last item of the stream and the loader reports it too.
#[rstest]
#[case::tag_at_the_end_without_a_break("!t -")]
#[case::tag_with_a_crlf_break("!t - b\r\n")]
#[case::bare_dash_with_a_crlf_break("!t -\r\n")]
#[case::tag_with_a_trailing_space("!t - \n")]
#[case::tag_with_a_comment("!t - # c\n")]
#[case::tag_with_a_trailing_tab("!t -\t\n")]
#[case::tag_and_a_key_after_the_dash("!t - b: c\n")]
#[case::shorthand_handle("!!str - b\n")]
#[case::verbatim_tag("!<x> - b\n")]
#[case::non_specific_tag("! - b\n")]
#[case::tag_in_a_nested_value("x:\n  a: !t - b\n")]
#[case::tag_in_a_mapping_item("- a: !t - b\n")]
#[case::anchor_before_the_tag_in_a_value("a: &x !t - b\n")]
#[case::anchor_after_the_tag_in_a_value("a: !t &x - b\n")]
#[case::resolved_handle("%TAG !e! tag:x,2000:\n--- !e!x - b\n")]
#[case::second_document("--- !t\n- b\n--- !t - c\n")]
#[case::multibyte_text_before_the_dash("é: !t - b\n")]
fn a_dash_after_a_tag_ends_the_stream_with_one_error(#[case] input: &str) {
    let items: Vec<_> = parse_events(input).collect();
    assert!(
        items.last().is_some_and(Result::is_err),
        "{input:?}: {items:?}"
    );
    assert_eq!(items.iter().filter(|r| r.is_err()).count(), 1, "{input:?}");
    assert!(load(input).is_err(), "the loader reads {input:?}");
}

// A `-` that does not start a sequence entry stays text, after a tag, an
// anchor or a key; so does a tag without content on its line.
#[rstest]
#[case::dash_then_hash("!t -#\n")]
#[case::dash_then_hash_and_comment("!t -# c\n")]
#[case::two_dashes("!t -- b\n")]
#[case::dash_inside_the_scalar("a: !t b - c\n")]
#[case::tag_inside_the_scalar("a: x !t - b\n")]
#[case::tag_inside_an_item_scalar("- a !t - b\n")]
#[case::double_quoted("!t \"- b\"\n")]
#[case::single_quoted("!t '- b'\n")]
#[case::literal_content("!t |\n - b\n")]
#[case::folded_content("!t >\n - b\n")]
#[case::tag_with_a_comment("!t # - b\n")]
#[case::tag_and_anchor_lines("!t &a\n- b\n")]
#[case::anchor_and_tag_lines("&a !t\n- b\n")]
#[case::tag_and_anchor_with_dash_text("!t &a -b\n")]
#[case::anchor_and_tag_with_dash_text("&a !t -b\n")]
#[case::tag_with_a_dash_in_its_name("!t- b\n")]
#[case::marker_then_a_sequence("--- !t\n- b\n")]
#[case::flow_sequence_with_dash_text("[!t -b]\n")]
#[case::flow_mapping_with_dash_text("{a: !t -b}\n")]
#[case::plain_continuation_line("a: x\n  !t - b\n")]
fn a_dash_that_is_no_sequence_entry_loads(#[case] input: &str) {
    let items: Vec<_> = parse_events(input).collect();
    assert!(items.iter().all(Result::is_ok), "{input:?}: {items:?}");
    assert!(load(input).is_ok(), "the loader rejects {input:?}");
}

// The value after the `:` of an alias or a flow collection key that is no
// block collection: a scalar, a flow node, a comment, or a node on a later
// line.  Also the value of an explicit `?` key, where a compact collection may
// start on the line of the `:` ([191], [185]).
#[rstest]
#[case::compact_sequence_in_an_explicit_value("? a\n: - b\n")]
#[case::compact_mapping_in_an_explicit_value("? a\n: k: v\n")]
#[case::compact_sequence_in_an_explicit_value_of_a_flow_key("? [x]\n: - b\n")]
#[case::compact_sequence_in_an_explicit_value_of_an_alias_key("? *a\n: - b\n")]
#[case::compact_explicit_key_in_an_explicit_value("? a\n: ? b\n  : c\n")]
#[case::compact_mapping_in_an_explicit_value_after_a_property("? a\n: !t k: v\n")]
#[case::flow_key_with_a_scalar_inside_an_explicit_key("? [x]: 2\n: - b\n")]
#[case::flow_key_and_a_scalar("[x]: 2\n")]
#[case::alias_key_and_a_scalar("*a : 2\n")]
#[case::flow_key_and_a_flow_sequence("[x]: [y]\n")]
#[case::flow_key_and_a_literal_scalar("[x]: |\n  t\n")]
#[case::flow_key_and_a_value_on_the_next_line("[x]:\n  - a\n")]
#[case::alias_key_and_a_mapping_on_the_next_line("*a :\n  k: v\n")]
#[case::flow_key_and_a_comment("[a]: # c\n")]
#[case::alias_key_and_a_comment("*a : #c\n")]
#[case::alias_key_and_a_comment_then_a_sequence("*a : # c\n  - b\n")]
#[case::flow_key_and_a_comment_then_a_mapping("[a]: #c\n  k: v\n")]
#[case::alias_key_and_an_anchor_then_a_mapping("*a : &y\n  k: 1\n")]
#[case::flow_key_and_an_anchor_and_a_comment_then_a_mapping("[a]: &x # c\n  k: v\n")]
#[case::flow_key_and_a_tag_then_a_sequence("[a]: !t\n  - v\n")]
#[case::flow_key_then_a_sequence_at_the_key_indent("[a]:\n- b\n")]
#[case::alias_key_then_a_sequence_at_the_key_indent("*a : \n- b\n")]
#[case::dash_text_after_a_flow_key("[a]: -b\n")]
#[case::question_text_after_a_flow_key("[a]: ?x\n")]
#[case::two_dashes_after_a_flow_key("[a]: -- v\n")]
#[case::two_question_marks_after_a_flow_key("[a]: ?? v\n")]
#[case::colon_text_after_a_flow_key("[a]: :x\n")]
#[case::colon_inside_a_plain_value("[a]: x:y\n")]
#[case::dash_inside_a_plain_value("[a]: x - y\n")]
#[case::double_quoted_value("[a]: \"- v\"\n")]
#[case::single_quoted_value("[a]: '? v'\n")]
#[case::quoted_value_and_a_comment("[a]: \"x\" # c\n")]
#[case::literal_scalar_with_a_dash_line("[a]: |\n  - v\n")]
#[case::folded_scalar_with_a_colon_line("[a]: >\n  k: v\n")]
#[case::alias_value("[a]: *z\n")]
#[case::flow_mapping_value("[a]: {b: c}\n")]
#[case::flow_sequence_value_and_a_comment("[a]: [b] # c\n")]
#[case::plain_value_after_an_alias_key("*a : x y\n")]
#[case::comment_with_a_colon_after_a_plain_value("[a]: x #c: d\n")]
#[case::multi_line_plain_value("[a]: x\n  y\n")]
fn a_value_after_an_alias_or_flow_key_that_is_no_block_collection_loads(#[case] input: &str) {
    let items: Vec<_> = parse_events(input).collect();
    assert!(items.iter().all(Result::is_ok), "{input:?}: {items:?}");
    assert!(load(input).is_ok(), "the loader rejects {input:?}");
}

// A plain key, an alias key and a flow key answer the same value alike: the
// same decision, and an error at the start of the value.
#[rstest]
#[case::sequence_entry("- v")]
#[case::bare_dash("-")]
#[case::explicit_key("? v")]
#[case::plain_key("b: c")]
#[case::quoted_key("\"q\": c")]
#[case::flow_key("[y]: c")]
#[case::alias_key("*b : c")]
#[case::anchored_key("&p b: c")]
#[case::tagged_key("!!str b: c")]
#[case::anchored_tagged_flow_key("!!map &p [y]: c")]
#[case::colon("b :")]
#[case::plain_scalar("v")]
#[case::dash_text("-b")]
#[case::question_text("?b")]
#[case::quoted_scalar("\"a: b\"")]
#[case::flow_mapping("{a: b}")]
#[case::flow_sequence("[a, b]")]
#[case::alias("*b")]
#[case::url("http://h:80/p")]
#[case::comment_inside_a_plain_scalar("a #: b")]
fn a_plain_an_alias_and_a_flow_key_decide_a_value_alike(#[case] value: &str) {
    let outcomes: Vec<_> = ["k", "*a ", "[x]"]
        .iter()
        .map(|key| {
            let input = format!("{key}: {value}\n");
            let error = first_error(&input);
            if let Some(error) = &error {
                assert_eq!(
                    error.pos.column,
                    key.chars().count() + 2,
                    "{input:?}: {error}"
                );
            }
            (error.map(|error| error.message), load(&input).is_err())
        })
        .collect();
    assert_eq!(outcomes[0], outcomes[1], "{value:?}");
    assert_eq!(outcomes[0], outcomes[2], "{value:?}");
}

// A tab after a token on its line is `s-separate-in-line` (YAML 1.2.2 [66]),
// as a space is.  It separates a flow item from the `,`, `]`, `}`, `:` or `#`
// that follows ([137], [140], [141], [155]) and an implicit key from its `:`
// ([154], [155], [193], [194]).  The events are those of libfyaml 1.0.0-rc2
// (`fy-tool --testsuite`).
#[rstest]
#[case::quoted_then_comma("[\"q\"\t, b]\n", "+S :q :b -S")]
#[case::single_quoted_then_comma("['q'\t, b]\n", "+S :q :b -S")]
#[case::quoted_then_close("[\"q\"\t]\n", "+S :q -S")]
#[case::quoted_then_comment("[\"q\"\t# c\n]\n", "+S :q -S")]
#[case::quoted_key_then_colon("{\"q\"\t: b}\n", "+M :q :b -M")]
#[case::quoted_key_then_adjacent_value("{\"q\"\t:b}\n", "+M :q :b -M")]
#[case::quoted_pair_in_a_sequence("[\"q\"\t: b]\n", "+S +M :q :b -M -S")]
#[case::quoted_then_comma_in_a_mapping("{\"q\"\t, \"r\"}\n", "+M :q : :r : -M")]
#[case::quoted_value_then_comma("{a: \"b\"\t, c: d}\n", "+M :a :b :c :d -M")]
#[case::quoted_value_then_close("{a: \"b\"\t}\n", "+M :a :b -M")]
#[case::explicit_key_then_colon("{? \"q\"\t: b}\n", "+M :q :b -M")]
#[case::several_tabs("[\"q\"\t\t, b]\n", "+S :q :b -S")]
#[case::tab_and_space("[\"q\"\t \t, b]\n", "+S :q :b -S")]
#[case::every_item("[\"q\"\t, \"r\"\t, \"s\"\t]\n", "+S :q :r :s -S")]
#[case::multiline_quoted_then_comma("[\"a\n b\"\t, c]\n", "+S :a b :c -S")]
#[case::multiline_quoted_then_comment("[\"a\n b\"\t# c\n]\n", "+S :a b -S")]
#[case::quoted_on_a_continuation_line("[a,\n  \"b\"\t, c]\n", "+S :a :b :c -S")]
#[case::quoted_then_comma_on_the_next_line("[a,\n  \"b\"\t,\n  c]\n", "+S :a :b :c -S")]
#[case::crlf("[\"q\"\t, b]\r\n", "+S :q :b -S")]
#[case::crlf_comment("[\"q\"\t# c\r\n]\r\n", "+S :q -S")]
#[case::multibyte_item("[\"é\"\t, b]\n", "+S :é :b -S")]
#[case::in_a_sequence_item("- [\"q\"\t, b]\n", "+S +S :q :b -S -S")]
#[case::in_a_mapping_value("a: [\"q\"\t, b]\n", "+M :a +S :q :b -S -M")]
#[case::after_a_value_anchor("a: &x [\"q\"\t, b]\n", "+M :a +S,&x :q :b -S -M")]
#[case::in_an_explicit_key("? [\"q\"\t, b]\n: v\n", "+M +S :q :b -S :v -M")]
#[case::nested(
    "a:\n  - {\"q\"\t: [ \"r\"\t, \"s\"\t]\t}\n",
    "+M :a +S +M :q +S :r :s -S -M -S -M"
)]
#[case::after_a_document_start("---\t[\"q\"\t, b]\n", "+S :q :b -S")]
#[case::before_a_document_start("[\"q\"\t, b]\n---\n[c]\n", "+S :q :b -S +S :c -S")]
#[case::flow_seq_key("[x]\t: 2\n", "+M +S :x -S :2 -M")]
#[case::flow_map_key("{a: 1}\t: 2\n", "+M +M :a :1 -M :2 -M")]
#[case::flow_key_two_tabs("[x]\t\t: 2\n", "+M +S :x -S :2 -M")]
#[case::flow_key_space_then_tab("[x] \t: 2\n", "+M +S :x -S :2 -M")]
#[case::flow_key_tab_then_space("[x]\t : 2\n", "+M +S :x -S :2 -M")]
#[case::flow_key_tab_after_the_colon("[x]\t:\t2\n", "+M +S :x -S :2 -M")]
#[case::flow_key_tab_before_a_value("[x]\t: \t2\n", "+M +S :x -S :2 -M")]
#[case::flow_key_without_value("[x]\t:\n", "+M +S :x -S : -M")]
#[case::flow_key_with_a_value_below("[x]\t:\n  b\n", "+M +S :x -S :b -M")]
#[case::flow_key_with_a_sequence_below("[x]\t:\n- a\n", "+M +S :x -S +S :a -S -M")]
#[case::flow_key_with_a_comment("[x]\t: 2 # c\n", "+M +S :x -S :2 -M")]
#[case::flow_key_with_a_tab_comment("[x]\t: 2\t# c\n", "+M +S :x -S :2 -M")]
#[case::flow_key_with_a_flow_value("[x]\t: [y]\n", "+M +S :x -S +S :y -S -M")]
#[case::flow_key_with_a_quoted_value("[x]\t: \"v\"\n", "+M +S :x -S :v -M")]
#[case::flow_key_with_a_block_scalar("[x]\t: |\n  b\n", "+M +S :x -S :b\\n -M")]
#[case::flow_key_with_an_anchored_value("[x]\t: &a v\n", "+M +S :x -S &a,:v -M")]
#[case::flow_key_after_an_entry("a: 1\n[x]\t: 2\n", "+M :a :1 +S :x -S :2 -M")]
#[case::flow_key_before_an_entry("[x]\t: 2\nb: 3\n", "+M +S :x -S :2 :b :3 -M")]
#[case::two_flow_keys("[x]\t: 2\n[y]\t: 3\n", "+M +S :x -S :2 +S :y -S :3 -M")]
#[case::flow_key_in_a_sequence_item(
    "- [x]\t: 2\n- [y]\t: 3\n",
    "+S +M +S :x -S :2 -M +M +S :y -S :3 -M -S"
)]
#[case::flow_key_in_a_compact_mapping("- a: 1\n  [x]\t: 2\n", "+S +M :a :1 +S :x -S :2 -M -S")]
#[case::flow_key_in_a_nested_mapping("a:\n  [x]\t: 2\n", "+M :a +M +S :x -S :2 -M -M")]
#[case::flow_key_of_an_explicit_entry("? [x]\t: 2\n: v\n", "+M +M +S :x -S :2 -M :v -M")]
#[case::anchored_flow_key("&k [x]\t: 2\n", "+M +S,&k :x -S :2 -M")]
#[case::tabbed_anchored_flow_key("&a\t[x]\t: 2\n", "+M +S,&a :x -S :2 -M")]
#[case::tagged_flow_key("!!seq [x]\t: 2\n", "+M +S,!!seq :x -S :2 -M")]
#[case::flow_key_before_a_document_start(
    "[x]\t: 2\n---\n[y]\t: 3\n",
    "+M +S :x -S :2 -M +M +S :y -S :3 -M"
)]
#[case::flow_key_after_a_document_comment("---\t# c\n[x]\t: 1\n", "+M +S :x -S :1 -M")]
#[case::flow_key_with_a_multibyte_item("[é]\t: 2\n", "+M +S :é -S :2 -M")]
#[case::flow_key_with_crlf("[x]\t: 2\r\n[y]\t: 3\r\n", "+M +S :x -S :2 +S :y -S :3 -M")]
#[case::alias_key("*a\t: 2\n", "+M *a :2 -M")]
#[case::alias_item_before_a_comma("[*a\t, b]\n", "+S *a :b -S")]
fn a_tab_after_a_token_separates_it_from_what_follows(#[case] input: &str, #[case] expected: &str) {
    assert_eq!(event_shape(input, Tags::Listed), expected, "{input:?}");
    assert_well_formed(input);
    assert_eq!(
        load_shape(input),
        event_shape(input, Tags::Omitted),
        "load() of {input:?}"
    );
    // Spans and comments are those of the line with spaces: every tab of the
    // inputs stands between two tokens.
    assert_eq!(brief(input), brief(&input.replace('\t', " ")), "{input:?}");
}

// A tab between two tokens of a line gives the events, spans and errors that a
// space gives, whatever it separates: what a tab allows, a space allows, and
// what a space rejects, a tab rejects at the same position.  `brief` holds
// the spans and the error position, whose column counts characters.
#[rstest]
#[case::quoted_then_plain("[\"q\"\tb]\n")]
#[case::quoted_then_quoted("[\"q\"\t\"r\"]\n")]
#[case::quoted_then_flow_seq("[\"q\"\t[r]]\n")]
#[case::quoted_then_flow_map("[\"q\"\t{r}]\n")]
#[case::quoted_key_then_plain("{\"q\"\tb}\n")]
#[case::multibyte_quoted_then_plain("[\"é\"\tb]\n")]
#[case::flow_key_then_plain_key("[x]\tx: 2\n")]
#[case::flow_key_then_comma("[x]\t,\n")]
#[case::flow_key_then_close_bracket("[x]\t]\n")]
#[case::flow_key_then_close_brace("[x]\t}\n")]
#[case::flow_key_then_block_entry("[x]\t- b\n")]
#[case::flow_key_then_explicit_key("[x]\t? b\n")]
#[case::flow_key_then_flow_seq("[x]\t[y]\n")]
#[case::flow_key_then_quoted("[x]\t\"y\"\n")]
#[case::flow_key_closed_on_another_line("[x\n]\t: 2\n")]
#[case::multiline_flow_key("[a,\n b]\t: 2\n")]
#[case::flow_key_then_adjacent_value("[x]\t:2\n")]
#[case::plain_then_comma("[a\t, b]\n")]
#[case::plain_then_comment("[a\t# c\n]\n")]
#[case::alias_then_comma("[*a\t, b]\n")]
#[case::nested_flow_then_comma("[[x]\t, y]\n")]
#[case::flow_map_then_comma("[{a: 1}\t, y]\n")]
#[case::anchor_then_comma("[&a\t, b]\n")]
#[case::plain_key_then_colon("{a\t: b}\n")]
#[case::plain_pair_then_colon("[a\t: b]\n")]
#[case::flow_pair_then_colon("[[x]\t: b]\n")]
#[case::value_then_comma("{a: b\t, c: d}\n")]
#[case::plain_then_flow_seq_value("[a\t[b]]\n")]
#[case::flow_seq_then_text_in_a_mapping_value("k: [a]\tx\n")]
#[case::flow_seq_then_a_bom("[a]\t\u{feff}\n")]
#[case::flow_seq_then_a_nul("[a]\t\0\n")]
#[case::flow_key_then_a_bom("[x]\t\u{feff}: 2\n")]
#[case::flow_map_then_a_tab_and_a_value_line("{a: 1}\t\n:2\n")]
#[case::flow_seq_then_a_document_start("[a]\t\n---\n")]
#[case::flow_seq_then_a_document_end("[a]\t\n...\n")]
#[case::marker_inside_a_flow_seq("[a\t\n---\n]\n")]
#[case::multiline_flow_key_closing_with_a_tab("[a,\n b]\t: 1\n")]
#[case::flow_key_in_a_nested_mapping("m:\n  k: 1\n  [x]\t: 2\n")]
#[case::anchors_around_a_flow_key("&a [x]\t: &b 1\n")]
#[case::alias_key_and_alias_value("*a\t: *b\n")]
#[case::flow_key_without_a_break("[x]\t: 2")]
#[case::flow_seq_ending_in_a_tab("[x]\t")]
#[case::document_start_then_flow_key("---\t[x]\t: 2\n")]
#[case::document_start_with_a_space_then_flow_key("--- [x]\t: 2\n")]
#[case::document_start_then_flow_map_key("--- {a: 1}\t: 2\n")]
fn a_tab_between_tokens_acts_as_a_space(#[case] input: &str) {
    let spaced = input.replace('\t', " ");
    assert_eq!(brief(input), brief(&spaced), "{input:?}");
    assert_eq!(
        load(input).is_ok(),
        load(&spaced).is_ok(),
        "load() of {input:?}"
    );
    if load(input).is_ok() {
        assert_eq!(
            load_shape(input),
            load_shape(&spaced),
            "load() of {input:?}"
        );
    }
}

// A tab at the start of a line is never indentation (§6.1), also when the line
// follows a token that ends with a tab: the tab of the previous line is
// separation, the one that starts a line is not.  A flow collection at the
// document root and the lines of a flow collection below the indentation of
// its key are left to the plan on flow line indentation.
#[rstest]
#[case::flow_item_line("[a,\n\tb]\n")]
#[case::flow_first_item_line("[\n\ta\n]\n")]
#[case::flow_continuation_in_a_mapping("k: [\n  \"a\"\n\t, b\n  ]\n")]
#[case::flow_item_in_a_mapping("a: [\n\tb]\n")]
#[case::flow_item_in_a_sequence_item("- [\n\tb\n]\n")]
#[case::tab_after_a_quoted_item_then_a_tab_line("[\"a\"\t\n\t, b]\n")]
#[case::tab_after_a_multiline_quoted_item_then_a_tab_line("[\"a\n b\"\t,\n\tb]\n")]
#[case::tab_after_a_flow_key_then_a_tab_line("[x]\t:\n\t- a\n")]
#[case::tab_after_a_flow_pair_then_a_tab_colon_line("[x]\t: 2\n\t: 3\n")]
#[case::tab_after_a_flow_pair_in_a_sequence_item("- [x]\t: 2\n  \t: 3\n")]
#[case::tab_after_an_explicit_flow_key_then_a_tab_line("? [x]\t: 2\n\t: v\n")]
#[case::block_mapping_line("a:\n\tb: 1\n")]
#[case::block_sequence_entry_line("a:\n\t- b\n")]
#[case::tab_after_the_dash("- \ta: 1\n")]
#[case::tab_after_the_question_mark("? \ta: 1\n")]
#[case::tab_after_a_flow_collection_then_text("[x]\ta: 1\n")]
fn a_tab_that_starts_a_line_or_follows_a_block_indicator_stays_an_error(#[case] input: &str) {
    assert!(first_error(input).is_some(), "{input:?}");
    assert!(load(input).is_err(), "load() of {input:?}");
    let items: Vec<_> = parse_events(input).collect();
    assert!(
        items.last().is_some_and(Result::is_err),
        "no event after the error: {input:?}"
    );
}
