// SPDX-License-Identifier: MIT
//
// A document without content has the empty node (YAML 1.2.2 [208]
// `l-explicit-document`, [106] `e-node`): `parse_events` yields an empty plain
// scalar at the document's end, and `load` reads it as the root.

use rlsp_yaml_parser::loader::LoaderBuilder;
use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{Event, ScalarStyle, load, parse_events};
use rstest::rstest;

/// The events of `input` with their spans, one word each: `+DOC`, `-DOC`,
/// `=VAL` for a scalar without properties, `#` for a comment, `node` for any
/// other node event.  The stream events are left out.
fn document_events(input: &str) -> Vec<(&'static str, usize, usize)> {
    parse_events(input)
        .map(Result::unwrap)
        .filter_map(|(event, span)| {
            let word = match event {
                Event::StreamStart | Event::StreamEnd => return None,
                Event::DocumentStart { .. } => "+DOC",
                Event::DocumentEnd { .. } => "-DOC",
                Event::Comment { .. } => "#",
                Event::Scalar {
                    value,
                    style: ScalarStyle::Plain,
                    meta: None,
                } if value.is_empty() => "=VAL",
                Event::Scalar { .. }
                | Event::Alias { .. }
                | Event::SequenceStart { .. }
                | Event::SequenceEnd
                | Event::MappingStart { .. }
                | Event::MappingEnd => "node",
            };
            Some((word, span.start as usize, span.end as usize))
        })
        .collect()
}

/// For each document, the offset of its root if the root is an empty scalar
/// without properties and with a zero-width span.
fn empty_roots(input: &str) -> Vec<Option<u32>> {
    load(input)
        .unwrap()
        .iter()
        .map(|document| match &document.root {
            Node::Scalar {
                value,
                style: ScalarStyle::Plain,
                loc,
                meta: None,
                ..
            } if value.is_empty() && loc.start == loc.end => Some(loc.start),
            Node::Scalar { .. }
            | Node::Mapping { .. }
            | Node::Sequence { .. }
            | Node::Alias { .. } => None,
        })
        .collect()
}

#[rstest]
#[case::two_markers(
    "---\n---\n",
    &[("+DOC", 0, 3), ("=VAL", 4, 4), ("-DOC", 4, 4), ("+DOC", 4, 7), ("=VAL", 8, 8), ("-DOC", 8, 8)],
    &[Some(4), Some(8)]
)]
#[case::marker_alone("---\n", &[("+DOC", 0, 3), ("=VAL", 4, 4), ("-DOC", 4, 4)], &[Some(4)])]
#[case::marker_without_a_line_break("---", &[("+DOC", 0, 3), ("=VAL", 3, 3), ("-DOC", 3, 3)], &[Some(3)])]
#[case::marker_and_document_end(
    "---\n...\n",
    &[("+DOC", 0, 3), ("=VAL", 4, 4), ("-DOC", 4, 7)],
    &[Some(4)]
)]
#[case::marker_after_a_document(
    "a\n---\n",
    &[("+DOC", 0, 0), ("node", 0, 1), ("-DOC", 2, 2), ("+DOC", 2, 5), ("=VAL", 6, 6), ("-DOC", 6, 6)],
    &[None, Some(6)]
)]
#[case::comment_on_the_marker_line(
    "--- # c\n",
    &[("+DOC", 0, 3), ("#", 4, 7), ("=VAL", 8, 8), ("-DOC", 8, 8)],
    &[Some(8)]
)]
#[case::comment_line_before_the_document_end(
    "---\n# c\n...\n",
    &[("+DOC", 0, 3), ("#", 4, 7), ("=VAL", 8, 8), ("-DOC", 8, 11)],
    &[Some(8)]
)]
#[case::directive_before_the_marker(
    "%YAML 1.2\n---\n",
    &[("+DOC", 10, 13), ("=VAL", 14, 14), ("-DOC", 14, 14)],
    &[Some(14)]
)]
fn document_without_content_has_an_empty_scalar_at_its_end(
    #[case] input: &str,
    #[case] events: &[(&str, usize, usize)],
    #[case] roots: &[Option<u32>],
) {
    assert_eq!(document_events(input), events, "{input:?}");
    assert_eq!(empty_roots(input), roots, "{input:?}");
    let resolved = LoaderBuilder::new().resolved().build().load(input).unwrap();
    assert_eq!(resolved.len(), roots.len(), "{input:?}");
}

#[rstest]
#[case::empty_input("")]
#[case::line_break("\n")]
#[case::comment("# c\n")]
#[case::document_end_marker("...\n")]
#[case::comment_and_document_end_marker("# c\n...\n")]
#[case::byte_order_mark("\u{FEFF}")]
fn input_without_a_document_has_no_scalar(#[case] input: &str) {
    assert!(
        document_events(input)
            .iter()
            .all(|(word, _, _)| *word == "#"),
        "{input:?}"
    );
    assert!(load(input).unwrap().is_empty(), "{input:?}");
}

// A root that consists of properties is the one scalar of its document.
#[rstest]
#[case::anchor("--- &a\n", 1)]
#[case::tag("--- !t\n", 1)]
#[case::anchor_and_tag("--- &a !t\n", 1)]
#[case::anchor_then_a_document_without_content("--- &a\n---\n", 2)]
fn root_of_properties_stays_the_only_node_of_its_document(
    #[case] input: &str,
    #[case] documents: usize,
) {
    let scalars: Vec<bool> = parse_events(input)
        .map(Result::unwrap)
        .filter_map(|(event, _)| match event {
            Event::Scalar { meta, .. } => Some(meta.is_some()),
            Event::StreamStart
            | Event::StreamEnd
            | Event::DocumentStart { .. }
            | Event::DocumentEnd { .. }
            | Event::Comment { .. }
            | Event::Alias { .. }
            | Event::SequenceStart { .. }
            | Event::SequenceEnd
            | Event::MappingStart { .. }
            | Event::MappingEnd => None,
        })
        .collect();

    assert_eq!(scalars.len(), documents, "{input:?}");
    assert_eq!(scalars.first(), Some(&true), "{input:?}");
    assert_eq!(load(input).unwrap().len(), documents, "{input:?}");
}

#[rstest]
#[case::markers("---\n")]
#[case::markers_with_document_ends("---\n...\n")]
#[case::markers_with_comments("--- # c\n")]
fn many_documents_without_content_have_one_scalar_each(#[case] document: &str) {
    let documents = 10_000;
    let input = document.repeat(documents);

    let words: Vec<&str> = document_events(&input)
        .into_iter()
        .map(|(word, _, _)| word)
        .filter(|word| *word != "#")
        .collect();

    assert_eq!(words, ["+DOC", "=VAL", "-DOC"].repeat(documents));
    assert_eq!(empty_roots(&input).iter().flatten().count(), documents);
}

#[test]
fn error_in_the_first_document_has_no_scalar_before_it() {
    let items: Vec<_> = parse_events("--- ]\n").collect();

    assert!(matches!(
        items.as_slice(),
        [Ok((Event::StreamStart, _)), Err(_)]
    ));
}

#[test]
fn error_in_a_later_document_follows_the_scalar_of_the_document_before_it() {
    let input = "---\n--- [\n";
    let mut events = parse_events(input);
    let before: Vec<_> = events
        .by_ref()
        .take_while(Result::is_ok)
        .map(Result::unwrap)
        .filter(|(event, _)| matches!(event, Event::Scalar { .. }))
        .collect();

    assert_eq!(before.len(), 1);
    assert_eq!(
        before.first().map(|(_, span)| (span.start, span.end)),
        Some((4, 4))
    );
    let error = parse_events(input).find_map(Result::err).unwrap();
    assert_eq!(
        (error.message.as_str(), error.pos.byte_offset),
        ("unterminated flow collection: unexpected end of input", 10)
    );
}

#[test]
fn document_without_content_costs_no_anchor_or_expansion_budget() {
    let loader = LoaderBuilder::new()
        .resolved()
        .max_anchors(0)
        .max_expanded_nodes(0)
        .build();

    assert_eq!(loader.load("---\n---\n").unwrap().len(), 2);
}

// The comments of a document without content stay where they are.
#[rstest]
#[case::on_the_marker_line("--- # c\n", 1)]
#[case::before_the_document_end("---\n# c\n...\n", 1)]
#[case::before_the_next_document("---\n# c\n---\nk: v\n", 2)]
fn comment_in_a_document_without_content_stays_its_leading_comment(
    #[case] input: &str,
    #[case] documents: usize,
) {
    let loaded = load(input).unwrap();

    assert_eq!(loaded.len(), documents, "{input:?}");
    let first = loaded.first().unwrap();
    assert_eq!(first.comments, ["# c"], "{input:?}");
    assert!(first.end_comments.is_empty(), "{input:?}");
}
