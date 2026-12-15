// SPDX-License-Identifier: MIT
//
// A node with an anchor may follow `---` on the marker line (YAML 1.2.2 [208]
// `l-explicit-document` → [207] → [196] `s-l+block-node` → [197]
// `s-l+flow-in-block` → [161] `ns-flow-node`: properties and flow content).  A
// block mapping cannot start there ([200] `s-l+block-collection` needs a line
// break first), so a line that is an implicit key stays an error.  A `: `
// inside the flow collection, the quoted scalar or a comment is no key.

use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{Error, Event, Span, load, parse_events};
use rstest::rstest;

const MARKER_LINE_ERROR: &str = "invalid content after document-start marker '---'";

/// The anchor of the first node event of `input`.
fn first_node_anchor(input: &str) -> Option<String> {
    parse_events(input)
        .map(Result::unwrap)
        .find_map(|(event, _)| {
            if let Event::Scalar { meta, .. }
            | Event::MappingStart { meta, .. }
            | Event::SequenceStart { meta, .. } = event
            {
                Some(meta.and_then(|meta| meta.anchor.map(str::to_owned)))
            } else {
                None
            }
        })
        .flatten()
}

/// The root of the one document of `input`, after a check that the first node
/// event carries the anchor `anchor` too.
fn root_with_anchor(input: &str, anchor: &str) -> Node<Span> {
    assert_eq!(
        first_node_anchor(input).as_deref(),
        Some(anchor),
        "{input:?}"
    );
    let mut docs: Vec<Document<Span>> = load(input).unwrap();
    assert_eq!(docs.len(), 1, "{input:?}");
    let root = docs.remove(0).root;
    assert_eq!(root.anchor(), Some(anchor), "{input:?}");
    root
}

/// The first error of the event stream, after a check that `load` fails too.
fn first_error(input: &str) -> Error {
    assert!(load(input).is_err(), "{input:?}");
    parse_events(input).find_map(Result::err).unwrap()
}

fn scalar_value(node: &Node<Span>) -> Option<&str> {
    if let Node::Scalar { value, .. } = node {
        Some(value)
    } else {
        None
    }
}

const fn mapping_len(node: &Node<Span>) -> Option<usize> {
    if let Node::Mapping { entries, .. } = node {
        Some(entries.len())
    } else {
        None
    }
}

const fn sequence_len(node: &Node<Span>) -> Option<usize> {
    if let Node::Sequence { items, .. } = node {
        Some(items.len())
    } else {
        None
    }
}

#[rstest]
#[case::single_pair("--- &a {a: 1}\n", "a", 1)]
#[case::tag_after_the_anchor("--- &a !t {a: 1}\n", "a", 1)]
#[case::alias_to_itself("--- &a {a: *a}\n", "a", 1)]
#[case::comment_after_the_mapping("--- &a {a: 1} # c\n", "a", 1)]
#[case::nested_collections("--- &a {a: [b, {c: d}]}\n", "a", 1)]
#[case::quoted_key_with_colon("--- &a {\"a: b\": 1, c: 2}\n", "a", 2)]
#[case::closed_on_a_later_line("--- &a {a: 1\n}\n", "a", 1)]
#[case::tab_after_the_anchor("--- &a\t{a: 1}\n", "a", 1)]
#[case::multi_byte_anchor_name("--- &é {é: 1}\n", "é", 1)]
#[case::verbatim_tag_after_the_anchor("--- &a !<tag:x> {a: 1}\n", "a", 1)]
fn an_anchored_flow_mapping_loads_on_the_marker_line(
    #[case] input: &str,
    #[case] anchor: &str,
    #[case] entries: usize,
) {
    let root = root_with_anchor(input, anchor);

    assert_eq!(mapping_len(&root), Some(entries), "{input:?}");
}

#[rstest]
#[case::single_pair_entry("--- &a [a: 1]\n", 1)]
#[case::comment_with_colon("--- &a [a, b] # c: d\n", 2)]
fn an_anchored_flow_sequence_loads_on_the_marker_line(#[case] input: &str, #[case] items: usize) {
    let root = root_with_anchor(input, "a");

    assert_eq!(sequence_len(&root), Some(items), "{input:?}");
}

#[rstest]
#[case::double_quoted("--- &a \"x: y\"\n", "x: y")]
#[case::single_quoted("--- &a 'x: y'\n", "x: y")]
#[case::double_quoted_with_escaped_quote("--- &a \"x\\\"y: z\"\n", "x\"y: z")]
#[case::single_quoted_with_doubled_quote("--- &a 'it''s: x'\n", "it's: x")]
#[case::plain_before_a_comment_with_colon("--- &a x # c: d\n", "x")]
#[case::no_node_before_a_comment_with_colon("--- &a # c: d\n", "")]
#[case::tag_that_holds_a_quote_and_a_colon("--- &a !t'x': v\n", "v")]
fn an_anchored_scalar_with_a_colon_in_it_or_after_it_loads_on_the_marker_line(
    #[case] input: &str,
    #[case] value: &str,
) {
    let root = root_with_anchor(input, "a");

    assert_eq!(scalar_value(&root), Some(value), "{input:?}");
}

#[rstest]
#[case::plain_key("--- &anchor a: b\n")]
#[case::flow_mapping_key("--- &a {a: 1}: v\n")]
#[case::flow_sequence_key("--- &a [x]: v\n")]
#[case::single_quoted_key("--- &a 'x: y': z\n")]
#[case::double_quoted_key("--- &a \"a\": 1\n")]
#[case::alias_key("--- &a *b : v\n")]
#[case::tagged_key("--- &a !t a: b\n")]
#[case::key_with_empty_value("--- &a a:\n")]
fn an_anchored_key_is_an_error_at_the_start_of_the_content(#[case] input: &str) {
    let error = first_error(input);

    assert_eq!(error.message, MARKER_LINE_ERROR, "{input:?}");
    assert_eq!(
        (error.pos.byte_offset, error.pos.line, error.pos.column),
        (4, 1, 4),
        "{input:?}"
    );
}

// The error stands at the first character after the property that is glued
// to what follows it.
#[rstest]
#[case::glued_flow_sequence_key("--- &a", "[x]: v\n")]
#[case::glued_flow_mapping_key("--- &a", "{a: 1}: v\n")]
#[case::glued_flow_mapping("--- &a", "{a: 1}\n")]
#[case::glued_flow_sequence("--- &a", "[a: 1]\n")]
#[case::glued_flow_sequence_without_colon("--- &a", "[x]\n")]
#[case::control_character_after_the_name("--- &a", "\u{1}[x]: v\n")]
#[case::non_character_after_the_name("--- &a", "\u{FFFE}[x]: v\n")]
#[case::delete_character_after_the_name("--- &a", "\u{7F}[x]: v\n")]
#[case::control_character_before_a_flow_mapping("--- &a", "\u{1}{a: 1}\n")]
#[case::comma_after_the_name("--- &a", ",b\n")]
#[case::tag_glued_to_a_double_quoted_key("--- &a !t", "\"x\": v\n")]
#[case::secondary_tag_glued_to_a_double_quoted_key("--- &a !!str", "\"x\": v\n")]
#[case::non_specific_tag_glued_to_a_double_quoted_key("--- &a !", "\"x\": v\n")]
#[case::tag_glued_to_a_double_quoted_scalar("--- &a !t", "\"x\"\n")]
#[case::non_specific_tag_glued_to_multi_byte_text("--- &a !", "é x\n")]
#[case::second_anchor_glued_to_a_flow_sequence_key("--- &a !t &b", "[x]: v\n")]
#[case::closing_bracket_after_the_name("--- &a", "]\n")]
#[case::multi_byte_anchor_name("--- &é", "[x]\n")]
fn content_glued_to_a_property_is_an_error_at_its_first_character(
    #[case] before: &str,
    #[case] from_the_error: &str,
) {
    let input = format!("{before}{from_the_error}");
    let error = first_error(&input);

    assert_eq!(error.message, MARKER_LINE_ERROR, "{input:?}");
    assert_eq!(
        (error.pos.byte_offset, error.pos.line, error.pos.column),
        (before.len(), 1, before.chars().count()),
        "{input:?}"
    );
}

#[rstest]
#[case::key_closed_on_a_later_line("--- &a {a: 1\n}: v\n")]
#[case::two_anchors("--- &a &b {a: 1}\n")]
#[case::anchor_on_an_alias("--- &a *b\n")]
#[case::block_sequence_entry("--- &a - b\n")]
#[case::text_after_a_quoted_scalar("--- &a \"x: y\" z\n")]
#[case::anchor_without_a_name("--- &[x]\n")]
fn other_invalid_content_after_an_anchor_stays_an_error(#[case] input: &str) {
    assert!(load(input).is_err(), "{input:?}");
    assert!(parse_events(input).any(|event| event.is_err()), "{input:?}");
}

#[rstest]
#[case::double_quoted_key("--- \"a\": 1\n")]
#[case::single_quoted_key("--- 'a': 1\n")]
#[case::tagged_key("--- !t a: b\n")]
fn a_quoted_or_tagged_key_on_the_marker_line_loads_as_before(#[case] input: &str) {
    // Kept by the plan's Decisions entry "Marker line with a tag or a quoted
    // key": the user's decision on these forms is open.
    let docs: Vec<Document<Span>> = load(input).unwrap();

    assert_eq!(docs.len(), 1, "{input:?}");
    assert_eq!(mapping_len(&docs[0].root), Some(1), "{input:?}");
    assert!(parse_events(input).all(|event| event.is_ok()), "{input:?}");
}

#[test]
fn a_deep_flow_collection_after_an_anchor_does_not_panic() {
    let depth = 2_000;
    let input = format!("--- &a {}{}\n", "[".repeat(depth), "]".repeat(depth));

    // The nesting limit of the parser decides between a value and an error.
    let events_fail = parse_events(&input).any(|event| event.is_err());

    assert_eq!(load(&input).is_err(), events_fail);
}

#[test]
fn a_long_quoted_scalar_with_many_colons_after_an_anchor_loads() {
    let text = "k: ".repeat(50_000);
    let input = format!("--- &a \"{text}\"\n");

    let root = root_with_anchor(&input, "a");

    assert_eq!(scalar_value(&root), Some(text.as_str()));
}
