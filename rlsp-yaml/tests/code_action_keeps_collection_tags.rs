// SPDX-License-Identifier: MIT
//
// "Convert flow mapping/sequence to block style" and "Convert block to flow
// style" keep the tag of every collection they print.  A collection's tag is
// part of the data (YAML 1.2.2, "Node Properties" and "Node Tags"): `!!set` on
// a mapping and `!!omap` on a sequence are other types than the kind's own tag,
// and the non-specific `!` is told from no tag only by its text.  "Convert
// block to flow style" also keeps the braces of a mapping it turns into an item
// of a flow sequence, where the source shows no written form.

#![expect(missing_docs, reason = "test code")]

mod common;
mod loaded_data;

use common::*;
use loaded_data::data_signature;
use rlsp_yaml::editing::code_actions::code_actions;
use rlsp_yaml::editing::formatter::YamlFormatOptions;
use rlsp_yaml::validation::ValidationSettings;
use rlsp_yaml::validation::validators::validate_flow_style;
use rlsp_yaml_parser::Span;
use rlsp_yaml_parser::node::Node;
use rstest::rstest;
use tower_lsp::lsp_types::CodeAction;

/// `input` after the edit of `action`.
fn applied(input: &str, action: &CodeAction) -> Option<String> {
    let edits = action.edit.as_ref()?.changes.as_ref()?.get(&test_uri())?;
    match edits.as_slice() {
        [edit] => Some(apply_text_edit(input, edit)),
        _ => None,
    }
}

/// `input` after "to block style" on the flow collection that starts at
/// `column` of line `line`.
fn to_block_style(input: &str, line: u32, column: u32) -> Option<String> {
    let docs = docs_for(input);
    let diagnostics = validate_flow_style(&docs, &ValidationSettings::default());
    let diagnostic = diagnostics
        .iter()
        .find(|d| d.range.start.line == line && d.range.start.character == column)?;
    let actions = code_actions(
        &docs,
        input,
        cursor_range(line, column),
        std::slice::from_ref(diagnostic),
        &test_uri(),
        &YamlFormatOptions::default(),
    );
    let action = actions
        .iter()
        .find(|a| a.title.ends_with("to block style"))?;
    applied(input, action)
}

/// `input` after "to flow style" with the cursor on line `line`.
fn to_flow_style(input: &str, line: u32) -> Option<String> {
    let docs = docs_for(input);
    let actions = code_actions(
        &docs,
        input,
        cursor_range(line, 0),
        &[],
        &test_uri(),
        &YamlFormatOptions::default(),
    );
    let action = actions
        .iter()
        .find(|a| a.title == "Convert block to flow style")?;
    applied(input, action)
}

/// The resolved tag of every collection of `yaml`, in document order.  `None`
/// when `yaml` does not load.
fn collection_tags(yaml: &str) -> Option<Vec<String>> {
    fn collect(node: &Node<Span>, tags: &mut Vec<String>) {
        match node {
            Node::Mapping { entries, tag, .. } => {
                tags.push(tag.as_deref().unwrap_or_default().to_string());
                for (key, value) in entries {
                    collect(key, tags);
                    collect(value, tags);
                }
            }
            Node::Sequence { items, tag, .. } => {
                tags.push(tag.as_deref().unwrap_or_default().to_string());
                for item in items {
                    collect(item, tags);
                }
            }
            Node::Scalar { .. } | Node::Alias { .. } => {}
        }
    }
    let docs = rlsp_yaml_parser::load(yaml).ok()?;
    let mut tags = Vec::new();
    for doc in &docs {
        collect(&doc.root, &mut tags);
    }
    Some(tags)
}

/// The output is `expected`, loads to the same data as `input`, and its
/// collections have the same resolved tags.
fn assert_keeps_tags(input: &str, output: &str, expected: &str) {
    assert_eq!(output, expected, "{input:?}");
    let before = data_signature(input);
    assert!(before.is_some(), "{input:?} loads");
    assert_eq!(
        data_signature(output),
        before,
        "{input:?} became {output:?}"
    );
    assert_eq!(
        collection_tags(output),
        collection_tags(input),
        "{input:?} became {output:?}"
    );
}

#[rstest]
#[case::set_in_a_sequence("k: [!!set {a, b}, c]\n", 0, 3, "k: \n  - !!set { a, b }\n  - c\n")]
#[case::omap_in_a_sequence("k: [!!omap [a: 1], c]\n", 0, 3, "k: \n  - !!omap [a: 1]\n  - c\n")]
#[case::non_specific_tag_on_a_mapping("k: [! {a: 1}, c]\n", 0, 3, "k: \n  - ! { a: 1 }\n  - c\n")]
#[case::non_specific_tag_on_a_sequence("k: [! [a], c]\n", 0, 3, "k: \n  - ! [a]\n  - c\n")]
#[case::str_on_a_sequence("k: [!!str [a]]\n", 0, 3, "k: \n  - !!str [a]\n")]
#[case::set_as_a_mapping_value("k: {a: !!set {x, y}}\n", 0, 3, "k: \n  a: !!set { x, y }\n")]
#[case::local_tag("k: [!t {a: 1}]\n", 0, 3, "k: \n  - !t { a: 1 }\n")]
#[case::core_tag_with_a_dot("k: [!!a.b {x: 1}, c]\n", 0, 3, "k: \n  - !!a.b { x: 1 }\n  - c\n")]
// The tag of the converted collection stays in the text before the edit.
#[case::set_on_the_converted_mapping("k: !!set {a, b}\n", 0, 9, "k: !!set \n  a:\n  b:\n")]
#[case::non_specific_tag_on_the_converted_sequence("k: ! [a, b]\n", 0, 5, "k: ! \n  - a\n  - b\n")]
// A tag prints as written, escapes included.
#[case::core_tag_with_an_escaped_comma(
    "k: [!!a%2Cb {x: 1}, c]\n",
    0,
    3,
    "k: \n  - !!a%2Cb { x: 1 }\n  - c\n"
)]
// A shorthand keeps the handle of the `%TAG` line above the edit.
#[case::shorthands_below_a_directive(
    "%TAG !e! tag:x:\n---\nk: [!e!m {a: !e!x v}, !!set {s}]\n",
    2,
    3,
    "%TAG !e! tag:x:\n---\nk: \n  - !e!m { a: !e!x v }\n  - !!set { s }\n"
)]
#[case::core_prefix_without_a_suffix(
    "k: [!<tag:yaml.org,2002:> {x: 1}, c]\n",
    0,
    3,
    "k: \n  - !<tag:yaml.org,2002:> { x: 1 }\n  - c\n"
)]
#[case::core_tag_with_an_escape_kept_verbatim(
    "k: [!<tag:yaml.org,2002:a%20b> {x: 1}, c]\n",
    0,
    3,
    "k: \n  - !<tag:yaml.org,2002:a%20b> { x: 1 }\n  - c\n"
)]
// The `%TAG` directive stays above the edit, so `!!set` would load there as
// `tag:other:set`.
#[case::core_tag_below_a_directive_that_redefines_the_handle(
    "%TAG !! tag:other:\n---\nk: [!<tag:yaml.org,2002:set> {x}, c]\n",
    2,
    3,
    "%TAG !! tag:other:\n---\nk: \n  - !<tag:yaml.org,2002:set> { x }\n  - c\n"
)]
fn to_block_style_keeps_the_tags_of_collections(
    #[case] input: &str,
    #[case] line: u32,
    #[case] column: u32,
    #[case] expected: &str,
) {
    let output = to_block_style(input, line, column).expect("the action is offered with one edit");

    assert_keeps_tags(input, &output, expected);
}

#[rstest]
#[case::set("a: !!set\n  x:\n  y:\n", 0, "a: !!set { x, y }\n")]
#[case::omap(
    "a: !!omap\n  - x: 1\n  - y: 2\n",
    0,
    "a: !!omap [{ x: 1 }, { y: 2 }]\n"
)]
#[case::non_specific_tag_on_a_mapping("a: !\n  x: 1\n", 0, "a: ! { x: 1 }\n")]
#[case::non_specific_tag_on_a_sequence("a: !\n  - x\n", 0, "a: ! [x]\n")]
#[case::str_on_a_sequence("a: !!str\n  - x\n", 0, "a: !!str [x]\n")]
#[case::set_below_another_key("a:\n  b: !!set\n    x:\n", 1, "a:\n  b: !!set { x }\n")]
#[case::set_on_an_item("a:\n  - !!set\n    x:\n  - c\n", 0, "a: [!!set { x }, c]\n")]
#[case::local_tag("a: !t\n  x: 1\n", 0, "a: !t { x: 1 }\n")]
#[case::core_tag_with_an_escaped_comma(
    "a:\n  b: !!a%2Cb\n    x: 1\n",
    1,
    "a:\n  b: !!a%2Cb { x: 1 }\n"
)]
// A shorthand keeps the handle of the `%TAG` line above the edit, and the tag
// of the converted collection prints once.
#[case::shorthands_below_a_directive(
    "%TAG !e! tag:x:\n---\na: !e!m\n  x: !e!x v\n  s: !!set\n    y:\n",
    2,
    "%TAG !e! tag:x:\n---\na: !e!m { x: !e!x v, s: !!set { y } }\n"
)]
// The empty item prints as `""`, so its null takes a tag nobody wrote: the
// long form, since `!!null` would load as `tag:other:null` here.
#[case::unwritten_null_below_a_directive_that_redefines_the_handle(
    "%TAG !! tag:other:\n---\nk:\n  -\n  - b\n",
    2,
    "%TAG !! tag:other:\n---\nk: [!<tag:yaml.org,2002:null> \"\", b]\n"
)]
#[case::core_prefix_without_a_suffix(
    "a: !<tag:yaml.org,2002:>\n  x: 1\n",
    0,
    "a: !<tag:yaml.org,2002:> { x: 1 }\n"
)]
#[case::core_tag_with_an_escape_kept_verbatim(
    "a: !<tag:yaml.org,2002:a%20b>\n  x: 1\n",
    0,
    "a: !<tag:yaml.org,2002:a%20b> { x: 1 }\n"
)]
// A directive holds for its own document only.
#[case::core_tag_in_the_document_after_one_that_redefines_the_handle(
    "%TAG !! tag:other:\n---\nz: 1\n...\n---\na: !!set\n  x:\n",
    5,
    "%TAG !! tag:other:\n---\nz: 1\n...\n---\na: !!set { x }\n"
)]
#[case::core_tag_below_a_directive_that_redefines_the_handle(
    "%TAG !! tag:other:\n---\na: !<tag:yaml.org,2002:set>\n  x:\n",
    2,
    "%TAG !! tag:other:\n---\na: !<tag:yaml.org,2002:set> { x }\n"
)]
fn to_flow_style_keeps_the_tags_of_collections(
    #[case] input: &str,
    #[case] line: u32,
    #[case] expected: &str,
) {
    let output = to_flow_style(input, line).expect("the action is offered with one edit");

    assert_keeps_tags(input, &output, expected);
}

#[test]
fn to_flow_style_keeps_the_braces_of_mappings_with_one_entry() {
    let input = "k:\n  - a: 1\n  - b: 2\n";

    let output = to_flow_style(input, 0).expect("the action is offered with one edit");

    assert_eq!(output, "k: [{ a: 1 }, { b: 2 }]\n");
    assert_eq!(data_signature(&output), data_signature(input));
}
