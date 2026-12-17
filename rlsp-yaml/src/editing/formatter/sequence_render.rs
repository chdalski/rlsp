// SPDX-License-Identifier: MIT

use rlsp_fmt::{Doc, concat, hard_line, indent, text};
use rlsp_yaml_parser::CollectionStyle;
use rlsp_yaml_parser::Span;
use rlsp_yaml_parser::node::Node;

use super::blank_lines::span_of;
use super::mapping_render::{
    Comma, Entry, FlowItem, Lead, block_mapping_parts, flow_collection_doc, flow_lines_in,
    is_block_collection, join_entries, line_end_comment, pair_without_braces, with_comments_above,
    with_line_end_comment,
};
use super::node_to_doc::renders_empty;
use super::options::Print;
use super::properties::collection_properties;

/// Convert a YAML sequence to Doc, branching on block vs flow style.
pub(super) fn sequence_to_doc(seq: &[Node<Span>], style: CollectionStyle, print: Print<'_>) -> Doc {
    let Entry { above, doc } = sequence_to_parts(seq, style, Pairs::InBraces, print);
    with_comments_above(doc, above)
}

/// Convert a YAML sequence to its Doc and the comments above its first item, for
/// a caller that puts the sequence's properties before the first item (see
/// `mapping_render::mapping_to_parts`).
pub(super) fn sequence_to_parts<'a>(
    seq: &'a [Node<Span>],
    style: CollectionStyle,
    pairs: Pairs,
    print: Print<'_>,
) -> Entry<'a> {
    if seq.is_empty() {
        return Entry {
            above: Vec::new(),
            doc: text("[]"),
        };
    }

    let effective_style = if print.options.format_enforce_block_style {
        CollectionStyle::Block
    } else {
        style
    };

    match effective_style {
        CollectionStyle::Flow => Entry {
            above: Vec::new(),
            doc: flow_sequence_to_doc(seq, pairs, print),
        },
        CollectionStyle::Block => block_sequence_parts(seq, print),
    }
}

/// Convert the items of a block sequence to their Doc and the comments above the
/// first one, for a caller that puts text before the first `- ` (see
/// `mapping_render::block_mapping_parts`).
pub(super) fn block_sequence_parts<'a>(seq: &'a [Node<Span>], print: Print<'_>) -> Entry<'a> {
    join_entries(
        seq.iter().map(|item| sequence_item_parts(item, print)),
        "[]",
    )
}

/// How the single pairs of a flow sequence (`[a: b]`) print.
#[derive(Clone, Copy)]
pub(super) enum Pairs {
    /// Without braces where they were written so (`pair_without_braces`).
    AsWritten,
    /// In braces, as every pair of a sequence the source does not show in
    /// flow style: one a code action turned from block into flow style keeps
    /// the spans of its block text, which do not show the written form.
    InBraces,
}

impl Pairs {
    /// How the pairs of the sequence `node` print: as written where its text
    /// starts with `[`.
    pub(super) fn of(node: &Node<Span>, print: Print<'_>) -> Self {
        let written_in_flow = print
            .tree
            .source
            .get(span_of(node).start as usize..)
            .is_some_and(|text| text.starts_with('['));
        if written_in_flow {
            Self::AsWritten
        } else {
            Self::InBraces
        }
    }
}

/// Render a flow sequence as `[item1, item2, item3]`. Uses `group()` so the
/// printer keeps it on one line when it fits within `print_width` and holds no
/// comment, and breaks it across lines (one item per line, indented) when it
/// does not.
fn flow_sequence_to_doc(seq: &[Node<Span>], pairs: Pairs, print: Print<'_>) -> Doc {
    let items = seq
        .iter()
        .map(|item| FlowItem {
            above: item.leading_comments(),
            doc: match pairs {
                Pairs::AsWritten => pair_without_braces(item, print),
                Pairs::InBraces => None,
            }
            .unwrap_or_else(|| super::node_to_doc::flow_seq_item_to_doc(item, print)),
            line_end: line_end_comment(item),
            comma: Comma::OnLine,
        })
        .collect();
    flow_collection_doc("[", "]", "", items)
}

/// Render a single sequence item with its `- ` prefix and the comments above it.
///
/// A comment on the `- ` line of an item that is a block collection reads as the
/// collection's own comment, so every comment of such an item prints above the
/// `- `: the item's, and those of its first entry.
fn sequence_item_parts<'a>(item: &'a Node<Span>, print: Print<'_>) -> Entry<'a> {
    let mut above: Vec<&str> = item.leading_comments().iter().map(String::as_str).collect();

    let (item_doc, line_end) = match item {
        // Block mapping item: `- key: val\n  key2: val2`.
        // With anchor: `- &anchor\n  key: val\n  key2: val2`.
        // With tag: `- !tag\n  key: val` (anchor before tag per formatter convention).
        Node::Mapping {
            entries,
            style,
            tag,
            ..
        } if is_block_collection(item, print.options.format_enforce_block_style) => {
            above.extend(item.trailing_comment());
            let prefix = collection_properties(item, print).unwrap_or_default();
            let Entry {
                above: first_above,
                doc: inner,
            } = block_mapping_parts(entries, print, Lead::of(item, print));
            above.extend(first_above);
            let doc = if prefix.is_empty() {
                // `- key: val\n  key2: val2` — first pair on the dash line, remaining
                // pairs indented one level so they align under the first key.
                // indent() shifts all hard_line breaks inside `inner` by one level;
                // the marker is as wide as a level, so the continuation pairs
                // align under the first key.
                concat(vec![text(print.options.compact_marker('-')), indent(inner)])
            } else {
                // `- &anchor\n  key: val` or `- !tag\n  key: val` — prefix on the dash
                // line, content indented.
                concat(vec![
                    text("- "),
                    text(prefix),
                    indent(concat(vec![hard_line(), inner])),
                ])
            };
            (doc, None)
        }
        // Block sequence item: `- - item`.
        // With anchor: `- &anchor\n  - item`.
        // With tag: `- !tag\n  - item` (anchor before tag per formatter convention).
        Node::Sequence {
            items, style, tag, ..
        } if is_block_collection(item, print.options.format_enforce_block_style) => {
            above.extend(item.trailing_comment());
            let Entry {
                above: first_above,
                doc: inner,
            } = block_sequence_parts(items, print);
            above.extend(first_above);
            let doc = match collection_properties(item, print) {
                // `- - x\n  - y` — the first item on the dash line, the items
                // after it in its column.
                None => concat(vec![text(print.options.compact_marker('-')), indent(inner)]),
                // `- &anchor\n  - x` — the properties on the dash line.
                Some(properties) => concat(vec![
                    text("- "),
                    text(properties),
                    indent(concat(vec![hard_line(), inner])),
                ]),
            };
            (doc, None)
        }
        // Flow collections, scalars, empty collections, aliases — inline under `- `.
        Node::Scalar { .. } | Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
            let comment = line_end_comment(item);
            // An item that prints nothing would leave the dash's space at the
            // end of the line, so it is left out.
            let dash = if renders_empty(item, print) {
                "-"
            } else {
                "- "
            };
            (
                concat(vec![text(dash), flow_lines_in(item, print)]),
                comment,
            )
        }
    };

    Entry {
        above,
        doc: with_line_end_comment(item_doc, line_end),
    }
}
