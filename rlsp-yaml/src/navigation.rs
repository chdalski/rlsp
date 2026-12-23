// SPDX-License-Identifier: MIT

use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{LineIndex, Pos, Span};
use tower_lsp::lsp_types::Position;

use crate::lsp_util::span_contains;

/// Find-references provider.
pub mod references;
/// Symbol rename provider.
pub mod rename;

/// `(name, span)` pairs for anchor or alias tokens.
pub(crate) type NamedSpans<'a> = Vec<(&'a str, Span)>;

/// Walk a single document and collect `(name, span)` pairs for every anchor
/// token and every alias token.
///
/// Anchor spans come from `Node::*.anchor_loc` (the `&name` token span).
/// Alias spans come from `Node::Alias.loc` (the `*name` token span).
pub(crate) fn collect_anchor_alias_entries(
    doc: &Document<Span>,
) -> (NamedSpans<'_>, NamedSpans<'_>) {
    let mut anchors = Vec::new();
    let mut aliases = Vec::new();
    collect_node(&doc.root, &mut anchors, &mut aliases);
    (anchors, aliases)
}

/// Every node of `doc` that has an anchor, with the anchor's name and the
/// span of its token, in the order of the document.
pub(crate) fn collect_anchored_nodes(doc: &Document<Span>) -> Vec<(&str, Span, &Node<Span>)> {
    let mut anchored = Vec::new();
    collect_anchored(&doc.root, &mut anchored);
    anchored
}

fn collect_anchored<'a>(node: &'a Node<Span>, anchored: &mut Vec<(&'a str, Span, &'a Node<Span>)>) {
    if let (Some(name), Some(loc)) = (node.anchor(), node.anchor_loc()) {
        anchored.push((name, loc, node));
    }
    match node {
        Node::Mapping { entries, .. } => {
            for (key, value) in entries {
                collect_anchored(key, anchored);
                collect_anchored(value, anchored);
            }
        }
        Node::Sequence { items, .. } => {
            for item in items {
                collect_anchored(item, anchored);
            }
        }
        Node::Scalar { .. } | Node::Alias { .. } => {}
    }
}

fn collect_node<'a>(
    node: &'a Node<Span>,
    anchors: &mut NamedSpans<'a>,
    aliases: &mut NamedSpans<'a>,
) {
    match node {
        Node::Scalar { .. } | Node::Mapping { .. } | Node::Sequence { .. } => {
            if let (Some(name), Some(loc)) = (node.anchor(), node.anchor_loc()) {
                anchors.push((name, loc));
            }
        }
        Node::Alias { name, loc, .. } => {
            aliases.push((name.as_str(), *loc));
        }
    }
    match node {
        Node::Mapping { entries, .. } => {
            for (k, v) in entries {
                collect_node(k, anchors, aliases);
                collect_node(v, anchors, aliases);
            }
        }
        Node::Sequence { items, .. } => {
            for item in items {
                collect_node(item, anchors, aliases);
            }
        }
        Node::Scalar { .. } | Node::Alias { .. } => {}
    }
}

/// Find the document whose root span contains the cursor (per-document scoping).
fn containing_document(
    docs: &[Document<Span>],
    cursor: Pos,
) -> Option<(&Document<Span>, &LineIndex)> {
    docs.iter().find_map(|doc| {
        let idx = doc.line_index();
        if span_contains(node_loc(&doc.root), cursor, idx) {
            Some((doc, idx))
        } else {
            None
        }
    })
}

/// Returns the location span of a node.
const fn node_loc(node: &Node<Span>) -> Span {
    match node {
        Node::Scalar { loc, .. }
        | Node::Mapping { loc, .. }
        | Node::Sequence { loc, .. }
        | Node::Alias { loc, .. } => *loc,
    }
}

/// Convert an LSP `Position` (0-based line, 0-based character) to a parser `Pos`
/// (1-based line, 0-based column).
const fn lsp_to_pos(position: Position) -> Pos {
    Pos {
        byte_offset: 0,
        line: position.line as usize + 1,
        column: position.character as usize,
    }
}
