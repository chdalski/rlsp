// SPDX-License-Identifier: MIT

//! The quick fix of `largeIntegerKey`: it puts the key in double quotes, so
//! that every program reads it as text.
//!
//! The fix changes one key and nothing else.  It is offered disabled, with
//! the reason, where that cannot be shown: where the quoted key could be the
//! same key as another one for a reader of YAML 1.2 or of YAML 1.1, where
//! the key means more than its entry (an anchor in use, a mapping that a
//! merge key brings into another or an alias into a key), and where the text
//! with the quotes does not load to the same data.

use std::cell::Cell;
use std::collections::HashSet;

use tower_lsp::lsp_types::{CodeAction, CodeActionKind, Diagnostic, TextEdit, Url};

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{Document, ResolvedTag, Schema, Span};

use crate::editing::formatter::YamlFormatOptions;
use crate::lsp_util::span_to_lsp;
use crate::mapping_keys::KeyReading;
use crate::navigation::collect_anchor_alias_entries;
use crate::version_readings::is_large_integer;

use super::diagnosed_scalar::title;
use super::mapping_key::{
    Found, find_scalar, is_merged_into_another, may_be_the_same_key,
    may_lie_in_a_key_through_an_alias,
};
use super::same_data::keeps_all_but_the_key_as_text;
use super::{MAX_CHECKED_DIAGNOSTICS, disabled_action, make_action};

const MAKE_THE_KEY_TEXT: &str = "Make the key text";

const TOO_MANY: &str = "Too many keys of this kind in the requested lines. Quote some of the others first, or request fewer lines.";
const INSIDE_A_KEY: &str = "The key lies inside a key that is a collection. That key could then be the same key as another one of its mapping.";
const WRITTEN_TWICE: &str =
    "The mapping holds this key more than once. Remove the duplicate first.";
const SAME_AS_ANOTHER: &str = "The mapping holds this key as text already, or an alias key or a merge key that may bring it in. The two could become one key.";
const ANCHOR_IN_USE: &str = "An alias uses the anchor of this key and would then stand for text too. Quote the key by hand and check the alias.";
const MERGED: &str = "A merge key brings this mapping into another one, where the key could then stand twice. Quote the key by hand and check that mapping.";
const IN_A_KEY_BY_ALIAS: &str = "An alias may bring this mapping into a key that is a collection. That key could then be the same key as another one of its mapping. Quote the key by hand and check the keys that are aliases.";
const CHANGES_MORE: &str = "With the key in quotes the file would not load to the same data. A very long key needs the explicit form, a line that starts with a question mark.";

/// The quick fix for the diagnostic `diag` of the code `largeIntegerKey`.
///
/// `checked` counts the diagnostics of this code that the request has met.
/// Each one costs a walk of its document and a load of the text, so the fixes
/// beyond the limit of a request are offered disabled without a look at the
/// document.
///
/// The diagnostic can be stale: the fix is offered only where the document
/// still holds, at the diagnostic's range, a key that meets the diagnostic's
/// condition.
pub(super) fn large_integer_key_actions(
    docs: &[Document<Span>],
    text: &str,
    diag: &Diagnostic,
    uri: &Url,
    options: &YamlFormatOptions,
    checked: &Cell<usize>,
) -> Vec<CodeAction> {
    let within_limit = checked.get() < MAX_CHECKED_DIAGNOSTICS;
    checked.set(checked.get().saturating_add(1));
    let disabled = |title: &str, reason| {
        vec![disabled_action(
            title,
            CodeActionKind::QUICKFIX,
            reason,
            Some(vec![diag.clone()]),
        )]
    };
    if !within_limit {
        return disabled(MAKE_THE_KEY_TEXT, TOO_MANY);
    }
    let Some((found, document)) = docs.iter().find_map(|document| {
        let idx = document.line_index();
        let found = find_scalar(&document.root, &|node| {
            matches!(node, Node::Scalar { loc, .. } if span_to_lsp(*loc, idx) == diag.range)
                && is_large_integer(document.schema, node)
        })?;
        Some((found, document))
    }) else {
        return vec![];
    };
    let Node::Scalar { value, loc, .. } = found.scalar else {
        return vec![];
    };
    // A scalar that is no key has no such diagnostic.
    let (Some(mapping), Some(other_keys)) = (found.mapping, found.other_keys.as_deref()) else {
        return vec![];
    };
    let quoted = format!("\"{value}\"");
    let title = title(MAKE_THE_KEY_TEXT, &quoted);
    if let Some(reason) = reason_against(&found, mapping, other_keys, document) {
        return disabled(&title, reason);
    }
    let Some(after) = (usize::try_from(loc.start).ok())
        .zip(usize::try_from(loc.end).ok())
        .and_then(|(start, end)| Some([text.get(..start)?, &quoted, text.get(end..)?].concat()))
    else {
        return disabled(&title, CHANGES_MORE);
    };
    if !keeps_all_but_the_key_as_text(
        docs,
        text,
        &after,
        options.read_as().for_file(&after),
        found.scalar,
    ) {
        return disabled(&title, CHANGES_MORE);
    }
    vec![make_action(
        title,
        uri,
        vec![TextEdit {
            range: span_to_lsp(*loc, document.line_index()),
            new_text: quoted,
        }],
        CodeActionKind::QUICKFIX,
        Some(vec![diag.clone()]),
    )]
}

/// Why the key of `found` cannot be quoted, as far as the documents before
/// the edit show it.
fn reason_against(
    found: &Found<'_>,
    mapping: &Node<Span>,
    other_keys: &[&Node<Span>],
    document: &Document<Span>,
) -> Option<&'static str> {
    let Node::Scalar { value, .. } = found.scalar else {
        return None;
    };
    if found.inside_a_key {
        return Some(INSIDE_A_KEY);
    }
    // Another key of the same text that is an integer too is the same key
    // today: with one of the two in quotes the duplicate would no longer be
    // reported.  A key of that text with another tag is another key.
    let written_twice = other_keys.iter().any(|key| {
        matches!(key, Node::Scalar { value: other, tag, .. }
            if other == value && tag.as_deref() == Some(ResolvedTag::Int.as_str()))
    });
    if written_twice {
        return Some(WRITTEN_TWICE);
    }
    let as_text = KeyReading::Text {
        tag: Some(ResolvedTag::Str.as_str()),
        text: value,
    };
    let same_as_another = [Schema::Core, Schema::Yaml11].into_iter().any(|reader| {
        other_keys
            .iter()
            .any(|key| may_be_the_same_key(key, as_text, reader))
    });
    if same_as_another {
        return Some(SAME_AS_ANOTHER);
    }
    // An alias counts by its name, whichever anchor of that name it refers to.
    let aliases: HashSet<&str> = collect_anchor_alias_entries(document)
        .1
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let anchor_in_use = found
        .scalar
        .anchor()
        .is_some_and(|anchor| aliases.contains(anchor));
    if anchor_in_use {
        return Some(ANCHOR_IN_USE);
    }
    if is_merged_into_another(&document.root, mapping) {
        return Some(MERGED);
    }
    may_lie_in_a_key_through_an_alias(&document.root, mapping, &aliases)
        .then_some(IN_A_KEY_BY_ALIAS)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use tower_lsp::lsp_types::{Diagnostic, Position, Range};

    use super::super::code_actions;
    use super::super::test_helpers::{apply_text_edit, make_diagnostic};
    use super::*;
    use crate::editing::formatter::format_yaml;
    use crate::test_utils::test_uri;
    use crate::validation::validators::validate_large_integer_keys;

    const N: &str = "99999999999999999999";

    /// What each fix of `yaml` does, in the order of its diagnostics: the text
    /// it leaves, or the reason it is disabled with.
    fn fixes_for(yaml: &str, diagnostics: &[Diagnostic]) -> Vec<Result<String, String>> {
        let options = YamlFormatOptions::default();
        let docs = options.read_as().for_file(yaml).parse(yaml).documents;
        let everywhere = Range::new(Position::new(0, 0), Position::new(u32::MAX, 0));
        code_actions(&docs, yaml, everywhere, diagnostics, &test_uri(), &options)
            .into_iter()
            .filter(|action| action.title.starts_with(MAKE_THE_KEY_TEXT))
            .map(|action| match (&action.disabled, &action.edit) {
                (Some(disabled), None) => Err(disabled.reason.clone()),
                (None, Some(edit)) => {
                    let edits = edit
                        .changes
                        .as_ref()
                        .and_then(|changes| changes.values().next())
                        .expect("an edit of the document");
                    let [edit] = edits.as_slice() else {
                        panic!("one edit: {edits:?}");
                    };
                    Ok(apply_text_edit(yaml, edit))
                }
                other => panic!("an edit or a reason: {other:?}"),
            })
            .collect()
    }

    fn fixes(yaml: &str) -> Vec<Result<String, String>> {
        let options = YamlFormatOptions::default();
        let docs = options.read_as().for_file(yaml).parse(yaml).documents;
        fixes_for(yaml, &validate_large_integer_keys(&docs))
    }

    /// A flow mapping on one line with `count` large keys, all different.
    fn large_keys_on_one_line(count: usize) -> String {
        let entries: Vec<String> = (0..count).map(|at| format!("{N}{at}: 0")).collect();
        format!("{{{}}}\n", entries.join(", "))
    }

    // One line can hold any number of such keys, and each checked fix walks
    // the document and loads the text.
    #[rstest]
    #[case::one_below_the_limit(MAX_CHECKED_DIAGNOSTICS - 1)]
    #[case::at_the_limit(MAX_CHECKED_DIAGNOSTICS)]
    #[case::one_above_the_limit(MAX_CHECKED_DIAGNOSTICS + 1)]
    #[case::thousands(5000)]
    fn the_fixes_of_a_request_are_checked_up_to_a_limit(#[case] keys: usize) {
        let fixes = fixes(&large_keys_on_one_line(keys));

        let with_an_edit = fixes.iter().filter(|fix| fix.is_ok()).count();
        let over_the_limit = fixes
            .iter()
            .filter(|fix| fix.as_ref().is_err_and(|reason| reason == TOO_MANY))
            .count();
        assert_eq!(with_an_edit, keys.min(MAX_CHECKED_DIAGNOSTICS));
        assert_eq!(over_the_limit, keys.saturating_sub(MAX_CHECKED_DIAGNOSTICS));
    }

    // A diagnostic that names no key, or none of this kind, counts all the
    // same: the limit bounds the walks, whatever they find.
    #[test]
    fn a_diagnostic_without_its_key_counts_toward_the_limit() {
        let yaml = format!("{N}: 0\n");
        let stale = make_diagnostic(5, 0, 3, "largeIntegerKey");
        let mut diagnostics = vec![stale; MAX_CHECKED_DIAGNOSTICS];
        diagnostics.push(make_diagnostic(0, 0, 20, "largeIntegerKey"));

        assert_eq!(fixes_for(&yaml, &diagnostics), [Err(TOO_MANY.to_string())]);
    }

    // The diagnostic comes from an earlier state of the document.
    #[rstest]
    #[case::on_a_value(format!("a: {N}\n"), (0, 3, 23))]
    #[case::on_a_sequence_item(format!("- {N}\n"), (0, 2, 22))]
    #[case::on_a_quoted_key(format!("\"{N}\": 1\n"), (0, 0, 22))]
    #[case::on_a_key_with_a_written_tag(format!("!!int {N}: 1\n"), (0, 6, 26))]
    #[case::on_a_key_with_a_value(String::from("9223372036854775807: 1\n"), (0, 0, 19))]
    #[case::one_column_beside_the_key(format!("{N}: 1\n"), (0, 1, 21))]
    #[case::shorter_than_the_key(format!("{N}: 1\n"), (0, 0, 19))]
    #[case::on_another_line(format!("a: 1\n{N}: 1\n"), (0, 0, 20))]
    #[case::in_a_document_that_does_not_load(format!("{N}: [\n"), (0, 0, 20))]
    fn a_stale_diagnostic_gets_no_fix(#[case] yaml: String, #[case] at: (u32, u32, u32)) {
        let diagnostic = make_diagnostic(at.0, at.1, at.2, "largeIntegerKey");

        assert_eq!(fixes_for(&yaml, &[diagnostic]), []);
    }

    #[test]
    fn the_formatter_keeps_the_quotes_the_fix_wrote() {
        let yaml = format!("{N}: 1\nb: \"c\"\n");
        let fixes = fixes(&yaml);
        let [Ok(with_quotes)] = fixes.as_slice() else {
            panic!("one fix with an edit: {fixes:?}");
        };
        let options = YamlFormatOptions {
            format_remove_unneeded_quotes: true,
            ..YamlFormatOptions::default()
        };

        assert_eq!(
            format_yaml(with_quotes, &options),
            format!("\"{N}\": 1\nb: c\n")
        );
    }
}
