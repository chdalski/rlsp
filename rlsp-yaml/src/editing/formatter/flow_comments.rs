// SPDX-License-Identifier: MIT

use rlsp_yaml_parser::Span;
use rlsp_yaml_parser::node::{Node, NodeMeta};

/// Whether a node inside `node` carries a comment.  The comments of `node`
/// itself do not count.
pub(super) fn holds_comment(node: &Node<Span>) -> bool {
    fn carries(node: &Node<Span>) -> bool {
        !node.leading_comments().is_empty()
            || node.trailing_comment().is_some()
            || holds_comment(node)
    }
    match node {
        Node::Mapping { entries, .. } => entries
            .iter()
            .any(|(key, value)| carries(key) || carries(value)),
        Node::Sequence { items, .. } => items.iter().any(carries),
        Node::Scalar { .. } | Node::Alias { .. } => false,
    }
}

/// The leading comments of `node`, created empty when it has none.
pub(super) fn leading_comments_mut(node: &mut Node<Span>) -> &mut Vec<String> {
    match node {
        Node::Scalar { meta, .. } | Node::Mapping { meta, .. } | Node::Sequence { meta, .. } => {
            meta.get_or_insert_with(|| {
                Box::new(NodeMeta {
                    anchor: None,
                    anchor_loc: None,
                    tag_loc: None,
                    leading_comments: None,
                    trailing_comment: None,
                })
            })
            .leading_comments
            .get_or_insert_with(Vec::new)
        }
        Node::Alias {
            leading_comments, ..
        } => leading_comments.get_or_insert_with(Vec::new),
    }
}

/// Take the comments of `node` and of the nodes inside it, in the order they
/// read in the source: a node's leading comments, the nodes inside it, its
/// trailing comment.
pub(super) fn drain_comments(node: &mut Node<Span>, out: &mut Vec<String>) {
    out.extend(take_leading_comments(node));
    drain_inner_comments(node, out);
    out.extend(take_trailing_comment(node));
}

/// Take the comments of the nodes inside `node`, not its own.
fn drain_inner_comments(node: &mut Node<Span>, out: &mut Vec<String>) {
    match node {
        Node::Mapping { entries, .. } => {
            for (key, value) in entries.iter_mut() {
                drain_comments(key, out);
                drain_comments(value, out);
            }
        }
        Node::Sequence { items, .. } => {
            for item in items.iter_mut() {
                drain_comments(item, out);
            }
        }
        Node::Scalar { .. } | Node::Alias { .. } => {}
    }
}

fn take_leading_comments(node: &mut Node<Span>) -> Vec<String> {
    match node {
        Node::Scalar { meta, .. } | Node::Mapping { meta, .. } | Node::Sequence { meta, .. } => {
            meta.as_mut().and_then(|m| m.leading_comments.take())
        }
        Node::Alias {
            leading_comments, ..
        } => leading_comments.take(),
    }
    .unwrap_or_default()
}

fn take_trailing_comment(node: &mut Node<Span>) -> Option<String> {
    match node {
        Node::Scalar { meta, .. } | Node::Mapping { meta, .. } | Node::Sequence { meta, .. } => {
            meta.as_mut().and_then(|m| m.trailing_comment.take())
        }
        Node::Alias {
            trailing_comment, ..
        } => trailing_comment.take(),
    }
}
