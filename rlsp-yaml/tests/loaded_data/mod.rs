// SPDX-License-Identifier: MIT
//
// The data a document loads to, for the tests that compare the output of the
// formatter with its input.  Imported by the test crates that need it via
// `mod loaded_data;`; not part of `common`, which every test crate compiles.

use std::fmt::Write as _;

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{LoaderBuilder, LoaderOptions, Schema, Span};

/// The data of `node`: structure, scalar values, tags, anchors and aliases; not
/// spans, styles or comments.
pub fn node_signature(node: &Node<Span>) -> String {
    fn walk(node: &Node<Span>, out: &mut String) {
        let props = format!("&{:?} !{:?}", node.anchor(), tag_of(node));
        match node {
            Node::Scalar { value, .. } => {
                let _ = write!(out, "S{props}{value:?};");
            }
            Node::Alias { name, .. } => {
                let _ = write!(out, "A{name};");
            }
            Node::Mapping { entries, .. } => {
                let _ = write!(out, "M{props}(");
                for (key, value) in entries {
                    walk(key, out);
                    walk(value, out);
                }
                out.push_str(");");
            }
            Node::Sequence { items, .. } => {
                let _ = write!(out, "Q{props}[");
                for item in items {
                    walk(item, out);
                }
                out.push_str("];");
            }
        }
    }
    fn tag_of(node: &Node<Span>) -> Option<&str> {
        match node {
            Node::Scalar { tag, .. } | Node::Mapping { tag, .. } | Node::Sequence { tag, .. } => {
                tag.as_deref()
            }
            Node::Alias { .. } => None,
        }
    }
    let mut out = String::new();
    walk(node, &mut out);
    out
}

/// The data of `yaml` as YAML 1.2 reads it and as YAML 1.1 reads it (see
/// `node_signature`), so that two texts with one signature are the same data
/// for both.  `None` when `yaml` does not load.
pub fn data_signature(yaml: &str) -> Option<String> {
    data_signature_within(yaml, LoaderOptions::default().max_nesting_depth)
}

/// The data of `yaml` under each schema (see `data_signature`).  `None` when
/// `yaml` does not load within `max_nesting_depth` with one of them.
///
/// Each load reads every document with its schema, whatever a `%YAML`
/// directive says: the formatter's output has to be the same data for a
/// program of either version.
pub fn data_signature_within(yaml: &str, max_nesting_depth: usize) -> Option<String> {
    let mut out = String::new();
    for schema in [Schema::Core, Schema::Yaml11] {
        let loader = LoaderBuilder::new()
            .max_nesting_depth(max_nesting_depth)
            .schema(schema)
            .build();
        let _ = writeln!(out, "{schema:?}:");
        for doc in loader.load(yaml).ok()? {
            out.push_str(&node_signature(&doc.root));
            out.push('\n');
        }
    }
    Some(out)
}
