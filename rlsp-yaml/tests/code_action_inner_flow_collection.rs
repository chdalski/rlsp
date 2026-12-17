// SPDX-License-Identifier: MIT
//
// "Convert flow mapping/sequence to block style" on a flow collection inside
// another flow collection.  A flow collection cannot hold a block collection
// (YAML 1.2.2, "Flow Collection Styles"), so the fix is offered disabled there,
// and it stays enabled on the outermost flow collection.

#![expect(missing_docs, reason = "test code")]

mod common;
mod loaded_data;

use common::*;
use loaded_data::data_signature;
use rlsp_yaml::editing::code_actions::code_actions;
use rlsp_yaml::editing::formatter::YamlFormatOptions;
use rlsp_yaml::validation::ValidationSettings;
use rlsp_yaml::validation::validators::validate_flow_style;
use rstest::rstest;
use tower_lsp::lsp_types::{CodeAction, CodeActionKind, Diagnostic, Position, Range};

const REASON: &str = "Convert the surrounding flow collection to block style first: a flow collection cannot hold block style";

/// The "to block style" fix for each flow-style warning of `input`, in the order
/// of the warnings: the warning and the one action offered for it.
fn to_block_style_actions(input: &str) -> Vec<(Diagnostic, CodeAction)> {
    let docs = docs_for(input);
    validate_flow_style(&docs, &ValidationSettings::default())
        .into_iter()
        .map(|diagnostic| {
            let mut actions = code_actions(
                &docs,
                input,
                cursor_range(
                    diagnostic.range.start.line,
                    diagnostic.range.start.character,
                ),
                std::slice::from_ref(&diagnostic),
                &test_uri(),
                &YamlFormatOptions::default(),
            );
            actions.retain(|a| a.title.ends_with("to block style"));
            assert_eq!(actions.len(), 1, "{input:?}: {actions:?}");
            (diagnostic, actions.remove(0))
        })
        .collect()
}

fn column_range(start: u32, end: u32) -> Range {
    Range::new(Position::new(0, start), Position::new(0, end))
}

// Each case lists the warnings of the input: the range of the collection on
// line 0 and the title of its fix.  The first is the outermost collection.
#[rstest]
#[case::sequence_in_a_sequence(
    "k: [[a, b], d]\n",
    &[(3, 14, "Convert flow sequence to block style"), (4, 10, "Convert flow sequence to block style")]
)]
#[case::mapping_in_a_sequence(
    "[{a: 1, b: 2}]\n",
    &[(0, 14, "Convert flow sequence to block style"), (1, 13, "Convert flow mapping to block style")]
)]
#[case::sequence_as_a_value_in_a_mapping(
    "{k: [x]}\n",
    &[(0, 8, "Convert flow mapping to block style"), (4, 7, "Convert flow sequence to block style")]
)]
#[case::three_levels(
    "[[[a]]]\n",
    &[
        (0, 7, "Convert flow sequence to block style"),
        (1, 6, "Convert flow sequence to block style"),
        (2, 5, "Convert flow sequence to block style"),
    ]
)]
#[case::mapping_as_a_key_in_a_mapping(
    "{{a: 1}: v}\n",
    &[(0, 11, "Convert flow mapping to block style"), (1, 7, "Convert flow mapping to block style")]
)]
fn to_block_style_is_disabled_for_every_flow_collection_inside_another(
    #[case] input: &str,
    #[case] warnings: &[(u32, u32, &str)],
) {
    let actions = to_block_style_actions(input);

    let found: Vec<(u32, u32, &str)> = actions
        .iter()
        .map(|(d, a)| {
            (
                d.range.start.character,
                d.range.end.character,
                a.title.as_str(),
            )
        })
        .collect();
    assert_eq!(found, warnings, "{input:?}");

    let (outer, inner) = actions.split_first().expect("at least one warning");
    let output = converted(input, &outer.1).expect("the outermost collection converts");
    let before = data_signature(input);
    assert!(before.is_some(), "{input:?} loads");
    assert_eq!(
        data_signature(&output),
        before,
        "{input:?} became {output:?}"
    );
    for (diagnostic, action) in inner {
        assert_disabled_without_an_edit(action, diagnostic);
    }
}

// A single pair in a flow sequence is a flow mapping inside that sequence.
// The warnings come from the validator, so the test does not fix their ranges.
#[test]
fn to_block_style_is_disabled_for_a_single_pair_in_a_flow_sequence() {
    let input = "[a: 1, b: 2]\n";

    let actions = to_block_style_actions(input);

    let titles: Vec<&str> = actions.iter().map(|(_, a)| a.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Convert flow sequence to block style",
            "Convert flow mapping to block style",
            "Convert flow mapping to block style",
        ]
    );
    let (outer, pairs) = actions.split_first().expect("three warnings");
    assert_eq!(outer.0.range, column_range(0, 12));
    let output = converted(input, &outer.1).expect("the outermost collection converts");
    let before = data_signature(input);
    assert!(before.is_some(), "{input:?} loads");
    assert_eq!(
        data_signature(&output),
        before,
        "{input:?} became {output:?}"
    );
    for (diagnostic, action) in pairs {
        assert_disabled_without_an_edit(action, diagnostic);
    }
}

/// The text after the enabled action's edit.  `None` when the action is
/// disabled or has no edit.
fn converted(input: &str, action: &CodeAction) -> Option<String> {
    if action.disabled.is_some() {
        return None;
    }
    let edit = action
        .edit
        .as_ref()
        .and_then(|e| e.changes.as_ref())
        .and_then(|c| c.get(&test_uri()))
        .and_then(|edits| edits.first())?;
    Some(apply_text_edit(input, edit))
}

/// The disabled action carries the reason, the kind and the warning, and
/// nothing a client could apply.
fn assert_disabled_without_an_edit(action: &CodeAction, diagnostic: &Diagnostic) {
    assert_eq!(
        action.disabled.as_ref().map(|d| d.reason.as_str()),
        Some(REASON),
        "{action:?}"
    );
    assert_eq!(action.kind, Some(CodeActionKind::REFACTOR_REWRITE));
    assert_eq!(
        action.diagnostics.as_deref(),
        Some(std::slice::from_ref(diagnostic))
    );
    assert!(action.edit.is_none(), "{action:?}");
    assert!(action.command.is_none(), "{action:?}");
    assert!(action.data.is_none(), "{action:?}");
    assert!(action.is_preferred.is_none(), "{action:?}");
}

// A flow mapping with properties whose first key is a flow collection: as
// block style the properties stand on the line above the mapping, where
// without `?` they would be read as the key's.  The key keeps `?`.
#[rstest]
#[case::tag("k: !t {[a]: v}\n", "k: !t")]
#[case::anchor("k: &m {[a]: v}\n", "k: &m")]
fn to_block_style_keeps_the_question_mark_of_a_flow_key_below_the_properties(
    #[case] input: &str,
    #[case] properties_line: &str,
) {
    let actions = to_block_style_actions(input);
    let (_, outer) = actions.first().expect("a warning for the flow mapping");
    assert_eq!(outer.title, "Convert flow mapping to block style");
    let output = converted(input, outer).expect("the outermost collection converts");
    let lines: Vec<&str> = output.lines().map(str::trim_end).collect();
    assert_eq!(lines, [properties_line, "  ? [a]", "  : v"], "{output:?}");
    let before = data_signature(input);
    assert!(before.is_some(), "{input:?} loads");
    assert_eq!(
        data_signature(&output),
        before,
        "{input:?} became {output:?}"
    );
}
