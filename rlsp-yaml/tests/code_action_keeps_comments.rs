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
use rstest::rstest;
use tower_lsp::lsp_types::{CodeAction, Position, Range, TextEdit};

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
        "k: \n  - [\n      a, # c\n      b,\n    ]\n  - [x, y]\n"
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

/// The "to block style" action for the flow collection that starts at `column`
/// of line `line` of `input`.
fn to_block_style_action(input: &str, line: u32, column: u32) -> Option<CodeAction> {
    let docs = docs_for(input);
    let diagnostics = validate_flow_style(&docs, &ValidationSettings::default());
    let diagnostic = diagnostics
        .iter()
        .find(|d| d.range.start.line == line && d.range.start.character == column)?;
    code_actions(
        &docs,
        input,
        cursor_range(line, column),
        std::slice::from_ref(diagnostic),
        &test_uri(),
        &YamlFormatOptions::default(),
    )
    .into_iter()
    .find(|a| a.title.ends_with("to block style"))
}

/// The edits of an enabled action.  Empty for a disabled one.
fn edits_of(action: &CodeAction) -> Vec<TextEdit> {
    action
        .edit
        .as_ref()
        .and_then(|e| e.changes.as_ref())
        .and_then(|c| c.get(&test_uri()))
        .cloned()
        .unwrap_or_default()
}

/// `input` after every edit, the last one in the text first, so that no edit
/// moves the range of another.
fn apply_all(input: &str, edits: &[TextEdit]) -> String {
    let mut edits: Vec<&TextEdit> = edits.iter().collect();
    edits.sort_by_key(|e| std::cmp::Reverse((e.range.start.line, e.range.start.character)));
    edits
        .iter()
        .fold(input.to_string(), |text, edit| apply_text_edit(&text, edit))
}

/// The text of every comment of `yaml`, sorted.  `None` when `yaml` does not load.
fn comments_of(yaml: &str) -> Option<Vec<String>> {
    let docs = rlsp_yaml_parser::load(yaml).ok()?;
    let mut comments: Vec<String> = docs
        .iter()
        .flat_map(rlsp_yaml_parser::Document::comment_spans)
        .filter_map(|span| yaml.get(span.start as usize..span.end as usize))
        .map(str::to_string)
        .collect();
    comments.sort();
    Some(comments)
}

// Block style has no place after a collection, so the comment after the closing
// bracket goes to the line of the key, or to a line of its own above the
// collection's line for a sequence item.  Every other comment stays at its
// entry.  The output loads to the same data and holds the same comments.
#[rstest]
#[case::value("k: [a, b] # c\n", 0, 3, "k: # c\n  - a\n  - b\n")]
#[case::value_before_another_entry("k: [a, b] # c\nn: 1\n", 0, 3, "k: # c\n  - a\n  - b\nn: 1\n")]
#[case::value_before_an_own_line_comment(
    "k: [a, b] # c\n# own\nz: 1\n",
    0,
    3,
    "k: # c\n  - a\n  - b\n# own\nz: 1\n"
)]
#[case::value_with_a_tag("k: !t [a, b] # c\n", 0, 6, "k: !t # c\n  - a\n  - b\n")]
#[case::value_with_an_anchor("k: &x [a, b] # c\n", 0, 6, "k: &x # c\n  - a\n  - b\n")]
#[case::comment_with_blanks_around_it("k: [a, b]   # c   \n", 0, 3, "k: # c   \n  - a\n  - b\n")]
#[case::several_blanks_before_the_collection("k:   [a, b] # c\n", 0, 5, "k: # c\n  - a\n  - b\n")]
#[case::tab_before_the_collection("k:\t[a, b] # c\n", 0, 3, "k: # c\n  - a\n  - b\n")]
#[case::item("- [a, b] # c\n", 0, 2, "# c\n- - a\n  - b\n")]
#[case::item_with_a_tag("- !t [a, b] # c\n", 0, 5, "# c\n- !t \n  - a\n  - b\n")]
#[case::later_item_of_an_indented_sequence(
    "x:\n  - 1\n  - [a] # c\n",
    2,
    4,
    "x:\n  - 1\n  # c\n  - - a\n"
)]
// The AST has no span for the dash, so the comment goes above the collection's
// line also when the dash is not alone on it or stands on the line before.
#[case::item_below_its_dash("-\n  [a, b] # c\n", 1, 2, "-\n# c\n  - a\n  - b\n")]
#[case::item_of_an_item("- - [a, b] # c\n", 0, 4, "  # c\n- - - a\n    - b\n")]
#[case::item_in_an_explicit_key("? - [a, b] # c\n", 0, 4, "  # c\n? - - a\n    - b\n")]
// Comments between the brackets stay at their entries, apart from the one after
// the closing bracket.
#[case::comment_inside_and_after("k: [ x #c\n  ] #d\n", 0, 3, "k: #d\n  - x #c\n")]
#[case::mapping_with_a_comment_inside_and_after(
    "k: {a: 1, # c\n  b: 2} # d\n",
    0,
    3,
    "k: # d\n  a: 1 # c\n  b: 2\n"
)]
#[case::comment_above_the_first_item_and_after(
    "k: [ # c\n  a] # d\n",
    0,
    3,
    "k: # d\n  # c\n  - a\n"
)]
#[case::comment_after_an_inner_collection_and_after(
    "k: [a, {b: 1} # i\n  ] # c\n",
    0,
    3,
    "k: # c\n  - a\n  - { b: 1 } # i\n"
)]
#[case::comment_after_a_key_without_a_value("k: {a: # c\n  }\n", 0, 3, "k: \n  a: # c\n")]
#[case::comment_after_a_key_without_a_value_before_another_entry(
    "k: {a: # c\n  , b: 1}\n",
    0,
    3,
    "k: \n  a: # c\n  b: 1\n"
)]
#[case::comment_inside_only("k: [a, # c\n  b]\n", 0, 3, "k: \n  - a # c\n  - b\n")]
// An entry without a value whose key is a collection prints as `? key` alone.
#[case::collection_key_without_a_value("k: {[a]: , b: 1}\n", 0, 3, "k: \n  ? [a]\n  b: 1\n")]
#[case::collection_key_without_a_value_with_a_comment(
    "k: {[a]: # c\n  , b: 1}\n",
    0,
    3,
    "k: \n  ? [a] # c\n  b: 1\n"
)]
// A `?` in flow style does not stand at the start of its line, so the key
// prints with a colon in block style.
#[case::scalar_key_after_a_question_mark_with_a_comment(
    "k: {? a # c\n  , b: 1}\n",
    0,
    3,
    "k: \n  a: # c\n  b: 1\n"
)]
fn to_block_style_keeps_every_comment(
    #[case] input: &str,
    #[case] line: u32,
    #[case] column: u32,
    #[case] expected: &str,
) {
    let action = to_block_style_action(input, line, column).expect("the action is offered");
    assert!(action.disabled.is_none(), "{input:?}: {action:?}");

    let output = apply_all(input, &edits_of(&action));

    assert_eq!(output, expected, "{input:?}");
    let before = data_signature(input);
    assert!(before.is_some(), "{input:?} loads");
    assert_eq!(
        data_signature(&output),
        before,
        "{input:?} became {output:?}"
    );
    assert_eq!(
        comments_of(&output),
        comments_of(input),
        "{input:?} became {output:?}"
    );
}

// The comment for the line above the item is an edit of its own, before the
// edit of the collection, and the two do not overlap.
#[test]
fn to_block_style_inserts_the_comment_of_an_item_before_its_line() {
    let action = to_block_style_action("- [a, b] # c\n", 0, 2).expect("the action is offered");

    assert_eq!(
        edits_of(&action),
        [
            TextEdit {
                range: Range::new(Position::new(0, 0), Position::new(0, 0)),
                new_text: "# c\n".to_string(),
            },
            TextEdit {
                range: Range::new(Position::new(0, 2), Position::new(0, 12)),
                new_text: "- a\n  - b".to_string(),
            },
        ]
    );
}

// The comment ends before the line break, whatever the line break is.
#[test]
fn to_block_style_leaves_the_line_break_after_the_comment() {
    let action =
        to_block_style_action("k: [a, b] # c\r\nz: 1\r\n", 0, 3).expect("the action is offered");

    assert_eq!(
        edits_of(&action),
        [TextEdit {
            range: Range::new(Position::new(0, 2), Position::new(0, 13)),
            new_text: " # c\n  - a\n  - b".to_string(),
        }]
    );
}

// The block form prints the comments the entries carry.  A comment between the
// brackets that no entry carries would be lost, and a comment before the
// opening bracket that an entry carries would be printed twice.
#[rstest]
#[case::own_line_before_the_closing_bracket("k: [a,\n  # own\n  ]\n", 0, 3)]
#[case::inside_an_empty_inner_collection("k: [a, [ # e\n  ]]\n", 0, 3)]
#[case::own_line_between_a_key_and_its_colon("k: {a\n  # c\n  : 1}\n", 0, 3)]
#[case::own_line_between_a_colon_and_its_value("k: {a:\n  # c\n  1}\n", 0, 3)]
// Block style prints the comment after a key behind the key's value, where it
// loads as the value's comment.
#[case::after_a_key_with_a_value_on_a_later_line("k: {a: # c\n  1}\n", 0, 3)]
#[case::after_a_key_of_a_sequence_item("- {a: # c\n    1}\n", 0, 2)]
#[case::after_a_key_with_a_collection_as_value("k: {a: # c\n  [x, y]}\n", 0, 3)]
#[case::after_a_key_before_its_colon("k: {a # c\n  : 1}\n", 0, 3)]
#[case::after_a_key_with_an_anchor_as_value("k: {a: # c\n  &x }\n", 0, 3)]
#[case::before_the_opening_bracket("k:\n  # lead\n  [a, b]\n", 2, 2)]
#[case::before_the_opening_and_before_the_closing_bracket(
    "k:\n  # lead\n  [a,\n  # own\n  ]\n",
    2,
    2
)]
fn to_block_style_is_disabled_when_the_entries_do_not_carry_the_comments_between_the_brackets(
    #[case] input: &str,
    #[case] line: u32,
    #[case] column: u32,
) {
    let action = to_block_style_action(input, line, column).expect("the action is offered");

    assert_eq!(
        action.disabled.as_ref().map(|d| d.reason.as_str()),
        Some("Block style would lose or move a comment of this collection"),
        "{input:?}"
    );
    assert!(action.edit.is_none(), "{input:?}: {action:?}");
}

// Only the line of an implicit key and the line above a sequence item can take
// the comment after the closing bracket.
#[rstest]
#[case::key_line_holds_a_comment("k: # a\n  [x, y] # c\n", 1, 2)]
#[case::value_below_its_key("k:\n  [a, b] # c\n", 1, 2)]
#[case::anchor_on_the_line_below_the_key("k:\n  &x [a, b] # c\n", 1, 5)]
#[case::tag_on_the_line_below_the_key("k:\n  !t [a, b] # c\n", 1, 5)]
#[case::anchor_below_a_key_line_that_holds_a_comment("k: # a\n  &x [x, y] # c\n", 1, 5)]
#[case::anchored_value_of_an_explicit_key("? k\n: &x [a, b] # c\n", 1, 5)]
#[case::below_the_anchor_on_the_key_line("k: &x\n  [a, b] # c\n", 1, 2)]
#[case::root("[a, b] # c\n", 0, 0)]
#[case::value_of_an_explicit_key("? k\n: [a, b] # c\n", 1, 2)]
fn to_block_style_is_disabled_when_the_comment_after_the_bracket_has_no_line_to_go_to(
    #[case] input: &str,
    #[case] line: u32,
    #[case] column: u32,
) {
    let action = to_block_style_action(input, line, column).expect("the action is offered");

    assert_eq!(
        action.disabled.as_ref().map(|d| d.reason.as_str()),
        Some("Block style has no place for the comment after the closing bracket here"),
        "{input:?}"
    );
    assert!(action.edit.is_none(), "{input:?}: {action:?}");
}

// An empty value with a comment on its `:` line carries that comment, also next
// to a comment after its key: the conversion keeps both, each on its line.
// (`k: ` keeps its trailing blank; see the backlog entry on `flow_to_block`.)
#[rstest]
#[case::empty_value_with_a_comment("k: { ? a\n : # c\n }\n", "k: \n  a: # c\n")]
#[case::key_and_empty_value_with_comments(
    "k: { ? a # c\n : # d\n , b: 1 }\n",
    "k: \n  ? a # c\n  : # d\n  b: 1\n"
)]
fn to_block_style_keeps_the_comment_of_an_empty_value(#[case] input: &str, #[case] expected: &str) {
    let action = to_block_style_action(input, 0, 3).expect("the action is offered");
    assert!(action.disabled.is_none(), "{input:?}: {action:?}");

    let output = apply_all(input, &edits_of(&action));

    assert_eq!(output, expected, "{input:?}");
    assert_eq!(data_signature(&output), data_signature(input));
    assert_eq!(comments_of(&output), comments_of(input));
}

// Flow style has no line for the comment on the `:` line of an empty value:
// the conversion to flow style comes disabled for a mapping that holds one.
#[rstest]
#[case::comment_on_the_colon_line_of_an_empty_value("x:\n  ? - a\n  : # c\n  b: 1\n")]
#[case::comment_after_the_tag_of_an_empty_value("x:\n  a:\n    !t # c\n  b: 1\n")]
fn to_flow_style_is_disabled_for_a_comment_of_an_empty_value(#[case] input: &str) {
    let docs = docs_for(input);
    let actions = code_actions(
        &docs,
        input,
        cursor_range(0, 0),
        &[],
        &test_uri(),
        &YamlFormatOptions::default(),
    );

    let action = actions
        .iter()
        .find(|a| a.title == "Convert block to flow style")
        .expect("the action is offered");
    assert_eq!(
        action.disabled.as_ref().map(|d| d.reason.as_str()),
        Some("Flow style would lose the comments in this collection"),
        "{input:?}"
    );
    assert!(action.edit.is_none(), "{input:?}: {action:?}");
}
