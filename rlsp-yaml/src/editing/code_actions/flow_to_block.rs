// SPDX-License-Identifier: MIT

use tower_lsp::lsp_types::{
    CodeAction, CodeActionDisabled, CodeActionKind, Diagnostic, Position, Range, TextEdit,
};

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{CollectionStyle, Document, LineIndex, Span};

use crate::editing::formatter::{YamlFormatOptions, format_subtree};

use super::{make_action, span_matches_diag};

/// Why the action is offered disabled for a flow collection inside another flow
/// collection: a flow collection cannot hold a block collection.
const INNER_DISABLED_REASON: &str = "Convert the surrounding flow collection to block style first: a flow collection cannot hold block style";

/// The kind of flow collection a flow-style diagnostic names.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FlowKind {
    Mapping,
    Sequence,
}

impl FlowKind {
    const fn of(node: &Node<Span>) -> Option<Self> {
        match node {
            Node::Mapping {
                style: CollectionStyle::Flow,
                ..
            } => Some(Self::Mapping),
            Node::Sequence {
                style: CollectionStyle::Flow,
                ..
            } => Some(Self::Sequence),
            Node::Mapping { .. }
            | Node::Sequence { .. }
            | Node::Scalar { .. }
            | Node::Alias { .. } => None,
        }
    }

    const fn title(self) -> &'static str {
        match self {
            Self::Mapping => "Convert flow mapping to block style",
            Self::Sequence => "Convert flow sequence to block style",
        }
    }
}

/// Why the action is offered disabled for a flow collection used as a mapping
/// key: the block form of a key needs the `? ` indicator, and the AST does not
/// say whether the key is written with it.
const KEY_DISABLED_REASON: &str =
    "A flow collection used as a mapping key cannot be converted to block style";

/// Why the action is offered disabled when the block form would exceed
/// [`MAX_NEW_TEXT_LEN`].
const TOO_LARGE_DISABLED_REASON: &str =
    "The block form of this collection is too large for one edit";

/// The largest replacement text the action writes, in bytes.
///
/// Every line of the block form is indented to the column of the collection,
/// and both the column and the number of lines are as large as the document
/// allows, so the text grows with the square of the document size.  A megabyte
/// holds the block form of any collection written by hand: ten thousand
/// entries of fifty characters at an indent of fifty.
const MAX_NEW_TEXT_LEN: usize = 1 << 20;

/// The action that converts the flow collection of `kind` at the diagnostic's
/// range to block style, or that action disabled when the block form cannot
/// stand where the collection is.
pub(super) fn flow_to_block(
    kind: FlowKind,
    docs: &[Document<Span>],
    diag: &Diagnostic,
    uri: &tower_lsp::lsp_types::Url,
    options: &YamlFormatOptions,
) -> Option<CodeAction> {
    let (found, doc) = find_flow_collection(kind, docs, diag)?;
    if found.inside_flow {
        return Some(disabled_action(kind, INNER_DISABLED_REASON, diag));
    }
    let node = found.node;
    let loc = match node {
        Node::Mapping { loc, .. } | Node::Sequence { loc, .. } => *loc,
        Node::Scalar { .. } | Node::Alias { .. } => return None,
    };
    let idx = doc.line_index();
    let (start_line, start_col) = idx.line_column(loc.start);
    let start = match found.site {
        Site::Key => return Some(disabled_action(kind, KEY_DISABLED_REASON, diag)),
        Site::Value { key } => block_start_of_value(node, key, start_line, idx),
        Site::Item => block_start_after_properties(node, start_line, idx),
        Site::Root => block_start_of_root(node, doc.explicit_start, start_line, start_col, idx),
    };

    let mut block_node = node.clone();
    // The edit range starts at loc.start (the '{' or '['), so any preceding &anchor/!tag
    // prefix is outside the replaced range. Clear properties from the clone so
    // format_subtree does not re-emit them in new_text and double the single source
    // occurrence.
    if let Node::Mapping {
        style, tag, meta, ..
    }
    | Node::Sequence {
        style, tag, meta, ..
    } = &mut block_node
    {
        *style = CollectionStyle::Block;
        *tag = None;
        if let Some(m) = meta.as_mut() {
            m.anchor = None;
            m.anchor_loc = None;
            m.tag_loc = None;
        }
    }

    let rendered = format_subtree(&block_node, options, 0);
    if rendered.trim().is_empty() {
        return None;
    }
    let Some(new_text) = place_block(&rendered, start, start_col) else {
        return Some(disabled_action(kind, TOO_LARGE_DISABLED_REASON, diag));
    };

    let (end_line, end_col) = idx.line_column(loc.end);
    let edit_range = Range::new(
        Position::new(start_line.saturating_sub(1), start_col),
        Position::new(end_line.saturating_sub(1), end_col.saturating_add(1)),
    );

    Some(make_action(
        kind.title().to_string(),
        uri,
        vec![TextEdit {
            range: edit_range,
            new_text,
        }],
        CodeActionKind::REFACTOR_REWRITE,
        Some(vec![diag.clone()]),
    ))
}

/// Where the block form starts.
#[derive(Clone, Copy)]
enum BlockStart {
    /// At the column of the opening bracket.
    Inline,
    /// On a new line, indented by this many spaces: a block collection cannot
    /// follow the key or a property on their line.
    NewLine(u32),
}

/// The block form of a mapping value goes below the key when the key is on the
/// collection's line, indented two columns from the start of the entry.
fn block_start_of_value(
    node: &Node<Span>,
    key: &Node<Span>,
    start_line: u32,
    idx: &LineIndex,
) -> BlockStart {
    let key_start = match key {
        Node::Scalar { loc, .. }
        | Node::Mapping { loc, .. }
        | Node::Sequence { loc, .. }
        | Node::Alias { loc, .. } => loc.start,
    };
    let (key_line, key_col) = idx.line_column(key_start);
    if key_line != start_line {
        return block_start_after_properties(node, start_line, idx);
    }
    let entry_col =
        leftmost_property_on_line(key, key_line, idx).map_or(key_col, |c| c.min(key_col));
    BlockStart::NewLine(entry_col.saturating_add(2))
}

/// The block form goes below a property of the collection that is on the
/// collection's line, at the property's column; without one it stays inline.
fn block_start_after_properties(node: &Node<Span>, start_line: u32, idx: &LineIndex) -> BlockStart {
    leftmost_property_on_line(node, start_line, idx).map_or(BlockStart::Inline, BlockStart::NewLine)
}

/// The root of a document goes below the `---` marker and below its own
/// properties.  The marker has no span, so a root that does not start at
/// column 0 of a document with a marker counts as being on the marker's line.
fn block_start_of_root(
    node: &Node<Span>,
    explicit_start: bool,
    start_line: u32,
    start_col: u32,
    idx: &LineIndex,
) -> BlockStart {
    match block_start_after_properties(node, start_line, idx) {
        BlockStart::Inline if explicit_start && start_col > 0 => BlockStart::NewLine(0),
        start @ (BlockStart::Inline | BlockStart::NewLine(_)) => start,
    }
}

/// The column of the leftmost of the node's own anchor and tag on `line`.
fn leftmost_property_on_line(node: &Node<Span>, line: u32, idx: &LineIndex) -> Option<u32> {
    [node.anchor_loc(), node.tag_loc()]
        .into_iter()
        .flatten()
        .map(|property| idx.line_column(property.start))
        .filter(|(property_line, _)| *property_line == line)
        .map(|(_, column)| column)
        .min()
}

/// The replacement text: `rendered`, which starts at column 0, with every line
/// after the first indented to where the block form starts.  `None` when the
/// text would exceed [`MAX_NEW_TEXT_LEN`]; it is then not built.
fn place_block(rendered: &str, start: BlockStart, start_col: u32) -> Option<String> {
    let (indent, on_new_line) = match start {
        BlockStart::Inline => (start_col, false),
        BlockStart::NewLine(indent) => (indent, true),
    };
    let indent = usize::try_from(indent).ok()?;
    let indented_lines = rendered
        .matches('\n')
        .count()
        .checked_add(usize::from(on_new_line))?;
    // Each indented line adds its indent; the line break before the block adds one byte.
    let len = indented_lines
        .checked_mul(indent)?
        .checked_add(rendered.len())?
        .checked_add(usize::from(on_new_line))?;
    if len > MAX_NEW_TEXT_LEN {
        return None;
    }
    let line_break = format!("\n{}", " ".repeat(indent));
    let body = rendered.replace('\n', &line_break);
    Some(if on_new_line {
        format!("{line_break}{body}")
    } else {
        body
    })
}

/// The action without an edit, with the reason why it cannot be applied.
fn disabled_action(kind: FlowKind, reason: &str, diag: &Diagnostic) -> CodeAction {
    CodeAction {
        title: kind.title().to_string(),
        kind: Some(CodeActionKind::REFACTOR_REWRITE),
        diagnostics: Some(vec![diag.clone()]),
        disabled: Some(CodeActionDisabled {
            reason: reason.to_string(),
        }),
        ..CodeAction::default()
    }
}

/// Where a flow collection sits in the document.
#[derive(Clone, Copy)]
enum Site<'a> {
    /// The root node of a document.
    Root,
    /// An item of a sequence.
    Item,
    /// The value of the mapping entry with this key.
    Value { key: &'a Node<Span> },
    /// The key of a mapping entry.
    Key,
}

/// A flow collection the finder located.
struct Found<'a> {
    node: &'a Node<Span>,
    site: Site<'a>,
    /// Whether another flow collection holds the node, as an entry, a key or a
    /// value, however deep.
    inside_flow: bool,
}

/// Walk the AST to find the flow collection of `kind` whose span matches the diagnostic
/// range, and the document that holds it.
fn find_flow_collection<'a>(
    kind: FlowKind,
    docs: &'a [Document<Span>],
    diag: &Diagnostic,
) -> Option<(Found<'a>, &'a Document<Span>)> {
    docs.iter().find_map(|doc| {
        find_flow_collection_in_node(kind, &doc.root, Site::Root, false, diag, doc.line_index())
            .map(|found| (found, doc))
    })
}

/// `site` says where `node` sits, and `inside_flow` whether a flow collection
/// lies above it.
fn find_flow_collection_in_node<'a>(
    kind: FlowKind,
    node: &'a Node<Span>,
    site: Site<'a>,
    inside_flow: bool,
    diag: &Diagnostic,
    idx: &LineIndex,
) -> Option<Found<'a>> {
    let node_kind = FlowKind::of(node);
    let below = inside_flow || node_kind.is_some();
    match node {
        Node::Mapping { loc, entries, .. } => {
            if node_kind == Some(kind) && span_matches_diag(*loc, diag, idx) {
                return Some(Found {
                    node,
                    site,
                    inside_flow,
                });
            }
            entries.iter().find_map(|(key, value)| {
                find_flow_collection_in_node(kind, key, Site::Key, below, diag, idx).or_else(|| {
                    find_flow_collection_in_node(kind, value, Site::Value { key }, below, diag, idx)
                })
            })
        }
        Node::Sequence { loc, items, .. } => {
            if node_kind == Some(kind) && span_matches_diag(*loc, diag, idx) {
                return Some(Found {
                    node,
                    site,
                    inside_flow,
                });
            }
            items.iter().find_map(|item| {
                find_flow_collection_in_node(kind, item, Site::Item, below, diag, idx)
            })
        }
        Node::Scalar { .. } | Node::Alias { .. } => None,
    }
}

#[cfg(test)]
#[expect(clippy::items_after_statements, reason = "test code")]
mod tests {
    use rstest::rstest;

    use rlsp_yaml_parser::Span;
    use rlsp_yaml_parser::node::Node;
    use tower_lsp::lsp_types::{CodeActionKind, Position, Range};

    use super::super::code_actions;
    use super::super::test_helpers::{
        cursor_range, docs_for, flow_diags_for, flow_map_action, flow_seq_action, line_range,
        make_diagnostic, make_flow_diag, new_text_for,
    };
    use super::{BlockStart, MAX_NEW_TEXT_LEN, place_block};
    use crate::editing::formatter::YamlFormatOptions;
    use crate::test_utils::{data_signature, test_uri};

    fn count(haystack: &str, needle: &str) -> usize {
        let mut count = 0;
        let mut start = 0;
        while let Some(pos) = haystack[start..].find(needle) {
            count += 1;
            start += pos + needle.len();
        }
        count
    }

    fn apply_flow_map_edit(yaml: &str) -> (String, String) {
        let action = flow_map_action(yaml).expect("expected flow-map action");
        let new_text = new_text_for(&action);
        let edit = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()][0];
        let source_lines: Vec<&str> = yaml.lines().collect();
        let start_line = edit.range.start.line as usize;
        let end_line = edit.range.end.line as usize;
        let start_col = edit.range.start.character as usize;
        let end_col = edit.range.end.character as usize;
        let mut result = String::new();
        for (i, line) in source_lines.iter().enumerate() {
            if i < start_line || i > end_line {
                result.push_str(line);
                result.push('\n');
            } else if i == start_line && i == end_line {
                result.push_str(&line[..start_col]);
                result.push_str(&new_text);
                result.push_str(&line[end_col..]);
                result.push('\n');
            } else if i == start_line {
                result.push_str(&line[..start_col]);
                result.push_str(&new_text);
            } else if i == end_line {
                result.push_str(&line[end_col..]);
                result.push('\n');
            }
        }
        (result, new_text)
    }

    fn apply_flow_seq_edit(yaml: &str) -> (String, String) {
        let action = flow_seq_action(yaml).expect("expected flow-seq action");
        let new_text = new_text_for(&action);
        let edit = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()][0];
        let source_lines: Vec<&str> = yaml.lines().collect();
        let start_line = edit.range.start.line as usize;
        let end_line = edit.range.end.line as usize;
        let start_col = edit.range.start.character as usize;
        let end_col = edit.range.end.character as usize;
        let mut result = String::new();
        for (i, line) in source_lines.iter().enumerate() {
            if i < start_line || i > end_line {
                result.push_str(line);
                result.push('\n');
            } else if i == start_line && i == end_line {
                result.push_str(&line[..start_col]);
                result.push_str(&new_text);
                result.push_str(&line[end_col..]);
                result.push('\n');
            } else if i == start_line {
                result.push_str(&line[..start_col]);
                result.push_str(&new_text);
            } else if i == end_line {
                result.push_str(&line[end_col..]);
                result.push('\n');
            }
        }
        (result, new_text)
    }

    // The edit range starts at the '{' or '[', so any preceding &anchor/!tag prefix is
    // outside the replaced range. The fix clears properties from the cloned node before
    // formatting, so new_text contains zero occurrences — the source buffer preserves
    // the single occurrence. The final document therefore contains exactly one occurrence.

    #[test]
    fn flow_map_to_block_new_text_does_not_duplicate_anchor() {
        let text = "config: &myanchor {a: 1, b: 2}\n";
        let (result, new_text) = apply_flow_map_edit(text);
        assert_eq!(
            count(&new_text, "&myanchor"),
            0,
            "new_text must not contain the anchor (source buffer preserves it): {new_text:?}"
        );
        assert_eq!(
            count(&result, "&myanchor"),
            1,
            "final document must contain the anchor exactly once: {result:?}"
        );
        // The block form starts below the property, which stays on the collection:
        // the result loads to the same data, tags and anchors included.
        assert_eq!(data_signature(&result), data_signature(text));
        assert_eq!(result, "config: &myanchor \n  a: 1\n  b: 2\n");
    }

    #[test]
    fn flow_map_to_block_new_text_does_not_duplicate_user_tag() {
        let text = "config: !mytag {a: 1, b: 2}\n";
        let (result, new_text) = apply_flow_map_edit(text);
        assert_eq!(
            count(&new_text, "!mytag"),
            0,
            "new_text must not contain the user tag (source buffer preserves it): {new_text:?}"
        );
        assert_eq!(
            count(&result, "!mytag"),
            1,
            "final document must contain the user tag exactly once: {result:?}"
        );
        // The block form starts below the property, which stays on the collection:
        // the result loads to the same data, tags and anchors included.
        assert_eq!(data_signature(&result), data_signature(text));
        assert_eq!(result, "config: !mytag \n  a: 1\n  b: 2\n");
    }

    #[test]
    fn flow_map_to_block_new_text_does_not_duplicate_anchor_or_tag() {
        let text = "config: &a !mytag {a: 1, b: 2}\n";
        let (result, new_text) = apply_flow_map_edit(text);
        assert_eq!(
            count(&new_text, "&a"),
            0,
            "new_text must not contain the anchor (source buffer preserves it): {new_text:?}"
        );
        assert_eq!(
            count(&new_text, "!mytag"),
            0,
            "new_text must not contain the user tag (source buffer preserves it): {new_text:?}"
        );
        assert_eq!(
            count(&result, "&a"),
            1,
            "final document must contain the anchor exactly once: {result:?}"
        );
        assert_eq!(
            count(&result, "!mytag"),
            1,
            "final document must contain the user tag exactly once: {result:?}"
        );
        // The block form starts below the property, which stays on the collection:
        // the result loads to the same data, tags and anchors included.
        assert_eq!(data_signature(&result), data_signature(text));
        assert_eq!(result, "config: &a !mytag \n  a: 1\n  b: 2\n");
    }

    #[test]
    fn flow_seq_to_block_new_text_does_not_duplicate_anchor() {
        let text = "items: &myanchor [a, b, c]\n";
        let (result, new_text) = apply_flow_seq_edit(text);
        assert_eq!(
            count(&new_text, "&myanchor"),
            0,
            "new_text must not contain the anchor (source buffer preserves it): {new_text:?}"
        );
        assert_eq!(
            count(&result, "&myanchor"),
            1,
            "final document must contain the anchor exactly once: {result:?}"
        );
        // The block form starts below the property, which stays on the collection:
        // the result loads to the same data, tags and anchors included.
        assert_eq!(data_signature(&result), data_signature(text));
        assert_eq!(result, "items: &myanchor \n  - a\n  - b\n  - c\n");
    }

    #[test]
    fn flow_seq_to_block_new_text_does_not_duplicate_user_tag() {
        let text = "items: !mytag [a, b, c]\n";
        let (result, new_text) = apply_flow_seq_edit(text);
        assert_eq!(
            count(&new_text, "!mytag"),
            0,
            "new_text must not contain the user tag (source buffer preserves it): {new_text:?}"
        );
        assert_eq!(
            count(&result, "!mytag"),
            1,
            "final document must contain the user tag exactly once: {result:?}"
        );
        // The block form starts below the property, which stays on the collection:
        // the result loads to the same data, tags and anchors included.
        assert_eq!(data_signature(&result), data_signature(text));
        assert_eq!(result, "items: !mytag \n  - a\n  - b\n  - c\n");
    }

    #[test]
    fn flow_seq_to_block_new_text_does_not_duplicate_anchor_or_tag() {
        let text = "items: &a !mytag [a, b, c]\n";
        let (result, new_text) = apply_flow_seq_edit(text);
        assert_eq!(
            count(&new_text, "&a"),
            0,
            "new_text must not contain the anchor (source buffer preserves it): {new_text:?}"
        );
        assert_eq!(
            count(&new_text, "!mytag"),
            0,
            "new_text must not contain the user tag (source buffer preserves it): {new_text:?}"
        );
        assert_eq!(
            count(&result, "&a"),
            1,
            "final document must contain the anchor exactly once: {result:?}"
        );
        assert_eq!(
            count(&result, "!mytag"),
            1,
            "final document must contain the user tag exactly once: {result:?}"
        );
        // The block form starts below the property, which stays on the collection:
        // the result loads to the same data, tags and anchors included.
        assert_eq!(data_signature(&result), data_signature(text));
        assert_eq!(result, "items: &a !mytag \n  - a\n  - b\n  - c\n");
    }

    // ---- Flow map to block ----

    #[test]
    fn should_convert_simple_flow_map_to_block() {
        let text = "config: {a: 1, b: 2}\n";
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &flow_diags_for(text),
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title.contains("flow mapping"))
            .unwrap();
        let edit = action.edit.as_ref().unwrap();
        let changes = edit.changes.as_ref().unwrap();
        let edits = &changes[&test_uri()];
        assert!(edits[0].new_text.contains("a: 1"));
        assert!(edits[0].new_text.contains("b: 2"));
        assert!(!edits[0].new_text.contains('{'));
    }

    #[rstest]
    #[case::flow_map_invalid_range("config: {a: 1}\n", "flowMap", "flow mapping")]
    #[case::flow_seq_invalid_range("items: [a]\n", "flowSeq", "flow sequence")]
    #[case::unused_anchor_invalid_range("data: &unused\n", "unusedAnchor", "unused anchor")]
    fn invalid_range_produces_no_action(
        #[case] text: &str,
        #[case] code: &str,
        #[case] title_fragment: &str,
    ) {
        let diag = make_diagnostic(0, 100, 200, code);
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        assert!(actions.iter().all(|a| !a.title.contains(title_fragment)));
    }

    // ---- Flow seq to block ----

    #[test]
    fn should_convert_simple_flow_seq_to_block() {
        let text = "items: [one, two, three]\n";
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &flow_diags_for(text),
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title.contains("flow sequence"))
            .unwrap();
        let edit = action.edit.as_ref().unwrap();
        let changes = edit.changes.as_ref().unwrap();
        let edits = &changes[&test_uri()];
        assert!(edits[0].new_text.contains("- one"));
        assert!(edits[0].new_text.contains("- two"));
        assert!(edits[0].new_text.contains("- three"));
        assert!(!edits[0].new_text.contains('['));
    }

    #[test]
    fn should_indent_block_items_under_key_when_nested() {
        let text = "      command: [\"python\", \"-m\"]\n";
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &flow_diags_for(text),
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title.contains("flow sequence"))
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        let new_text = &edits[0].new_text;
        assert!(
            new_text.contains("python"),
            "python must be present: {new_text:?}"
        );
        assert!(
            new_text.contains("\"-m\"") || new_text.contains("'-m'") || new_text.contains("- -m"),
            "second item must be present: {new_text:?}"
        );
        assert!(
            edits[0].range.start.character > 0,
            "edit must not start at col 0 (key is preserved by caller): {:?}",
            edits[0].range
        );
    }

    #[test]
    fn should_indent_block_items_at_top_level_key() {
        let text = "items: [one, two]\n";
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &flow_diags_for(text),
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title.contains("flow sequence"))
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        let new_text = &edits[0].new_text;
        assert!(
            new_text.contains("- one"),
            "one must be present: {new_text:?}"
        );
        assert!(
            new_text.contains("- two"),
            "two must be present: {new_text:?}"
        );
        assert!(
            edits[0].range.start.character > 0,
            "edit must not start at col 0 (key is preserved by caller): {:?}",
            edits[0].range
        );
    }

    #[test]
    fn should_indent_block_items_under_key_at_indent_2() {
        let text = "  command: [\"a\", \"b\"]\n";
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &flow_diags_for(text),
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title.contains("flow sequence"))
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        let new_text = &edits[0].new_text;
        assert!(
            new_text.contains("- a") || new_text.contains("- \"a\""),
            "a must be present: {new_text:?}"
        );
        assert!(
            new_text.contains("- b") || new_text.contains("- \"b\""),
            "b must be present: {new_text:?}"
        );
        assert!(
            edits[0].range.start.character > 0,
            "edit must not start at col 0 (key is preserved by caller): {:?}",
            edits[0].range
        );
    }

    // ---- Diagnostic overlap ----

    #[test]
    fn should_not_produce_actions_for_non_overlapping_diagnostics() {
        let text = "config: {a: 1}\nother: value\n";
        let diag = make_diagnostic(0, 8, 14, "flowMap");
        let actions = code_actions(
            &docs_for(text),
            text,
            cursor_range(1, 0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        assert!(actions.iter().all(|a| !a.title.contains("flow mapping")));
    }

    // ---- Empty diagnostics ----

    #[test]
    fn should_return_empty_for_plain_yaml_no_diagnostics() {
        let text = "key: value\n";
        let actions = code_actions(
            &docs_for(text),
            text,
            cursor_range(0, 0),
            &[],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        assert!(actions.is_empty());
    }

    #[test]
    fn should_preserve_double_quoted_item_when_converting_block_seq_to_flow() {
        let text = "items:\n  - \"true\"\n  - \"false\"\n";
        let actions = code_actions(
            &docs_for(text),
            text,
            cursor_range(0, 0),
            &[],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title.contains("block to flow"))
            .unwrap();
        let edit = action.edit.as_ref().unwrap();
        let changes = edit.changes.as_ref().unwrap();
        let edits = &changes[&test_uri()];
        assert!(
            edits[0].new_text.contains("[\"true\", \"false\"]"),
            "pre-quoted items must not be double-quoted: {:?}",
            edits[0].new_text
        );
    }

    #[test]
    fn should_preserve_single_quoted_item_when_converting_block_seq_to_flow() {
        let text = "items:\n  - 'hello'\n  - 'world'\n";
        let actions = code_actions(
            &docs_for(text),
            text,
            cursor_range(0, 0),
            &[],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title.contains("block to flow"))
            .unwrap();
        let edit = action.edit.as_ref().unwrap();
        let changes = edit.changes.as_ref().unwrap();
        let edits = &changes[&test_uri()];
        assert!(
            edits[0].new_text.contains("hello") && edits[0].new_text.contains("world"),
            "single-quoted items must appear in flow output: {:?}",
            edits[0].new_text
        );
        assert!(
            !edits[0].new_text.contains("\"hello\"") && !edits[0].new_text.contains("\"world\""),
            "safe items must not be double-quoted: {:?}",
            edits[0].new_text
        );
    }

    #[test]
    fn should_quote_unsafe_item_alongside_pre_quoted_item() {
        let text = "args:\n  - \"true\"\n  - value, with comma\n";
        let actions = code_actions(
            &docs_for(text),
            text,
            cursor_range(0, 0),
            &[],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title.contains("block to flow"))
            .unwrap();
        let edit = action.edit.as_ref().unwrap();
        let changes = edit.changes.as_ref().unwrap();
        let edits = &changes[&test_uri()];
        assert!(
            edits[0]
                .new_text
                .contains("[\"true\", \"value, with comma\"]"),
            "pre-quoted item preserved and unsafe item quoted: {:?}",
            edits[0].new_text
        );
    }

    #[test]
    fn should_not_quote_plain_item_alongside_pre_quoted_item() {
        let text = "args:\n  - \"true\"\n  - plain\n";
        let actions = code_actions(
            &docs_for(text),
            text,
            cursor_range(0, 0),
            &[],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title.contains("block to flow"))
            .unwrap();
        let edit = action.edit.as_ref().unwrap();
        let changes = edit.changes.as_ref().unwrap();
        let edits = &changes[&test_uri()];
        assert!(
            edits[0].new_text.contains("[\"true\", plain]"),
            "pre-quoted item preserved and plain item unquoted: {:?}",
            edits[0].new_text
        );
    }

    // The replacement text stops at `MAX_NEW_TEXT_LEN`: the largest text is
    // still written whole, and one byte more gives none.
    #[rstest]
    #[case::inline(BlockStart::Inline, 0, MAX_NEW_TEXT_LEN - 7)]
    #[case::on_a_new_line(BlockStart::NewLine(524_284), 524_284, 0)]
    fn place_block_writes_a_text_of_the_largest_size(
        #[case] start: BlockStart,
        #[case] indent: usize,
        #[case] start_col: usize,
    ) {
        let start_col = u32::try_from(start_col).unwrap();
        let text = place_block("- a\n- a", start, start_col).expect("text at the limit");

        assert_eq!(text.len(), MAX_NEW_TEXT_LEN);
        let indent = indent.max(start_col as usize);
        assert!(text.ends_with(&format!("\n{}- a", " ".repeat(indent))));
    }

    #[rstest]
    #[case::inline(BlockStart::Inline, MAX_NEW_TEXT_LEN - 6)]
    #[case::on_a_new_line(BlockStart::NewLine(524_285), 0)]
    fn place_block_writes_nothing_beyond_the_largest_size(
        #[case] start: BlockStart,
        #[case] start_col: usize,
    ) {
        let start_col = u32::try_from(start_col).unwrap();

        assert_eq!(place_block("- a\n- a", start, start_col), None);
    }

    // ---- AST-based flow_to_block on a mapping (FM-* tests) ----

    // FM-1: sequence-item flow mapping produces clean block output, no data loss
    #[test]
    fn flow_map_sequence_item_no_data_loss() {
        let text = "- {target: linux, os: ubuntu}\n";
        let action = flow_map_action(text).expect("action must be offered");
        let new_text = new_text_for(&action);
        assert!(new_text.contains("target: linux"), "new_text: {new_text:?}");
        assert!(new_text.contains("os: ubuntu"), "new_text: {new_text:?}");
        assert!(!new_text.contains('{'), "new_text: {new_text:?}");
        assert!(!new_text.contains('}'), "new_text: {new_text:?}");
        let edit = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()][0];
        assert!(
            edit.range.start.character > 0,
            "range must not start at col 0: {:?}",
            edit.range
        );
    }

    // FM-2: multi-line flow mapping spans all input lines
    #[test]
    fn flow_map_multiline_spans_all_lines() {
        let text = "key:\n  {a: 1,\n  b: 2}\n";
        let action = flow_map_action(text).expect("action must be offered");
        let new_text = new_text_for(&action);
        assert!(new_text.contains("a: 1"), "new_text: {new_text:?}");
        assert!(new_text.contains("b: 2"), "new_text: {new_text:?}");
        let edit = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()][0];
        assert_eq!(
            edit.range.start.line, 1,
            "range must start on line 1: {:?}",
            edit.range
        );
        assert_eq!(
            edit.range.end.line, 2,
            "range must end on line 2: {:?}",
            edit.range
        );
    }

    // FM-3: flow mapping as mapping value — edit covers only the node
    #[test]
    fn flow_map_as_mapping_value_edit_covers_node_only() {
        let text = "key: {a: 1, b: 2}\n";
        let action = flow_map_action(text).expect("action must be offered");
        let new_text = new_text_for(&action);
        assert!(new_text.contains("a: 1"), "new_text: {new_text:?}");
        assert!(new_text.contains("b: 2"), "new_text: {new_text:?}");
        let edit = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()][0];
        assert!(
            edit.range.start.character > 0,
            "edit should start past col 0: {:?}",
            edit.range
        );
    }

    // FM-4: nested flow mapping — no scalar loss
    #[test]
    fn flow_map_nested_no_data_loss() {
        let text = "outer: {inner: {x: 1}}\n";
        let action = flow_map_action(text).expect("action must be offered");
        let new_text = new_text_for(&action);
        assert!(
            new_text.contains('1'),
            "scalar value 1 must survive: {new_text:?}"
        );
        assert!(
            new_text.contains('x'),
            "scalar key x must survive: {new_text:?}"
        );
    }

    // FM-5: empty flow mapping — no action offered
    #[test]
    fn flow_map_empty_no_action() {
        let text = "key: {}\n";
        let docs = docs_for(text);
        let diags = flow_diags_for(text);
        let whole = Range::new(Position::new(0, 0), Position::new(999, 0));
        let actions = code_actions(
            &docs,
            text,
            whole,
            &diags,
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let has_map_action = actions.iter().any(|a| a.title.contains("flow mapping"));
        if has_map_action {
            let action = actions
                .iter()
                .find(|a| a.title.contains("flow mapping"))
                .unwrap();
            let new_text = new_text_for(action);
            assert!(
                !new_text.is_empty(),
                "action for empty map must produce non-empty text"
            );
        }
    }

    // FM-6: diagnostic range matches no AST node — no action offered
    #[test]
    fn flow_map_no_matching_node_no_action() {
        let text = "key: value\n";
        let docs = docs_for(text);
        let fake_diag = make_flow_diag("flowMap", 0, 5, 0, 10);
        let whole = Range::new(Position::new(0, 0), Position::new(999, 0));
        let actions = code_actions(
            &docs,
            text,
            whole,
            &[fake_diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        assert!(
            actions.iter().all(|a| !a.title.contains("flow mapping")),
            "no matching node should yield no action"
        );
    }

    // FM-7: flow mapping with nested flow sequence as value — no data loss
    #[test]
    fn flow_map_with_nested_flow_seq_no_data_loss() {
        let text = "root: {a: [1, 2]}\n";
        let action = flow_map_action(text).expect("action must be offered");
        let new_text = new_text_for(&action);
        assert!(new_text.contains('a'), "key a must survive: {new_text:?}");
        assert!(
            new_text.contains('1'),
            "scalar 1 must survive: {new_text:?}"
        );
        assert!(
            new_text.contains('2'),
            "scalar 2 must survive: {new_text:?}"
        );
    }

    // FM-4b: flow mapping nested inside a flow sequence
    #[test]
    fn flow_map_to_block_inside_flow_seq_no_data_loss() {
        let text = "list: [{a: 1, b: 2}]\n";
        let action = flow_map_action(text).expect("flow-map action must be offered for inner map");
        assert_eq!(
            action.disabled.map(|d| d.reason),
            Some(super::INNER_DISABLED_REASON.to_string())
        );
        assert!(action.edit.is_none(), "no edit expected: {:?}", action.edit);
    }

    // A warning whose range lies inside a flow collection but is the span of no
    // node gets no action, enabled or disabled.
    #[rstest]
    #[case::part_of_the_inner_sequence("flowSeq", 4, 9)]
    #[case::inner_sequence_under_the_code_of_a_mapping("flowMap", 4, 10)]
    #[case::one_item("flowSeq", 5, 6)]
    fn flow_to_block_offers_nothing_for_a_range_that_is_no_flow_collection_of_that_kind(
        #[case] code: &str,
        #[case] start: u32,
        #[case] end: u32,
    ) {
        let text = "k: [[a, b], d]\n";
        let diag = make_flow_diag(code, 0, start, 0, end);

        let actions = code_actions(
            &docs_for(text),
            text,
            diag.range,
            std::slice::from_ref(&diag),
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        assert!(
            actions.iter().all(|a| !a.title.ends_with("to block style")),
            "{actions:?}"
        );
    }

    // ---- AST-based flow_to_block on a sequence (FS-* tests) ----

    // FS-1: all-scalars flow sequence
    #[test]
    fn flow_seq_all_scalars_to_block() {
        let text = "list: [a, b, c]\n";
        let action = flow_seq_action(text).expect("action must be offered");
        let new_text = new_text_for(&action);
        assert!(new_text.contains("- a"), "new_text: {new_text:?}");
        assert!(new_text.contains("- b"), "new_text: {new_text:?}");
        assert!(new_text.contains("- c"), "new_text: {new_text:?}");
        assert!(!new_text.contains('['), "new_text: {new_text:?}");
        assert!(!new_text.contains(']'), "new_text: {new_text:?}");
    }

    // FS-2: flow sequence of flow mappings — no data loss
    #[test]
    fn flow_seq_of_flow_maps_no_data_loss() {
        let text = "items: [{x: 1}, {x: 2}]\n";
        let action = flow_seq_action(text).expect("action must be offered");
        let new_text = new_text_for(&action);
        assert!(
            new_text.contains('1'),
            "scalar 1 must survive: {new_text:?}"
        );
        assert!(
            new_text.contains('2'),
            "scalar 2 must survive: {new_text:?}"
        );
    }

    // FS-3: empty flow sequence — no destructive action
    #[test]
    fn flow_seq_empty_no_destructive_action() {
        let text = "list: []\n";
        let docs = docs_for(text);
        let diags = flow_diags_for(text);
        let whole = Range::new(Position::new(0, 0), Position::new(999, 0));
        let actions = code_actions(
            &docs,
            text,
            whole,
            &diags,
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let has_seq_action = actions.iter().any(|a| a.title.contains("flow sequence"));
        if has_seq_action {
            let action = actions
                .iter()
                .find(|a| a.title.contains("flow sequence"))
                .unwrap();
            let new_text = new_text_for(action);
            assert!(
                !new_text.is_empty(),
                "action for empty seq must produce non-empty text"
            );
        }
    }

    // ---- SIG-* signature compatibility tests ----

    // SIG-1: code_actions accepts empty docs slice
    #[test]
    fn sig_accepts_empty_docs() {
        let actions = code_actions(
            &[],
            "key: value\n",
            cursor_range(0, 0),
            &[],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        assert!(actions.iter().all(|a| !a.title.contains("flow")));
    }

    // SIG-2: parsed docs + matching flowMap diagnostic returns action
    #[test]
    fn sig_parsed_docs_with_flow_map_returns_action() {
        let text = "- {k: v}\n";
        let docs = docs_for(text);
        let diags = flow_diags_for(text);
        let whole = Range::new(Position::new(0, 0), Position::new(999, 0));
        let actions = code_actions(
            &docs,
            text,
            whole,
            &diags,
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        assert!(
            actions.iter().any(|a| a.title.contains("flow mapping")),
            "should return flow map action: {actions:?}"
        );
    }

    // SIG-3: non-flow diagnostics still produce actions when docs are provided
    #[test]
    fn sig_tab_action_still_works_with_docs() {
        let text = "\tkey: value\n";
        let docs = docs_for(text);
        let actions = code_actions(
            &docs,
            text,
            cursor_range(0, 0),
            &[],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        assert!(
            actions.iter().any(|a| a.title.contains("tabs to spaces")),
            "tab action should still be offered: {actions:?}"
        );
    }

    // ---- INT-* integration tests ----

    // INT-1: sequence-item flow map preserves all scalars end-to-end
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "INT-1 exercises end-to-end scalar preservation; nested collect helpers inflate line count"
    )]
    fn int_sequence_item_flow_map_preserves_all_scalars() {
        let text = "- {target: linux, os: ubuntu}\n";
        let docs = docs_for(text);
        let pre_scalars: Vec<String> = {
            let mut out = Vec::new();
            fn collect(node: &Node<Span>, out: &mut Vec<String>) {
                match node {
                    Node::Scalar { value, .. } => out.push(value.clone()),
                    Node::Mapping { entries, .. } => {
                        for (k, v) in entries {
                            collect(k, out);
                            collect(v, out);
                        }
                    }
                    Node::Sequence { items, .. } => {
                        for item in items {
                            collect(item, out);
                        }
                    }
                    Node::Alias { .. } => {}
                }
            }
            for doc in &docs {
                collect(&doc.root, &mut out);
            }
            out
        };

        let diags = flow_diags_for(text);
        let whole = Range::new(Position::new(0, 0), Position::new(999, 0));
        let actions = code_actions(
            &docs,
            text,
            whole,
            &diags,
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        for action in &actions {
            if action.kind.as_ref() != Some(&CodeActionKind::REFACTOR_REWRITE) {
                continue;
            }
            let Some(edits) = action
                .edit
                .as_ref()
                .and_then(|e| e.changes.as_ref())
                .and_then(|c| c.get(&test_uri()))
            else {
                continue;
            };
            if edits.is_empty() {
                continue;
            }

            let edit = &edits[0];
            let lines: Vec<&str> = text.lines().collect();
            let start_line = edit.range.start.line as usize;
            let end_line = edit.range.end.line as usize;
            let start_char = edit.range.start.character as usize;
            let end_char = edit.range.end.character as usize;

            let mut result = String::new();
            for (i, line) in lines.iter().enumerate() {
                if i < start_line || i > end_line {
                    result.push_str(line);
                    result.push('\n');
                } else if i == start_line && i == end_line {
                    result.push_str(&line[..start_char]);
                    result.push_str(&edit.new_text);
                    result.push_str(&line[end_char..]);
                    result.push('\n');
                } else if i == start_line {
                    result.push_str(&line[..start_char]);
                    result.push_str(&edit.new_text);
                } else if i == end_line {
                    result.push_str(&line[end_char..]);
                    result.push('\n');
                }
            }

            let post_docs = docs_for(&result);
            let mut post_scalars = Vec::new();
            fn collect2(node: &Node<Span>, out: &mut Vec<String>) {
                match node {
                    Node::Scalar { value, .. } => out.push(value.clone()),
                    Node::Mapping { entries, .. } => {
                        for (k, v) in entries {
                            collect2(k, out);
                            collect2(v, out);
                        }
                    }
                    Node::Sequence { items, .. } => {
                        for item in items {
                            collect2(item, out);
                        }
                    }
                    Node::Alias { .. } => {}
                }
            }
            for doc in &post_docs {
                collect2(&doc.root, &mut post_scalars);
            }

            for scalar in &pre_scalars {
                assert!(
                    post_scalars.contains(scalar),
                    "scalar {scalar:?} was lost after applying action {:?}\npre: {pre_scalars:?}\npost: {post_scalars:?}\nresult: {result:?}",
                    action.title
                );
            }
        }
    }

    // INT-2: github-token expression value preserved
    #[test]
    fn int_github_token_expression_preserved() {
        let text = "env:\n  - {GITHUB_TOKEN: \"${{ secrets.GITHUB_TOKEN }}\"}\n";
        let docs = docs_for(text);
        let diags = flow_diags_for(text);
        let whole = Range::new(Position::new(0, 0), Position::new(999, 0));
        let actions = code_actions(
            &docs,
            text,
            whole,
            &diags,
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        for action in &actions {
            if action.kind.as_ref() != Some(&CodeActionKind::REFACTOR_REWRITE) {
                continue;
            }
            let Some(edits) = action
                .edit
                .as_ref()
                .and_then(|e| e.changes.as_ref())
                .and_then(|c| c.get(&test_uri()))
            else {
                continue;
            };
            if edits.is_empty() {
                continue;
            }
            let new_text = &edits[0].new_text;
            assert!(
                new_text.contains("GITHUB_TOKEN"),
                "GITHUB_TOKEN key must be preserved: {new_text:?}"
            );
            assert!(
                new_text.contains("secrets.GITHUB_TOKEN"),
                "token value must be preserved: {new_text:?}"
            );
        }
    }
}
