// SPDX-License-Identifier: MIT

//! Tab-to-spaces code action: replaces the tabs in the blanks at the start of
//! the cursor line.
//!
//! A tab in the indentation makes a document invalid (YAML 1.2.2 §6.1), so
//! the action must work on a text that does not load and has no AST: it reads
//! the raw text of the line.  Only the run of spaces and tabs at the start of
//! the line is in reach, where neither content nor a comment lies.  In a
//! document that loads, the action still compares what its edit loads to: a
//! tab after the indentation of a block scalar's line is content.

use tower_lsp::lsp_types::{CodeAction, CodeActionKind, Position, Range, TextEdit};

use rlsp_yaml_parser::{Document, LineBuffer, Span};

use crate::editing::formatter::YamlFormatOptions;

use super::same_data::keeps_data_and_comments;
use super::{BLANKS, disabled_action, make_action};

const TITLE: &str = "Convert tabs to spaces";

/// Why the action is offered disabled when the text after the edit would not
/// load to the same data and comments.
const CHANGES_DOCUMENT_REASON: &str =
    "Replacing the tabs would change the value or the comments of the document";

/// A byte order mark, which may start the text: no blank, and not replaced.
const BYTE_ORDER_MARK: char = '\u{FEFF}';

pub(super) fn tab_to_spaces(
    text: &str,
    docs: &[Document<Span>],
    line_idx: usize,
    uri: &tower_lsp::lsp_types::Url,
    options: &YamlFormatOptions,
) -> Option<CodeAction> {
    let mut lines = LineBuffer::new(text);
    let line = std::iter::from_fn(|| lines.consume_next()).nth(line_idx)?;
    // The mark takes one column and several bytes: the two are counted apart.
    let (mark_columns, after_mark) = match line.content.strip_prefix(BYTE_ORDER_MARK) {
        Some(rest) if line_idx == 0 => (1, rest),
        _ => (0, line.content),
    };
    let blanks =
        after_mark.get(..after_mark.len() - after_mark.trim_start_matches(BLANKS).len())?;
    if !blanks.contains('\t') {
        return None;
    }
    let new_text = blanks.replace('\t', "  ");

    // Blanks are one byte and one column each.
    let line_number = u32::try_from(line_idx).ok()?;
    let range = Range::new(
        Position::new(line_number, mark_columns),
        Position::new(
            line_number,
            mark_columns + u32::try_from(blanks.len()).ok()?,
        ),
    );
    // Without documents the text did not load, or holds none: nothing to
    // compare, and the tab may be what keeps it from loading.
    if !docs.is_empty() {
        let start = line.offset + line.content.len() - after_mark.len();
        let after = [
            text.get(..start)?,
            &new_text,
            text.get(start + blanks.len()..)?,
        ]
        .concat();
        if !keeps_data_and_comments(docs, text, &after, options.max_nesting_depth) {
            return Some(disabled_action(
                TITLE,
                CodeActionKind::QUICKFIX,
                CHANGES_DOCUMENT_REASON,
                None,
            ));
        }
    }

    Some(make_action(
        TITLE.to_string(),
        uri,
        vec![TextEdit { range, new_text }],
        CodeActionKind::QUICKFIX,
        None,
    ))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use tower_lsp::lsp_types::{CodeAction, CodeActionKind, Position, Range, TextEdit};

    use crate::editing::formatter::YamlFormatOptions;
    use crate::parser::{parse_yaml, parse_yaml_with_limit};
    use crate::test_utils::test_uri;

    use super::{CHANGES_DOCUMENT_REASON, tab_to_spaces};

    fn action_with_options(
        yaml: &str,
        line: usize,
        options: &YamlFormatOptions,
    ) -> Option<CodeAction> {
        tab_to_spaces(
            yaml,
            &parse_yaml(yaml).documents,
            line,
            &test_uri(),
            options,
        )
    }

    fn action_on(yaml: &str, line: usize) -> Option<CodeAction> {
        action_with_options(yaml, line, &YamlFormatOptions::default())
    }

    fn edit_of(action: &CodeAction) -> TextEdit {
        assert_eq!(action.disabled, None, "{action:?}");
        action
            .edit
            .as_ref()
            .expect("the action has an edit")
            .changes
            .as_ref()
            .unwrap()[&test_uri()][0]
            .clone()
    }

    fn assert_disabled(action: &CodeAction) {
        assert_eq!(
            action.disabled.as_ref().map(|d| d.reason.as_str()),
            Some(CHANGES_DOCUMENT_REASON),
            "{action:?}"
        );
        assert_eq!(action.edit, None, "{action:?}");
        assert_eq!(action.kind, Some(CodeActionKind::QUICKFIX));
        assert_eq!(action.title, "Convert tabs to spaces");
    }

    // The edit covers the blanks at the start of the line and nothing else;
    // each tab in them becomes two spaces.  `start` is the column after a byte
    // order mark, `blanks` the run as written.
    #[rstest]
    #[case::tab_in_the_indentation("k:\n\ta: 1\n", 1, 0, "\t")]
    #[case::tabs_and_spaces("k:\n \t \ta: 1\n", 1, 0, " \t \t")]
    #[case::a_tab_between_tokens_stays("k:\n\ta:\t1\n", 1, 0, "\t")]
    #[case::a_tab_in_a_comment_stays("\t# a\tb\nk: v\n", 0, 0, "\t")]
    #[case::a_tab_in_a_quoted_scalar_stays("k:\n\ta: \"b\tc\"\n", 1, 0, "\t")]
    #[case::crlf("k:\r\n\ta: 1\r\n", 1, 0, "\t")]
    #[case::lone_cr("k:\r\ta: 1\r", 1, 0, "\t")]
    #[case::end_of_input("k:\n\ta: 1", 1, 0, "\t")]
    #[case::a_line_of_blanks_only("k: v\n \t\nm: 1\n", 1, 0, " \t")]
    #[case::after_a_byte_order_mark("\u{FEFF}\tk: v\n", 0, 1, "\t")]
    #[case::non_ascii_after_the_blanks("k:\n\t\u{1F600}: \u{e9}\n", 1, 0, "\t")]
    fn the_edit_replaces_the_tabs_in_the_blanks_at_the_start_of_the_line(
        #[case] yaml: &str,
        #[case] line: u32,
        #[case] start: u32,
        #[case] blanks: &str,
    ) {
        let action = action_on(yaml, line as usize).expect("the action is offered");

        let width = u32::try_from(blanks.len()).unwrap();
        assert_eq!(
            edit_of(&action),
            TextEdit {
                range: Range::new(
                    Position::new(line, start),
                    Position::new(line, start + width)
                ),
                new_text: blanks.replace('\t', "  "),
            }
        );
        assert_eq!(action.kind, Some(CodeActionKind::QUICKFIX));
    }

    // A tab the action does not replace gives no action.
    #[rstest]
    #[case::no_tab("k: v\n", 0)]
    #[case::between_tokens("k:\tv\n", 0)]
    #[case::between_tokens_after_spaces("k:\n  a:\t1\n", 1)]
    #[case::in_a_flow_sequence("items: [a,\tb]\n", 0)]
    #[case::in_a_quoted_scalar("k: \"a\tb\"\n", 0)]
    #[case::in_a_plain_scalar("k: a\tb\n", 0)]
    #[case::in_a_comment("k: v #\tc\n", 0)]
    #[case::before_a_comment("k: v\t# c\n", 0)]
    #[case::inside_a_block_scalar_line("k: |\n  a\tb\n", 1)]
    #[case::at_the_end_of_the_line("k: v\t\n", 0)]
    #[case::on_another_line("k:\n\ta: 1\n", 0)]
    #[case::a_line_past_the_end("\tk: v\n", 5)]
    #[case::a_byte_order_mark_alone("\u{FEFF}", 0)]
    #[case::after_a_byte_order_mark_on_a_later_line("k: v\n\u{FEFF}\tm: 1\n", 1)]
    #[case::empty_text("", 0)]
    fn a_line_without_a_tab_in_its_leading_blanks_gets_no_action(
        #[case] yaml: &str,
        #[case] line: usize,
    ) {
        assert_eq!(action_on(yaml, line), None);
    }

    // In a document that loads, the action is enabled where the text after
    // the edit loads to the same data and comments.
    #[rstest]
    #[case::comment_line("\t# c\nk: v\n", 0)]
    #[case::comment_line_after_a_byte_order_mark("\u{FEFF}\t# c\nk: v\n", 0)]
    #[case::continuation_of_a_quoted_scalar("k: \"a\n \tb\"\n", 1)]
    #[case::continuation_of_a_plain_scalar("k: a\n \tb\n", 1)]
    #[case::before_a_flow_sequence("\t[a]\n", 0)]
    #[case::line_in_a_flow_sequence("k: [a,\n \tb]\n", 1)]
    #[case::blank_line_between_entries("k: v\n\t\nm: 1\n", 1)]
    fn a_tab_that_is_no_content_is_replaced_in_a_document_that_loads(
        #[case] yaml: &str,
        #[case] line: usize,
    ) {
        let before = parse_yaml(yaml);
        assert!(!before.documents.is_empty(), "the input loads: {yaml:?}");

        let action = action_on(yaml, line).expect("the action is offered");

        edit_of(&action);
    }

    // After the indentation of a block scalar's line a tab is content (YAML
    // 1.2.2 §8.1): the action does not change the line.
    #[rstest]
    #[case::literal("k: |\n  \ta\n", 1)]
    #[case::folded("k: >\n  a\n  \tb\n", 2)]
    #[case::literal_in_a_sequence("- |\n  a\n  \tb\n- c\n", 2)]
    fn a_tab_at_the_start_of_block_scalar_content_is_offered_disabled(
        #[case] yaml: &str,
        #[case] line: usize,
    ) {
        assert!(!parse_yaml(yaml).documents.is_empty(), "{yaml:?}");

        assert_disabled(&action_on(yaml, line).expect("the action is offered"));
    }

    // Decisions entry "The test for the disabled tab action pins an input that
    // loads only through a kept deviation": the line of a space and a tab
    // after the block scalar fits neither [167] `l-strip-empty` nor [169]
    // `l-trail-comments` (YAML 1.2.2 §8.1), and the parser skips it as a blank
    // line.  With spaces for the tab the line would be content of the block
    // scalar.
    #[test]
    fn an_edit_that_would_add_a_line_to_a_block_scalar_is_offered_disabled() {
        let yaml = "- |\n  a\n \t\n- b\n";
        assert!(!parse_yaml(yaml).documents.is_empty());

        assert_disabled(&action_on(yaml, 2).expect("the action is offered"));
    }

    // A tab in the indentation keeps the document from loading (YAML 1.2.2
    // §6.1): without an AST nothing is compared, and the action is offered.
    #[rstest]
    #[case::mapping("k:\n\ta: 1\n", 1)]
    #[case::sequence("k:\n\t- a\n", 1)]
    #[case::other_error_elsewhere("\tk: [1, 2\n", 0)]
    fn a_document_that_does_not_load_gets_the_action(#[case] yaml: &str, #[case] line: usize) {
        assert!(parse_yaml(yaml).documents.is_empty(), "{yaml:?}");

        let action = action_on(yaml, line).expect("the action is offered");

        assert_eq!(edit_of(&action).new_text, "  ");
    }

    // The text after the edit is loaded with the nesting limit of the options.
    // A text that does not load within it shows nothing, so no edit is offered.
    #[test]
    fn a_document_deeper_than_the_nesting_limit_is_offered_disabled() {
        let yaml = "\t# c\nx:\n  y:\n    z: 1\n";
        let limit = (1..64)
            .find(|&limit| parse_yaml_with_limit(yaml, limit).diagnostics.is_empty())
            .expect("the text loads within some limit");
        let with_limit = |max_nesting_depth| YamlFormatOptions {
            max_nesting_depth,
            ..YamlFormatOptions::default()
        };

        edit_of(&action_with_options(yaml, 0, &with_limit(limit)).expect("offered"));
        edit_of(&action_with_options(yaml, 0, &with_limit(limit + 1)).expect("offered"));
        assert_disabled(&action_with_options(yaml, 0, &with_limit(limit - 1)).expect("offered"));
    }
}
