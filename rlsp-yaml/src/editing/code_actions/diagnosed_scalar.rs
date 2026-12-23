// SPDX-License-Identifier: MIT

//! The plain scalar that a diagnostic points at, and the quick fixes that
//! replace its text.
//!
//! The scalar can be a mapping key, or lie inside one.  Every fix is built
//! here, and here it asks whether the rewritten key could become the same key
//! as another one, so no fix can leave the question out.

use tower_lsp::lsp_types::{CodeAction, CodeActionKind, Diagnostic, Position, TextEdit, Url};

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::schema::resolve_scalar;
use rlsp_yaml_parser::{Document, LineIndex, ResolvedTag, ScalarStyle, Span};

use crate::editing::formatter::{Directives, YamlFormatOptions, format_subtree};
use crate::lsp_util::span_to_lsp;
use crate::server::YamlVersion;

use super::mapping_key::{Against, NewSpelling, Site, find_scalar, reason_against_rewriting};
use super::same_data::{Rewritten, keeps_all_but_the_scalar};
use super::{CheckedKeys, block_to_flow::node_loc, disabled_action, make_action};

const TOO_MANY: &str = "Too many keys of this kind in the requested lines. Fix some of the others first, or request fewer lines.";
const INSIDE_A_KEY: &str = "This lies inside a key that is a collection. That key could then be the same key as another one of its mapping. Change it by hand and check the keys of that mapping.";
const WRITTEN_TWICE: &str =
    "The mapping holds this key more than once. Remove the duplicate first.";
const SAME_AS_ANOTHER: &str = "The mapping holds the new key already, or an alias key or a merge key that may bring it in. The two could become one key.";
const ANCHOR_IN_USE: &str = "An alias uses the anchor of this key and would then stand for the new key too. Change the key by hand and check the alias.";
const MERGED: &str = "A merge key brings this mapping into another one, where the key could then stand twice. Change the key by hand and check that mapping.";
const IN_A_KEY_BY_ALIAS: &str = "An alias may bring this mapping into a key that is a collection. That key could then be the same key as another one of its mapping. Change the key by hand and check the keys that are aliases.";
const CHANGES_MORE: &str = "With this change the file would not load to the same data but for this key. Change the key by hand.";

/// A plain scalar found for a diagnostic.
pub(super) struct DiagnosedScalar<'a> {
    scalar: &'a Node<Span>,
    value: &'a str,
    loc: Span,
    base_indent: usize,
    doc: &'a Document<Span>,
    /// All the documents of the text, the scalar's among them.
    docs: &'a [Document<Span>],
    site: Site<'a>,
    is_a_key: bool,
    /// Whether the request has met more diagnostics of this code on keys than
    /// it checks.  Never set for a scalar that is a value.
    beyond_the_limit: bool,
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
/// `is_form`: a value, a key, or a scalar inside a key.
///
/// A diagnostic can be stale or made up: the range must be the scalar's token
/// from start to end, `is_form` is the condition of the diagnostic checked anew
/// on the scalar, and the caller checks what it does not see, the version of the
/// scalar's document.
///
/// A scalar that is a key or lies inside one is counted in `checked`: each of
/// its fixes loads the text again, so the fixes of the keys beyond the limit of
/// a request are offered disabled.
///
/// `yaml` is the text the documents were loaded from.
pub(super) fn find_plain_scalar<'a>(
    docs: &'a [Document<Span>],
    yaml: &str,
    diag: &Diagnostic,
    is_form: fn(&Node<Span>) -> bool,
    checked: &CheckedKeys,
) -> Option<DiagnosedScalar<'a>> {
    // No scalar starts at a position the text does not have.
    // All the documents of one text share its line index.
    let start = offset_of(yaml, docs.first()?.line_index(), diag.range.start)?;
    docs.iter().find_map(|doc| {
        let search = Search {
            diag,
            start,
            idx: doc.line_index(),
            is_form,
        };
        let found = find_scalar(&doc.root, &|node| search.is_target(node))?;
        let scalar = found.scalar;
        let Node::Scalar { value, loc, .. } = scalar else {
            return None;
        };
        // A mapping value is indented from its key, any other scalar from
        // its own column.
        let indented_from = found.key_of_value.unwrap_or(scalar);
        let base_indent = search.idx.line_column(node_loc(indented_from).start).1 as usize;
        let is_a_key = found.mapping.is_some();
        let site = found.into_site();
        let beyond_the_limit = match site {
            Site::Value => false,
            Site::Key { .. } | Site::InsideAKey => !checked.admits(diag),
        };
        Some(DiagnosedScalar {
            scalar,
            value,
            loc: *loc,
            base_indent,
            doc,
            docs,
            site,
            is_a_key,
            beyond_the_limit,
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

    /// Whether the scalar is a key of a mapping, wherever that mapping stands.
    pub(super) const fn is_a_key(&self) -> bool {
        self.is_a_key
    }

    /// The quick fix that puts the scalar's text in double quotes, whatever the
    /// settings do to quotes.
    pub(super) fn quote_action(&self, title: &str, cx: &FixContext<'_>) -> CodeAction {
        let quote_opts = YamlFormatOptions {
            preserve_quotes: true,
            format_remove_unneeded_quotes: false,
            ..cx.options.clone()
        };
        self.replace_action(title, NewSpelling::Quoted(self.value), cx, &quote_opts)
    }

    /// The quick fix that writes `value` as a plain scalar in place of the
    /// scalar's text.
    pub(super) fn plain_action(&self, title: &str, value: &str, cx: &FixContext<'_>) -> CodeAction {
        self.replace_action(title, NewSpelling::Plain(value), cx, cx.options)
    }

    /// The fix that writes `new` in place of the scalar's token: offered
    /// disabled, with the reason, where the scalar is a key or lies inside one
    /// and the rewrite is not shown to leave every other key what it was.
    fn replace_action(
        &self,
        title: &str,
        new: NewSpelling<'_>,
        cx: &FixContext<'_>,
        options: &YamlFormatOptions,
    ) -> CodeAction {
        let (new_style, new_value) = match new {
            NewSpelling::Quoted(text) => (ScalarStyle::DoubleQuoted, text),
            NewSpelling::Plain(text) => (ScalarStyle::Plain, text),
        };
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
            *value = new_value.to_string();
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
        let against = match &self.site {
            Site::Value => None,
            Site::Key { .. } | Site::InsideAKey if self.beyond_the_limit => Some(TOO_MANY),
            Site::InsideAKey => Some(INSIDE_A_KEY),
            Site::Key {
                mapping,
                other_keys,
            } => self.reason_against_the_key(mapping, other_keys, new, &new_text, cx),
        };
        if let Some(reason) = against {
            return disabled_action(
                title,
                CodeActionKind::QUICKFIX,
                reason,
                Some(vec![cx.diag.clone()]),
            );
        }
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

    /// Why the scalar, a key of `mapping` beside `other_keys`, cannot be
    /// rewritten to `new`, which the edit writes as `new_text`: the new key
    /// may be the same key as another one, or the text after the edit is not
    /// shown to load to the same data but for this key.
    fn reason_against_the_key(
        &self,
        mapping: &Node<Span>,
        other_keys: &[&Node<Span>],
        new: NewSpelling<'_>,
        new_text: &str,
        cx: &FixContext<'_>,
    ) -> Option<&'static str> {
        if let Some(against) =
            reason_against_rewriting(self.scalar, mapping, other_keys, self.doc, new)
        {
            return Some(match against {
                Against::WrittenTwice => WRITTEN_TWICE,
                Against::SameAsAnother => SAME_AS_ANOTHER,
                Against::AnchorInUse => ANCHOR_IN_USE,
                Against::Merged => MERGED,
                Against::InAKeyByAlias => IN_A_KEY_BY_ALIAS,
            });
        }
        // What the document's own reader must load in place of the key.
        let (tag, value) = match new {
            NewSpelling::Quoted(text) => (Some(ResolvedTag::Str), text),
            NewSpelling::Plain(text) => (
                resolve_scalar(self.doc.schema, ScalarStyle::Plain, text, None)
                    .ok()
                    .flatten(),
                text,
            ),
        };
        let after = (usize::try_from(self.loc.start).ok())
            .zip(usize::try_from(self.loc.end).ok())
            .and_then(|(start, end)| {
                Some([cx.text.get(..start)?, new_text, cx.text.get(end..)?].concat())
            });
        let keeps_the_rest = tag.zip(after).is_some_and(|(tag, after)| {
            keeps_all_but_the_scalar(
                self.docs,
                cx.text,
                &after,
                cx.options.read_as().for_file(&after),
                Rewritten {
                    scalar: self.scalar,
                    tag: tag.as_str(),
                    value,
                },
            )
        });
        (!keeps_the_rest).then_some(CHANGES_MORE)
    }
}

/// The byte offset in `yaml` of the position `at`, a line and a column in
/// code points as `idx`, the line index of `yaml`, counts them, or `None`
/// where the text has no such position.
///
/// A binary search over the offsets of the text: the line index gives each
/// offset its position in bounded time, however long the text before it and
/// the line are, so the work does not grow with the bytes before the
/// position.
///
/// It only narrows the search for a scalar: one found at the offset is still
/// compared with the diagnostic's range through the line index.
fn offset_of(yaml: &str, idx: &LineIndex, at: Position) -> Option<u32> {
    let target = (at.line.checked_add(1)?, at.character);
    // The line index has a position for the start of a character only, and
    // for a line break at its first byte: every other offset stands for the
    // nearest such offset before it, so that positions never decrease.
    let position = |offset: usize| {
        let character = yaml.floor_char_boundary(offset);
        let in_a_break = character
            .checked_sub(1)
            .is_some_and(|before| yaml.as_bytes().get(before..=character) == Some(b"\r\n"));
        let counted = character.saturating_sub(usize::from(in_a_break));
        u32::try_from(counted).map(|counted| idx.line_column(counted))
    };
    let mut candidates = 0..yaml.len().checked_add(1)?;
    while !candidates.is_empty() {
        let middle = candidates.start + candidates.len() / 2;
        if position(middle).ok()? < target {
            candidates.start = middle + 1;
        } else {
            candidates.end = middle;
        }
    }
    let first_not_before = candidates.start;
    (position(first_not_before).ok()? == target)
        .then(|| u32::try_from(first_not_before).ok())
        .flatten()
}

/// One search for the scalar of a diagnostic in one document.
struct Search<'d> {
    diag: &'d Diagnostic,
    /// The byte offset of the start of the diagnostic's range.
    start: u32,
    idx: &'d LineIndex,
    is_form: fn(&Node<Span>) -> bool,
}

impl Search<'_> {
    /// Whether `node` is the scalar the diagnostic points at: a plain scalar
    /// whose token starts and ends where the diagnostic's range does and that
    /// satisfies the diagnostic's condition.
    ///
    /// The start is compared first, as a byte offset, then both ends as the
    /// positions the line index gives them, then the condition: nearly every
    /// scalar of a document differs in the start, and the search runs once
    /// per diagnostic over values and keys.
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
        loc.start == self.start
            && self.is_at(loc.start, range.start)
            && self.is_at(loc.end, range.end)
            && (self.is_form)(node)
    }

    /// Whether the byte offset `offset` is the position `at`.
    fn is_at(&self, offset: u32, at: Position) -> bool {
        let (line, column) = self.idx.line_column(offset);
        line as usize == at.line as usize + 1 && column == at.character
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use rlsp_yaml_parser::LineIndex;

    use super::*;

    // The offset must be the one the line index gives the same position, or
    // the search would pass by the scalar of the diagnostic.
    #[rstest]
    #[case::start_of_the_text("a: b\n", 0, 0, Some(0))]
    #[case::inside_the_first_line("a: b\n", 0, 3, Some(3))]
    #[case::end_of_a_line("a: b\n", 0, 4, Some(4))]
    #[case::past_the_end_of_a_line("a: b\n", 0, 5, None)]
    #[case::second_line("a: b\nc: d\n", 1, 3, Some(8))]
    #[case::after_crlf("a: b\r\nc: d\r\n", 1, 3, Some(9))]
    #[case::after_a_lone_cr("a: b\rc: d\r", 1, 3, Some(8))]
    #[case::after_an_empty_line("a: b\n\nc: d\n", 2, 0, Some(6))]
    #[case::end_of_a_text_without_a_final_break("a: b", 0, 4, Some(4))]
    #[case::the_empty_line_after_the_final_break("a: b\n", 1, 0, Some(5))]
    #[case::a_line_the_text_does_not_have("a: b\n", 2, 0, None)]
    #[case::behind_characters_of_several_bytes("é😀: b\n", 0, 4, Some(8))]
    #[case::behind_a_byte_order_mark("\u{feff}a: b\n", 0, 4, Some(6))]
    #[case::behind_a_character_outside_the_bmp_after_crlf("a\r\n😀😀: b\r\n", 1, 2, Some(11))]
    #[case::end_of_a_line_before_crlf("a: b\r\nc\r\n", 0, 4, Some(4))]
    #[case::past_the_end_of_a_line_before_crlf("a: b\r\nc\r\n", 0, 5, None)]
    #[case::the_empty_text("", 0, 0, Some(0))]
    #[case::a_column_in_the_empty_text("", 0, 1, None)]
    fn offset_of_a_position(
        #[case] yaml: &str,
        #[case] line: u32,
        #[case] character: u32,
        #[case] expected: Option<u32>,
    ) {
        let found = offset_of(yaml, &LineIndex::new(yaml), Position::new(line, character));

        assert_eq!(found, expected);
        if let Some(offset) = found {
            assert_eq!(
                LineIndex::new(yaml).line_column(offset),
                (line + 1, character)
            );
        }
    }
}
