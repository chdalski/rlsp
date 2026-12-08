// SPDX-License-Identifier: MIT
//
// A node's properties are separated from its content (YAML 1.2.2 [96]
// `c-ns-properties`, [161] `ns-flow-node`: `c-ns-properties s-separate
// ns-flow-content`).  After an anchor or a tag the line ends, or a space or a
// tab follows; in a flow collection a `,`, `]` or `}` may follow too, which
// ends an empty node.  The anchor scanner ends a name at a flow indicator or a
// character that is no `ns-char`, and the tag scanner at a character that is
// no `ns-tag-char`, so a glued node is an error at the property.

use rlsp_yaml_parser::{Error, Event, Span, load, parse_events};
use rstest::rstest;

use super::libfyaml_events::render_events;

const ANCHOR_ERROR: &str = "anchor must be separated from node content by whitespace";
const TAG_ERROR: &str = "tag must be separated from node content by whitespace";

/// The one error of the event stream, which is its last item, after a check
/// that `load` fails too.
fn only_error(input: &str) -> Error {
    assert!(load(input).is_err(), "{input:?}");
    let mut items: Vec<_> = parse_events(input).collect();
    let error = items.pop().unwrap().unwrap_err();
    assert!(items.iter().all(Result::is_ok), "{input:?}");
    error
}

fn assert_error(input: &str, message: &str, position: (usize, usize)) {
    let error = only_error(input);

    assert_eq!(error.message, message, "{input:?}");
    assert_eq!((error.pos.line, error.pos.column), position, "{input:?}");
}

// libfyaml 1.0.0-rc2 loads the anchors glued to a flow collection: see
// "[96], [161] — an anchor glued to a flow collection" under "Deviations from
// libfyaml" in `docs/conformance/design-decisions.md`.
#[rstest]
#[case::flow_sequence_at_the_root("&a[x]\n", (1, 0))]
#[case::flow_mapping_at_the_root("&a{a: 1}\n", (1, 0))]
#[case::mapping_value("k: &a[x]\n", (1, 3))]
#[case::sequence_entry("- &a[x]\n", (1, 2))]
#[case::explicit_key("? &a[x]\n", (1, 2))]
#[case::after_a_tag("!t &a[x]\n", (1, 3))]
#[case::in_a_flow_sequence("[&a[x]]\n", (1, 1))]
#[case::flow_sequence_key_in_a_flow_mapping("{&a[x]: 1}\n", (1, 1))]
#[case::flow_mapping_key_in_a_flow_mapping("{&a{b: 1}: 2}\n", (1, 1))]
#[case::control_character_before_a_key("&a\x01[x]: v\n", (1, 0))]
#[case::control_character_before_a_space("&a\x01 x\n", (1, 0))]
#[case::byte_order_mark("- &a\u{feff}x\n", (1, 2))]
#[case::after_a_multi_byte_key("\u{e9}: &a[x]\n", (1, 3))]
#[case::after_a_multi_byte_entry("[\u{e9}, &a[x]]\n", (1, 4))]
#[case::comma_in_block_context("- &a,\n", (1, 2))]
#[case::second_anchor_in_block_context("&a &b[x]\n", (1, 3))]
#[case::second_anchor_in_a_flow_sequence("[&a &b[x]]\n", (1, 4))]
fn anchor_glued_to_content_is_an_error_at_the_anchor(
    #[case] input: &str,
    #[case] position: (usize, usize),
) {
    assert_error(input, ANCHOR_ERROR, position);
}

#[rstest]
#[case::double_quoted_at_the_root("!t\"x\"\n", (1, 0))]
#[case::double_quoted_mapping_value("k: !t\"x\"\n", (1, 3))]
#[case::double_quoted_sequence_entry("- !t\"x\"\n", (1, 2))]
#[case::double_quoted_key_after_an_anchor("&a !t\"x\": v\n", (1, 3))]
#[case::double_quoted_key_on_the_marker_line("--- !t\"x\": v\n", (1, 4))]
#[case::double_quoted_after_a_secondary_tag("!!str\"x\"\n", (1, 0))]
#[case::double_quoted_after_a_named_handle(
    "%TAG !e! tag:e,2000:\n---\n!e!a\"x\"\n",
    (3, 0)
)]
#[case::double_quoted_before_a_comment("- !t\"x\" # c\n", (1, 2))]
#[case::less_than_sign("!foo<bar val\n", (1, 0))]
#[case::literal_at_the_root("!t|\n x\n", (1, 0))]
#[case::literal_mapping_value("k: !t|\n x\n", (1, 3))]
#[case::folded_mapping_value("k: !t>\n x\n", (1, 3))]
#[case::literal_on_the_marker_line("--- !t|\n x\n", (1, 4))]
#[case::letter_outside_ascii("!t\u{e9}\n", (1, 0))]
#[case::letter_outside_ascii_after_a_bare_bang("!\u{e9} b\n", (1, 0))]
#[case::double_quoted_in_a_flow_sequence("[!t\"x\"]\n", (1, 1))]
#[case::flow_sequence_in_a_flow_sequence("[!t[x]]\n", (1, 1))]
#[case::flow_mapping_in_a_flow_sequence("[!t{a: 1}]\n", (1, 1))]
#[case::second_tag_in_block_context("!a !b\"x\"\n", (1, 3))]
#[case::second_tag_in_a_flow_sequence("[!a !b\"x\"]\n", (1, 4))]
fn tag_glued_to_content_is_an_error_at_the_tag(
    #[case] input: &str,
    #[case] position: (usize, usize),
) {
    assert_error(input, TAG_ERROR, position);
}

// These are errors before the shared predicate too, with the same message and
// position.
#[rstest]
#[case::tag_before_a_flow_sequence("!t[x]\n", TAG_ERROR, (1, 0))]
#[case::tag_before_a_flow_mapping("!t{a: 1}\n", TAG_ERROR, (1, 0))]
#[case::verbatim_tag_before_a_letter("!<x>a\n", TAG_ERROR, (1, 0))]
#[case::verbatim_tag_before_a_letter_in_a_flow_sequence("[!<x>a]\n", TAG_ERROR, (1, 1))]
#[case::verbatim_tag_before_a_colon("!<x>: v\n", TAG_ERROR, (1, 0))]
#[case::verbatim_tag_before_a_colon_in_a_flow_mapping("{!<x>: v}\n", TAG_ERROR, (1, 1))]
#[case::tag_before_a_comma_in_block_context("- !t,\n", TAG_ERROR, (1, 2))]
#[case::anchor_on_the_marker_line(
    "--- &a[x]\n",
    "invalid content after document-start marker '---'",
    (1, 4)
)]
#[case::second_tag_before_a_separation("[!a !b]\n", "a node may not have more than one tag", (1, 4))]
fn property_errors_that_stay(
    #[case] input: &str,
    #[case] message: &str,
    #[case] position: (usize, usize),
) {
    assert_error(input, message, position);
}

// In a flow collection a `,`, `]` or `}` after a verbatim tag ends an empty
// node, as after a shorthand tag; before the shared predicate these were the
// tag error.
#[rstest]
#[case::sequence_end("[!<x>]\n", "+STR\n+DOC\n+SEQ []\n=VAL <x> :\n-SEQ\n-DOC\n-STR\n")]
#[case::comma_in_a_sequence(
    "[!<x>,b]\n",
    "+STR\n+DOC\n+SEQ []\n=VAL <x> :\n=VAL :b\n-SEQ\n-DOC\n-STR\n"
)]
#[case::mapping_end(
    "{!<x>}\n",
    "+STR\n+DOC\n+MAP {}\n=VAL <x> :\n=VAL :\n-MAP\n-DOC\n-STR\n"
)]
#[case::comma_in_a_mapping(
    "{!<x>,b}\n",
    "+STR\n+DOC\n+MAP {}\n=VAL <x> :\n=VAL :\n=VAL :b\n=VAL :\n-MAP\n-DOC\n-STR\n"
)]
fn verbatim_tag_before_the_end_of_a_flow_entry_is_an_empty_node(
    #[case] input: &str,
    #[case] events: &str,
) {
    assert_eq!(render_events(input).as_deref(), Ok(events), "{input:?}");
    assert!(load(input).is_ok(), "{input:?}");
}

// The empty node and its tag have the spans they have after a shorthand tag
// (`[!t]` and `{!t}`: tag 1..3, node 3..3; `[!t,b]` and `{!t,b}`: node 4..4).
#[rstest]
#[case::sequence_end("[!<x>]\n", Span { start: 1, end: 5 }, Span { start: 5, end: 5 })]
#[case::comma("[!<x>,b]\n", Span { start: 1, end: 5 }, Span { start: 6, end: 6 })]
#[case::mapping_end("{!<x>}\n", Span { start: 1, end: 5 }, Span { start: 5, end: 5 })]
#[case::comma_in_a_mapping("{!<x>,b}\n", Span { start: 1, end: 5 }, Span { start: 6, end: 6 })]
fn verbatim_tag_of_an_empty_flow_node_has_the_spans_of_a_shorthand_tag(
    #[case] input: &str,
    #[case] tag_span: Span,
    #[case] node_span: Span,
) {
    let tagged: Vec<(Option<Span>, Span)> = parse_events(input)
        .map(Result::unwrap)
        .filter_map(|(event, span)| {
            if let Event::Scalar {
                meta: Some(meta), ..
            } = event
            {
                Some((meta.tag_loc, span))
            } else {
                None
            }
        })
        .collect();

    assert_eq!(tagged, [(Some(tag_span), node_span)], "{input:?}");
}

// Inputs whose properties are separated, or which hold no glued node: they
// load what they load before the shared predicate.
#[rstest]
#[case::double_quote_in_an_anchor_name("&a\"x\"\n", "=VAL &a\"x\" :\n")]
#[case::single_quote_in_an_anchor_name("&a'x'\n", "=VAL &a'x' :\n")]
#[case::bar_in_an_anchor_name("k: &a|\n x\n", "+MAP\n=VAL :k\n=VAL &a| :x\n-MAP\n")]
#[case::single_quote_in_a_tag("!t'x'\n", "=VAL <!t'x'> :\n")]
#[case::colon_in_an_anchor_name("&a: v\n", "=VAL &a: :v\n")]
#[case::colon_in_a_tag("!t: v\n", "=VAL <!t:> :v\n")]
#[case::anchor_before_a_sequence_end("[&a]\n", "+SEQ []\n=VAL &a :\n-SEQ\n")]
#[case::tag_before_a_sequence_end("[!t]\n", "+SEQ []\n=VAL <!t> :\n-SEQ\n")]
#[case::anchor_before_a_comma("[&a,b]\n", "+SEQ []\n=VAL &a :\n=VAL :b\n-SEQ\n")]
#[case::tag_before_a_comma("[!t,b]\n", "+SEQ []\n=VAL <!t> :\n=VAL :b\n-SEQ\n")]
#[case::anchor_before_a_mapping_end("{&a}\n", "+MAP {}\n=VAL &a :\n=VAL :\n-MAP\n")]
#[case::tag_before_a_mapping_end("{!t}\n", "+MAP {}\n=VAL <!t> :\n=VAL :\n-MAP\n")]
#[case::tag_before_a_space("[!t ]\n", "+SEQ []\n=VAL <!t> :\n-SEQ\n")]
#[case::anchor_alone("&a\n", "=VAL &a :\n")]
#[case::tag_alone("!t\n", "=VAL <!t> :\n")]
#[case::verbatim_tag_alone("!<x>\n", "=VAL <x> :\n")]
#[case::verbatim_tag_before_a_space("!<x> a\n", "=VAL <x> :a\n")]
#[case::verbatim_tag_as_a_mapping_value("k: !<x>\n", "+MAP\n=VAL :k\n=VAL <x> :\n-MAP\n")]
#[case::colon_in_an_anchor_name_in_a_flow_sequence("[&a: v]\n", "+SEQ []\n=VAL &a: :v\n-SEQ\n")]
#[case::colon_in_a_tag_in_a_flow_mapping("{!t: v}\n", "+MAP {}\n=VAL <!t:> :v\n=VAL :\n-MAP\n")]
#[case::anchor_before_a_space_in_a_flow_sequence("[&a :v]\n", "+SEQ []\n=VAL &a ::v\n-SEQ\n")]
#[case::anchor_and_a_line_end_in_a_flow_sequence(
    "[&a\n[x]]\n",
    "+SEQ []\n+SEQ [] &a\n=VAL :x\n-SEQ\n-SEQ\n"
)]
#[case::tag_and_a_line_end_in_a_flow_sequence("[!t\n x]\n", "+SEQ []\n=VAL <!t> :x\n-SEQ\n")]
#[case::anchor_before_a_tab("&a\t[x]\n", "+SEQ [] &a\n=VAL :x\n-SEQ\n")]
#[case::tag_before_a_tab("!t\t\"x\"\n", "=VAL <!t> \"x\n")]
#[case::anchor_on_the_marker_line("--- &a x\n", "=VAL &a :x\n")]
#[case::anchor_alone_on_the_marker_line("--- &a\n", "=VAL &a :\n")]
#[case::anchor_and_crlf_line_breaks("&a\r\n[x]\r\n", "+SEQ [] &a\n=VAL :x\n-SEQ\n")]
fn separated_property_keeps_its_node(#[case] input: &str, #[case] node_events: &str) {
    let events = render_events(input).unwrap();
    let document_start = if input.starts_with("---") {
        "+DOC ---\n"
    } else {
        "+DOC\n"
    };

    assert_eq!(
        events,
        format!("+STR\n{document_start}{node_events}-DOC\n-STR\n"),
        "{input:?}"
    );
    assert!(load(input).is_ok(), "{input:?}");
}
