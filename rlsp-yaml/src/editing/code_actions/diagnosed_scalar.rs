// SPDX-License-Identifier: MIT

//! The plain scalar that a diagnostic points at, and the quick fixes that
//! replace its text.

use tower_lsp::lsp_types::{CodeAction, CodeActionKind, Diagnostic, TextEdit, Url};

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{Document, LineIndex, ScalarStyle, Span};

use crate::editing::formatter::{Directives, YamlFormatOptions, format_subtree};
use crate::lsp_util::span_to_lsp;
use crate::server::YamlVersion;

use super::{block_to_flow::node_loc, make_action};

/// How a diagnostic names its scalar.
#[derive(Clone, Copy)]
pub(super) enum Locate {
    /// The diagnostic's range is the scalar's token: its columns must match.
    ByColumns,
    /// The diagnostic's range is wider than the token: the scalar is found only
    /// when it is the one matching scalar on the diagnostic's line.
    OnlyOneOnLine,
}

/// A plain scalar found for a diagnostic.
pub(super) struct DiagnosedScalar<'a> {
    scalar: &'a Node<Span>,
    value: &'a str,
    loc: Span,
    base_indent: usize,
    doc: &'a Document<Span>,
}

/// What a quick fix needs besides the scalar.
pub(super) struct FixContext<'a> {
    pub text: &'a str,
    pub diag: &'a Diagnostic,
    pub uri: &'a Url,
    pub options: &'a YamlFormatOptions,
}

/// Longest replacement text that a quick-fix title shows.
const MAX_TITLE_TEXT_LEN: usize = 40;

/// `intent` followed by the text the fix writes, when that text is short.
pub(super) fn title(intent: &str, new_text: &str) -> String {
    if new_text.len() <= MAX_TITLE_TEXT_LEN {
        format!("{intent}: {new_text}")
    } else {
        intent.to_string()
    }
}

/// Find the plain scalar on the line of `diag` that satisfies `is_form`.
///
/// A diagnostic comes from the client and can be stale or made up: `is_form`
/// is the condition of the diagnostic checked anew on the scalar, and the
/// caller checks what it does not see, the version of the scalar's document.
pub(super) fn find_plain_scalar<'a>(
    docs: &'a [Document<Span>],
    diag: &Diagnostic,
    locate: Locate,
    is_form: fn(&Node<Span>) -> bool,
) -> Option<DiagnosedScalar<'a>> {
    let parser_line = diag.range.start.line as usize + 1;
    let col_match = matches!(locate, Locate::ByColumns);
    if !col_match {
        let count: usize = docs
            .iter()
            .map(|doc| count_on_line(&doc.root, parser_line, doc.line_index(), is_form))
            .sum();
        if count != 1 {
            return None;
        }
    }
    docs.iter().find_map(|doc| {
        let search = Search {
            parser_line,
            diag,
            col_match,
            idx: doc.line_index(),
            is_form,
        };
        let (scalar, base_indent) = search.find(&doc.root)?;
        let Node::Scalar { value, loc, .. } = scalar else {
            return None;
        };
        Some(DiagnosedScalar {
            scalar,
            value,
            loc: *loc,
            base_indent,
            doc,
        })
    })
}

impl DiagnosedScalar<'_> {
    /// The scalar itself.
    pub(super) const fn node(&self) -> &Node<Span> {
        self.scalar
    }

    /// The YAML version the scalar's document was read as.
    pub(super) const fn yaml_version(&self) -> YamlVersion {
        YamlVersion::of(self.doc)
    }

    /// The scalar's text.
    pub(super) const fn value(&self) -> &str {
        self.value
    }

    /// The quick fix that puts the scalar's text in double quotes, whatever the
    /// settings do to quotes.
    pub(super) fn quote_action(&self, title: &str, cx: &FixContext<'_>) -> CodeAction {
        let quote_opts = YamlFormatOptions {
            preserve_quotes: true,
            format_remove_unneeded_quotes: false,
            ..cx.options.clone()
        };
        self.replace_action(
            title,
            ScalarStyle::DoubleQuoted,
            self.value.to_string(),
            cx,
            &quote_opts,
        )
    }

    /// The quick fix that writes `value` as a plain scalar in place of the
    /// scalar's text.
    pub(super) fn plain_action(
        &self,
        title: &str,
        value: String,
        cx: &FixContext<'_>,
    ) -> CodeAction {
        self.replace_action(title, ScalarStyle::Plain, value, cx, cx.options)
    }

    fn replace_action(
        &self,
        title: &str,
        new_style: ScalarStyle,
        new_value: String,
        cx: &FixContext<'_>,
        options: &YamlFormatOptions,
    ) -> CodeAction {
        // The edit range covers only the scalar token (not the preceding
        // anchor/tag prefix). Clear the properties of the clone so that
        // format_subtree does not emit them again in new_text, which would
        // double them — the source buffer already keeps the single occurrence.
        let mut replacement = self.scalar.clone();
        if let Node::Scalar {
            style,
            value,
            tag,
            meta,
            ..
        } = &mut replacement
        {
            *style = new_style;
            *value = new_value;
            *tag = None;
            if let Some(m) = meta.as_mut() {
                m.anchor = None;
                m.anchor_loc = None;
                m.tag_loc = None;
            }
        }
        let new_text = format_subtree(
            &replacement,
            cx.text,
            Directives::of(self.doc),
            options,
            self.base_indent,
        );
        make_action(
            title.to_string(),
            cx.uri,
            vec![TextEdit {
                range: span_to_lsp(self.loc, self.doc.line_index()),
                new_text,
            }],
            CodeActionKind::QUICKFIX,
            Some(vec![cx.diag.clone()]),
        )
    }
}

/// Count the plain scalars on `parser_line` (1-based) under `node` that satisfy
/// `is_form`.
fn count_on_line(
    node: &Node<Span>,
    parser_line: usize,
    idx: &LineIndex,
    is_form: fn(&Node<Span>) -> bool,
) -> usize {
    let count_child = |child: &Node<Span>| match child {
        Node::Scalar {
            style: ScalarStyle::Plain,
            loc,
            ..
        } => usize::from(idx.line_column(loc.start).0 as usize == parser_line && is_form(child)),
        Node::Scalar { .. } | Node::Alias { .. } | Node::Mapping { .. } | Node::Sequence { .. } => {
            count_on_line(child, parser_line, idx, is_form)
        }
    };
    match node {
        Node::Mapping { entries, .. } => entries
            .iter()
            .map(|(k, v)| count_on_line(k, parser_line, idx, is_form) + count_child(v))
            .sum(),
        Node::Sequence { items, .. } => items.iter().map(count_child).sum(),
        Node::Scalar { .. } | Node::Alias { .. } => 0,
    }
}

/// One search for the scalar of a diagnostic in one document.
struct Search<'d> {
    parser_line: usize,
    diag: &'d Diagnostic,
    col_match: bool,
    idx: &'d LineIndex,
    is_form: fn(&Node<Span>) -> bool,
}

impl Search<'_> {
    /// Whether `node` is the scalar the diagnostic points at.
    fn is_target(&self, node: &Node<Span>) -> bool {
        let Node::Scalar {
            style: ScalarStyle::Plain,
            loc,
            ..
        } = node
        else {
            return false;
        };
        let (line, start_col) = self.idx.line_column(loc.start);
        line as usize == self.parser_line
            && (self.is_form)(node)
            && (!self.col_match
                || (self.diag.range.start.character == start_col
                    && self.diag.range.end.character == self.idx.line_column(loc.end).1))
    }

    /// The scalar under `node` that the diagnostic points at, with the column
    /// its replacement is indented from: its key's for a mapping value, its own
    /// for a sequence item.  A key or a root scalar is never found.
    fn find<'a>(&self, node: &'a Node<Span>) -> Option<(&'a Node<Span>, usize)> {
        match node {
            Node::Mapping { entries, .. } => entries.iter().find_map(|(k, v)| {
                if self.is_target(v) {
                    let key_col = self.idx.line_column(node_loc(k).start).1 as usize;
                    return Some((v, key_col));
                }
                self.find(k).or_else(|| self.find(v))
            }),
            Node::Sequence { items, .. } => items.iter().find_map(|item| {
                if self.is_target(item) {
                    let col = self.idx.line_column(node_loc(item).start).1 as usize;
                    return Some((item, col));
                }
                self.find(item)
            }),
            Node::Scalar { .. } | Node::Alias { .. } => None,
        }
    }
}
