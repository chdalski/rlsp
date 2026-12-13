// SPDX-License-Identifier: MIT
//
// "Convert flow mapping/sequence to block style" takes the place of the
// collection from the AST: value of a key, sequence item, key or root.  A block
// collection cannot follow a key or a node property on their line (YAML 1.2.2,
// "Block Collection Styles" and "Node Properties"), so the block form starts on
// a new line there, and the property stays on the collection.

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
use tower_lsp::lsp_types::CodeAction;

/// The "to block style" fix for each flow-style warning of `input`, in the order
/// of the warnings.
fn to_block_style_actions(input: &str) -> Vec<CodeAction> {
    let docs = docs_for(input);
    validate_flow_style(&docs, &ValidationSettings::default())
        .into_iter()
        .filter_map(|diagnostic| {
            code_actions(
                &docs,
                input,
                cursor_range(
                    diagnostic.range.start.line,
                    diagnostic.range.start.character,
                ),
                std::slice::from_ref(&diagnostic),
                &test_uri(),
                &YamlFormatOptions::default(),
            )
            .into_iter()
            .find(|a| a.title.ends_with("to block style"))
        })
        .collect()
}

/// The text after the action's edit.  `None` when the action has no edit.
fn converted(input: &str, action: &CodeAction) -> Option<String> {
    let edit = action
        .edit
        .as_ref()
        .and_then(|e| e.changes.as_ref())
        .and_then(|c| c.get(&test_uri()))
        .and_then(|edits| edits.first())?;
    Some(apply_text_edit(input, edit))
}

// The data signature holds the tag and the anchor of every node, so equal
// signatures show that the property is still on the collection.
#[rstest]
// A property before the collection: the block form starts below it.
#[case::tag_on_a_value("items: !mytag [a, b, c]\n", "items: !mytag \n  - a\n  - b\n  - c\n")]
#[case::anchor_on_a_value(
    "config: &myanchor {a: 1, b: 2}\n",
    "config: &myanchor \n  a: 1\n  b: 2\n"
)]
#[case::tag_on_an_item("- !t [a, b]\n", "- !t \n  - a\n  - b\n")]
#[case::anchor_on_an_item("- &x {a: 1, b: 2}\n", "- &x \n  a: 1\n  b: 2\n")]
#[case::tag_on_an_item_of_an_indentless_sequence("k:\n- !t [a, b]\n", "k:\n- !t \n  - a\n  - b\n")]
#[case::tag_on_the_root("!t [a, b]\n", "!t \n- a\n- b\n")]
#[case::anchor_and_tag_on_a_value("k: &a !t [a, b]\n", "k: &a !t \n  - a\n  - b\n")]
#[case::anchor_on_the_key_line_and_tag_on_the_next(
    "k: &a\n  !t [a, b]\n",
    "k: &a\n  !t \n  - a\n  - b\n"
)]
#[case::tag_on_the_line_below_the_key("k:\n  !t [a, b]\n", "k:\n  !t \n  - a\n  - b\n")]
#[case::tag_on_the_value_of_an_explicit_key("? k\n: !t [a, b]\n", "? k\n: !t \n  - a\n  - b\n")]
#[case::tab_after_the_tag("- !t\t[a, b]\n", "- !t\t\n  - a\n  - b\n")]
// A mapping value inside a sequence item: the indent counts from the key.
#[case::value_in_a_sequence_item("- k: {a: 1, b: 2}\n", "- k: \n    a: 1\n    b: 2\n")]
#[case::value_in_a_nested_sequence_item(
    "outer:\n  - k: {a: 1}\n    m: 2\n",
    "outer:\n  - k: \n      a: 1\n    m: 2\n"
)]
#[case::value_in_an_item_of_an_item("- - k: [a, b]\n", "- - k: \n      - a\n      - b\n")]
#[case::value_of_a_key_with_an_anchor("&a k: [a, b]\n", "&a k: \n  - a\n  - b\n")]
// The root on the line of the document marker.
#[case::root_after_the_marker("--- [a, b]\n", "--- \n- a\n- b\n")]
#[case::root_with_a_tag_after_the_marker("--- !t [a, b]\n", "--- !t \n    - a\n    - b\n")]
// Unchanged: the key or nothing is before the collection.
#[case::value("k: [a, b]\n", "k: \n  - a\n  - b\n")]
#[case::value_after_a_tab("k:\t[a, b]\n", "k:\t\n  - a\n  - b\n")]
#[case::item("- [a, b]\n", "- - a\n  - b\n")]
#[case::root("[a, b]\n", "- a\n- b\n")]
#[case::value_on_its_own_line("k:\n  [a, b]\n", "k:\n  - a\n  - b\n")]
#[case::value_on_its_own_line_with_the_tag_above("k: !t\n  [a, b]\n", "k: !t\n  - a\n  - b\n")]
#[case::value_of_an_explicit_key("? k\n: [a, b]\n", "? k\n: - a\n  - b\n")]
fn to_block_style_starts_the_block_form_where_it_loads_to_the_same_data(
    #[case] input: &str,
    #[case] expected: &str,
) {
    let actions = to_block_style_actions(input);
    let [action] = actions.as_slice() else {
        panic!("{input:?}: one action expected; got {actions:?}");
    };

    let output = converted(input, action).expect("the action has an edit");

    assert_eq!(output, expected, "{input:?}");
    let before = data_signature(input);
    assert!(before.is_some(), "{input:?} loads");
    assert_eq!(
        data_signature(&output),
        before,
        "{input:?} became {output:?}"
    );
}

// Each document of a stream is converted by the rule for its own marker.
#[rstest]
#[case::two_documents_with_markers(
    "--- [a]\n--- [b, c]\n",
    &["--- \n- a\n--- [b, c]\n", "--- [a]\n--- \n- b\n- c\n"]
)]
#[case::second_document_with_a_marker_and_a_tag(
    "[a]\n--- !t [b, c]\n",
    &["- a\n--- !t [b, c]\n", "[a]\n--- !t \n    - b\n    - c\n"]
)]
fn to_block_style_converts_the_root_of_each_document(
    #[case] input: &str,
    #[case] expected: &[&str],
) {
    let actions = to_block_style_actions(input);

    let outputs: Vec<Option<String>> = actions.iter().map(|a| converted(input, a)).collect();

    let expected: Vec<Option<String>> = expected.iter().map(|e| Some((*e).to_string())).collect();
    assert_eq!(outputs, expected, "{input:?}");
    let before = data_signature(input);
    assert!(before.is_some(), "{input:?} loads");
    for output in outputs.iter().flatten() {
        assert_eq!(
            data_signature(output),
            before,
            "{input:?} became {output:?}"
        );
    }
}

// The block form of a key needs the `? ` indicator, and the AST does not say
// whether the key is written with it, so the action is disabled for every key.
#[rstest]
#[case::sequence_as_an_implicit_key("[a, b]: 1\n")]
#[case::mapping_as_an_implicit_key("{a: 1}: v\n")]
#[case::sequence_as_an_explicit_key("? [a, b]\n: 1\n")]
fn to_block_style_is_disabled_for_a_flow_collection_used_as_a_key(#[case] input: &str) {
    let actions = to_block_style_actions(input);
    let [action] = actions.as_slice() else {
        panic!("{input:?}: one action expected; got {actions:?}");
    };

    assert_eq!(
        action.disabled.as_ref().map(|d| d.reason.as_str()),
        Some("A flow collection used as a mapping key cannot be converted to block style")
    );
    assert!(action.edit.is_none(), "{action:?}");
    assert!(action.command.is_none(), "{action:?}");
    assert!(action.data.is_none(), "{action:?}");
}

/// A value whose key stands `column` columns into a sequence item, with `items`
/// items: every line of the block form is indented beyond `column`.
fn value_far_to_the_right(column: usize, items: usize) -> String {
    format!(
        "-{}k: [{}]\n",
        " ".repeat(column),
        vec!["a"; items].join(", ")
    )
}

// The replacement text grows with the column times the number of items.  Below
// the size limit the action converts; above it, it is disabled and builds no
// text.
#[test]
fn to_block_style_converts_a_collection_whose_block_form_is_below_the_size_limit() {
    let input = value_far_to_the_right(100_000, 5);

    let actions = to_block_style_actions(&input);
    let [action] = actions.as_slice() else {
        panic!("one action expected; got {} actions", actions.len());
    };
    let output = converted(&input, action).expect("the action has an edit");

    let before = data_signature(&input);
    assert!(before.is_some(), "the input loads");
    assert_eq!(data_signature(&output), before);
}

#[test]
fn to_block_style_is_disabled_for_a_collection_whose_block_form_exceeds_the_size_limit() {
    let input = value_far_to_the_right(100_000, 20);

    let actions = to_block_style_actions(&input);
    let [action] = actions.as_slice() else {
        panic!("one action expected; got {} actions", actions.len());
    };

    assert_eq!(
        action.disabled.as_ref().map(|d| d.reason.as_str()),
        Some("The block form of this collection is too large for one edit")
    );
    assert!(action.edit.is_none(), "an edit is not expected");
}
