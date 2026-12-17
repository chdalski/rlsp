// SPDX-License-Identifier: MIT

use tower_lsp::lsp_types::{CodeAction, CodeActionKind, Position, Range, TextEdit};

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::{Chomp, CollectionStyle, Document, LineIndex, ScalarStyle, Span};

use crate::editing::formatter::{Directives, YamlFormatOptions, format_subtree};
use crate::lsp_util::offset_to_lsp;

use super::same_data::keeps_data_and_comments;
use super::{BLANKS, block_to_flow::node_loc, disabled_action, make_action};

/// Why the action is offered disabled when the text after the edit would not
/// load to the same data and comments.
const CHANGES_DOCUMENT_REASON: &str =
    "The block scalar would change the value or the comments of the document";

/// The chomping that keeps the end of `value`: a block scalar's content ends
/// without a line break (strip), with one (clip), or with every line break
/// that follows it (keep).
fn chomp_for(value: &str) -> Chomp {
    if value.ends_with("\n\n") {
        Chomp::Keep
    } else if value.ends_with('\n') {
        Chomp::Clip
    } else {
        Chomp::Strip
    }
}

pub(super) fn string_to_block_scalar(
    docs: &[Document<Span>],
    text: &str,
    line_idx: usize,
    uri: &tower_lsp::lsp_types::Url,
    options: &YamlFormatOptions,
) -> Vec<CodeAction> {
    let parser_line = line_idx + 1;
    let Some((scalar, key_col, scalar_loc, doc)) = find_block_scalar_candidate(docs, parser_line)
    else {
        return vec![];
    };
    let idx = doc.line_index();
    let directives = Directives::of(doc);

    let base_indent = key_col;
    let comment_end = trailing_comment_line_end(text, scalar, scalar_loc.end);
    // Whatever else the line holds after the scalar would stay behind the block
    // text, where it is content.  Only a document and a text that disagree reach
    // this.
    let line_rest_is_clear = match scalar.trailing_comment() {
        Some(_) => comment_end.is_some(),
        None => rest_of_line(text, scalar_loc.end as usize)
            .is_some_and(|rest| rest.trim_matches(BLANKS).is_empty()),
    };
    if !line_rest_is_clear {
        return vec![];
    }
    let blanks_end = trailing_blanks_end(text, scalar_loc.end);

    let chomp = chomp_for(scalar_value(scalar));
    let disabled = |title: &str, reason| {
        disabled_action(title, CodeActionKind::REFACTOR_REWRITE, reason, None)
    };

    let make_block_action = |style: ScalarStyle, title: &str| -> Option<CodeAction> {
        let mut block_scalar = scalar.clone();
        // Clear anchor, anchor_loc, tag, and tag_loc from the clone before formatting.
        // The edit range covers only the scalar token (not the anchor/tag prefix), so
        // the source buffer already preserves those properties. If the clone retains
        // them, format_subtree re-emits them, doubling the properties in the output.
        // The leading comments sit above the scalar's line, outside the edit.
        if let Node::Scalar {
            style: s,
            tag,
            meta,
            ..
        } = &mut block_scalar
        {
            *s = style;
            *tag = None;
            if let Some(m) = meta.as_mut() {
                m.anchor = None;
                m.anchor_loc = None;
                m.tag_loc = None;
                m.leading_comments = None;
            }
        }
        // The trailing comment follows the scalar on its line.  After the block
        // scalar it would be part of the value, so the edit replaces it too and
        // the header carries it.
        let edit_end = comment_end.unwrap_or(blanks_end);
        let new_text = format_subtree(&block_scalar, text, directives, options, base_indent);
        if new_text.trim().is_empty() {
            return None;
        }
        let range = Range::new(
            lsp_position(text, idx, scalar_loc.start)?,
            lsp_position(text, idx, edit_end)?,
        );
        let after = [
            text.get(..usize::try_from(scalar_loc.start).ok()?)?,
            &new_text,
            text.get(usize::try_from(edit_end).ok()?..)?,
        ]
        .concat();
        if !keeps_data_and_comments(docs, text, &after, options.max_nesting_depth) {
            return Some(disabled(title, CHANGES_DOCUMENT_REASON));
        }
        Some(make_action(
            title.to_string(),
            uri,
            vec![TextEdit { range, new_text }],
            CodeActionKind::REFACTOR_REWRITE,
            None,
        ))
    };

    [
        make_block_action(
            ScalarStyle::Literal(chomp),
            "Convert to block scalar (literal)",
        ),
        make_block_action(
            ScalarStyle::Folded(chomp),
            "Convert to block scalar (folded)",
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The value of a scalar node; empty for every other node.
fn scalar_value(node: &Node<Span>) -> &str {
    match node {
        Node::Scalar { value, .. } => value,
        Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => "",
    }
}

/// The position of a byte offset of `text`.  `None` when the offset is not a
/// char boundary of `text`, so that no edit is built on a position that was
/// guessed.
fn lsp_position(text: &str, index: &LineIndex, offset: u32) -> Option<Position> {
    text.is_char_boundary(usize::try_from(offset).ok()?)
        .then(|| offset_to_lsp(offset, index))
}

/// The rest of the line of `text` from the byte offset `end`: up to the next
/// line break (`\n`, `\r\n` or a lone `\r`) or the end of the text.
fn rest_of_line(text: &str, end: usize) -> Option<&str> {
    text.get(end..)?.split(['\n', '\r']).next()
}

/// The byte offset of the end of the line `scalar` ends on, when the rest of
/// that line is the scalar's trailing comment (after spaces or tabs) and
/// nothing else.  `None` when the scalar has no trailing comment or the line
/// holds anything else, so that no neighbouring text is ever replaced; the
/// caller tells the two apart.
fn trailing_comment_line_end(text: &str, scalar: &Node<Span>, scalar_end: u32) -> Option<u32> {
    let comment = scalar.trailing_comment()?;
    let end = scalar_end as usize;
    let rest = rest_of_line(text, end)?;
    let matches =
        rest.starts_with(BLANKS) && rest.trim_matches(BLANKS) == comment.trim_end_matches(BLANKS);
    if matches {
        u32::try_from(end + rest.len()).ok()
    } else {
        None
    }
}

/// The byte offset of the end of the line `scalar_end` is on, when the rest of
/// that line is spaces and tabs only; `scalar_end` otherwise.  Blanks in front
/// of a comment stay: they separate it from whatever precedes it.
fn trailing_blanks_end(text: &str, scalar_end: u32) -> u32 {
    let end = scalar_end as usize;
    rest_of_line(text, end)
        .filter(|rest| rest.trim_matches(BLANKS).is_empty())
        .and_then(|rest| u32::try_from(end + rest.len()).ok())
        .unwrap_or(scalar_end)
}

/// Walk the AST to find a qualifying scalar mapping value on the given parser line.
///
/// Returns `(scalar_node, key_start_column, scalar_loc, line_index)` when found.
fn find_block_scalar_candidate(
    docs: &[Document<Span>],
    parser_line: usize,
) -> Option<(&Node<Span>, usize, &Span, &Document<Span>)> {
    for doc in docs {
        let idx = doc.line_index();
        if let Some((node, col, loc)) = find_block_scalar_in_node(&doc.root, parser_line, idx) {
            return Some((node, col, loc, doc));
        }
    }
    None
}

fn find_block_scalar_in_node<'a>(
    node: &'a Node<Span>,
    parser_line: usize,
    idx: &LineIndex,
) -> Option<(&'a Node<Span>, usize, &'a Span)> {
    match node {
        Node::Mapping { entries, style, .. } => {
            let is_block = matches!(style, CollectionStyle::Block);
            for (k, v) in entries {
                if is_block
                    && let Node::Scalar {
                        style: scalar_style,
                        value,
                        loc,
                        ..
                    } = v
                    && idx.line_column(loc.start).0 as usize == parser_line
                    && matches!(
                        scalar_style,
                        ScalarStyle::Plain | ScalarStyle::SingleQuoted | ScalarStyle::DoubleQuoted
                    )
                    && value.chars().count() >= 40
                {
                    let key_col = idx.line_column(node_loc(k).start).1 as usize;
                    return Some((v, key_col, loc));
                }
                if let Some(result) = find_block_scalar_in_node(k, parser_line, idx) {
                    return Some(result);
                }
                if let Some(result) = find_block_scalar_in_node(v, parser_line, idx) {
                    return Some(result);
                }
            }
            None
        }
        Node::Sequence { items, style, .. } => {
            let is_block = matches!(style, CollectionStyle::Block);
            for item in items {
                if is_block
                    && let Node::Scalar {
                        style: scalar_style,
                        value,
                        loc,
                        ..
                    } = item
                    && idx.line_column(loc.start).0 as usize == parser_line
                    && matches!(
                        scalar_style,
                        ScalarStyle::Plain | ScalarStyle::SingleQuoted | ScalarStyle::DoubleQuoted
                    )
                    && value.chars().count() >= 40
                {
                    let scalar_col = idx.line_column(loc.start).1 as usize;
                    let base_indent = scalar_col.saturating_sub(2);
                    return Some((item, base_indent, loc));
                }
                if let Some(result) = find_block_scalar_in_node(item, parser_line, idx) {
                    return Some(result);
                }
            }
            None
        }
        Node::Scalar { .. } | Node::Alias { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use rlsp_yaml_parser::Span;
    use rlsp_yaml_parser::node::Node;
    use rstest::rstest;
    use tower_lsp::lsp_types::{Position, TextEdit};

    use crate::editing::formatter::YamlFormatOptions;
    use crate::parser::{parse_yaml, parse_yaml_with_limit};
    use crate::test_utils::{parse_docs, test_uri};

    use super::super::test_helpers::{apply_block_scalar_edit, apply_text_edit};
    use super::super::{CodeAction, CodeActionKind};
    use super::{CHANGES_DOCUMENT_REASON, string_to_block_scalar};

    fn count(haystack: &str, needle: &str) -> usize {
        let mut count = 0;
        let mut start = 0;
        while let Some(pos) = haystack[start..].find(needle) {
            count += 1;
            start += pos + needle.len();
        }
        count
    }

    fn actions_for(yaml: &str) -> Vec<CodeAction> {
        actions_with_text(yaml, yaml, 0)
    }

    fn apply_folded_edit(yaml: &str) -> (String, tower_lsp::lsp_types::TextEdit) {
        use crate::editing::code_actions::code_actions;
        use tower_lsp::lsp_types::Range;
        let docs = parse_docs(yaml);
        let cursor = Range::new(Position::new(0, 0), Position::new(0, 0));
        let all_actions = code_actions(
            &docs,
            yaml,
            cursor,
            &[],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = all_actions
            .iter()
            .find(|a| a.title.contains("folded"))
            .expect("expected folded action");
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

    // Group 1 — Vec return: two actions are produced

    #[test]
    fn returns_two_actions_for_qualifying_scalar() {
        let text = "key: \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\n";
        let actions = actions_for(text);
        assert_eq!(
            actions.len(),
            2,
            "expected two actions for qualifying scalar: {actions:?}"
        );
    }

    #[test]
    fn first_action_title_is_literal() {
        let text = "key: \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\n";
        let actions = actions_for(text);
        assert_eq!(
            actions[0].title, "Convert to block scalar (literal)",
            "first action must be literal"
        );
    }

    #[test]
    fn second_action_title_is_folded() {
        let text = "key: \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\n";
        let actions = actions_for(text);
        assert_eq!(
            actions[1].title, "Convert to block scalar (folded)",
            "second action must be folded"
        );
    }

    #[test]
    fn literal_action_new_text_starts_with_pipe() {
        let text = "key: \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\n";
        let actions = actions_for(text);
        let new_text = actions[0].edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()][0]
            .new_text
            .clone();
        assert!(
            new_text.starts_with('|'),
            "literal action new_text must start with '|': {new_text:?}"
        );
    }

    #[test]
    fn folded_action_new_text_starts_with_gt() {
        let text = "key: \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\n";
        let actions = actions_for(text);
        let new_text = actions[1].edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()][0]
            .new_text
            .clone();
        assert!(
            new_text.starts_with('>'),
            "folded action new_text must start with '>': {new_text:?}"
        );
    }

    // Group 2 — Existing inline tests updated to also assert folded sibling exists

    // Pattern C (kept inline): column-exact range assertion — edit.range.end.character must equal
    // the end of the full line, because the edit replaces the trailing comment together with the
    // scalar and the header carries the comment. The fixture format has no range-structure field.
    #[test]
    fn should_preserve_trailing_comment_when_converting_to_block_scalar() {
        let text = "description: \"this is a long string that exceeds forty chars\"  # keep me\n";
        let (result, edit) = apply_block_scalar_edit(text, 0);
        let line_end_col = text.trim_end().len();
        assert_eq!(
            edit.range.end.character as usize, line_end_col,
            "edit end column must equal the end of the line: range={:?}",
            edit.range
        );
        assert_eq!(
            count(&edit.new_text, "# keep me"),
            1,
            "new_text must carry the trailing comment on the header: {:?}",
            edit.new_text
        );
        assert!(
            edit.new_text.starts_with("|- # keep me\n"),
            "the comment must be on the header line: {:?}",
            edit.new_text
        );
        assert_eq!(
            count(&result, "# keep me"),
            1,
            "trailing comment must survive exactly once in the final edited text: {result:?}"
        );
        // folded sibling must also exist
        let actions = actions_for(text);
        assert!(
            actions.iter().any(|a| a.title.contains("folded")),
            "folded action must also be present: {actions:?}"
        );
    }

    // The edit range covers only the scalar token (not the preceding anchor/tag prefix).
    // The fix clears properties from the cloned node before formatting, so new_text
    // contains zero occurrences — the source buffer preserves the single occurrence.
    // The final document (source + new_text splice) therefore contains exactly one occurrence.

    #[test]
    fn new_text_does_not_duplicate_anchor() {
        let text = "description: &myanchor \"this is a long string that exceeds forty chars\"\n";
        let (result, edit) = apply_block_scalar_edit(text, 0);
        assert_eq!(
            count(&edit.new_text, "&myanchor"),
            0,
            "new_text must not contain the anchor (source buffer preserves it): {:?}",
            edit.new_text
        );
        assert_eq!(
            count(&result, "&myanchor"),
            1,
            "final document must contain the anchor exactly once: {result:?}"
        );
        let actions = actions_for(text);
        assert!(
            actions.iter().any(|a| a.title.contains("folded")),
            "folded action must also be present: {actions:?}"
        );
    }

    #[test]
    fn new_text_does_not_duplicate_user_tag() {
        let text = "description: !mytag \"this is a long string that exceeds forty chars\"\n";
        let (result, edit) = apply_block_scalar_edit(text, 0);
        assert_eq!(
            count(&edit.new_text, "!mytag"),
            0,
            "new_text must not contain the user tag (source buffer preserves it): {:?}",
            edit.new_text
        );
        assert_eq!(
            count(&result, "!mytag"),
            1,
            "final document must contain the user tag exactly once: {result:?}"
        );
        let actions = actions_for(text);
        assert!(
            actions.iter().any(|a| a.title.contains("folded")),
            "folded action must also be present: {actions:?}"
        );
    }

    #[test]
    fn new_text_does_not_duplicate_anchor_or_tag_when_both_present() {
        let text = "description: &a !mytag \"this is a long string that exceeds forty chars\"\n";
        let (result, edit) = apply_block_scalar_edit(text, 0);
        assert_eq!(
            count(&edit.new_text, "&a"),
            0,
            "new_text must not contain the anchor (source buffer preserves it): {:?}",
            edit.new_text
        );
        assert_eq!(
            count(&edit.new_text, "!mytag"),
            0,
            "new_text must not contain the user tag (source buffer preserves it): {:?}",
            edit.new_text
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
        let actions = actions_for(text);
        assert!(
            actions.iter().any(|a| a.title.contains("folded")),
            "folded action must also be present: {actions:?}"
        );
    }

    // Group 3 — Folded action edit correctness

    #[test]
    fn folded_action_does_not_duplicate_anchor() {
        let text = "description: &myanchor \"this is a long string that exceeds forty chars\"\n";
        let (result, edit) = apply_folded_edit(text);
        assert_eq!(
            count(&edit.new_text, "&myanchor"),
            0,
            "folded new_text must not contain the anchor (source buffer preserves it): {:?}",
            edit.new_text
        );
        assert_eq!(
            count(&result, "&myanchor"),
            1,
            "final document must contain the anchor exactly once: {result:?}"
        );
    }

    #[test]
    fn folded_action_does_not_duplicate_user_tag() {
        let text = "description: !mytag \"this is a long string that exceeds forty chars\"\n";
        let (result, edit) = apply_folded_edit(text);
        assert_eq!(
            count(&edit.new_text, "!mytag"),
            0,
            "folded new_text must not contain the user tag (source buffer preserves it): {:?}",
            edit.new_text
        );
        assert_eq!(
            count(&result, "!mytag"),
            1,
            "final document must contain the user tag exactly once: {result:?}"
        );
    }

    #[test]
    fn folded_action_edit_range_end_column_is_exact() {
        let text = "description: \"this is a long string that exceeds forty chars\"  # keep me\n";
        let (_, edit) = apply_folded_edit(text);
        let line_end_col = text.trim_end().len();
        assert_eq!(
            edit.range.end.character as usize, line_end_col,
            "folded edit end column must equal the end of the line, which holds the trailing comment: range={:?}",
            edit.range
        );
    }

    // Group 4 — Empty Vec when no candidate (regression guard)

    #[test]
    fn returns_empty_vec_for_short_scalar() {
        let text = "key: \"short\"\n";
        let actions = actions_for(text);
        assert!(
            actions.is_empty(),
            "expected empty Vec for short scalar, got: {actions:?}"
        );
    }

    #[test]
    fn returns_empty_vec_for_already_literal_scalar() {
        let text = "key: |\n  aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n";
        let actions = actions_for(text);
        assert!(
            actions.is_empty(),
            "expected empty Vec for already-literal scalar, got: {actions:?}"
        );
    }

    #[rstest]
    #[case::next_key_follows(
        "description: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n  bbbb\nother: 1\n"
    )]
    #[case::blank_line_follows(
        "description: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n  bbbb\n\nother: 1\n"
    )]
    #[case::end_of_input_without_newline(
        "description: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n  bbbb"
    )]
    fn multiline_plain_edit_range_ends_at_last_content_byte(#[case] text: &str) {
        let actions = actions_for(text);
        let edit = &actions[0].edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()][0];
        assert_eq!(edit.range.end, Position::new(1, 6));
    }

    // ---- Comments around the converted scalar ----

    const LONG_TEXT: &str = "this is a long string that exceeds forty chars";

    fn scalar_values(yaml: &str) -> Vec<String> {
        fn collect(node: &Node<Span>, out: &mut Vec<String>) {
            match node {
                Node::Scalar { value, .. } => out.push(value.clone()),
                Node::Alias { .. } => {}
                Node::Mapping { entries, .. } => {
                    for (key, value) in entries {
                        collect(key, out);
                        collect(value, out);
                    }
                }
                Node::Sequence { items, .. } => {
                    for item in items {
                        collect(item, out);
                    }
                }
            }
        }
        let mut out = Vec::new();
        for doc in rlsp_yaml_parser::load(yaml).expect("test input must parse") {
            collect(&doc.root, &mut out);
        }
        out
    }

    /// The text after applying the action named `kind` ("literal" or "folded")
    /// for the scalar on `line`, and the action's edit.
    fn apply_action(yaml: &str, line: usize, kind: &str) -> (String, TextEdit) {
        let docs = parse_docs(yaml);
        let actions = string_to_block_scalar(
            &docs,
            yaml,
            line,
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions
            .iter()
            .find(|a| a.title.contains(kind))
            .expect("expected the block scalar action");
        let edit = action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()][0].clone();
        (apply_text_edit(yaml, &edit), edit)
    }

    // The comment after the scalar moves to the header line of the block scalar:
    // left behind, it would be part of the value.  A comment above the scalar's
    // line is not part of the edit.
    #[rstest]
    #[case::double_quoted(format!("a: \"{LONG_TEXT}\" # c\n"), 0, LONG_TEXT)]
    #[case::plain(format!("a: {LONG_TEXT} # c\n"), 0, LONG_TEXT)]
    #[case::sequence_item(format!("- \"{LONG_TEXT}\" # c\n"), 0, LONG_TEXT)]
    #[case::with_anchor(format!("a: &x \"{LONG_TEXT}\" # c\n"), 0, LONG_TEXT)]
    #[case::nested_key(format!("x:\n  a: \"{LONG_TEXT}\" # c\n"), 1, LONG_TEXT)]
    #[case::tab_before_comment(format!("a: \"{LONG_TEXT}\"\t# c\n"), 0, LONG_TEXT)]
    #[case::trailing_spaces_after_comment(format!("a: \"{LONG_TEXT}\" # c   \n"), 0, LONG_TEXT)]
    #[case::leading_comment_above(format!("# lead\na: \"{LONG_TEXT}\" # c\n"), 1, LONG_TEXT)]
    #[case::crlf_buffer(format!("a: \"{LONG_TEXT}\" # c\r\nb: 1\r\n"), 0, LONG_TEXT)]
    #[case::multiline_plain(
        "a: this is a long string that\n  exceeds forty chars # c\nb: 1\n".to_string(),
        0,
        LONG_TEXT
    )]
    #[case::emoji_in_key(format!("\u{1F600}: \"{LONG_TEXT}\" # c\n"), 0, LONG_TEXT)]
    #[case::emoji_in_scalar(
        "a: \"this is a long \u{1F600} string that exceeds forty chars\" # c\n".to_string(),
        0,
        "this is a long \u{1F600} string that exceeds forty chars"
    )]
    #[case::emoji_before_the_scalar_on_the_line(
        format!("a: \"\u{1F600}{LONG_TEXT}\" # c\n"),
        0,
        &format!("\u{1F600}{LONG_TEXT}")
    )]
    #[case::emoji_everywhere(
        "\u{1F600}: \"this is a long \u{1F600} string that exceeds forty chars\" # c\n".to_string(),
        0,
        "this is a long \u{1F600} string that exceeds forty chars"
    )]
    fn converting_moves_the_trailing_comment_to_the_header(
        #[case] yaml: String,
        #[case] line: usize,
        #[case] text: &str,
        #[values("literal", "folded")] kind: &str,
    ) {
        let (result, edit) = apply_action(&yaml, line, kind);
        assert_eq!(count(&result, "# c"), 1, "one comment: {result:?}");
        let comment_line = result
            .lines()
            .find(|l| l.contains("# c"))
            .expect("the comment is in the result");
        assert!(
            comment_line.contains("|- # c") || comment_line.contains(">- # c"),
            "the comment must be on the header line: {result:?}"
        );
        assert!(
            !edit.new_text.contains("# lead"),
            "new_text must not carry the leading comment: {:?}",
            edit.new_text
        );
        assert!(scalar_values(&yaml).iter().any(|v| v == text), "{yaml:?}");
        assert_eq!(
            scalar_values(&result),
            scalar_values(&yaml),
            "the value must not change: {result:?}"
        );
    }

    // The edit replaces only the line of the scalar: the lines around it, and the
    // text after a multi-line quoted scalar's last line, stay as they are.
    #[test]
    fn converting_replaces_nothing_beyond_the_scalar_and_its_comment() {
        let yaml = format!("before: 1 # keep\na: \"{LONG_TEXT}\" # c\nafter: 2 # keep\n");
        let (result, _) = apply_action(&yaml, 1, "literal");
        assert!(
            result.starts_with("before: 1 # keep\na: |- # c\n"),
            "{result:?}"
        );
        assert!(result.ends_with("\nafter: 2 # keep\n"), "{result:?}");
    }

    // ---- Blanks after the converted scalar ----

    /// Applies the action named `kind` for the scalar on `line` of `yaml` and
    /// checks what every conversion keeps: the values, the comments, no blank
    /// at the end of a line, and `tail` (the line break after the scalar and
    /// everything behind it) byte for byte.
    fn assert_converted(yaml: &str, line: usize, kind: &str, tail: &str) -> (String, TextEdit) {
        assert!(
            yaml.ends_with(tail),
            "the tail must end the input: {yaml:?}"
        );
        let (result, edit) = apply_action(yaml, line, kind);
        assert_eq!(
            scalar_values(&result),
            scalar_values(yaml),
            "values: {result:?}"
        );
        assert_eq!(count(&result, "# c"), count(yaml, "# c"), "{result:?}");
        assert!(result.ends_with(tail), "tail: {result:?}");
        // A line that ends in blanks is one of the input's own, or the header
        // line, which carries the comment as it was written.
        let source_lines: Vec<&str> = yaml.split(['\n', '\r']).collect();
        assert!(
            result.split(['\n', '\r']).all(|l| {
                !l.ends_with([' ', '\t']) || source_lines.contains(&l) || l.contains("# c")
            }),
            "no new line may end in a blank: {result:?}"
        );
        assert!(
            !edit.new_text.ends_with(['\n', '\r']),
            "new_text must not end in a line break: {:?}",
            edit.new_text
        );
        (result, edit)
    }

    // Blanks after the scalar, with or without a comment of its own, are not part
    // of the value: left behind they would end the last line of the block scalar.
    #[rstest]
    #[case::double_quoted_one_space(format!("a: \"{LONG_TEXT}\" \nb: 1\n"), 0, "\nb: 1\n")]
    #[case::double_quoted_many_spaces(format!("a: \"{LONG_TEXT}\"     \nb: 1\n"), 0, "\nb: 1\n")]
    #[case::single_quoted(format!("a: '{LONG_TEXT}'  \nb: 1\n"), 0, "\nb: 1\n")]
    #[case::plain(format!("a: {LONG_TEXT}  \nb: 1\n"), 0, "\nb: 1\n")]
    #[case::tab(format!("a: \"{LONG_TEXT}\"\t\nb: 1\n"), 0, "\nb: 1\n")]
    #[case::mixed_space_and_tab(format!("a: \"{LONG_TEXT}\" \t \t\nb: 1\n"), 0, "\nb: 1\n")]
    #[case::sequence_item(format!("- \"{LONG_TEXT}\"  \n- x\n"), 0, "\n- x\n")]
    #[case::nested_key(format!("x:\n  a: \"{LONG_TEXT}\"  \n  b: 1\n"), 1, "\n  b: 1\n")]
    #[case::before_a_blank_line(format!("a: \"{LONG_TEXT}\"  \n\nb: 1\n"), 0, "\n\nb: 1\n")]
    #[case::before_a_comment_line(
        format!("a: \"{LONG_TEXT}\"  \n# next\nb: 1\n"),
        0,
        "\n# next\nb: 1\n"
    )]
    #[case::crlf(format!("a: \"{LONG_TEXT}\"  \r\nb: 1\r\n"), 0, "\r\nb: 1\r\n")]
    #[case::lone_cr(format!("a: \"{LONG_TEXT}\"  \rb: 1\r"), 0, "\rb: 1\r")]
    #[case::second_line_crlf(
        format!("x: 1\r\na: \"{LONG_TEXT}\"  \r\nb: 1\r\n"),
        1,
        "\r\nb: 1\r\n"
    )]
    #[case::second_line_lone_cr(format!("x: 1\ra: \"{LONG_TEXT}\"  \rb: 1\r"), 1, "\rb: 1\r")]
    #[case::end_of_input(format!("a: \"{LONG_TEXT}\"  "), 0, "")]
    #[case::plain_end_of_input(format!("a: {LONG_TEXT}  "), 0, "")]
    #[case::comment_many_blanks(format!("a: \"{LONG_TEXT}\"     # c\nb: 1\n"), 0, "\nb: 1\n")]
    #[case::comment_mixed_blanks(
        format!("a: \"{LONG_TEXT}\" \t # c   \nb: 1\n"),
        0,
        "\nb: 1\n"
    )]
    #[case::comment_single_quoted(format!("a: '{LONG_TEXT}'  # c  \nb: 1\n"), 0, "\nb: 1\n")]
    #[case::comment_plain(format!("a: {LONG_TEXT}  # c  \nb: 1\n"), 0, "\nb: 1\n")]
    #[case::comment_sequence_item(format!("- \"{LONG_TEXT}\"  # c  \n- x\n"), 0, "\n- x\n")]
    #[case::comment_end_of_input(format!("a: \"{LONG_TEXT}\"  # c  "), 0, "")]
    #[case::comment_lone_cr(format!("a: \"{LONG_TEXT}\"  # c  \rb: 1\r"), 0, "\rb: 1\r")]
    #[case::neighbours_keep_their_blanks(
        format!("before: 1  # keep  \na: \"{LONG_TEXT}\"   \nafter: 2  # keep  \n"),
        1,
        "\nafter: 2  # keep  \n"
    )]
    fn converting_drops_the_blanks_after_the_scalar(
        #[case] yaml: String,
        #[case] line: usize,
        #[case] tail: &str,
        #[values("literal", "folded")] kind: &str,
    ) {
        let (result, _) = assert_converted(&yaml, line, kind, tail);
        if yaml.contains("before: 1") {
            assert!(result.starts_with("before: 1  # keep  \na: "), "{result:?}");
        }
    }

    // The next key keeps its own line and its data after a multi-line scalar.
    #[rstest]
    #[case::double_quoted(
        "a: \"this is a long string\n  that exceeds forty chars\"\nb: 1\n",
        0,
        "\nb: 1\n"
    )]
    #[case::blanks(
        "a: \"this is a long string\n  that exceeds forty chars\"  \nb: 1\n",
        0,
        "\nb: 1\n"
    )]
    #[case::blanks_and_comment(
        "a: \"this is a long string\n  that exceeds forty chars\"  # c\nb: 1\n",
        0,
        "\nb: 1\n"
    )]
    #[case::single_quoted(
        "a: 'this is a long string\n  that exceeds forty chars'  \nb: 1\n",
        0,
        "\nb: 1\n"
    )]
    #[case::three_lines(
        "a: \"this is a long\n  string that exceeds\n  forty chars\"  \nb: 1\n",
        0,
        "\nb: 1\n"
    )]
    #[case::escaped_line_break(
        "a: \"this is a long string \\\n  that exceeds forty chars\"  \nb: 1\n",
        0,
        "\nb: 1\n"
    )]
    #[case::blank_line_inside(
        "a: \"first line is long enough for forty\n\n  second\"  \nb: 1\n",
        0,
        "\nb: 1\n"
    )]
    #[case::sequence_item(
        "- \"this is a long string\n  that exceeds forty chars\"  \n- x\n",
        0,
        "\n- x\n"
    )]
    #[case::nested(
        "x:\n  a: \"this is a long string\n    that exceeds forty chars\"  \ny: 1\n",
        1,
        "\ny: 1\n"
    )]
    #[case::crlf(
        "a: \"this is a long string\r\n  that exceeds forty chars\"  \r\nb: 1\r\n",
        0,
        "\r\nb: 1\r\n"
    )]
    #[case::lone_cr(
        "a: \"this is a long string\r  that exceeds forty chars\"  \rb: 1\r",
        0,
        "\rb: 1\r"
    )]
    #[case::end_of_input("a: \"this is a long string\n  that exceeds forty chars\"  ", 0, "")]
    #[case::anchor(
        "a: &x \"this is a long string\n  that exceeds forty chars\"  \nb: 1\n",
        0,
        "\nb: 1\n"
    )]
    #[case::plain(
        "a: this is a long string that\n  exceeds forty chars  \nb: 1\n",
        0,
        "\nb: 1\n"
    )]
    #[case::plain_comment(
        "a: this is a long string that\n  exceeds forty chars  # c\nb: 1\n",
        0,
        "\nb: 1\n"
    )]
    #[case::plain_crlf(
        "a: this is a long string that\r\n  exceeds forty chars  \r\nb: 1\r\n",
        0,
        "\r\nb: 1\r\n"
    )]
    #[case::plain_end_of_input("a: this is a long string that\n  exceeds forty chars  ", 0, "")]
    fn converting_a_multiline_scalar_keeps_the_next_key_on_its_own_line(
        #[case] yaml: &str,
        #[case] line: usize,
        #[case] tail: &str,
        #[values("literal", "folded")] kind: &str,
    ) {
        assert_converted(yaml, line, kind, tail);
    }

    // The anchor and the tag stay in front of the header.
    #[rstest]
    #[case::anchor(format!("a: &x \"{LONG_TEXT}\"  \nb: 1\n"), "a: &x ")]
    #[case::tag(format!("a: !custom \"{LONG_TEXT}\"  \nb: 1\n"), "a: !custom ")]
    #[case::anchor_tag_and_comment(
        format!("a: &x !custom \"{LONG_TEXT}\"   # c\nb: 1\n"),
        "a: &x !custom "
    )]
    #[case::multiline_anchor(
        "a: &x \"this is a long string\n  that exceeds forty chars\"  \nb: 1\n".to_string(),
        "a: &x "
    )]
    fn converting_keeps_the_properties_in_front_of_the_header(
        #[case] yaml: String,
        #[case] prefix: &str,
        #[values("literal", "folded")] kind: &str,
    ) {
        let (result, _) = assert_converted(&yaml, 0, kind, "\nb: 1\n");
        let rest = result.strip_prefix(prefix).expect("the properties stay");
        assert!(rest.starts_with(['|', '>']), "{result:?}");
    }

    // The edit ends at the end of the line, counted in code points.
    #[rstest]
    #[case::emoji_in_key(format!("\u{1F600}: \"{LONG_TEXT}\"  \nb: 1\n"), 0)]
    #[case::emoji_in_scalar(
        "a: \"this is a long \u{1F600} string that exceeds forty chars\"  \nb: 1\n".to_string(),
        0
    )]
    #[case::bmp_non_ascii_key(
        format!("\u{43A}\u{43B}\u{44E}\u{447}: \"{LONG_TEXT}\"  # c\nb: 1\n"),
        0
    )]
    #[case::emoji_in_comment(format!("a: \"{LONG_TEXT}\"  # \u{1F600}\nb: 1\n"), 0)]
    fn converting_ends_the_edit_at_the_end_of_the_line_in_code_points(
        #[case] yaml: String,
        #[case] line: usize,
        #[values("literal", "folded")] kind: &str,
    ) {
        let (_, edit) = apply_action(&yaml, line, kind);
        let line_text = yaml.split('\n').nth(line).expect("the line exists");
        assert_eq!(edit.range.end.line as usize, line);
        assert_eq!(
            edit.range.end.character as usize,
            line_text.chars().count(),
            "{edit:?}"
        );
    }

    #[rstest]
    fn converting_a_multiline_scalar_ends_the_edit_on_its_last_line_in_code_points(
        #[values("literal", "folded")] kind: &str,
    ) {
        let yaml = "a: \"this is a long string\n  \u{1F600} that exceeds forty chars\"  \nb: 1\n";
        let (_, edit) = assert_converted(yaml, 0, kind, "\nb: 1\n");
        assert_eq!(edit.range.end, Position::new(1, 31), "{edit:?}");
    }

    // ---- The header keeps the end of the value ----

    /// A text long enough for the action.
    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn actions_with_options(yaml: &str, options: &YamlFormatOptions) -> Vec<CodeAction> {
        string_to_block_scalar(&parse_yaml(yaml).documents, yaml, 0, &test_uri(), options)
    }

    fn new_text_of(action: &CodeAction) -> &str {
        &action
            .edit
            .as_ref()
            .expect("the action has an edit")
            .changes
            .as_ref()
            .unwrap()[&test_uri()][0]
            .new_text
    }

    /// Checks that both actions are offered for line 0 of `yaml`, and that
    /// each is disabled for `reason` and has no edit.
    fn assert_both_disabled(actions: &[CodeAction], reason: &str) {
        let titles: Vec<&str> = actions.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Convert to block scalar (literal)",
                "Convert to block scalar (folded)"
            ]
        );
        for action in actions {
            assert_eq!(
                action.disabled.as_ref().map(|d| d.reason.as_str()),
                Some(reason),
                "{action:?}"
            );
            assert_eq!(action.edit, None, "{action:?}");
            assert_eq!(action.kind, Some(CodeActionKind::REFACTOR_REWRITE));
        }
    }

    // YAML 1.2.2 §8.1.1.2: with strip chomping (`-`) the final line break is
    // not content; with clip chomping (no indicator) it is.
    #[rstest]
    #[case::no_line_break_at_the_end(format!("k: \"{A}\"\nm: 1\n"), "|-\n", ">-\n")]
    #[case::one_line_break_at_the_end(format!("k: \"{A}\\n\"\nm: 1\n"), "|\n", ">\n")]
    #[case::a_line_break_inside_only(format!("k: \"{A}\\nb\"\nm: 1\n"), "|-\n", ">-\n")]
    fn the_header_follows_the_end_of_the_value(
        #[case] yaml: String,
        #[case] literal: &str,
        #[case] folded: &str,
    ) {
        let actions = actions_with_options(&yaml, &YamlFormatOptions::default());

        assert_eq!(actions.len(), 2, "{actions:?}");
        assert!(new_text_of(&actions[0]).starts_with(literal), "{actions:?}");
        assert!(new_text_of(&actions[1]).starts_with(folded), "{actions:?}");
        for kind in ["literal", "folded"] {
            let (result, _) = apply_action(&yaml, 0, kind);
            assert_eq!(scalar_values(&result), scalar_values(&yaml), "{result:?}");
        }
    }

    // The text after the edit would not load to the same data and comments:
    // the comment line below would be content, the formatter prints no blank
    // line at the end of a block scalar, a block scalar holds no carriage
    // return and no byte order mark.
    #[rstest]
    #[case::an_indented_comment_line_below(format!("k: \"{A}\"\n  # note\nm: 1\n"))]
    #[case::two_line_breaks_at_the_end(format!("k: \"{A}\\n\\n\"\nm: 1\n"))]
    #[case::a_carriage_return_in_the_value(format!("k: \"{A}\\rb\"\n"))]
    #[case::a_byte_order_mark_in_the_value(format!("k: \"{A}\\uFEFFb\"\n"))]
    fn an_edit_that_would_change_the_document_is_offered_disabled(#[case] yaml: String) {
        let actions = actions_with_options(&yaml, &YamlFormatOptions::default());

        assert_both_disabled(&actions, CHANGES_DOCUMENT_REASON);
    }

    // A line of spaces and a line that starts with a tab are content of a
    // block scalar: the action writes them, also below a sequence item, where
    // the block text is indented further.
    #[rstest]
    #[case::a_line_of_spaces_at_the_end(format!("k: \"{A}\\n   \"\n"), "|-\n  {A}\n     ")]
    #[case::a_line_of_one_space_inside(
        format!("a: \"{A}\\n \\nb\"\nb: 1\n"),
        "|-\n  {A}\n   \n  b"
    )]
    #[case::a_line_of_spaces_first(format!("a: \"  \\n{A}\\n\"\n"), "|2\n    \n  {A}")]
    #[case::a_tab_line_first(format!("a: \"\\t\\n{A}\\n\"\n"), "|\n  \t\n  {A}")]
    #[case::a_line_of_spaces_in_a_sequence_item(
        format!("- k: \"{A}\\n  \\nb\\n\"\n"),
        "|\n    {A}\n      \n    b"
    )]
    fn a_value_with_a_line_of_white_space_becomes_a_block_scalar(
        #[case] yaml: String,
        #[case] literal: &str,
    ) {
        let actions = actions_with_options(&yaml, &YamlFormatOptions::default());

        assert_eq!(actions.len(), 2, "{actions:?}");
        assert_eq!(new_text_of(&actions[0]), literal.replace("{A}", A));
        for action in &actions {
            let edit = &action
                .edit
                .as_ref()
                .expect("an edit")
                .changes
                .as_ref()
                .unwrap()[&test_uri()][0];
            let result = apply_text_edit(&yaml, edit);
            assert_eq!(scalar_values(&result), scalar_values(&yaml), "{result:?}");
        }
    }

    // The text after the edit is loaded with the nesting limit of the options.
    // A text that does not load within it shows nothing, so no edit is offered.
    #[test]
    fn a_document_deeper_than_the_nesting_limit_is_offered_disabled() {
        let yaml = format!("k: \"{A}\"\nx:\n  y:\n    z: 1\n");
        let limit = (1..64)
            .find(|&limit| parse_yaml_with_limit(&yaml, limit).diagnostics.is_empty())
            .expect("the text loads within some limit");
        let with_limit = |max_nesting_depth| YamlFormatOptions {
            max_nesting_depth,
            ..YamlFormatOptions::default()
        };

        let at_the_limit = actions_with_options(&yaml, &with_limit(limit));
        assert!(new_text_of(&at_the_limit[0]).starts_with("|-\n"));
        assert!(new_text_of(&at_the_limit[1]).starts_with(">-\n"));
        let above_the_limit = actions_with_options(&yaml, &with_limit(limit + 1));
        assert!(new_text_of(&above_the_limit[0]).starts_with("|-\n"));
        assert_both_disabled(
            &actions_with_options(&yaml, &with_limit(limit - 1)),
            CHANGES_DOCUMENT_REASON,
        );
    }

    // Aliases are compared by name and never expanded: a document whose
    // aliases would expand to a huge tree still gets the action.
    #[rstest]
    #[case::one_alias(format!("k: &a \"{A}\"\nm: *a\n"))]
    #[case::aliases_of_aliases(
        std::iter::once(format!("k: &l0 \"{A}\"\n"))
            .chain((1..=9).map(|level| {
                let aliases = vec![format!("*l{}", level - 1); 9].join(", ");
                format!("l{level}: &l{level} [{aliases}]\n")
            }))
            .collect::<String>()
    )]
    fn a_document_with_aliases_gets_the_action(#[case] yaml: String) {
        let actions = actions_with_options(&yaml, &YamlFormatOptions::default());

        assert_eq!(actions.len(), 2, "{actions:?}");
        assert!(new_text_of(&actions[0]).starts_with("|-\n"), "{actions:?}");
        assert!(new_text_of(&actions[1]).starts_with(">-\n"), "{actions:?}");
    }

    // Whatever the line breaks and a byte order mark at the start: an edit
    // that is offered keeps the values.
    #[rstest]
    #[case::crlf(format!("k: \"{A}\"\r\nm: 1\r\n"))]
    #[case::crlf_and_a_line_break_in_the_value(format!("k: \"{A}\\nb\"\r\nm: 1\r\n"))]
    #[case::byte_order_mark_at_the_start(format!("\u{FEFF}k: \"{A}\"\nm: 1\n"))]
    #[case::byte_order_mark_and_crlf(format!("\u{FEFF}k: \"{A}\"\r\nm: 1\r\n"))]
    #[case::end_of_input_after_the_scalar(format!("k: \"{A}\""))]
    #[case::end_of_input_and_a_line_break_in_the_value(format!("k: \"{A}\\n\""))]
    fn an_offered_edit_keeps_the_values(#[case] yaml: String) {
        let actions = actions_with_options(&yaml, &YamlFormatOptions::default());

        assert_eq!(actions.len(), 2, "{actions:?}");
        for action in &actions {
            let Some(edit) = &action.edit else {
                assert!(action.disabled.is_some(), "{action:?}");
                continue;
            };
            let edit = &edit.changes.as_ref().unwrap()[&test_uri()][0];
            let result = apply_text_edit(&yaml, edit);
            assert_eq!(scalar_values(&result), scalar_values(&yaml), "{result:?}");
        }
    }

    // Blanks inside the quotes are part of the value; the ones after the closing
    // quote are not.
    #[rstest]
    fn converting_keeps_the_blanks_inside_the_quotes(#[values("literal", "folded")] kind: &str) {
        let yaml = format!("a: \"{LONG_TEXT}   \"   \nb: 1\n");
        let (result, _) = apply_action(&yaml, 0, kind);
        let values = scalar_values(&result);
        assert!(values.contains(&format!("{LONG_TEXT}   ")), "{result:?}");
        assert!(result.ends_with("\nb: 1\n"), "{result:?}");
    }

    // An offset that is not on a char boundary, or past the end, builds no
    // position and moves no edit end: nothing is guessed.
    #[rstest]
    #[case::inside_a_char(1)]
    #[case::past_the_end(100)]
    fn offsets_off_the_text_build_no_position_and_move_no_end(#[case] offset: u32) {
        let text = "\u{E9}: 1  \n";
        let docs = parse_docs(text);
        assert_eq!(
            super::lsp_position(text, docs[0].line_index(), offset),
            None
        );
        assert_eq!(super::trailing_blanks_end(text, offset), offset);
    }

    #[test]
    fn trailing_blanks_end_stops_before_the_line_break() {
        let text = "a: x \t \r\nb: 1\n";
        assert_eq!(super::trailing_blanks_end(text, 4), 7);
        assert_eq!(super::trailing_blanks_end("a: x \rb", 4), 5);
        assert_eq!(super::trailing_blanks_end("a: x \u{A0}\n", 4), 4);
        assert_eq!(super::trailing_blanks_end("a: x # c\n", 4), 4);
    }

    // A no-break space after the scalar is content, not a blank.
    #[test]
    fn converting_does_not_treat_a_no_break_space_as_a_blank() {
        let yaml = format!("a: {LONG_TEXT}\u{A0}\nb: 1\n");
        let (result, _) = apply_action(&yaml, 0, "literal");
        assert!(
            scalar_values(&result)
                .iter()
                .any(|v| v.starts_with(LONG_TEXT) && v.contains('\u{A0}')),
            "{result:?}"
        );
        assert!(result.ends_with("\nb: 1\n"), "{result:?}");
    }

    // ---- A document and a text that disagree about the comment ----

    /// The actions for the scalar on `line` of `text`, with the document loaded
    /// from `docs_from`: the two differ only in a test.
    fn actions_with_text(docs_from: &str, text: &str, line: usize) -> Vec<CodeAction> {
        string_to_block_scalar(
            &parse_docs(docs_from),
            text,
            line,
            &test_uri(),
            &YamlFormatOptions::default(),
        )
    }

    // A comment the line of the text does not hold would stay behind the block
    // text, where it is content: no action is offered.  `after_scalar` is what
    // the text holds after the scalar; the document's comment is `# c`.
    #[rstest]
    #[case::different_comment(" # d\n")]
    #[case::comment_missing_in_text("\n")]
    #[case::comment_on_the_next_line("\n# c\n")]
    #[case::no_blank_before_the_comment("# c\n")]
    #[case::other_text_between_scalar_and_comment(" x # c\n")]
    #[case::longer_comment_in_text(" # c d\n")]
    #[case::no_break_space_before_the_comment("\u{A0}# c\n")]
    #[case::crlf_before_the_comment("\r\n# c\r\n")]
    #[case::lone_cr_before_the_comment("\r# c\r")]
    #[case::text_ends_at_the_scalar("")]
    fn no_action_when_the_comment_is_not_on_the_scalars_line_of_the_text(
        #[case] after_scalar: &str,
    ) {
        let value = "a".repeat(40);
        let text = format!("k: {value}{after_scalar}");
        let actions = actions_with_text(&format!("k: {value} # c\n"), &text, 0);
        assert!(actions.is_empty(), "{text:?}");
    }

    #[test]
    fn no_action_when_the_comment_in_text_is_shorter_than_the_documents() {
        let value = "a".repeat(40);
        let actions = actions_with_text(
            &format!("k: {value} # cd\n"),
            &format!("k: {value} # c\n"),
            0,
        );
        assert!(actions.is_empty());
    }

    #[rstest]
    #[case::text_shorter_than_the_scalar_end("k: abc")]
    #[case::empty_text("")]
    fn no_action_when_the_text_ends_before_the_scalar(#[case] text: &str) {
        let value = "a".repeat(40);
        assert!(actions_with_text(&format!("k: {value} # c\n"), text, 0).is_empty());
    }

    #[rstest]
    #[case::multiline_plain("a: this is a long string that\n  exceeds forty chars # c\nb: 1\n", 0)]
    #[case::multiline_double_quoted(
        "a: \"this is a long string\n  that exceeds forty chars\" # c\nb: 1\n",
        0
    )]
    #[case::sequence_item(&format!("- \"{LONG_TEXT}\" # c\n"), 0)]
    #[case::nested_key(&format!("x:\n  a: \"{LONG_TEXT}\" # c\n"), 1)]
    #[case::single_quoted(&format!("a: '{LONG_TEXT}' # c\n"), 0)]
    fn no_action_for_a_different_comment_on_every_kind_of_scalar(
        #[case] docs_from: &str,
        #[case] line: usize,
    ) {
        let text = docs_from.replace("# c", "# d");
        assert!(
            actions_with_text(docs_from, &text, line).is_empty(),
            "{text:?}"
        );
    }

    // The guard comes before the check whether the header can carry the comment.
    #[test]
    fn no_action_for_a_different_comment_when_the_header_cannot_carry_it() {
        let docs_from = "a: \"this is a long string that\\n \\nexceeds forty chars\" # c\n";
        let text = docs_from.replace("# c", "# d");
        assert!(
            actions_with_text(docs_from, &text, 0).is_empty(),
            "{text:?}"
        );
    }

    // The scalar's end lies inside a character of the text: no position is
    // guessed, with a comment in the document or without.
    #[rstest]
    #[case::comment_in_the_document(" # c\n")]
    #[case::no_comment_in_the_document("\n")]
    fn no_action_when_the_scalar_end_lies_inside_a_char_of_the_text(#[case] after_value: &str) {
        let value = "a".repeat(40);
        let docs_from = format!("k: {value}{after_value}");
        let text = format!("k: {}\u{E9} # c\n", "a".repeat(39));
        assert!(
            actions_with_text(&docs_from, &text, 0).is_empty(),
            "{text:?}"
        );
    }

    // Text after a scalar without a comment in the document would stay behind
    // the block text as well.
    #[rstest]
    #[case::comment_in_text(" # d\n")]
    #[case::other_text(" x\n")]
    #[case::no_blank_before_the_comment("# d\n")]
    fn no_action_when_the_text_holds_more_than_the_document_after_the_scalar(
        #[case] after_scalar: &str,
    ) {
        let value = "a".repeat(40);
        let text = format!("k: {value}{after_scalar}");
        assert!(actions_with_text(&format!("k: {value}\n"), &text, 0).is_empty());
    }

    // The text ends right after the scalar: nothing follows it on the line.
    #[test]
    fn both_actions_are_offered_when_the_text_ends_at_the_scalar() {
        let text = format!("k: {}", "a".repeat(40));
        assert_eq!(actions_with_text(&text, &text, 0).len(), 2);
    }

    // Other blanks around the same comment are no disagreement.
    #[test]
    fn both_actions_are_offered_when_only_the_blanks_around_the_comment_differ() {
        let value = "a".repeat(40);
        let text = format!("k: {value} \t   # c  \n");
        let actions = actions_with_text(&format!("k: {value} # c\n"), &text, 0);
        assert_eq!(actions.len(), 2);
    }
}
