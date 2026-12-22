// SPDX-License-Identifier: MIT

//! The quick fixes of a `duplicateKey` diagnostic: remove the entry the
//! diagnostic stands on, or the nearest earlier entry with the same key.
//!
//! A fix deletes the text of one entry and nothing else.  Before it is
//! offered, the text it leaves is loaded and compared with the documents
//! before: they must be the same but for that entry.  Where that is not
//! shown, or where a comment, an anchor or a modeline would no longer mean
//! what it meant, the fix is offered disabled with its reason.
//!
//! Where YAML 1.2 alone takes the two keys for one (`yes` beside `"yes"`), a
//! third fix marks the file as YAML 1.1 with a modeline.

use std::cell::{Cell, OnceCell};
use std::collections::HashMap;
use std::ops::Range as Bytes;

use tower_lsp::lsp_types::{CodeAction, CodeActionKind, Diagnostic, Range, TextEdit, Url};

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{CollectionStyle, Document, ResolvedTag, Span};

use crate::editing::formatter::YamlFormatOptions;
use crate::lsp_util::span_to_lsp;
use crate::mapping_keys::{KeyReading, MappingKeys, yaml11_reading};
use crate::navigation::collect_anchor_alias_entries;
use crate::schema::association::{
    extract_custom_tags, extract_schema_url, extract_yaml_version, yaml11_modeline_edit,
};
use crate::server::YamlVersion;

use super::same_data::{Entry, keeps_all_but_the_entry};
use super::{BLANKS, disabled_action, make_action};

const REMOVE_THIS: &str = "Remove this entry";

/// How many `duplicateKey` diagnostics of one request get their fixes
/// checked.  Each check loads the text twice, and one line can hold any
/// number of duplicates; the fixes of the diagnostics beyond are offered
/// disabled.
const MAX_CHECKED_DIAGNOSTICS: usize = 8;

const TOO_MANY: &str = "Too many duplicate keys in the requested lines. Remove some of the others first, or request fewer lines.";
const ALIAS_OR_MERGE_KEY: &str =
    "The key is an alias or a merge key: what its entry means depends on other entries.";
const ANCHOR_IN_USE: &str = "The entry defines an anchor that an alias outside the entry uses.";
const HAS_A_COMMENT: &str =
    "A comment stands in or next to the entry and would be lost or belong to another entry.";
const MOVES_A_MODELINE: &str =
    "Removing the entry would move a modeline into the lines the server reads modelines from.";
const CHANGES_MORE: &str = "Removing the entry would change more than the entry.";

const TREAT_AS_YAML11: &str = "Treat this file as YAML 1.1";
const BOOLEAN_WORDS: &str = " (yes, no, on, off are booleans)";
const DUPLICATE_IN_YAML11: &str =
    "Read as YAML 1.1, the file still holds a duplicate key. Remove one of its entries.";
const MOVES_ANOTHER_MODELINE: &str = "The new line would push another modeline of the file out of the lines the server reads modelines from. Move that modeline further up first.";
const NOT_YAML11_AFTERWARDS: &str = "With the modeline the file would not load as YAML 1.1.";

/// The duplicate keys of the stored documents, found once for a request.
pub(super) struct DuplicateKeys<'a> {
    docs: &'a [Document<Span>],
    keys: Vec<MappingKeys<'a>>,
    found: Vec<Found<'a>>,
    /// Where each reported key stands, as a diagnostic names it, with its
    /// place in `found`; `None` for a place that more than one key has.
    by_range: HashMap<RangeKey, Option<usize>>,
    /// The aliases of each document by name and start, collected for the first
    /// fix in that document.
    aliases: Vec<OnceCell<Vec<(&'a str, u32)>>>,
    checked: Cell<usize>,
    /// The edit that marks the file as YAML 1.1, or the reason why it cannot
    /// be applied: the same for every diagnostic, and worked out for the
    /// first that asks.
    yaml11_modeline: OnceCell<Result<TextEdit, &'static str>>,
}

/// A key the validator reports, and the mapping it stands in.
struct Found<'a> {
    doc: usize,
    entries: &'a [Entry],
    style: CollectionStyle,
    /// Where the mapping ends.
    mapping_end: u32,
    entry: usize,
    earlier: usize,
    /// Whether YAML 1.2 alone takes the two keys for one.
    for_yaml12_alone: bool,
}

impl<'a> DuplicateKeys<'a> {
    pub(super) fn new(docs: &'a [Document<Span>]) -> Self {
        let keys: Vec<MappingKeys<'a>> = docs.iter().map(MappingKeys::of).collect();
        let mut found = Vec::new();
        for (doc, (document, keys)) in docs.iter().zip(&keys).enumerate() {
            collect(&document.root, doc, keys, &mut found);
        }
        let mut by_range = HashMap::with_capacity(found.len());
        for (place, reported) in found.iter().enumerate() {
            let key = docs
                .get(reported.doc)
                .zip(reported.entries.get(reported.entry))
                .map(|(document, (key, _))| span_to_lsp(loc(key), document.line_index()));
            if let Some(range) = key {
                by_range
                    .entry(range_key(range))
                    .and_modify(|at| *at = None)
                    .or_insert(Some(place));
            }
        }
        Self {
            docs,
            keys,
            found,
            by_range,
            aliases: docs.iter().map(|_| OnceCell::new()).collect(),
            checked: Cell::new(0),
            yaml11_modeline: OnceCell::new(),
        }
    }

    /// The edit that writes the YAML 1.1 modeline into `text`, or the reason
    /// why it is offered disabled.  The text with the modeline is loaded
    /// once for a request, whatever the outcome.
    fn yaml11_modeline(
        &self,
        file: &str,
        options: &YamlFormatOptions,
    ) -> &Result<TextEdit, &'static str> {
        self.yaml11_modeline.get_or_init(|| {
            let (replaced, modeline) = yaml11_modeline_edit(file, self.docs);
            let after = [
                file.get(..replaced.start).ok_or(NOT_YAML11_AFTERWARDS)?,
                modeline.as_str(),
                file.get(replaced.end..).ok_or(NOT_YAML11_AFTERWARDS)?,
            ]
            .concat();
            let read_as = options.read_as().for_file(&after);
            let loaded = read_as.parse(&after);
            if read_as.yaml_version != YamlVersion::V1_1 || !loaded.diagnostics.is_empty() {
                return Err(NOT_YAML11_AFTERWARDS);
            }
            if (extract_schema_url(file), extract_custom_tags(file))
                != (extract_schema_url(&after), extract_custom_tags(&after))
            {
                return Err(MOVES_ANOTHER_MODELINE);
            }
            let mut duplicates = Vec::new();
            for (doc, document) in loaded.documents.iter().enumerate() {
                collect(
                    &document.root,
                    doc,
                    &MappingKeys::of(document),
                    &mut duplicates,
                );
            }
            if !duplicates.is_empty() {
                return Err(DUPLICATE_IN_YAML11);
            }
            let index = self.docs.first().ok_or(NOT_YAML11_AFTERWARDS)?.line_index();
            let span = Span {
                start: u32::try_from(replaced.start).map_err(|_| NOT_YAML11_AFTERWARDS)?,
                end: u32::try_from(replaced.end).map_err(|_| NOT_YAML11_AFTERWARDS)?,
            };
            Ok(TextEdit {
                range: span_to_lsp(span, index),
                new_text: modeline,
            })
        })
    }

    /// The duplicate that `diag` stands on.  `None` when the documents hold
    /// none there, as after an edit the diagnostic has not followed, or more
    /// than one, as empty keys can.
    fn at(&self, diag: &Diagnostic) -> Option<&Found<'a>> {
        let place = (*self.by_range.get(&range_key(diag.range))?)?;
        self.found.get(place)
    }
}

/// A range as the key of a map.
type RangeKey = (u32, u32, u32, u32);

const fn range_key(range: Range) -> RangeKey {
    (
        range.start.line,
        range.start.character,
        range.end.line,
        range.end.character,
    )
}

/// Collect the duplicates of every mapping under `node`.
fn collect<'a>(
    node: &'a Node<Span>,
    doc: usize,
    keys: &MappingKeys<'a>,
    found: &mut Vec<Found<'a>>,
) {
    match node {
        Node::Mapping {
            entries,
            style,
            loc,
            ..
        } => {
            let duplicates = keys.duplicates(entries);
            found.extend(duplicates.iter().map(|duplicate| Found {
                doc,
                entries,
                style: *style,
                mapping_end: loc.end,
                entry: duplicate.entry,
                earlier: duplicate.earlier,
                for_yaml12_alone: keys.is_duplicate_for_yaml12_alone(
                    entries,
                    &duplicates,
                    *duplicate,
                ),
            }));
            for (key, value) in entries {
                collect(key, doc, keys, found);
                collect(value, doc, keys, found);
            }
        }
        Node::Sequence { items, .. } => {
            for item in items {
                collect(item, doc, keys, found);
            }
        }
        Node::Scalar { .. } | Node::Alias { .. } => {}
    }
}

/// The fixes for the `duplicateKey` diagnostic `diag`: none when the
/// documents no longer hold that duplicate.
pub(super) fn duplicate_key_actions(
    index: &DuplicateKeys<'_>,
    text: &str,
    diag: &Diagnostic,
    uri: &Url,
    options: &YamlFormatOptions,
) -> Vec<CodeAction> {
    let Some(found) = index.at(diag) else {
        return vec![];
    };
    let Some((document, (earlier_key, _))) = index
        .docs
        .get(found.doc)
        .zip(found.entries.get(found.earlier))
    else {
        return vec![];
    };
    let (line, _) = document.line_index().line_column(loc(earlier_key).start);
    let remove_earlier = format!("Remove the earlier entry on line {line}");
    let within_limit = index.checked.get() < MAX_CHECKED_DIAGNOSTICS;
    index.checked.set(index.checked.get().saturating_add(1));

    let removals = [
        (REMOVE_THIS, found.entry),
        (remove_earlier.as_str(), found.earlier),
    ]
    .into_iter()
    .map(|(title, which)| {
        let removal = if within_limit {
            Removal {
                index,
                found,
                which,
                text,
                options,
            }
            .edit()
        } else {
            Err(TOO_MANY)
        };
        match removal {
            Ok(edit) => make_action(
                title.to_string(),
                uri,
                vec![edit],
                CodeActionKind::QUICKFIX,
                Some(vec![diag.clone()]),
            ),
            Err(reason) => disabled_action(
                title,
                CodeActionKind::QUICKFIX,
                reason,
                Some(vec![diag.clone()]),
            ),
        }
    });
    // A `%YAML` directive goes before the modeline: the fix would change
    // nothing in its document.
    let treat_as_yaml11 = (found.for_yaml12_alone && document.version.is_none()).then(|| {
        let a_boolean_word = [found.entry, found.earlier].into_iter().any(|which| {
            found
                .entries
                .get(which)
                .and_then(|(key, _)| yaml11_reading(key))
                .is_some_and(|reading| matches!(reading, KeyReading::Bool(_)))
        });
        let title = if a_boolean_word {
            format!("{TREAT_AS_YAML11}{BOOLEAN_WORDS}")
        } else {
            TREAT_AS_YAML11.to_string()
        };
        match index.yaml11_modeline(text, options) {
            Ok(edit) => make_action(
                title,
                uri,
                vec![edit.clone()],
                CodeActionKind::QUICKFIX,
                Some(vec![diag.clone()]),
            ),
            Err(reason) => disabled_action(
                &title,
                CodeActionKind::QUICKFIX,
                reason,
                Some(vec![diag.clone()]),
            ),
        }
    });
    removals.chain(treat_as_yaml11).collect()
}

/// The removal of the entry `which` of the mapping of `found`.
struct Removal<'r, 'a> {
    index: &'r DuplicateKeys<'a>,
    found: &'r Found<'a>,
    which: usize,
    text: &'r str,
    options: &'r YamlFormatOptions,
}

impl<'a> Removal<'_, 'a> {
    /// The edit that removes the entry, or the reason why it is not offered.
    fn edit(&self) -> Result<TextEdit, &'static str> {
        let docs: &'a [Document<Span>] = self.index.docs;
        let entries: &'a [Entry] = self.found.entries;
        let document = docs.get(self.found.doc).ok_or(CHANGES_MORE)?;
        let keys = self.index.keys.get(self.found.doc).ok_or(CHANGES_MORE)?;
        let entry = entries.get(self.which).ok_or(CHANGES_MORE)?;
        if is_alias_or_merge_key(keys, &entry.0) {
            return Err(ALIAS_OR_MERGE_KEY);
        }
        let place = self.place(entry).ok_or(CHANGES_MORE)?;
        if self.defines_an_anchor_in_use(document, keys, &place) {
            return Err(ANCHOR_IN_USE);
        }
        if has_comment_inside(entry) || self.a_comment_is_near(&place) {
            return Err(HAS_A_COMMENT);
        }
        let after = [
            self.text.get(..place.removed.start).ok_or(CHANGES_MORE)?,
            self.text.get(place.removed.end..).ok_or(CHANGES_MORE)?,
        ]
        .concat();
        if !keeps_all_but_the_entry(
            self.index.docs,
            self.text,
            &after,
            self.options.read_as(),
            entry,
        ) {
            return Err(CHANGES_MORE);
        }
        if modelines(self.text) != modelines(&after) {
            return Err(MOVES_A_MODELINE);
        }
        let removed = Span {
            start: u32::try_from(place.removed.start).map_err(|_| CHANGES_MORE)?,
            end: u32::try_from(place.removed.end).map_err(|_| CHANGES_MORE)?,
        };
        Ok(TextEdit {
            range: span_to_lsp(removed, document.line_index()),
            new_text: String::new(),
        })
    }

    /// Where the entry stands and which bytes its removal deletes.  `None`
    /// where the text does not have the form the spans promise.
    fn place(&self, entry: &Entry) -> Option<Place> {
        let text = self.text;
        let comments = self.index.docs.get(self.found.doc)?.comment_spans();
        let start = entry_start(text, entry)?;
        let end = entry_end(text, comments, self.found.style, entry)?;
        let last = self.which + 1 == self.found.entries.len();
        let next_start = || entry_start(text, self.found.entries.get(self.which + 1)?);
        let removed = match self.found.style {
            CollectionStyle::Flow if last => {
                let before = self.found.entries.get(self.which.checked_sub(1)?)?;
                entry_end(text, comments, self.found.style, before)?..end
            }
            CollectionStyle::Flow => start..next_start()?,
            CollectionStyle::Block => {
                let line_start = line_start_of(text, start);
                if is_blank(text.get(line_start..start)?) {
                    // Whole lines: from the start of the entry's first line to
                    // the start of the line after its last.  A block scalar or
                    // a block collection already ends there.
                    let ends_a_line = end > start && line_start_of(text, end) == end;
                    let line_end = if ends_a_line {
                        end
                    } else {
                        let rest = line_end(text, end);
                        // Only a comment can follow on the line, and a comment
                        // disables the fix; anything else is unexpected.
                        let rest_text = text.get(end..rest)?;
                        if !is_blank(rest_text)
                            && !rest_text.trim_start_matches(BLANKS).starts_with('#')
                        {
                            return None;
                        }
                        after_line_break(text, rest)
                    };
                    line_start..line_end
                } else if last {
                    return None;
                } else {
                    // The first entry after `- ` or `? `: the next entry
                    // takes its place.
                    start..next_start()?
                }
            }
        };
        (removed.start <= start && end <= removed.end).then_some(Place {
            start,
            end,
            removed,
            last,
            key_column: start - line_start_of(text, start),
        })
    }

    /// Whether the entry defines an anchor that an alias outside the entry
    /// refers to.  The load of the text after the edit does not show this: an
    /// alias then refers to an earlier anchor of the same name, or to none.
    fn defines_an_anchor_in_use(
        &self,
        document: &'a Document<Span>,
        keys: &MappingKeys<'a>,
        place: &Place,
    ) -> bool {
        let inside = |offset: u32| place.contains(offset as usize);
        let Some(aliases) = self.index.aliases.get(self.found.doc) else {
            return true;
        };
        aliases
            .get_or_init(|| {
                collect_anchor_alias_entries(document)
                    .1
                    .into_iter()
                    .map(|(name, span)| (name, span.start))
                    .collect()
            })
            .iter()
            .filter(|(_, alias)| !inside(*alias))
            .any(|(name, alias)| keys.definition_of(name, *alias).is_some_and(inside))
    }

    /// Whether a comment stands where the removal would delete it or leave it
    /// with another entry: in the removed text, on a line the entry stands
    /// on (in a flow mapping: before its closing brace), on a line of its own
    /// directly above an entry that starts its line, or below it and
    /// indented deeper than its key (after the last entry of a flow mapping:
    /// anywhere before the closing brace).
    fn a_comment_is_near(&self, place: &Place) -> bool {
        let text = self.text;
        let Some(document) = self.index.docs.get(self.found.doc) else {
            return true;
        };
        let first_line = line_start_of(text, place.start);
        // A block scalar or a block collection ends at the start of the line
        // after it: that line is not one the entry stands on.
        let ends_its_line = place.end > place.start && line_start_of(text, place.end) == place.end;
        let last_line_end = if ends_its_line {
            place.end
        } else {
            line_end(text, place.end.max(place.start))
        };
        // A comment after the closing brace of a flow mapping is a comment of
        // the mapping, which stays.
        let last_line_end = match self.found.style {
            CollectionStyle::Flow => last_line_end.min(self.found.mapping_end as usize),
            CollectionStyle::Block => last_line_end,
        };
        let line_above = line_start_of(text, end_of_the_line_before(text, first_line));
        let comments = || {
            document
                .comment_spans()
                .iter()
                .map(|span| span.start as usize)
        };
        // The comment above a line is a comment of what starts that line: of
        // an outer key or item where the entry stands behind one.
        let starts_its_line = text.get(first_line..place.start).is_some_and(is_blank);
        let in_or_beside = comments().any(|comment| {
            place.removed.contains(&comment)
                || (first_line..last_line_end).contains(&comment)
                || (starts_its_line
                    && (line_above..first_line).contains(&comment)
                    && text.get(line_above..comment).is_some_and(is_blank))
        });
        let below = match self.found.style {
            CollectionStyle::Flow => {
                place.last
                    && comments().any(|comment| {
                        (place.end..self.found.mapping_end as usize).contains(&comment)
                    })
            }
            CollectionStyle::Block => comments()
                .filter(|comment| *comment >= place.removed.end)
                .min()
                .is_some_and(|comment| {
                    text.get(place.removed.end..comment)
                        .is_some_and(|between| between.trim().is_empty())
                        && comment - line_start_of(text, comment) > place.key_column
                }),
        };
        in_or_beside || below
    }
}

/// Where an entry stands in the text.
struct Place {
    /// The first byte of the entry: its key, a tag or anchor before the key,
    /// or the `?` of an explicit entry.
    start: usize,
    /// The end of what the entry writes: its value, or its `:` without one.
    end: usize,
    /// The bytes the removal deletes.
    removed: Bytes<usize>,
    /// Whether the entry is the last of its mapping.
    last: bool,
    /// How far the entry's first byte stands from the start of its line.
    key_column: usize,
}

impl Place {
    /// Whether `offset` lies in the entry or in the text removed with it.
    fn contains(&self, offset: usize) -> bool {
        (self.start..self.end).contains(&offset) || self.removed.contains(&offset)
    }
}

/// Whether `key` is an alias or the merge key `<<`, by its reading: `"<<"`
/// in quotes is the same key.
fn is_alias_or_merge_key<'a>(keys: &MappingKeys<'a>, key: &'a Node<Span>) -> bool {
    match keys.reading(key) {
        Some(KeyReading::Alias { .. }) | None => true,
        Some(KeyReading::Text { tag, text }) => {
            text == "<<" && tag == Some(ResolvedTag::Str.as_str())
        }
        Some(_) => false,
    }
}

/// Whether a comment stands inside `entry`.  The comments above the entry,
/// which the loader gives to its key, are not inside it: where they stand
/// decides (`Removal::a_comment_is_near`).
fn has_comment_inside((key, value): &Entry) -> bool {
    let inside_the_key = key.trailing_comment().is_some()
        || match key {
            Node::Mapping { entries, .. } => entries
                .iter()
                .any(|(key, value)| has_comment(key) || has_comment(value)),
            Node::Sequence { items, .. } => items.iter().any(has_comment),
            Node::Scalar { .. } | Node::Alias { .. } => false,
        };
    inside_the_key || has_comment(value)
}

/// Whether `node` or a node below it carries a comment.
fn has_comment(node: &Node<Span>) -> bool {
    !node.leading_comments().is_empty()
        || node.trailing_comment().is_some()
        || match node {
            Node::Mapping { entries, .. } => entries
                .iter()
                .any(|(key, value)| has_comment(key) || has_comment(value)),
            Node::Sequence { items, .. } => items.iter().any(has_comment),
            Node::Scalar { .. } | Node::Alias { .. } => false,
        }
}

/// The modelines the server reads from `document`.
fn modelines(document: &str) -> (Option<String>, Option<String>, Vec<String>) {
    (
        extract_yaml_version(document),
        extract_schema_url(document),
        extract_custom_tags(document),
    )
}

const fn loc(node: &Node<Span>) -> Span {
    match node {
        Node::Scalar { loc, .. }
        | Node::Alias { loc, .. }
        | Node::Mapping { loc, .. }
        | Node::Sequence { loc, .. } => *loc,
    }
}

/// The first byte of what `node` writes: itself, or a tag or anchor before it.
fn written_start(node: &Node<Span>) -> usize {
    [node.anchor_loc(), node.tag_loc()]
        .into_iter()
        .flatten()
        .map(|span| span.start)
        .fold(loc(node).start, u32::min) as usize
}

/// The end of what `node` writes in `document`, or `None` when it writes
/// nothing: an empty value without tag and anchor.
///
/// The span of a block collection also covers the blank lines and comments
/// after it, which are not its text: its end is the end of its last line that
/// is neither.  The span of a flow collection ends before its closing
/// bracket.  The span of an empty scalar stands at the next token and says
/// nothing.
fn written_end(document: &str, comments: &[Span], node: &Node<Span>) -> Option<usize> {
    let after_bracket = |loc: &Span, bracket: char| {
        let end = loc.end as usize;
        let closes = document
            .get(end..)
            .is_some_and(|rest| rest.starts_with(bracket));
        if closes { end + 1 } else { end }
    };
    let own = match node {
        Node::Mapping {
            loc,
            style: CollectionStyle::Block,
            ..
        }
        | Node::Sequence {
            loc,
            style: CollectionStyle::Block,
            ..
        } => Some(without_lines_of_no_content(
            document,
            comments,
            loc.end as usize,
        )),
        Node::Mapping { loc, .. } => Some(after_bracket(loc, '}')),
        Node::Sequence { loc, .. } => Some(after_bracket(loc, ']')),
        Node::Scalar { loc, .. } | Node::Alias { loc, .. } => {
            (loc.start < loc.end).then_some(loc.end as usize)
        }
    };
    [node.anchor_loc(), node.tag_loc()]
        .into_iter()
        .flatten()
        .map(|span| span.end as usize)
        .chain(own)
        .max()
}

/// `end`, the start of a line, moved up over the lines before it that are
/// blank or hold a comment alone.
fn without_lines_of_no_content(document: &str, comments: &[Span], end: usize) -> usize {
    let mut end = end;
    while end > 0 && line_start_of(document, end) == end {
        let line_end = end_of_the_line_before(document, end);
        let line = line_start_of(document, line_end);
        let content = document.get(line..line_end).unwrap_or_default();
        let indentation = content.len() - content.trim_start_matches(BLANKS).len();
        // The comments stand in the order of the text.
        let comment_alone = comments
            .binary_search_by_key(&(line + indentation), |comment| comment.start as usize)
            .is_ok();
        if !(is_blank(content) || comment_alone) || line == end {
            break;
        }
        end = line;
    }
    end
}

/// The first byte of `entry`: its key, or the `?` that stands before the key,
/// on the key's line or alone on the line above.
fn entry_start(document: &str, entry: &Entry) -> Option<usize> {
    let key = written_start(&entry.0);
    let before = document.get(..key)?.trim_end_matches(BLANKS);
    let on_the_line = before.strip_suffix('?').filter(|before_mark| {
        before_mark
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace() || matches!(c, '{' | ',' | '-' | '\u{feff}'))
    });
    // A `?` on the line above is the entry's only where nothing but
    // indentation and the marks of outer entries stand before it, and where
    // the key is indented deeper: the last line of a scalar can end in `?`.
    let on_the_line_above = || {
        let above = ["\r\n", "\n", "\r"]
            .into_iter()
            .find_map(|line_break| before.strip_suffix(line_break))?
            .trim_end_matches(BLANKS)
            .strip_suffix('?')?;
        let line = line_start_of(document, above.len());
        let marks_alone = document
            .get(line..above.len())?
            .chars()
            .all(|c| matches!(c, ' ' | '-' | '?'));
        let deeper = key - line_start_of(document, key) > above.len() - line;
        (marks_alone && deeper).then_some(above)
    };
    Some(on_the_line.or_else(on_the_line_above).map_or(key, str::len))
}

/// The end of what `entry` writes: its value, else the `:` after its key, on
/// the key's line or below the entry's `?` (in a flow mapping: on any line),
/// else its key.
fn entry_end(
    document: &str,
    comments: &[Span],
    style: CollectionStyle,
    entry: &Entry,
) -> Option<usize> {
    let key_end =
        written_end(document, comments, &entry.0).unwrap_or_else(|| written_start(&entry.0));
    if let Some(value_end) = written_end(document, comments, &entry.1) {
        return Some(value_end.max(key_end));
    }
    let after_blanks = |from: usize| {
        let rest = document.get(from..)?;
        Some(from + rest.len() - rest.trim_start_matches(BLANKS).len())
    };
    let colon_at = |at: usize| document.get(at..).is_some_and(|rest| rest.starts_with(':'));
    if style == CollectionStyle::Flow {
        // In a flow mapping no outer entry can own a `:` that follows the
        // key, on whatever line it stands.
        let rest = document.get(key_end..)?;
        let colon = key_end + rest.len() - rest.trim_start().len();
        return Some(if colon_at(colon) { colon + 1 } else { key_end });
    }
    let on_the_line = after_blanks(key_end)?;
    if colon_at(on_the_line) {
        return Some(on_the_line + 1);
    }
    // A `:` on the next line is the entry's where it stands below its `?`;
    // any other belongs to an outer entry.
    let start = entry_start(document, entry)?;
    let explicit = document
        .get(start..)
        .is_some_and(|rest| rest.starts_with('?'));
    let next_line = after_line_break(document, on_the_line);
    let colon = after_blanks(next_line)?;
    let below_its_mark = colon - next_line == start - line_start_of(document, start);
    Some(
        if explicit && next_line > on_the_line && colon_at(colon) && below_its_mark {
            colon + 1
        } else {
            key_end
        },
    )
}

fn is_blank(part: &str) -> bool {
    part.trim_start_matches(BLANKS).is_empty()
}

/// The start of the line `offset` stands on.  A byte order mark, which can
/// stand before every document, is not text of its line: the line starts
/// after it.
fn line_start_of(document: &str, offset: usize) -> usize {
    let line = document
        .get(..offset)
        .and_then(|before| before.rfind(['\n', '\r']))
        .map_or(0, |line_break| line_break + 1);
    let after_mark = line + '\u{feff}'.len_utf8();
    let has_mark = document
        .get(line..offset)
        .is_some_and(|before| before.starts_with('\u{feff}'));
    if has_mark { after_mark } else { line }
}

/// The end of the line before the one that starts at `line_start`: the offset
/// before the line break that ends it, `\r\n` being one line break.  Without
/// a line before, `line_start` itself.
fn end_of_the_line_before(document: &str, line_start: usize) -> usize {
    let before = document.get(..line_start).unwrap_or_default();
    let before = before.strip_suffix('\u{feff}').unwrap_or(before);
    ["\r\n", "\n", "\r"]
        .into_iter()
        .find_map(|line_break| before.strip_suffix(line_break))
        .map_or(line_start, str::len)
}

/// The end of the line `offset` stands on, before its line break.
fn line_end(document: &str, offset: usize) -> usize {
    document
        .get(offset..)
        .and_then(|rest| rest.find(['\n', '\r']))
        .map_or(document.len(), |line_break| offset + line_break)
}

/// The offset after the line break that starts at `offset`, if one does.
fn after_line_break(document: &str, offset: usize) -> usize {
    let rest = document.get(offset..).unwrap_or_default();
    if rest.starts_with("\r\n") {
        offset + 2
    } else if rest.starts_with(['\n', '\r']) {
        offset + 1
    } else {
        offset
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use tower_lsp::lsp_types::{Position, Range};

    use super::super::code_actions;
    use super::super::test_helpers::apply_text_edit;
    use super::*;
    use crate::test_utils::test_uri;
    use crate::validation::ValidationSettings;
    use crate::validation::validators::validate_duplicate_keys;

    /// What a fix does: the text it leaves, or the reason it is disabled with.
    type Outcome = Result<String, String>;

    /// The fixes offered for every duplicate key of `yaml`, each with its
    /// title and its outcome.
    fn fixes(yaml: &str) -> Vec<(String, Outcome)> {
        let options = YamlFormatOptions::default();
        let docs = options.read_as().parse(yaml).documents;
        let diagnostics = validate_duplicate_keys(&docs, &ValidationSettings::default());
        let everywhere = Range::new(Position::new(0, 0), Position::new(u32::MAX, 0));
        code_actions(&docs, yaml, everywhere, &diagnostics, &test_uri(), &options)
            .into_iter()
            .filter(|action| action.title.starts_with("Remove "))
            .map(|action| {
                let outcome = match (&action.disabled, &action.edit) {
                    (Some(disabled), None) => Err(disabled.reason.clone()),
                    (None, Some(edit)) => {
                        let edits = edit
                            .changes
                            .as_ref()
                            .and_then(|changes| changes.values().next())
                            .expect("an edit of the document");
                        let [edit] = edits.as_slice() else {
                            panic!("one edit expected: {edits:?}");
                        };
                        assert_eq!(edit.new_text, "");
                        Ok(apply_text_edit(yaml, edit))
                    }
                    other => panic!("an action has an edit or a reason: {other:?}"),
                };
                (action.title, outcome)
            })
            .collect()
    }

    /// The outcomes of "Remove this entry" and of "Remove the earlier entry"
    /// for the one duplicate key of `yaml`.
    fn this_and_earlier(yaml: &str) -> (Outcome, Outcome) {
        let fixes = fixes(yaml);
        let [(this_title, this), (earlier_title, earlier)] = fixes.as_slice() else {
            panic!("two fixes expected for {yaml:?}: {fixes:?}");
        };
        assert_eq!(this_title, REMOVE_THIS);
        assert!(
            earlier_title.starts_with("Remove the earlier entry on line "),
            "{earlier_title}"
        );
        (this.clone(), earlier.clone())
    }

    /// Writes a text in another form of file.
    type Form = Box<dyn Fn(&str) -> String>;

    /// `yaml` in the forms a file can have: as written, with `\r\n` and with
    /// `\r` as line break, after a byte order mark, and as a second document
    /// after one.  A text that already
    /// has one of these forms stays alone.
    fn forms(yaml: &str) -> Vec<Form> {
        let as_written: Form = Box::new(str::to_string);
        if yaml.contains(['\r', '\u{feff}']) {
            return vec![as_written];
        }
        vec![
            as_written,
            Box::new(|part| part.replace('\n', "\r\n")),
            Box::new(|part| part.replace('\n', "\r")),
            Box::new(|part| format!("\u{feff}{part}")),
            Box::new(|part| format!("w: 1\n...\n\u{feff}{part}")),
        ]
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "an outcome, to compare with the outcome of a fix"
    )]
    fn left(remaining: &str) -> Outcome {
        Ok(remaining.to_string())
    }

    fn disabled(reason: &str) -> Outcome {
        Err(reason.to_string())
    }

    // Each fix deletes the text of one entry and leaves every other byte.
    #[rstest]
    #[case::block_mapping("a: 1\nb: 2\na: 3\n", "a: 1\nb: 2\n", "b: 2\na: 3\n")]
    #[case::nested_block_mapping(
        "m:\n  a: 1\n  a: 2\nn: 3\n",
        "m:\n  a: 1\nn: 3\n",
        "m:\n  a: 2\nn: 3\n"
    )]
    #[case::first_entry_after_a_dash("- a: 1\n  a: 2\n", "- a: 1\n", "- a: 2\n")]
    #[case::explicit_entries("? a\n: 1\n? a\n: 2\n", "? a\n: 1\n", "? a\n: 2\n")]
    #[case::flow_mapping("{a: 1, b: 2, a: 3}\n", "{a: 1, b: 2}\n", "{b: 2, a: 3}\n")]
    #[case::flow_mapping_of_two("m: {a: 1, a: 2}\n", "m: {a: 1}\n", "m: {a: 2}\n")]
    #[case::flow_mapping_on_several_lines(
        "{\n  a: 1,\n  a: 2\n}\n",
        "{\n  a: 1\n}\n",
        "{\n  a: 2\n}\n"
    )]
    #[case::last_entry_without_a_final_line_break("a: 1\na: 2", "a: 1\n", "a: 2")]
    #[case::crlf("a: 1\r\nb: 2\r\na: 3\r\n", "a: 1\r\nb: 2\r\n", "b: 2\r\na: 3\r\n")]
    #[case::byte_order_mark("\u{feff}a: 1\na: 2\n", "\u{feff}a: 1\n", "\u{feff}a: 2\n")]
    #[case::values_that_are_collections(
        "a:\n  - 1\n  - 2\nb: 0\na:\n  x: 1\n",
        "a:\n  - 1\n  - 2\nb: 0\n",
        "b: 0\na:\n  x: 1\n"
    )]
    #[case::block_scalar_values(
        "a: |\n  one\nb: 0\na: |\n  two\n",
        "a: |\n  one\nb: 0\n",
        "b: 0\na: |\n  two\n"
    )]
    #[case::keep_scalar_before_the_removed_entry(
        "a: |+\n  one\n\na: 2\n",
        "a: |+\n  one\n\n",
        "a: 2\n"
    )]
    #[case::no_value("a:\nb: 1\na:\n", "a:\nb: 1\n", "b: 1\na:\n")]
    #[case::value_with_tag_and_anchor("a: !t &x\nb: 1\na: 2\n", "a: !t &x\nb: 1\n", "b: 1\na: 2\n")]
    #[case::key_with_a_tag("!!str a: 1\na: 2\n", "!!str a: 1\n", "a: 2\n")]
    #[case::blank_lines_stay("a: 1\n\nb: 2\n\na: 3\n", "a: 1\n\nb: 2\n\n", "\nb: 2\n\na: 3\n")]
    #[case::text_before_the_entry_on_its_line("é: {ü: 1, ü: 2}\n", "é: {ü: 1}\n", "é: {ü: 2}\n")]
    #[case::flow_entries_without_values("{a, a}\n", "{a}\n", "{a}\n")]
    #[case::flow_mapping_with_a_last_comma("{a: 1, a: 2,}\n", "{a: 1,}\n", "{a: 2,}\n")]
    #[case::second_document("x: 1\n---\na: 1\na: 2\n", "x: 1\n---\na: 1\n", "x: 1\n---\na: 2\n")]
    #[case::header_comment_after_a_blank_line(
        "# file\n\na: 1\na: 2\n",
        "# file\n\na: 1\n",
        "# file\n\na: 2\n"
    )]
    #[case::last_child_without_a_value(
        "a:\n  x:\nb: 1\na: 2\n",
        "a:\n  x:\nb: 1\n",
        "b: 1\na: 2\n"
    )]
    #[case::last_item_without_a_value(
        "a:\n  - 1\n  -\nb: 1\na: 2\n",
        "a:\n  - 1\n  -\nb: 1\n",
        "b: 1\na: 2\n"
    )]
    #[case::last_item_a_mapping_without_a_value(
        "a:\n  - x:\nb: 1\na: 2\n",
        "a:\n  - x:\nb: 1\n",
        "b: 1\na: 2\n"
    )]
    #[case::explicit_entry_without_a_value("? a\n:\n? a\n: 1\n", "? a\n:\n", "? a\n: 1\n")]
    #[case::question_mark_on_a_line_of_its_own(
        "?\n  a\n: 1\n? a\n: 2\n",
        "?\n  a\n: 1\n",
        "? a\n: 2\n"
    )]
    #[case::comment_above_the_entry_after_a_collection(
        "a:\n  x: 1\n# about b\nb: 1\na: 2\n",
        "a:\n  x: 1\n# about b\nb: 1\n",
        "# about b\nb: 1\na: 2\n"
    )]
    #[case::comment_above_the_entry_after_a_block_scalar(
        "a: |\n  t\n# about b\nb: 1\na: 2\n",
        "a: |\n  t\n# about b\nb: 1\n",
        "# about b\nb: 1\na: 2\n"
    )]
    #[case::comment_above_the_outer_entry_after_a_collection(
        "m:\n  a: 1\n  a:\n    - 1\n# about n\nn: 1\n",
        "m:\n  a: 1\n# about n\nn: 1\n",
        "m:\n  a:\n    - 1\n# about n\nn: 1\n"
    )]
    #[case::question_mark_that_ends_the_line_above(
        "z: are you sure ?\na: 1\na: 2\n",
        "z: are you sure ?\na: 1\n",
        "z: are you sure ?\na: 2\n"
    )]
    #[case::question_mark_that_ends_a_block_scalar_above(
        "z: |\n  ?\na: 1\na: 2\n",
        "z: |\n  ?\na: 1\n",
        "z: |\n  ?\na: 2\n"
    )]
    #[case::colon_of_the_outer_entry_on_the_next_line(
        "? ? a\n  ? a\n:\n",
        "? ? a\n:\n",
        "? ? a\n:\n"
    )]
    #[case::colon_and_value_of_the_outer_entry_on_the_next_line(
        "? ? a\n  ? a\n: 1\n",
        "? ? a\n: 1\n",
        "? ? a\n: 1\n"
    )]
    #[case::blank_line_between_the_entries("a:\n\na:\n", "a:\n\n", "\na:\n")]
    #[case::keep_scalar_before_an_entry_with_an_empty_item(
        "b: |+\n    t\n\nb:\n  -\n",
        "b: |+\n    t\n\n",
        "b:\n  -\n"
    )]
    #[case::question_mark_alone_and_no_values("?\n  a\n:\na:\n", "?\n  a\n:\n", "a:\n")]
    #[case::comment_after_the_closing_brace(
        "m: {a: 1, a: 2} # c\n",
        "m: {a: 1} # c\n",
        "m: {a: 2} # c\n"
    )]
    #[case::comment_after_the_closing_brace_on_the_next_line(
        "m: {a: 1,\n  a: 2} # c\n",
        "m: {a: 1} # c\n",
        "m: {a: 2} # c\n"
    )]
    #[case::comment_after_the_closing_brace_of_a_nested_mapping(
        "m: {x: {a: 1, a: 2}, # about x\n  y: 1}\n",
        "m: {x: {a: 1}, # about x\n  y: 1}\n",
        "m: {x: {a: 2}, # about x\n  y: 1}\n"
    )]
    #[case::comment_and_blank_line_above_a_later_entry(
        "b: 2\n# h\n\na: 3\na: 4\n",
        "b: 2\n# h\n\na: 3\n",
        "b: 2\n# h\n\na: 4\n"
    )]
    #[case::comment_and_blank_line_above_a_nested_entry(
        "m:\n  # h\n\n  a: 3\n  a: 4\n",
        "m:\n  # h\n\n  a: 3\n",
        "m:\n  # h\n\n  a: 4\n"
    )]
    #[case::comment_above_the_key_of_the_flow_mapping(
        "# about m\nm: {a: 1, a: 2}\n",
        "# about m\nm: {a: 1}\n",
        "# about m\nm: {a: 2}\n"
    )]
    #[case::comment_above_the_item_of_the_entry(
        "# about item\n- a: 1\n  a: 2\n",
        "# about item\n- a: 1\n",
        "# about item\n- a: 2\n"
    )]
    #[case::comment_above_the_flow_sequence_of_the_mapping(
        "# c\n[{a: 1, a: 2}]\n",
        "# c\n[{a: 1}]\n",
        "# c\n[{a: 2}]\n"
    )]
    #[case::comment_above_the_next_entry(
        "a: 1\na: 2\n# about b\nb: 3\n",
        "a: 1\n# about b\nb: 3\n",
        "a: 2\n# about b\nb: 3\n"
    )]
    fn each_fix_removes_its_entry_and_nothing_else(
        #[case] yaml: &str,
        #[case] without_this: &str,
        #[case] without_earlier: &str,
    ) {
        for form in forms(yaml) {
            assert_eq!(
                this_and_earlier(&form(yaml)),
                (left(&form(without_this)), left(&form(without_earlier))),
                "{:?}",
                form(yaml)
            );
        }
    }

    #[test]
    fn a_flow_entry_without_a_value_goes_with_its_colon() {
        // Written in parts: the braces of YAML are not those of a format string.
        let (open, close) = ("{", "}\n");
        let yaml = format!("{open}a: 1, a: {close}");

        assert_eq!(
            this_and_earlier(&yaml),
            (
                left(&format!("{open}a: 1 {close}")),
                left(&format!("{open}a: {close}"))
            )
        );
    }

    #[test]
    fn a_flow_entry_goes_with_its_colon_on_the_next_line() {
        // Written in parts: the braces of YAML are not those of a format string.
        let (open, close) = ("{", "}\n");
        let yaml = format!("{open}a : 1 ,a\n : {close}");

        assert_eq!(
            this_and_earlier(&yaml),
            (
                left(&format!("{open}a : 1 {close}")),
                left(&format!("{open}a\n : {close}"))
            )
        );
    }

    // The last entry of a document stands before the marker that ends it.
    #[rstest]
    #[case::block_scalar_before_a_document_end("a: 1\na: |\n  two\n...\n", "a: 1\n...\n")]
    #[case::block_scalar_before_a_document_start(
        "a: 1\na: |\n  two\n---\nb: 1\n",
        "a: 1\n---\nb: 1\n"
    )]
    #[case::block_scalar_before_an_outer_key(
        "m:\n  a: 1\n  a: |\n    two\nn: 1\n",
        "m:\n  a: 1\nn: 1\n"
    )]
    #[case::block_scalar_and_blank_lines_before_an_outer_key(
        "m:\n  a: 1\n  a: |\n    two\n\nn: 1\n",
        "m:\n  a: 1\nn: 1\n"
    )]
    fn removing_the_last_entry_leaves_what_follows_its_mapping(
        #[case] yaml: &str,
        #[case] without_this: &str,
    ) {
        for form in forms(yaml) {
            assert_eq!(
                this_and_earlier(&form(yaml)).0,
                left(&form(without_this)),
                "{:?}",
                form(yaml)
            );
        }
    }

    #[test]
    fn the_fix_on_one_of_three_equal_keys_removes_the_nearest_earlier_one() {
        let fixes = fixes("a: 1\na: 2\na: 3\n");

        assert_eq!(
            fixes,
            [
                (REMOVE_THIS.to_string(), left("a: 1\na: 3\n")),
                (
                    "Remove the earlier entry on line 1".to_string(),
                    left("a: 2\na: 3\n")
                ),
                (REMOVE_THIS.to_string(), left("a: 1\na: 2\n")),
                (
                    "Remove the earlier entry on line 2".to_string(),
                    left("a: 1\na: 3\n")
                ),
            ]
        );
    }

    // Rule 2 of "Text the Server Writes": a comment is neither lost nor moved
    // to another entry.
    #[rstest]
    #[case::comment_after_the_value("a: 1\nb: 2\na: 3 # c\n", Some(HAS_A_COMMENT), None)]
    #[case::comment_after_the_earlier_value("a: 1 # c\nb: 2\na: 3\n", None, Some(HAS_A_COMMENT))]
    #[case::comment_above_the_entry("a: 1\nb: 2\n# c\na: 3\n", Some(HAS_A_COMMENT), None)]
    #[case::comment_above_the_first_entry(
        "# about a\na: 1\nb: 2\na: 3\n",
        None,
        Some(HAS_A_COMMENT)
    )]
    #[case::suppression_comment_above_the_first_entry(
        "# rlsp-yaml-disable-next-line flowMap\na: {x: 1}\nb: 2\na: 3\n",
        None,
        Some(HAS_A_COMMENT)
    )]
    #[case::comment_above_the_first_entry_after_a_marker(
        "---\n# about a\na: 1\nb: 2\na: 3\n",
        None,
        Some(HAS_A_COMMENT)
    )]
    #[case::comment_inside_the_value("a: 1\nb: 2\na:\n  # c\n  x: 1\n", Some(HAS_A_COMMENT), None)]
    #[case::deeper_comment_below_the_last_entry(
        "m:\n  a: 1\n  a: 2\n    # detail\nn: 1\n",
        Some(HAS_A_COMMENT),
        None
    )]
    #[case::deeper_comment_below_an_entry_that_is_not_the_last(
        "a: 1\n  # detail of a\nb: 2\na: 3\n",
        None,
        Some(HAS_A_COMMENT)
    )]
    #[case::child_in_a_comment_below_the_children(
        "z: 0\na:\n  x: 1\n  # y: 2\nb: 2\na: 3\n",
        None,
        Some(HAS_A_COMMENT)
    )]
    #[case::comment_above_the_later_entry_without_values(
        "a:\n# c\na:\n",
        Some(HAS_A_COMMENT),
        None
    )]
    #[case::comment_above_the_first_entry_without_values(
        "# c\na:\na:\n",
        None,
        Some(HAS_A_COMMENT)
    )]
    #[case::comment_above_a_flow_entry_that_starts_its_line(
        "{b: 1,\n # c\n a: 1,\n a: 2}\n",
        None,
        Some(HAS_A_COMMENT)
    )]
    #[case::comment_before_the_closing_brace("{a: 1,\n a: 2 # c\n}\n", Some(HAS_A_COMMENT), None)]
    #[case::comment_on_the_line_of_both_entries(
        "{a: 1, a: 2 # c\n}\n",
        Some(HAS_A_COMMENT),
        Some(HAS_A_COMMENT)
    )]
    #[case::comment_between_flow_entries(
        "{a: 1, # c\n a: 2}\n",
        Some(HAS_A_COMMENT),
        Some(HAS_A_COMMENT)
    )]
    fn a_fix_that_would_lose_or_move_a_comment_is_disabled(
        #[case] yaml: &str,
        #[case] this: Option<&str>,
        #[case] earlier: Option<&str>,
    ) {
        for form in forms(yaml) {
            let (this_outcome, earlier_outcome) = this_and_earlier(&form(yaml));

            assert_eq!(
                this_outcome.clone().err().as_deref(),
                this,
                "{this_outcome:?} for {:?}",
                form(yaml)
            );
            assert_eq!(
                earlier_outcome.clone().err().as_deref(),
                earlier,
                "{earlier_outcome:?} for {:?}",
                form(yaml)
            );
        }
    }

    #[rstest]
    #[case::alias_keys("x: &k a\n? *k\n: 1\n? *k\n: 2\n")]
    #[case::merge_keys("x: &m {p: 1}\n<<: *m\n<<: *m\n")]
    #[case::merge_key_beside_its_quoted_text("x: &m {p: 1}\n<<: *m\n\"<<\": 2\n")]
    #[case::merge_key_with_its_tag("x: &m {p: 1}\n!!merge <<: *m\n<<: *m\n")]
    fn both_fixes_are_disabled_on_an_alias_key_and_on_a_merge_key(#[case] yaml: &str) {
        assert_eq!(
            this_and_earlier(yaml),
            (disabled(ALIAS_OR_MERGE_KEY), disabled(ALIAS_OR_MERGE_KEY))
        );
    }

    // The text without the entry would load, with the alias referring to
    // another anchor or to none: only this check sees it.
    #[rstest]
    #[case::anchor_on_the_value("x: &q 1\na: &q 2\na: 3\nb: *q\n", None, Some(ANCHOR_IN_USE))]
    #[case::anchor_on_the_key("&q a: 1\na: 2\nb: *q\n", None, Some(ANCHOR_IN_USE))]
    #[case::anchor_deep_in_the_value("a: 1\na:\n  - [&q 2]\nb: *q\n", Some(ANCHOR_IN_USE), None)]
    #[case::alias_inside_the_entry_alone("a: 1\na: [&q 2, *q]\nb: 3\n", None, None)]
    #[case::anchor_defined_anew_before_the_alias("a: &q 1\na: 2\nc: &q 3\nb: *q\n", None, None)]
    fn a_fix_that_would_take_an_anchor_from_an_alias_is_disabled(
        #[case] yaml: &str,
        #[case] this: Option<&str>,
        #[case] earlier: Option<&str>,
    ) {
        for form in forms(yaml) {
            let (this_outcome, earlier_outcome) = this_and_earlier(&form(yaml));

            assert_eq!(
                this_outcome.clone().err().as_deref(),
                this,
                "{this_outcome:?} for {:?}",
                form(yaml)
            );
            assert_eq!(
                earlier_outcome.clone().err().as_deref(),
                earlier,
                "{earlier_outcome:?} for {:?}",
                form(yaml)
            );
        }
    }

    // Modelines count in the first ten lines: removing lines above one can
    // move it into them.
    #[rstest]
    #[case::yaml_version("# yaml-language-server: $yamlVersion=1.1")]
    #[case::schema("# yaml-language-server: $schema=https://example.com/s.json")]
    #[case::tags("# yaml-language-server: $tags=!include")]
    fn a_fix_that_would_move_a_modeline_into_the_first_lines_is_disabled(#[case] modeline: &str) {
        let between = "b1: 0\nb2: 0\nb3: 0\nb4: 0\nb5: 0\nb6: 0\n";
        let yaml = format!("a:\n  - 1\n  - 2\na: 2\n{between}c:\n  {modeline}\n  d: 1\n");

        // The modeline stands on line 12: without the one line of the later
        // entry it stays outside the first ten lines, without the three lines
        // of the earlier entry it does not.
        assert_eq!(
            this_and_earlier(&yaml),
            (
                left(&yaml.replacen("a: 2\n", "", 1)),
                disabled(MOVES_A_MODELINE)
            )
        );
    }

    #[test]
    fn empty_keys_on_lines_of_their_own_get_their_fixes() {
        assert_eq!(
            this_and_earlier(": 1\n: 2\n"),
            (left(": 1\n"), left(": 2\n"))
        );
    }

    #[test]
    fn a_stale_diagnostic_gets_no_fix() {
        let options = YamlFormatOptions::default();
        let before = options.read_as().parse("a: 1\na: 2\n").documents;
        let diagnostics = validate_duplicate_keys(&before, &ValidationSettings::default());
        let now = "a: 1\nb: 2\n";
        let docs = options.read_as().parse(now).documents;
        let line = Range::new(Position::new(1, 0), Position::new(1, 1));

        let actions = code_actions(&docs, now, line, &diagnostics, &test_uri(), &options);

        assert!(
            actions
                .iter()
                .all(|action| !action.title.starts_with("Remove ")),
            "{actions:?}"
        );
    }

    // One line can hold any number of duplicates, and each checked fix loads
    // the text: the fixes beyond the limit are offered disabled.
    #[rstest]
    #[case::one_below_the_limit(MAX_CHECKED_DIAGNOSTICS - 1)]
    #[case::at_the_limit(MAX_CHECKED_DIAGNOSTICS)]
    #[case::one_above_the_limit(MAX_CHECKED_DIAGNOSTICS + 1)]
    #[case::thousands(3000)]
    fn the_fixes_of_a_request_are_checked_up_to_a_limit(#[case] duplicates: usize) {
        let yaml = format!("{{a: 0{}}}\n", ", a: 1".repeat(duplicates));

        let fixes = fixes(&yaml);

        let enabled = fixes.iter().filter(|(_, outcome)| outcome.is_ok()).count();
        let too_many = fixes
            .iter()
            .filter(|(_, outcome)| *outcome == disabled(TOO_MANY))
            .count();
        assert_eq!(fixes.len(), 2 * duplicates);
        assert_eq!(enabled, 2 * duplicates.min(MAX_CHECKED_DIAGNOSTICS));
        assert_eq!(
            too_many,
            2 * duplicates.saturating_sub(MAX_CHECKED_DIAGNOSTICS)
        );
    }

    // ---- the fix that marks the file as YAML 1.1 ----

    /// The outcome of each fix "Treat this file as YAML 1.1" offered for
    /// `yaml`.
    fn treated_as_yaml11(yaml: &str) -> Vec<Outcome> {
        let options = YamlFormatOptions::default();
        let docs = options.read_as().parse(yaml).documents;
        let diagnostics = validate_duplicate_keys(&docs, &ValidationSettings::default());
        let everywhere = Range::new(Position::new(0, 0), Position::new(u32::MAX, 0));
        code_actions(&docs, yaml, everywhere, &diagnostics, &test_uri(), &options)
            .into_iter()
            .filter(|action| action.title.starts_with(TREAT_AS_YAML11))
            .map(|action| match (&action.disabled, &action.edit) {
                (Some(disabled), None) => Err(disabled.reason.clone()),
                (None, Some(edit)) => {
                    let edits = edit
                        .changes
                        .as_ref()
                        .and_then(|changes| changes.values().next())
                        .expect("an edit of the document");
                    let [edit] = edits.as_slice() else {
                        panic!("one edit expected: {edits:?}");
                    };
                    Ok(apply_text_edit(yaml, edit))
                }
                other => panic!("an action has an edit or a reason: {other:?}"),
            })
            .collect()
    }

    const YAML11_MODELINE: &str = "# yaml-language-server: $yamlVersion=1.1";

    // Modelines count in the first ten lines: the new first line pushes the
    // one on the tenth out of them.
    #[rstest]
    #[case::schema("# yaml-language-server: $schema=https://example.com/s.json")]
    #[case::tags("# yaml-language-server: $tags=!include")]
    fn the_modeline_fix_is_disabled_where_it_would_push_another_modeline_out(
        #[case] modeline: &str,
    ) {
        let on_line_nine = format!("yes: 1\n\"yes\": 2\n\n\n\n\n\n\n{modeline}\n");
        let on_line_ten = format!("yes: 1\n\"yes\": 2\n\n\n\n\n\n\n\n{modeline}\n");

        assert_eq!(
            treated_as_yaml11(&on_line_nine),
            [left(&format!("{YAML11_MODELINE}\n{on_line_nine}"))]
        );
        assert_eq!(
            treated_as_yaml11(&on_line_ten),
            [disabled(MOVES_ANOTHER_MODELINE)]
        );
    }

    #[rstest]
    #[case::the_pair_is_gone("yes: 1\nno: 2\n", YamlVersion::V1_2)]
    #[case::the_file_is_read_as_yaml_1_1("yes: 1\ntrue: 2\n", YamlVersion::V1_1)]
    fn a_stale_diagnostic_gets_no_modeline_fix(#[case] now: &str, #[case] version: YamlVersion) {
        let before_options = YamlFormatOptions::default();
        let before = before_options
            .read_as()
            .parse("yes: 1\n\"yes\": 2\n")
            .documents;
        let diagnostics = validate_duplicate_keys(&before, &ValidationSettings::default());
        let options = YamlFormatOptions {
            yaml_version: version,
            ..YamlFormatOptions::default()
        };
        let docs = options.read_as().parse(now).documents;
        let everywhere = Range::new(Position::new(0, 0), Position::new(u32::MAX, 0));

        let actions = code_actions(&docs, now, everywhere, &diagnostics, &test_uri(), &options);

        assert!(
            actions
                .iter()
                .all(|action| !action.title.starts_with(TREAT_AS_YAML11)),
            "{actions:?}"
        );
    }

    // The text with the modeline is loaded once for a request: every pair
    // gets the same edit.
    #[test]
    fn every_pair_of_a_request_gets_the_same_modeline_fix() {
        let pairs = 500;
        let yaml: String = (1..=pairs)
            .flat_map(|n| [format!("{n}e0: a\n"), format!("{n}.0: b\n")])
            .collect();

        let outcomes = treated_as_yaml11(&yaml);

        assert_eq!(outcomes.len(), pairs);
        let expected = left(&format!("{YAML11_MODELINE}\n{yaml}"));
        assert!(outcomes.iter().all(|outcome| *outcome == expected));
    }
}
