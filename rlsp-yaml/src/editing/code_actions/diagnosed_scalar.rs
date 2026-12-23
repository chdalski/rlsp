// SPDX-License-Identifier: MIT

//! The plain scalar that a diagnostic points at, and the quick fixes that
//! replace its text.

use tower_lsp::lsp_types::{CodeAction, CodeActionKind, Diagnostic, Position, TextEdit, Url};

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{Document, LineIndex, ScalarStyle, Span};

use crate::editing::formatter::{Directives, YamlFormatOptions, format_subtree};
use crate::lsp_util::span_to_lsp;
use crate::server::YamlVersion;

use super::{block_to_flow::node_loc, make_action};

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

/// Find the plain scalar whose token is the range of `diag` and that satisfies
/// `is_form`.
///
/// A diagnostic can be stale or made up: the range must be the scalar's token
/// from start to end, `is_form` is the condition of the diagnostic checked anew
/// on the scalar, and the caller checks what it does not see, the version of the
/// scalar's document.
pub(super) fn find_plain_scalar<'a>(
    docs: &'a [Document<Span>],
    diag: &Diagnostic,
    is_form: fn(&Node<Span>) -> bool,
) -> Option<DiagnosedScalar<'a>> {
    docs.iter().find_map(|doc| {
        let search = Search {
            diag,
            idx: doc.line_index(),
            is_form,
        };
        let (scalar, base_indent) = search.find_in_document(&doc.root)?;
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

/// One search for the scalar of a diagnostic in one document.
struct Search<'d> {
    diag: &'d Diagnostic,
    idx: &'d LineIndex,
    is_form: fn(&Node<Span>) -> bool,
}

impl Search<'_> {
    /// Whether `node` is the scalar the diagnostic points at: a plain scalar
    /// whose token starts and ends where the diagnostic's range does and that
    /// satisfies the diagnostic's condition.
    ///
    /// The start is compared first, then the end, then the condition: nearly
    /// every scalar of a document differs in the start, and the search runs
    /// once per diagnostic.
    fn is_target(&self, node: &Node<Span>) -> bool {
        let Node::Scalar {
            style: ScalarStyle::Plain,
            loc,
            ..
        } = node
        else {
            return false;
        };
        let range = &self.diag.range;
        self.is_at(loc.start, range.start) && self.is_at(loc.end, range.end) && (self.is_form)(node)
    }

    /// Whether the byte offset `offset` is the position `at`.
    fn is_at(&self, offset: u32, at: Position) -> bool {
        let (line, column) = self.idx.line_column(offset);
        line as usize == at.line as usize + 1 && column == at.character
    }

    /// The scalar of `root`'s document that the diagnostic points at, with the
    /// column its replacement is indented from. A scalar that is the whole
    /// document is found here and not in [`Self::find`], which also walks the
    /// keys of a mapping: a key itself is never found.
    fn find_in_document<'a>(&self, root: &'a Node<Span>) -> Option<(&'a Node<Span>, usize)> {
        if self.is_target(root) {
            let col = self.idx.line_column(node_loc(root).start).1 as usize;
            return Some((root, col));
        }
        self.find(root)
    }

    /// The scalar under `node` that the diagnostic points at, with the column
    /// its replacement is indented from: its key's for a mapping value, its own
    /// for a sequence item.  A key is never found.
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
