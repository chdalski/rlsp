// SPDX-License-Identifier: MIT

use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{LineIndex, Schema, Span};
use tower_lsp::lsp_types::{Diagnostic, DiagnosticSeverity, NumberOrString};

use crate::lsp_util::span_to_lsp;
use crate::version_readings::is_large_integer;

use super::truncate_name;

/// Warn on every mapping key that is an integer too large for programs to
/// read alike ([`is_large_integer`]), with the code `largeIntegerKey`.
///
/// Some programs round such a number, so that two different keys become one
/// and an entry is lost without a message; the duplicate-key check compares
/// such keys by their text and cannot see it.  The warning is about programs
/// and not about the other YAML version, so it is given in a document of
/// either version, by that version's reading.
///
/// Walks the whole tree, so its stack use follows the nesting depth, which the
/// loader bounds. Pass documents from a nesting-limited, non-`Resolved` load.
#[must_use]
pub fn validate_large_integer_keys(docs: &[Document<Span>]) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    for doc in docs {
        collect(&doc.root, doc.schema, doc.line_index(), &mut diagnostics);
    }
    diagnostics
}

/// Walks the collections under `node`.  A scalar is looked at where it is a
/// key and never walked into: most nodes are scalars, and this runs on every
/// change of a document.
fn collect(node: &Node<Span>, schema: Schema, idx: &LineIndex, diagnostics: &mut Vec<Diagnostic>) {
    match node {
        Node::Mapping { entries, .. } => {
            for (key, value) in entries {
                match key {
                    Node::Scalar { .. } => {
                        if is_large_integer(schema, key) {
                            diagnostics.push(diagnostic(key, idx));
                        }
                    }
                    Node::Mapping { .. } | Node::Sequence { .. } => {
                        collect(key, schema, idx, diagnostics);
                    }
                    Node::Alias { .. } => {}
                }
                if matches!(value, Node::Mapping { .. } | Node::Sequence { .. }) {
                    collect(value, schema, idx, diagnostics);
                }
            }
        }
        Node::Sequence { items, .. } => {
            for item in items {
                if matches!(item, Node::Mapping { .. } | Node::Sequence { .. }) {
                    collect(item, schema, idx, diagnostics);
                }
            }
        }
        Node::Scalar { .. } | Node::Alias { .. } => {}
    }
}

/// The warning on `key`, a scalar.
#[cold]
fn diagnostic(key: &Node<Span>, idx: &LineIndex) -> Diagnostic {
    let (shown, range) = match key {
        Node::Scalar { value, loc, .. } => (truncate_name(value), span_to_lsp(*loc, idx)),
        Node::Mapping { loc, .. } | Node::Sequence { loc, .. } | Node::Alias { loc, .. } => {
            (String::new(), span_to_lsp(*loc, idx))
        }
    };
    Diagnostic {
        range,
        severity: Some(DiagnosticSeverity::WARNING),
        code: Some(NumberOrString::String("largeIntegerKey".to_string())),
        message: format!(
            "Programs read the key {shown} differently: some read the whole number, \
             others round it, so that two different keys become one and an entry is lost. \
             Quote the key to make it text for every program."
        ),
        source: Some("rlsp-yaml".to_string()),
        ..Diagnostic::default()
    }
}
