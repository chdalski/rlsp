// SPDX-License-Identifier: MIT
//
// A code action keeps the comments of the text it changes, each at the node it
// was written on, and the edited text loads to the same data.

#![expect(missing_docs, reason = "test code")]

mod common;
mod loaded_data;

use common::*;
use loaded_data::data_signature;
use rlsp_yaml::editing::code_actions::code_actions;
use rlsp_yaml::editing::formatter::YamlFormatOptions;
use rlsp_yaml::validation::ValidationSettings;
use rlsp_yaml::validation::validators::validate_flow_style;
use rlsp_yaml_parser::CollectionStyle;
use rlsp_yaml_parser::node::Node;

/// The text after the "to block style" fix for the flow collection that starts
/// at `column` of the first line of `input`.  `None` when no warning starts
/// there or the fix is not offered with an edit.
fn to_block_style_at(input: &str, column: u32) -> Option<String> {
    let uri = test_uri();
    let docs = docs_for(input);
    let diagnostics = validate_flow_style(&docs, &ValidationSettings::default());
    let diagnostic = diagnostics
        .iter()
        .find(|d| d.range.start.line == 0 && d.range.start.character == column)?;
    let actions = code_actions(
        &docs,
        input,
        cursor_range(0, column),
        std::slice::from_ref(diagnostic),
        &uri,
        &YamlFormatOptions::default(),
    );
    let edit = actions
        .iter()
        .find(|a| a.title.contains("to block style"))
        .and_then(|a| a.edit.as_ref())
        .and_then(|e| e.changes.as_ref())
        .and_then(|c| c.get(&uri))
        .and_then(|edits| edits.first())?;
    Some(apply_text_edit(input, edit))
}

// Only the outer sequence changes style.  The inner sequences stay in flow
// style, and the comment stays at the item it was written on.
#[test]
fn to_block_style_on_the_outer_sequence_keeps_the_comment_inside_an_inner_sequence() {
    let input = "k: [[a, # c\n  b], [x, y]]\n";

    let output = to_block_style_at(input, 3).expect("the fix is offered with an edit");

    assert_eq!(
        output,
        "k: \n  - [\n    a,  # c\n    b\n    ]\n  - [x, y]\n"
    );
    assert_eq!(data_signature(&output), data_signature(input));
    let docs = docs_for(&output);
    let [doc] = docs.as_slice() else {
        panic!("one document");
    };
    let Node::Mapping { entries, .. } = &doc.root else {
        panic!("the root is a mapping");
    };
    let [(_, Node::Sequence { items, style, .. })] = entries.as_slice() else {
        panic!("the value of the key is a sequence");
    };
    assert_eq!(*style, CollectionStyle::Block);
    let [
        Node::Sequence {
            items: first,
            style: first_style,
            ..
        },
        Node::Sequence {
            style: second_style,
            ..
        },
    ] = items.as_slice()
    else {
        panic!("two inner sequences");
    };
    assert_eq!(*first_style, CollectionStyle::Flow);
    assert_eq!(*second_style, CollectionStyle::Flow);
    let [a, b] = first.as_slice() else {
        panic!("two items");
    };
    assert_eq!(a.trailing_comment(), Some("# c"));
    assert!(a.leading_comments().is_empty() && b.leading_comments().is_empty());
    assert_eq!(b.trailing_comment(), None);
}
