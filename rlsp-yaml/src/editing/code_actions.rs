// SPDX-License-Identifier: MIT

use tower_lsp::lsp_types::{
    CodeAction, CodeActionDisabled, CodeActionKind, Diagnostic, NumberOrString, TextEdit,
    WorkspaceEdit,
};

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;

use rlsp_yaml_parser::{Document, Span};

use crate::editing::formatter::YamlFormatOptions;
use crate::lsp_util::source_lines;

use block_scalar::string_to_block_scalar;
use block_to_flow::block_to_flow;
use delete_anchor::{AnchorIndex, delete_unused_anchor};
use duplicate_key::{DuplicateKeys, duplicate_key_actions};
use flow_to_block::{FlowKind, flow_to_block};
use large_integer_key::large_integer_key_actions;
use quoted_bool::quoted_bool_to_unquoted;
use tab_to_spaces::tab_to_spaces;
use yaml11_bool::{schema_yaml11_bool_type_actions, yaml11_bool_actions};
use yaml11_number::{schema_yaml11_number_type_actions, yaml11_number_actions};
use yaml11_octal::{schema_unquoted_string_actions, yaml11_octal_actions};

mod block_scalar;
mod block_to_flow;
mod delete_anchor;
mod diagnosed_scalar;
mod duplicate_key;
mod flow_to_block;
mod large_integer_key;
mod mapping_key;
mod quoted_bool;
mod same_data;
mod tab_to_spaces;
mod yaml11_bool;
mod yaml11_number;
mod yaml11_octal;

/// How many diagnostics of one code get their fixes checked in one request,
/// for a code whose fix loads the text again.  One line can hold any number
/// of such diagnostics; the fixes of the diagnostics beyond are offered
/// disabled.
const MAX_CHECKED_DIAGNOSTICS: usize = 8;

/// How many diagnostics of each code a request has met whose scalar is a key
/// or lies inside one.
pub(super) struct CheckedKeys {
    met: RefCell<HashMap<String, usize>>,
}

impl CheckedKeys {
    fn new() -> Self {
        Self {
            met: RefCell::new(HashMap::new()),
        }
    }

    /// Counts `diag`, and answers whether the request still checks the fixes
    /// of a diagnostic of its code.  A diagnostic without a code is not
    /// checked.
    pub(super) fn admits(&self, diag: &Diagnostic) -> bool {
        let Some(code) = diagnostic_code(diag) else {
            return false;
        };
        let mut met = self.met.borrow_mut();
        let count = met.entry(code.to_string()).or_insert(0);
        let within_limit = *count < MAX_CHECKED_DIAGNOSTICS;
        *count = count.saturating_add(1);
        within_limit
    }
}

/// What YAML calls separation space: the only characters that may sit between a
/// token and the end of its line.
const BLANKS: [char; 2] = [' ', '\t'];

/// Compute code actions available for the given text, range, and diagnostics.
///
/// Returns actions for:
/// - Converting flow mappings to block style (when cursor is on a `flowMap` diagnostic)
/// - Converting flow sequences to block style (when cursor is on a `flowSeq` diagnostic)
/// - Converting block mappings to flow style (when cursor is on a block mapping key)
/// - Replacing tabs with spaces (when the line contains tabs)
/// - Deleting unused anchors (when cursor is on an `unusedAnchor` diagnostic)
/// - Removing one entry of a duplicate key (when cursor is on a `duplicateKey` diagnostic)
/// - Marking the file as YAML 1.1 (when cursor is on a `duplicateKey` diagnostic that YAML 1.1
///   reads as two keys)
/// - Quoting a key that is an integer too large to be read alike (when cursor is on a
///   `largeIntegerKey` diagnostic)
/// - Converting quoted booleans to unquoted (`"true"` -> `true`)
/// - Converting long strings to block scalars (`|` style)
#[must_use]
pub fn code_actions(
    docs: &[Document<Span>],
    text: &str,
    range: tower_lsp::lsp_types::Range,
    diagnostics: &[Diagnostic],
    uri: &tower_lsp::lsp_types::Url,
    options: &YamlFormatOptions,
) -> Vec<CodeAction> {
    // The anchors are indexed for the first unused-anchor diagnostic and read by
    // all the others.
    let anchor_index = OnceCell::new();
    // So are the duplicate keys, for the first duplicate-key diagnostic.
    let duplicate_keys = OnceCell::new();

    // How many large-integer-key diagnostics the request has met.
    let large_integer_keys = Cell::new(0);
    // And how many diagnostics of each other code on a key.
    let checked_keys = CheckedKeys::new();

    // Diagnostic-driven actions
    let diag_actions = diagnostics
        .iter()
        .filter(|diag| ranges_overlap(&diag.range, &range))
        .flat_map(|diag| match diagnostic_code(diag) {
            Some("flowMap") => flow_to_block(FlowKind::Mapping, docs, text, diag, uri, options)
                .into_iter()
                .collect::<Vec<_>>(),
            Some("flowSeq") => flow_to_block(FlowKind::Sequence, docs, text, diag, uri, options)
                .into_iter()
                .collect::<Vec<_>>(),
            Some("unusedAnchor") => {
                let index = anchor_index.get_or_init(|| AnchorIndex::new(docs));
                delete_unused_anchor(index, text, diag, uri)
                    .into_iter()
                    .collect::<Vec<_>>()
            }
            Some("duplicateKey") => {
                let index = duplicate_keys.get_or_init(|| DuplicateKeys::new(docs));
                duplicate_key_actions(index, text, diag, uri, options)
            }
            Some("largeIntegerKey") => {
                large_integer_key_actions(docs, text, diag, uri, options, &large_integer_keys)
            }
            Some("yaml11Boolean" | "schemaYaml11Boolean") => {
                yaml11_bool_actions(docs, text, diag, uri, options, &checked_keys)
            }
            Some("yaml11Octal") => {
                yaml11_octal_actions(docs, text, diag, uri, options, &checked_keys)
            }
            Some("schemaUnquotedString") => {
                schema_unquoted_string_actions(docs, text, diag, uri, options, &checked_keys)
            }
            Some("yaml11Number") => {
                yaml11_number_actions(docs, text, diag, uri, options, &checked_keys)
            }
            Some("schemaYaml11NumberType") => {
                schema_yaml11_number_type_actions(docs, text, diag, uri, options, &checked_keys)
            }
            Some("schemaYaml11BooleanType") => {
                schema_yaml11_bool_type_actions(docs, text, diag, uri, options, &checked_keys)
            }
            _ => vec![],
        });

    // Context-driven actions (not tied to diagnostics)
    let line_idx = range.start.line as usize;
    let col = range.start.character as usize;
    let context_actions: Vec<CodeAction> = source_lines(text).nth(line_idx).map_or(vec![], |_| {
        let mut actions: Vec<CodeAction> = [
            tab_to_spaces(text, docs, line_idx, uri, options),
            quoted_bool_to_unquoted(docs, text, line_idx, col, uri, options),
            block_to_flow(docs, text, line_idx, uri, options),
        ]
        .into_iter()
        .flatten()
        .collect();
        actions.extend(string_to_block_scalar(docs, text, line_idx, uri, options));
        actions
    });

    diag_actions.chain(context_actions).collect()
}

/// The kinds of the actions [`code_actions`] answers: what the server tells a
/// client it provides.
pub const PROVIDED_KINDS: [CodeActionKind; 2] =
    [CodeActionKind::QUICKFIX, CodeActionKind::REFACTOR_REWRITE];

/// Whether a request whose context holds `only` selects an action of `kind`.
///
/// A request that names no kinds — `only` is absent or empty — selects every
/// action. Otherwise an action is selected when a requested kind contains its
/// kind; an action without a kind belongs to no requested kind.
#[must_use]
pub fn kind_requested(only: Option<&[CodeActionKind]>, kind: Option<&CodeActionKind>) -> bool {
    match only {
        None | Some([]) => true,
        Some(requested) => kind.is_some_and(|kind| {
            requested
                .iter()
                .any(|requested| kind_contains(requested, kind))
        }),
    }
}

/// Whether `kind` is `requested` or lies below it in the hierarchy of kinds,
/// whose levels a `.` separates. The empty kind is the root and contains every
/// kind.
fn kind_contains(requested: &CodeActionKind, kind: &CodeActionKind) -> bool {
    let requested = requested.as_str();
    requested.is_empty()
        || kind
            .as_str()
            .strip_prefix(requested)
            .is_some_and(|below| below.is_empty() || below.starts_with('.'))
}

pub(super) const fn diagnostic_code(diag: &Diagnostic) -> Option<&str> {
    match &diag.code {
        Some(NumberOrString::String(s)) => Some(s.as_str()),
        _ => None,
    }
}

const fn ranges_overlap(a: &tower_lsp::lsp_types::Range, b: &tower_lsp::lsp_types::Range) -> bool {
    a.start.line <= b.end.line && b.start.line <= a.end.line
}
pub(super) fn make_action(
    title: String,
    uri: &tower_lsp::lsp_types::Url,
    edits: Vec<TextEdit>,
    kind: CodeActionKind,
    diagnostics: Option<Vec<Diagnostic>>,
) -> CodeAction {
    let mut changes = HashMap::new();
    changes.insert(uri.clone(), edits);
    CodeAction {
        title,
        kind: Some(kind),
        diagnostics,
        edit: Some(WorkspaceEdit {
            changes: Some(changes),
            ..WorkspaceEdit::default()
        }),
        ..CodeAction::default()
    }
}

/// The action without an edit, with the reason why it cannot be applied.
pub(super) fn disabled_action(
    title: &str,
    kind: CodeActionKind,
    reason: &str,
    diagnostics: Option<Vec<Diagnostic>>,
) -> CodeAction {
    CodeAction {
        title: title.to_string(),
        kind: Some(kind),
        diagnostics,
        disabled: Some(CodeActionDisabled {
            reason: reason.to_string(),
        }),
        ..CodeAction::default()
    }
}

#[cfg(test)]
mod test_helpers {
    use tower_lsp::lsp_types::{CodeAction, Diagnostic, NumberOrString, Position, Range, TextEdit};

    use rlsp_yaml_parser::Span;
    use rlsp_yaml_parser::node::Document;

    use crate::editing::formatter::YamlFormatOptions;
    use crate::test_utils::{parse_docs, test_uri};
    use crate::validation::ValidationSettings;
    use crate::validation::validators::validate_flow_style;

    use super::code_actions;

    /// Every combination of the three quote settings of the formatter.
    pub(super) fn every_quote_setting() -> Vec<YamlFormatOptions> {
        (0..8)
            .map(|bits| YamlFormatOptions {
                single_quote: bits & 1 != 0,
                preserve_quotes: bits & 2 != 0,
                format_remove_unneeded_quotes: bits & 4 != 0,
                ..YamlFormatOptions::default()
            })
            .collect()
    }

    pub(super) fn cursor_range(line: u32, col: u32) -> Range {
        Range::new(Position::new(line, col), Position::new(line, col))
    }

    pub(super) fn line_range(line: u32) -> Range {
        Range::new(Position::new(line, 0), Position::new(line, 999))
    }

    pub(super) fn make_flow_diag(
        code: &str,
        start_line: u32,
        start_char: u32,
        end_line: u32,
        end_char: u32,
    ) -> Diagnostic {
        Diagnostic {
            range: Range::new(
                Position::new(start_line, start_char),
                Position::new(end_line, end_char),
            ),
            code: Some(NumberOrString::String(code.to_string())),
            source: Some("rlsp-yaml".to_string()),
            ..Diagnostic::default()
        }
    }

    /// The byte offset of a position of `buffer`: the column counts code points,
    /// as the columns of the features do, and lines end at `\n`, `\r\n` or a
    /// lone `\r`.
    fn byte_offset(buffer: &str, position: Position) -> usize {
        let mut line_start = 0;
        let mut line = 0;
        let bytes = buffer.as_bytes();
        let mut i = 0;
        while line < position.line {
            match bytes.get(i) {
                Some(b'\r') if bytes.get(i + 1) == Some(&b'\n') => i += 2,
                Some(b'\r' | b'\n') => i += 1,
                Some(_) => {
                    i += 1;
                    continue;
                }
                None => break,
            }
            line += 1;
            line_start = i;
        }
        buffer[line_start..]
            .char_indices()
            .nth(position.character as usize)
            .map_or(buffer.len(), |(offset, _)| line_start + offset)
    }

    /// `buffer` with `edit` applied.
    pub(super) fn apply_text_edit(buffer: &str, edit: &TextEdit) -> String {
        let (start, end) = (
            byte_offset(buffer, edit.range.start),
            byte_offset(buffer, edit.range.end),
        );
        format!("{}{}{}", &buffer[..start], edit.new_text, &buffer[end..])
    }

    pub(super) fn make_diagnostic(line: u32, start: u32, end: u32, code: &str) -> Diagnostic {
        make_flow_diag(code, line, start, line, end)
    }

    pub(super) fn docs_for(text: &str) -> Vec<Document<Span>> {
        parse_docs(text)
    }

    pub(super) fn flow_diags_for(text: &str) -> Vec<Diagnostic> {
        let docs = docs_for(text);
        validate_flow_style(&docs, &ValidationSettings::default())
    }

    pub(super) fn flow_map_action(text: &str) -> Option<CodeAction> {
        let docs = docs_for(text);
        let diags = flow_diags_for(text);
        let diag = diags
            .iter()
            .find(|d| d.code == Some(NumberOrString::String("flowMap".to_string())))?;
        let whole = Range::new(Position::new(0, 0), Position::new(999, 0));
        code_actions(
            &docs,
            text,
            whole,
            std::slice::from_ref(diag),
            &test_uri(),
            &YamlFormatOptions::default(),
        )
        .into_iter()
        .find(|a| a.title.contains("flow mapping"))
    }

    pub(super) fn flow_seq_action(text: &str) -> Option<CodeAction> {
        let docs = docs_for(text);
        let diags = flow_diags_for(text);
        let diag = diags
            .iter()
            .find(|d| d.code == Some(NumberOrString::String("flowSeq".to_string())))?;
        let whole = Range::new(Position::new(0, 0), Position::new(999, 0));
        code_actions(
            &docs,
            text,
            whole,
            std::slice::from_ref(diag),
            &test_uri(),
            &YamlFormatOptions::default(),
        )
        .into_iter()
        .find(|a| a.title.contains("flow sequence"))
    }

    pub(super) fn new_text_for(action: &CodeAction) -> String {
        action
            .edit
            .as_ref()
            .unwrap()
            .changes
            .as_ref()
            .unwrap()
            .get(&test_uri())
            .unwrap()[0]
            .new_text
            .clone()
    }

    /// The block-to-flow action for the cursor at the start of `line`, disabled
    /// or not, or `None` when the action is not offered.
    pub(super) fn block_to_flow_action(text: &str, line: u32) -> Option<CodeAction> {
        code_actions(
            &docs_for(text),
            text,
            cursor_range(line, 0),
            &[],
            &test_uri(),
            &YamlFormatOptions::default(),
        )
        .into_iter()
        .find(|a| a.title.contains("block to flow"))
    }

    /// The first edit of the block-to-flow action for the cursor at the start of
    /// `line`, or `None` when the action is not offered or is disabled.
    pub(super) fn block_to_flow_edit(text: &str, line: u32) -> Option<TextEdit> {
        let action = block_to_flow_action(text, line)?;
        let edits = &action.edit.as_ref()?.changes.as_ref().unwrap()[&test_uri()];
        Some(edits[0].clone())
    }

    /// Apply the first block-to-flow edit to `text` and return the resulting string.
    pub(super) fn apply_block_to_flow_edit(text: &str, line: u32) -> String {
        let edit = block_to_flow_edit(text, line).expect("expected block-to-flow action");
        apply_text_edit(text, &edit)
    }

    /// Apply the "Convert quoted string" (`quoted_bool`) edit to `yaml` at the given cursor column.
    /// Returns the full edited text and the raw `TextEdit` (for range assertions).
    pub(super) fn apply_quoted_bool_edit(yaml: &str, col: u32) -> (String, TextEdit) {
        let actions = code_actions(
            &docs_for(yaml),
            yaml,
            cursor_range(0, col),
            &[],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions
            .iter()
            .find(|a| a.title.contains("Convert quoted"))
            .expect("expected quoted-bool action");
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        let edit = edits[0].clone();
        let source_lines: Vec<&str> = yaml.lines().collect();
        let line_idx = edit.range.start.line as usize;
        let start_col = edit.range.start.character as usize;
        let end_col = edit.range.end.character as usize;
        let src_line = source_lines[line_idx];
        let new_line = format!(
            "{}{}{}",
            &src_line[..start_col],
            edit.new_text,
            &src_line[end_col..]
        );
        let mut result = String::new();
        for (i, l) in source_lines.iter().enumerate() {
            if i == line_idx {
                result.push_str(&new_line);
            } else {
                result.push_str(l);
            }
            result.push('\n');
        }
        (result, edit)
    }

    pub(super) fn apply_first_action_edit(
        yaml: &str,
        diag: Diagnostic,
        title: &str,
    ) -> (String, TextEdit) {
        let actions = code_actions(
            &docs_for(yaml),
            yaml,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions
            .iter()
            .find(|a| a.title == title)
            .expect("expected action with matching title");
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        let edit = edits[0].clone();
        let source_lines: Vec<&str> = yaml.lines().collect();
        let line_idx = edit.range.start.line as usize;
        let start_col = edit.range.start.character as usize;
        let end_col = edit.range.end.character as usize;
        let src_line = source_lines[line_idx];
        let new_line = format!(
            "{}{}{}",
            &src_line[..start_col],
            edit.new_text,
            &src_line[end_col..]
        );
        let mut result = String::new();
        for (i, l) in source_lines.iter().enumerate() {
            if i == line_idx {
                result.push_str(&new_line);
            } else {
                result.push_str(l);
            }
            result.push('\n');
        }
        (result, edit)
    }

    pub(super) fn apply_yaml11_bool_quote_edit(yaml: &str, diag: Diagnostic) -> (String, TextEdit) {
        apply_first_action_edit(yaml, diag, "Quote value")
    }

    pub(super) fn apply_yaml11_bool_convert_edit(
        yaml: &str,
        diag: Diagnostic,
    ) -> (String, TextEdit) {
        apply_first_action_edit(yaml, diag, "Convert to boolean")
    }

    /// Apply the "Convert to block scalar (literal)" edit to `text` at the given line.
    /// Returns the full edited text and the raw `TextEdit` (for range assertions).
    pub(super) fn apply_block_scalar_edit(text: &str, line: u32) -> (String, TextEdit) {
        let actions = code_actions(
            &docs_for(text),
            text,
            cursor_range(line, 0),
            &[],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions
            .iter()
            .find(|a| a.title.contains("literal"))
            .expect("expected block-scalar literal action");
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        let edit = edits[0].clone();
        let source_lines: Vec<&str> = text.lines().collect();
        let line_idx = edit.range.start.line as usize;
        let start_col = edit.range.start.character as usize;
        let end_col = edit.range.end.character as usize;
        let src_line = source_lines[line_idx];
        let new_line = format!(
            "{}{}{}",
            &src_line[..start_col],
            edit.new_text,
            &src_line[end_col..]
        );
        let mut result = String::new();
        for (i, l) in source_lines.iter().enumerate() {
            if i == line_idx {
                result.push_str(&new_line);
            } else {
                result.push_str(l);
            }
            result.push('\n');
        }
        (result, edit)
    }
}

#[cfg(test)]
mod tests {
    use rlsp_yaml_parser::{Document, Span};
    use rstest::rstest;
    use tower_lsp::lsp_types::{CodeAction, CodeActionKind, Diagnostic, Position, Range, TextEdit};

    use crate::editing::formatter::YamlFormatOptions;
    use crate::parser::parse_yaml;
    use crate::test_utils::test_uri;
    use crate::validation::ValidationSettings;
    use crate::validation::validators::{validate_flow_style, validate_unused_anchors};

    use super::test_helpers::{
        apply_text_edit, cursor_range, docs_for, flow_diags_for, make_diagnostic,
    };
    use super::{PROVIDED_KINDS, code_actions, kind_requested};

    /// What a document offers: the diagnostics are the flow-style ones of the
    /// document itself, as the server computes them, when `with_flow_diags`.
    fn actions_of(text: &str, range: Range, with_flow_diags: bool) -> Vec<CodeAction> {
        let diagnostics = if with_flow_diags {
            flow_diags_for(text)
        } else {
            vec![]
        };
        code_actions(
            &docs_for(text),
            text,
            range,
            &diagnostics,
            &test_uri(),
            &YamlFormatOptions::default(),
        )
    }

    /// From the start of `line` to far beyond the document: the diagnostics of
    /// the lines from `line` on apply.
    fn from_line(line: u32) -> Range {
        Range::new(Position::new(line, 0), Position::new(999, 0))
    }

    fn edit_of(action: &CodeAction) -> TextEdit {
        let changes = action
            .edit
            .as_ref()
            .and_then(|edit| edit.changes.as_ref())
            .expect("the action carries edits");
        changes[&test_uri()][0].clone()
    }

    fn titles(actions: &[CodeAction]) -> Vec<&str> {
        actions.iter().map(|a| a.title.as_str()).collect()
    }

    /// The edits write `\n` whatever the break of the document is, so compare
    /// documents by their lines.
    fn normalised(text: &str) -> String {
        text.replace("\r\n", "\n").replace('\r', "\n")
    }

    /// Offer and apply the action titled `title` for `template` and for
    /// `template` with every `\n` replaced by `line_break`, and assert that the
    /// two agree. Returns the applied text of the broken document.
    fn assert_parity(
        template: &str,
        line_break: &str,
        range: Range,
        with_flow_diags: bool,
        expected_titles: &[&str],
        applied_title: &str,
    ) -> String {
        let broken = template.replace('\n', line_break);
        let lf_actions = actions_of(template, range, with_flow_diags);
        let broken_actions = actions_of(&broken, range, with_flow_diags);

        assert_eq!(titles(&lf_actions), expected_titles, "the \\n document");
        assert_eq!(broken_actions, lf_actions, "offered with {line_break:?}");

        let apply = |text: &str, actions: &[CodeAction]| {
            let action = actions
                .iter()
                .find(|a| a.title == applied_title)
                .expect("the action to apply is offered");
            apply_text_edit(text, &edit_of(action))
        };
        let applied = apply(&broken, &broken_actions);
        assert_eq!(
            normalised(&applied),
            apply(template, &lf_actions),
            "applied with {line_break:?}"
        );
        applied
    }

    const TABS: &str = "Convert tabs to spaces";
    const BLOCK_TO_FLOW: &str = "Convert block to flow style";
    const FLOW_MAP: &str = "Convert flow mapping to block style";
    const FLOW_SEQ: &str = "Convert flow sequence to block style";

    #[rstest]
    fn should_offer_tabs_to_spaces_on_a_later_line_when_lines_end_with_a_break(
        #[values("\r\n", "\r")] line_break: &str,
    ) {
        let applied = assert_parity(
            "a: 1\n\tb: 2\nc: 3\n",
            line_break,
            cursor_range(1, 0),
            false,
            &[TABS],
            TABS,
        );

        assert_eq!(
            applied,
            format!("a: 1{line_break}  b: 2{line_break}c: 3{line_break}")
        );
    }

    #[rstest]
    fn should_change_only_the_cursor_line_when_tabs_are_on_two_lines(
        #[values("\r\n", "\r")] line_break: &str,
    ) {
        let applied = assert_parity(
            "\ta: 1\n\tb: 2\n",
            line_break,
            cursor_range(0, 0),
            false,
            &[TABS],
            TABS,
        );

        assert_eq!(applied, format!("  a: 1{line_break}\tb: 2{line_break}"));
    }

    #[rstest]
    fn should_offer_nothing_when_the_tab_is_on_another_line(
        #[values("\r\n", "\r")] line_break: &str,
    ) {
        let broken = "\ta: 1\nb: 2\nc: 3\n".replace('\n', line_break);

        assert!(actions_of(&broken, cursor_range(2, 0), false).is_empty());
    }

    #[rstest]
    fn should_count_an_empty_line_when_the_tab_follows_it(
        #[values("\r\n", "\r")] line_break: &str,
    ) {
        let applied = assert_parity(
            "a: 1\n\n\tb: 2\n",
            line_break,
            cursor_range(2, 0),
            false,
            &[TABS],
            TABS,
        );

        assert_eq!(
            applied,
            format!("a: 1{line_break}{line_break}  b: 2{line_break}")
        );
    }

    #[test]
    fn should_count_each_break_once_when_breaks_are_mixed() {
        let text = "a: 1\r\n\tb: 2\rc: 3\n";

        let actions = actions_of(text, cursor_range(1, 0), false);

        assert_eq!(titles(&actions), [TABS]);
        let edit = edit_of(&actions[0]);
        assert_eq!(
            edit.range,
            Range::new(Position::new(1, 0), Position::new(1, 1))
        );
        assert_eq!(edit.new_text, "  ");
    }

    #[rstest]
    fn should_offer_the_quoted_bool_on_a_later_line(#[values("\r\n", "\r")] line_break: &str) {
        let applied = assert_parity(
            "a: 1\nb: \"true\"\n",
            line_break,
            cursor_range(1, 3),
            false,
            &["Convert quoted string to true"],
            "Convert quoted string to true",
        );

        assert_eq!(applied, format!("a: 1{line_break}b: true{line_break}"));
    }

    #[rstest]
    fn should_convert_block_to_flow_on_a_later_line(#[values("\r\n", "\r")] line_break: &str) {
        let applied = assert_parity(
            "x: 1\nouter:\n  a: 1\n  b: 2\ny: 3\n",
            line_break,
            cursor_range(1, 0),
            false,
            &[BLOCK_TO_FLOW],
            BLOCK_TO_FLOW,
        );

        assert!(
            applied.starts_with(&format!("x: 1{line_break}")),
            "{applied:?}"
        );
        assert!(
            applied.ends_with(&format!("y: 3{line_break}")),
            "{applied:?}"
        );
        let reparsed = parse_yaml(&applied);
        assert!(reparsed.diagnostics.is_empty(), "{applied:?}");
    }

    // The edit ends with the flow collection, so the line breaks after it are the
    // document's own: none is inserted or turned into another.
    #[rstest]
    #[case::trailing_comment(
        "a:\n  b: 1\n  c: 2 # note\nd: 1\n",
        "a: { b: 1, c: 2 } # note\nd: 1\n"
    )]
    #[case::blank_line_and_comment("a:\n  b: 1\n\n# keep\nd: 1\n", "a: { b: 1 }\n\n# keep\nd: 1\n")]
    #[case::no_final_break("a:\n  b: 1", "a: { b: 1 }")]
    #[case::blank_lines_at_the_end("a:\n  b: 1\n\n\n", "a: { b: 1 }\n\n\n")]
    #[case::break_before_the_collection("a:\n  b: 1\nd: 1\n", "a: { b: 1 }\nd: 1\n")]
    #[case::comment_at_the_end("a:\n  b: 1\n# end\n", "a: { b: 1 }\n# end\n")]
    fn should_keep_the_line_breaks_after_the_converted_collection(
        #[case] template: &str,
        #[case] expected: &str,
        #[values("\r\n", "\r")] line_break: &str,
    ) {
        let applied = assert_parity(
            template,
            line_break,
            cursor_range(0, 0),
            false,
            &[BLOCK_TO_FLOW],
            BLOCK_TO_FLOW,
        );

        assert_eq!(applied, expected.replace('\n', line_break));
    }

    #[rstest]
    fn should_not_convert_block_to_flow_on_a_child_line(#[values("\r\n", "\r")] line_break: &str) {
        let broken = "x: 1\nouter:\n  a: 1\n  b: 2\ny: 3\n".replace('\n', line_break);

        let actions = actions_of(&broken, cursor_range(2, 0), false);

        assert!(titles(&actions).iter().all(|t| *t != BLOCK_TO_FLOW));
    }

    #[rstest]
    fn should_offer_block_scalar_conversion_on_a_later_line(
        #[values("\r\n", "\r")] line_break: &str,
    ) {
        let template = format!("x: 1\nkey: \"{}\"\n", "a".repeat(50));

        assert_parity(
            &template,
            line_break,
            cursor_range(1, 0),
            false,
            &[
                "Convert to block scalar (literal)",
                "Convert to block scalar (folded)",
            ],
            "Convert to block scalar (literal)",
        );
    }

    #[rstest]
    #[case::after_the_last_break("\ta: 1\n", 1, &[])]
    #[case::without_a_final_break("\ta: 1", 0, &[TABS])]
    #[case::empty_text("", 0, &[])]
    fn should_see_no_line_after_the_last_break(
        #[case] template: &str,
        #[case] line: u32,
        #[case] expected: &[&str],
        #[values("\r\n", "\r")] line_break: &str,
    ) {
        let broken = template.replace('\n', line_break);

        let actions = actions_of(&broken, cursor_range(line, 0), false);

        assert_eq!(titles(&actions), expected);
    }

    #[rstest]
    fn should_offer_nothing_when_the_line_is_beyond_the_document(
        #[values("\r\n", "\r")] line_break: &str,
        #[values(3, u32::MAX)] line: u32,
    ) {
        let broken = "\ta: 1\nb: 2\n".replace('\n', line_break);

        assert!(actions_of(&broken, cursor_range(line, 0), false).is_empty());
    }

    #[rstest]
    #[case::mapping_value_map("outer:\n  inner: {a: 1, b: 2}\n", 1, FLOW_MAP)]
    #[case::mapping_value_seq("outer:\n  items: [x, y]\n", 1, FLOW_SEQ)]
    #[case::deeper_indent("a:\n    deep: {x: 1}\n", 1, FLOW_MAP)]
    #[case::spanning_two_lines("top:\n  k: {a: 1,\n    b: 2}\n", 1, FLOW_MAP)]
    #[case::sequence_item("list:\n  - {a: 1}\n", 1, FLOW_MAP)]
    #[case::first_line("k: {a: 1}\nz: 2\n", 0, FLOW_MAP)]
    fn should_convert_a_flow_collection_when_lines_end_with_a_break(
        #[case] template: &str,
        #[case] line: u32,
        #[case] title: &str,
        #[values("\r\n", "\r")] line_break: &str,
    ) {
        let applied = assert_parity(template, line_break, from_line(line), true, &[title], title);

        let reparsed = parse_yaml(&applied);
        assert!(reparsed.diagnostics.is_empty(), "{applied:?}");
    }

    #[rstest]
    fn should_open_the_block_form_on_a_new_line_when_the_flow_value_follows_a_key(
        #[values("\r\n", "\r")] line_break: &str,
    ) {
        let broken = "outer:\n  inner: {a: 1, b: 2}\n".replace('\n', line_break);

        let actions = actions_of(&broken, from_line(1), true);

        assert_eq!(edit_of(&actions[0]).new_text, "\n    a: 1\n    b: 2");
    }

    #[rstest]
    #[case::cjk_key("日本語: [a, b]\n", 0, FLOW_SEQ)]
    #[case::accented_key("é: {a: 1}\n", 0, FLOW_MAP)]
    #[case::emoji_key("😀: [a]\n", 0, FLOW_SEQ)]
    #[case::on_a_later_line("x: 1\n日本語: {a: 1}\n", 1, FLOW_MAP)]
    fn should_convert_a_flow_collection_after_multibyte_text(
        #[case] template: &str,
        #[case] line: u32,
        #[case] title: &str,
        #[values("\n", "\r")] line_break: &str,
    ) {
        let applied = assert_parity(template, line_break, from_line(line), true, &[title], title);

        let reparsed = parse_yaml(&applied);
        assert!(reparsed.diagnostics.is_empty(), "{applied:?}");
    }

    fn kinds(only: &[&str]) -> Vec<CodeActionKind> {
        only.iter()
            .map(|kind| CodeActionKind::from((*kind).to_string()))
            .collect()
    }

    #[rstest]
    #[case::the_same_kind(&["quickfix"], "quickfix")]
    #[case::a_kind_one_level_above(&["refactor"], "refactor.rewrite")]
    #[case::a_kind_two_levels_above(&["refactor"], "refactor.rewrite.x")]
    #[case::the_empty_kind(&[""], "quickfix")]
    #[case::the_empty_kind_for_a_nested_kind(&[""], "refactor.rewrite")]
    #[case::a_matching_kind_after_another(&["source", "quickfix"], "quickfix")]
    #[case::a_matching_kind_before_another(&["quickfix", "source"], "quickfix")]
    #[case::the_same_kind_twice(&["quickfix", "quickfix"], "quickfix")]
    #[case::a_kind_above_beyond_ascii(&["é"], "é.x")]
    fn a_requested_kind_selects_its_own_kind_and_the_kinds_below(
        #[case] only: &[&str],
        #[case] kind: &str,
    ) {
        let kind = CodeActionKind::from(kind.to_string());

        assert!(kind_requested(Some(&kinds(only)), Some(&kind)));
    }

    #[rstest]
    #[case::another_kind(&["quickfix"], "refactor.rewrite")]
    #[case::a_text_prefix_of_the_kind(&["quick"], "quickfix")]
    #[case::a_kind_below(&["refactor.rewrite.x"], "refactor.rewrite")]
    #[case::a_kind_below_the_top_level(&["refactor.rewrite"], "refactor")]
    #[case::a_lone_separator(&["."], "quickfix")]
    #[case::a_trailing_separator(&["quickfix."], "quickfix")]
    #[case::two_trailing_separators(&["quickfix.."], "quickfix")]
    #[case::a_trailing_separator_above(&["refactor."], "refactor.rewrite")]
    #[case::a_prefix_ending_in_a_multibyte_character(&["quickfi\u{e4}"], "quickfix")]
    #[case::a_multibyte_character_after_the_prefix(&["quickfix"], "quickfix\u{e9}")]
    #[case::no_matching_kind_among_several(&["source", "refactor.extract"], "quickfix")]
    fn a_requested_kind_does_not_select_any_other_kind(#[case] only: &[&str], #[case] kind: &str) {
        let kind = CodeActionKind::from(kind.to_string());

        assert!(!kind_requested(Some(&kinds(only)), Some(&kind)));
    }

    #[rstest]
    #[case::without_only(None)]
    #[case::with_an_empty_only(Some(vec![]))]
    fn a_request_that_names_no_kinds_selects_every_action(
        #[case] only: Option<Vec<CodeActionKind>>,
        #[values(Some("quickfix"), Some("refactor.rewrite"), Some(""), None)] kind: Option<&str>,
    ) {
        let kind = kind.map(|kind| CodeActionKind::from(kind.to_string()));

        assert!(kind_requested(only.as_deref(), kind.as_ref()));
    }

    #[rstest]
    #[case::a_kind(&["quickfix"])]
    #[case::the_empty_kind(&[""])]
    fn a_request_that_names_kinds_selects_no_action_without_a_kind(#[case] only: &[&str]) {
        assert!(!kind_requested(Some(&kinds(only)), None));
    }

    type Docs = [Document<Span>];

    fn no_diagnostics(_: &Docs) -> Vec<Diagnostic> {
        vec![]
    }

    fn flow_style(docs: &Docs) -> Vec<Diagnostic> {
        validate_flow_style(docs, &ValidationSettings::default())
    }

    fn yaml11_boolean(_: &Docs) -> Vec<Diagnostic> {
        vec![make_diagnostic(0, 9, 12, "yaml11Boolean")]
    }

    fn schema_yaml11_boolean(_: &Docs) -> Vec<Diagnostic> {
        vec![make_diagnostic(0, 9, 12, "schemaYaml11Boolean")]
    }

    fn schema_yaml11_boolean_type(_: &Docs) -> Vec<Diagnostic> {
        vec![make_diagnostic(0, 9, 12, "schemaYaml11BooleanType")]
    }

    fn yaml11_octal(_: &Docs) -> Vec<Diagnostic> {
        vec![make_diagnostic(0, 6, 10, "yaml11Octal")]
    }

    fn schema_unquoted_string(_: &Docs) -> Vec<Diagnostic> {
        vec![make_diagnostic(0, 6, 10, "schemaUnquotedString")]
    }

    // One case per producer in `code_actions/` and per branch that builds an
    // action; `titles` are the actions the case must reach, with `true` for a
    // disabled one.
    #[rstest]
    #[case::flow_mapping_to_block("a: {b: 1}\n", 0, flow_style, &[(FLOW_MAP, false)])]
    #[case::flow_sequence_to_block("a: [1, 2]\n", 0, flow_style, &[(FLOW_SEQ, false)])]
    #[case::block_to_flow("a:\n  b: 1\n", 0, no_diagnostics, &[(BLOCK_TO_FLOW, false)])]
    #[case::block_to_flow_disabled(
        "a: # note\n  b: 1\n",
        0,
        no_diagnostics,
        &[(BLOCK_TO_FLOW, true)]
    )]
    #[case::delete_unused_anchor(
        "a: &x 1\n",
        0,
        validate_unused_anchors,
        &[("Delete unused anchor", false)]
    )]
    #[case::tab_to_spaces("\ta: 1\n", 0, no_diagnostics, &[("Convert tabs to spaces", false)])]
    #[case::quoted_bool(
        "enabled: \"true\"\n",
        9,
        no_diagnostics,
        &[("Convert quoted string to true", false)]
    )]
    #[case::block_scalar(
        "key: \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\n",
        0,
        no_diagnostics,
        &[
            ("Convert to block scalar (literal)", false),
            ("Convert to block scalar (folded)", false),
        ]
    )]
    #[case::yaml11_boolean(
        "enabled: yes\n",
        0,
        yaml11_boolean,
        &[("Quote value", false), ("Convert to boolean", false)]
    )]
    #[case::schema_yaml11_boolean(
        "enabled: yes\n",
        0,
        schema_yaml11_boolean,
        &[("Quote value", false), ("Convert to boolean", false)]
    )]
    #[case::schema_yaml11_boolean_type(
        "enabled: yes\n",
        0,
        schema_yaml11_boolean_type,
        &[("Convert to boolean", false)]
    )]
    #[case::yaml11_octal(
        "mode: 0755\n",
        0,
        yaml11_octal,
        &[
            ("Octal number for YAML 1.2: 0o755", false),
            ("Decimal number: 755", false),
            ("Text: \"0755\"", false)
        ]
    )]
    #[case::schema_unquoted_string(
        "mode: 0755\n",
        0,
        schema_unquoted_string,
        &[("Quote as string", false)]
    )]
    fn every_producer_answers_actions_of_a_provided_kind(
        #[case] text: &str,
        #[case] column: u32,
        #[case] diagnostics: fn(&Docs) -> Vec<Diagnostic>,
        #[case] titles: &[(&str, bool)],
    ) {
        let docs = docs_for(text);
        let actions = code_actions(
            &docs,
            text,
            cursor_range(0, column),
            &diagnostics(&docs),
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        for (title, disabled) in titles {
            assert!(
                actions
                    .iter()
                    .any(|a| a.title == *title && a.disabled.is_some() == *disabled),
                "{title:?} (disabled: {disabled}) expected; got: {actions:?}"
            );
        }
        for action in &actions {
            assert!(
                action
                    .kind
                    .as_ref()
                    .is_some_and(|kind| PROVIDED_KINDS.contains(kind)),
                "{:?} has the kind {:?}, which the server does not provide",
                action.title,
                action.kind
            );
        }
    }
}
