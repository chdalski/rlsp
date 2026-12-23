// SPDX-License-Identifier: MIT

use tower_lsp::lsp_types::{CodeAction, Diagnostic};

use rlsp_yaml_parser::{Document, Span};

use crate::editing::formatter::YamlFormatOptions;
use crate::server::YamlVersion;
use crate::version_readings::{Difference, diverging};

use super::CheckedKeys;
use super::diagnosed_scalar::{DiagnosedScalar, FixContext, find_plain_scalar, title};
use super::mapping_key::MAKE_THE_KEY_TEXT;

/// The quick fixes of the `yaml11Boolean` hint and of the `schemaYaml11Boolean`
/// warning.  Both stand on a scalar the document reads as text, so a key gets
/// the one fix that keeps it text; the boolean in its place would be another
/// key.
pub(super) fn yaml11_bool_actions(
    docs: &[Document<Span>],
    text: &str,
    diag: &Diagnostic,
    uri: &tower_lsp::lsp_types::Url,
    options: &YamlFormatOptions,
    checked: &CheckedKeys,
) -> Vec<CodeAction> {
    let Some((found, boolean)) = find_yaml11_bool_scalar(docs, text, diag, checked) else {
        return vec![];
    };
    let cx = FixContext {
        text,
        diag,
        uri,
        options,
    };
    if found.is_a_key() {
        let quoted = format!("\"{}\"", found.value());
        return vec![found.quote_action(&title(MAKE_THE_KEY_TEXT, &quoted), &cx)];
    }
    vec![
        found.quote_action("Quote value", &cx),
        convert_to_boolean(&found, boolean, &cx),
    ]
}

/// The quick fix of `schemaYaml11BooleanType`: the boolean the schema wants,
/// on a key too.
pub(super) fn schema_yaml11_bool_type_actions(
    docs: &[Document<Span>],
    text: &str,
    diag: &Diagnostic,
    uri: &tower_lsp::lsp_types::Url,
    options: &YamlFormatOptions,
    checked: &CheckedKeys,
) -> Vec<CodeAction> {
    let Some((found, boolean)) = find_yaml11_bool_scalar(docs, text, diag, checked) else {
        return vec![];
    };
    let cx = FixContext {
        text,
        diag,
        uri,
        options,
    };
    vec![convert_to_boolean(&found, boolean, &cx)]
}

fn convert_to_boolean(
    found: &DiagnosedScalar<'_>,
    boolean: bool,
    cx: &FixContext<'_>,
) -> CodeAction {
    found.plain_action("Convert to boolean", &boolean.to_string(), cx)
}

/// The scalar that `diag` points at, with the boolean YAML 1.1 reads in it,
/// when the diagnostic's condition holds for it: a plain scalar without a
/// written tag, in a document read as YAML 1.2, that YAML 1.1 alone reads as a
/// boolean.
fn find_yaml11_bool_scalar<'a>(
    docs: &'a [Document<Span>],
    text: &str,
    diag: &Diagnostic,
    checked: &CheckedKeys,
) -> Option<(DiagnosedScalar<'a>, bool)> {
    let found = find_plain_scalar(
        docs,
        text,
        diag,
        |node| matches!(diverging(node), Some(Difference::BooleanInYaml11(_))),
        checked,
    )?;
    match diverging(found.node()) {
        Some(Difference::BooleanInYaml11(boolean)) if found.yaml_version() == YamlVersion::V1_2 => {
            Some((found, boolean))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use tower_lsp::lsp_types::{Diagnostic, NumberOrString, Position, Range};

    use super::super::code_actions;
    use super::super::diagnostic_code;
    use super::super::test_helpers::{
        apply_text_edit, apply_yaml11_bool_convert_edit, apply_yaml11_bool_quote_edit, docs_for,
        every_quote_setting, line_range, make_diagnostic, make_flow_diag,
    };
    use crate::editing::formatter::YamlFormatOptions;
    use crate::server::YamlVersion;
    use crate::test_utils::{parse_docs_as, test_uri};

    fn count(haystack: &str, needle: &str) -> usize {
        let mut count = 0;
        let mut start = 0;
        while let Some(pos) = haystack[start..].find(needle) {
            count += 1;
            start += pos + needle.len();
        }
        count
    }

    // The edit range covers only the scalar token (not the preceding anchor/tag prefix).
    // The fix clears properties from both cloned nodes before formatting, so new_text
    // contains zero occurrences — the source buffer preserves the single occurrence.
    // The final document therefore contains exactly one occurrence.

    #[test]
    fn yaml11_bool_quote_action_new_text_does_not_duplicate_anchor() {
        let text = "enabled: &myanchor yes\n";
        let diag = make_diagnostic(0, 19, 22, "yaml11Boolean");
        let (result, edit) = apply_yaml11_bool_quote_edit(text, diag);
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
    }

    #[test]
    fn yaml11_bool_convert_action_new_text_does_not_duplicate_anchor() {
        let text = "enabled: &myanchor yes\n";
        let diag = make_diagnostic(0, 19, 22, "yaml11Boolean");
        let (result, edit) = apply_yaml11_bool_convert_edit(text, diag);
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
    }

    #[test]
    fn should_quote_yaml11_bool_yes_lowercase() {
        let text = "enabled: yes\n";
        let diag = make_diagnostic(0, 9, 12, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions.iter().find(|a| a.title == "Quote value").unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "\"yes\"");
        assert_eq!(
            edits[0].range.start.character, 9,
            "edit must start at scalar col"
        );
    }

    #[test]
    fn yaml11_bool_actions_do_what_their_titles_say_with_every_quote_setting() {
        let text = "enabled: yes\n";
        for options in every_quote_setting() {
            let diag = make_diagnostic(0, 9, 12, "yaml11Boolean");
            let actions = code_actions(
                &docs_for(text),
                text,
                line_range(0),
                &[diag],
                &test_uri(),
                &options,
            );
            let new_text = |title: &str| {
                let action = actions.iter().find(|a| a.title == title).unwrap();
                let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
                edits[0].new_text.clone()
            };

            assert_eq!(new_text("Quote value"), "\"yes\"", "{options:?}");
            assert_eq!(new_text("Convert to boolean"), "true", "{options:?}");
        }
    }

    #[test]
    fn should_quote_yaml11_bool_uppercase_on() {
        let text = "flag: ON\n";
        let diag = make_diagnostic(0, 6, 8, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions.iter().find(|a| a.title == "Quote value").unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "\"ON\"");
        assert_eq!(
            edits[0].range.start.character, 6,
            "edit must start at scalar col"
        );
    }

    #[test]
    fn should_quote_yaml11_bool_with_indentation() {
        let text = "  enabled: yes\n";
        let diag = make_diagnostic(0, 11, 14, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions.iter().find(|a| a.title == "Quote value").unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "\"yes\"");
        assert_eq!(
            edits[0].range.start.character, 11,
            "edit must start at scalar col"
        );
    }

    #[test]
    fn yaml11_bool_quote_wrong_diagnostic_code_no_action() {
        let text = "enabled: yes\n";
        let diag = make_diagnostic(0, 9, 12, "flowMap");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        assert!(actions.iter().all(|a| a.title != "Quote value"));
    }

    #[test]
    fn should_convert_yaml11_bool_yes_to_true() {
        let text = "enabled: yes\n";
        let diag = make_diagnostic(0, 9, 12, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "true");
        assert_eq!(edits[0].range.start.character, 9);
    }

    #[test]
    fn should_convert_yaml11_bool_no_to_false() {
        let text = "enabled: No\n";
        let diag = make_diagnostic(0, 9, 11, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "false");
        assert_eq!(edits[0].range.start.character, 9);
    }

    #[test]
    fn should_convert_yaml11_bool_on_to_true() {
        let text = "flag: ON\n";
        let diag = make_diagnostic(0, 6, 8, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "true");
        assert_eq!(edits[0].range.start.character, 6);
    }

    #[test]
    fn should_convert_yaml11_bool_off_to_false() {
        let text = "flag: OFF\n";
        let diag = make_diagnostic(0, 6, 9, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "false");
        assert_eq!(edits[0].range.start.character, 6);
    }

    #[test]
    fn should_convert_yaml11_bool_y_to_true() {
        let text = "active: Y\n";
        let diag = make_diagnostic(0, 8, 9, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "true");
        assert_eq!(edits[0].range.start.character, 8);
    }

    #[test]
    fn should_convert_yaml11_bool_n_to_false() {
        let text = "active: N\n";
        let diag = make_diagnostic(0, 8, 9, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "false");
        assert_eq!(edits[0].range.start.character, 8);
    }

    #[test]
    fn should_convert_yaml11_bool_preserving_indentation() {
        let text = "  active: yes\n";
        let diag = make_diagnostic(0, 10, 13, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "true");
        assert_eq!(
            edits[0].range.start.character, 10,
            "edit must start at scalar col"
        );
    }

    #[test]
    fn yaml11_bool_produces_exactly_two_actions() {
        let text = "enabled: yes\n";
        let diag = make_diagnostic(0, 9, 12, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        assert_eq!(
            actions
                .iter()
                .filter(|a| a.title == "Quote value" || a.title == "Convert to boolean")
                .count(),
            2
        );
    }

    #[test]
    fn yaml11_bool_actions_attach_diagnostic() {
        let text = "enabled: yes\n";
        let diag = make_diagnostic(0, 9, 12, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            std::slice::from_ref(&diag),
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        for action in actions
            .iter()
            .filter(|a| a.title == "Quote value" || a.title == "Convert to boolean")
        {
            let attached = action.diagnostics.as_ref().unwrap();
            assert_eq!(attached.len(), 1);
            assert_eq!(
                attached[0].code,
                Some(NumberOrString::String("yaml11Boolean".to_string()))
            );
        }
    }

    // Quote action produces valid double-quoted YAML (round-trip check).
    #[test]
    fn yaml11_bool_quote_value_produces_valid_double_quoted_yaml() {
        let text = "enabled: yes\n";
        let diag = make_diagnostic(0, 9, 12, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions.iter().find(|a| a.title == "Quote value").unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        let new_text = &edits[0].new_text;
        let start = edits[0].range.start.character as usize;
        let end = edits[0].range.end.character as usize;
        let line = "enabled: yes";
        let result = format!("{}{}{}\n", &line[..start], new_text, &line[end..]);
        let parse_result = crate::parser::parse_yaml(&result);
        assert!(
            parse_result.diagnostics.is_empty(),
            "quoted bool must produce valid YAML; got: {:?}\nresult: {result:?}",
            parse_result.diagnostics
        );
        assert_eq!(
            new_text, "\"yes\"",
            "quote action must wrap scalar in double quotes"
        );
    }

    #[test]
    fn yaml11_bool_convert_action_edit_range_targets_scalar_span() {
        let text = "enabled: yes\n";
        let diag = make_diagnostic(0, 9, 12, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(
            edits[0].range.start.character, 9,
            "convert edit must start at scalar col"
        );
        assert_eq!(
            edits[0].range.end.character, 12,
            "convert edit must end at scalar end"
        );
    }

    #[rstest]
    #[case::yes_lowercase("yes", "true")]
    #[case::yes_titlecase("Yes", "true")]
    #[case::yes_uppercase("YES", "true")]
    #[case::on_lowercase("on", "true")]
    #[case::on_titlecase("On", "true")]
    #[case::on_uppercase("ON", "true")]
    #[case::y_lowercase("y", "true")]
    #[case::y_uppercase("Y", "true")]
    #[case::no_lowercase("no", "false")]
    #[case::no_titlecase("No", "false")]
    #[case::no_uppercase("NO", "false")]
    #[case::off_lowercase("off", "false")]
    #[case::off_titlecase("Off", "false")]
    #[case::off_uppercase("OFF", "false")]
    #[case::n_lowercase("n", "false")]
    #[case::n_uppercase("N", "false")]
    fn yaml11_bool_convert_normalizes_all_16_tokens(#[case] token: &str, #[case] expected: &str) {
        let text = format!("flag: {token}\n");
        let col = 6u32;
        let end = col + u32::try_from(token.len()).unwrap();
        let diag = make_diagnostic(0, col, end, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(&text),
            &text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(
            edits[0].new_text, expected,
            "token {token:?} must convert to {expected:?}"
        );
    }

    #[rstest]
    #[case::yaml11_bool_code("yaml11Boolean")]
    #[case::schema_yaml11_bool_code("schemaYaml11Boolean")]
    fn yaml11_bool_actions_both_diag_codes_produce_two_actions(#[case] code: &str) {
        let text = "flag: yes\n";
        let diag = make_diagnostic(0, 6, 9, code);
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        assert_eq!(
            actions
                .iter()
                .filter(|a| a.title == "Quote value" || a.title == "Convert to boolean")
                .count(),
            2,
            "diag code {code:?} must produce two actions"
        );
    }

    #[test]
    fn yaml11_bool_actions_out_of_range_diag_returns_empty() {
        let text = "enabled: yes\nother: string\n";
        let diag = make_diagnostic(1, 7, 13, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(1),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        assert!(
            actions
                .iter()
                .all(|a| a.title != "Quote value" && a.title != "Convert to boolean"),
            "diag on non-yaml11-bool line must produce no yaml11-bool actions"
        );
    }

    #[test]
    fn yaml11_bool_trailing_comment_preserved_quote_action() {
        let text = "enabled: yes  # keep this\n";
        let diag = make_diagnostic(0, 9, 12, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions.iter().find(|a| a.title == "Quote value").unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(
            edits[0].new_text, "\"yes\"",
            "new_text must be just the quoted scalar"
        );
        assert!(
            edits[0].range.end.character <= 12,
            "edit end must not reach into the trailing comment: {:?}",
            edits[0].range
        );
        let start = edits[0].range.start.character as usize;
        let end = edits[0].range.end.character as usize;
        let line = "enabled: yes  # keep this";
        let result = format!("{}{}{}\n", &line[..start], edits[0].new_text, &line[end..]);
        assert!(
            result.contains("# keep this"),
            "trailing comment must survive in result: {result:?}"
        );
    }

    #[test]
    fn yaml11_bool_trailing_comment_preserved_convert_action() {
        let text = "flag: ON  # keep this\n";
        let diag = make_diagnostic(0, 6, 8, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "true");
        assert!(
            edits[0].range.end.character <= 8,
            "edit end must not reach into the trailing comment: {:?}",
            edits[0].range
        );
        let start = edits[0].range.start.character as usize;
        let end = edits[0].range.end.character as usize;
        let line = "flag: ON  # keep this";
        let result = format!("{}{}{}\n", &line[..start], edits[0].new_text, &line[end..]);
        assert!(
            result.contains("# keep this"),
            "trailing comment must survive: {result:?}"
        );
    }

    #[test]
    fn yaml11_bool_sequence_item_edit_starts_at_scalar_col() {
        let text = "items:\n  - yes\n";
        let diag = make_diagnostic(1, 4, 7, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(1),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions.iter().find(|a| a.title == "Quote value").unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert!(
            edits[0].range.start.character > 0,
            "edit must not start at col 0 for sequence-item value: {:?}",
            edits[0].range
        );
        assert_eq!(edits[0].new_text, "\"yes\"");
    }

    // schema_yaml11_bool_type_actions returns exactly ONE action (no "Quote value").
    #[test]
    fn schema_yaml11_bool_type_returns_exactly_one_action() {
        let text = "enabled: yes\n";
        let diag = make_diagnostic(0, 9, 12, "schemaYaml11BooleanType");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let count = actions
            .iter()
            .filter(|a| a.title == "Convert to boolean" || a.title == "Quote value")
            .count();
        assert_eq!(
            count, 1,
            "schemaYaml11BooleanType must offer exactly one action"
        );
        assert!(
            actions.iter().any(|a| a.title == "Convert to boolean"),
            "the single action must be 'Convert to boolean'"
        );
        assert!(
            actions.iter().all(|a| a.title != "Quote value"),
            "schemaYaml11BooleanType must not offer 'Quote value'"
        );
    }

    #[test]
    fn schema_yaml11_bool_type_gated_on_yaml11_bool() {
        let text = "enabled: hello\n";
        let diag = make_diagnostic(0, 9, 14, "schemaYaml11BooleanType");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        assert!(
            actions.iter().all(|a| a.title != "Convert to boolean"),
            "non-yaml11-bool input must not produce 'Convert to boolean' for schemaYaml11BooleanType"
        );
    }

    #[test]
    fn schema_yaml11_bool_type_actions_edit_range_targets_scalar_span() {
        let text = "flag: yes\n";
        let diag = make_diagnostic(0, 6, 9, "schemaYaml11BooleanType");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(
            edits[0].range.start.character, 6,
            "edit must start at scalar col"
        );
        assert_eq!(
            edits[0].range.end.character, 9,
            "edit must end at scalar end"
        );
        assert_eq!(edits[0].new_text, "true");
    }

    #[test]
    fn schema_yaml11_bool_type_actions_out_of_range_diag_returns_empty() {
        let text = "flag: yes\nother: string\n";
        let diag = make_diagnostic(1, 7, 13, "schemaYaml11BooleanType");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(1),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        assert!(
            actions.iter().all(|a| a.title != "Convert to boolean"),
            "diag on non-yaml11-bool line must produce no schema-yaml11-bool actions"
        );
    }

    // ---- A fix serves the scalar at the diagnostic's exact range ----

    /// Every fix that `code_actions` offers for `diag` over the whole of
    /// `yaml`: its title and `yaml` with its edit applied. The documents are
    /// loaded as the server loads them, each with the version of its `%YAML`
    /// directive.
    fn fixes(yaml: &str, diag: Diagnostic) -> Vec<(String, String)> {
        let whole = Range::new(Position::new(0, 0), Position::new(u32::MAX, 0));
        code_actions(
            &parse_docs_as(yaml, YamlVersion::V1_2),
            yaml,
            whole,
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        )
        .into_iter()
        .filter(|action| action.diagnostics.is_some())
        .map(|action| {
            let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
            (action.title, apply_text_edit(yaml, &edits[0]))
        })
        .collect()
    }

    fn titled(title: &str, result: &str) -> (String, String) {
        (title.to_string(), result.to_string())
    }

    #[rstest]
    #[case::first(4, 7, "{a: \"yes\", b: no}\n", "{a: true, b: no}\n")]
    #[case::second(12, 14, "{a: yes, b: \"no\"}\n", "{a: yes, b: false}\n")]
    fn each_of_two_scalars_on_a_line_gets_its_own_fixes(
        #[case] start: u32,
        #[case] end: u32,
        #[case] quoted: &str,
        #[case] converted: &str,
    ) {
        let text = "{a: yes, b: no}\n";

        assert_eq!(
            fixes(text, make_diagnostic(0, start, end, "schemaYaml11Boolean")),
            [
                titled("Quote value", quoted),
                titled("Convert to boolean", converted)
            ]
        );
        assert_eq!(
            fixes(
                text,
                make_diagnostic(0, start, end, "schemaYaml11BooleanType")
            ),
            [titled("Convert to boolean", converted)]
        );
    }

    #[rstest]
    #[case::block_key("flag: yes\n", 0, 0, 4)]
    #[case::first_flow_key("{a: yes, b: no}\n", 0, 1, 2)]
    #[case::second_flow_key("{a: yes, b: no}\n", 0, 9, 10)]
    #[case::nested_key("x:\n  a: yes\n  b: no\n", 1, 2, 3)]
    fn a_diagnostic_on_a_key_offers_no_fix_for_the_value_beside_it(
        #[case] text: &str,
        #[case] line: u32,
        #[case] start: u32,
        #[case] end: u32,
        #[values("schemaYaml11Boolean", "schemaYaml11BooleanType", "yaml11Boolean")] code: &str,
    ) {
        assert_eq!(fixes(text, make_diagnostic(line, start, end, code)), []);
    }

    // The diagnostic may have been computed for a value that stood where the
    // key stands now: the key gets the fixes of a key, whatever the code.
    #[rstest]
    #[case::hint("yaml11Boolean", "Make the key text: \"on\"", "\"on\": yes\n")]
    #[case::warning_of_the_schema(
        "schemaYaml11Boolean",
        "Make the key text: \"on\"",
        "\"on\": yes\n"
    )]
    #[case::error_of_the_schema("schemaYaml11BooleanType", "Convert to boolean", "true: yes\n")]
    fn a_diagnostic_on_a_key_offers_the_fixes_of_a_key(
        #[case] code: &str,
        #[case] title: &str,
        #[case] fixed: &str,
    ) {
        assert_eq!(
            fixes("on: yes\n", make_diagnostic(0, 0, 2, code)),
            [titled(title, fixed)]
        );
    }

    // A number with a leading zero where the schema wants text: on a key the
    // fix quotes the key, as it quotes a value.
    #[test]
    fn a_number_key_that_the_schema_wants_as_text_is_quoted() {
        assert_eq!(
            fixes(
                "0755: 1\n",
                make_diagnostic(0, 0, 4, "schemaUnquotedString")
            ),
            [titled("Quote as string", "\"0755\": 1\n")]
        );
    }

    // The fix writes what its title names, whatever the settings do to quotes.
    #[test]
    fn the_fix_of_a_key_writes_double_quotes_with_every_quote_setting() {
        let yaml = "on: 1\n";
        let whole = Range::new(Position::new(0, 0), Position::new(u32::MAX, 0));
        for options in every_quote_setting() {
            let fixed: Vec<_> = code_actions(
                &parse_docs_as(yaml, YamlVersion::V1_2),
                yaml,
                whole,
                &[make_diagnostic(0, 0, 2, "yaml11Boolean")],
                &test_uri(),
                &options,
            )
            .into_iter()
            .filter(|action| action.diagnostics.is_some())
            .map(|action| {
                let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
                (action.title, apply_text_edit(yaml, &edits[0]))
            })
            .collect();

            assert_eq!(
                fixed,
                [titled("Make the key text: \"on\"", "\"on\": 1\n")],
                "{options:?}"
            );
        }
    }

    // A diagnostic can be stale: the text changed since it was computed.
    #[rstest]
    #[case::start_and_end_one_column_on("flag: yes\n", make_flow_diag("", 0, 7, 0, 10))]
    #[case::start_one_column_back("flag: yes\n", make_flow_diag("", 0, 5, 0, 9))]
    #[case::end_one_column_on("flag: yes\n", make_flow_diag("", 0, 6, 0, 10))]
    #[case::end_one_column_back("flag: yes\n", make_flow_diag("", 0, 6, 0, 8))]
    #[case::end_on_another_line("flag: yes\nmore: 1\n", make_flow_diag("", 0, 6, 1, 9))]
    #[case::a_line_without_a_scalar_there("flag: yes\n\n", make_flow_diag("", 1, 6, 1, 9))]
    #[case::a_line_past_the_end("flag: yes\n", make_flow_diag("", 7, 6, 7, 9))]
    #[case::a_scalar_that_is_no_yaml_1_1_boolean("flag: abc\n", make_flow_diag("", 0, 6, 0, 9))]
    #[case::a_quoted_scalar("flag: \"yes\"\n", make_flow_diag("", 0, 6, 0, 11))]
    #[case::a_scalar_with_a_written_tag("flag: !!str yes\n", make_flow_diag("", 0, 12, 0, 15))]
    #[case::a_document_read_as_yaml_1_1(
        "%YAML 1.1\n---\nflag: yes\n",
        make_flow_diag("", 2, 6, 2, 9)
    )]
    fn a_stale_diagnostic_offers_no_fix(
        #[case] text: &str,
        #[case] stale: Diagnostic,
        #[values("schemaYaml11Boolean", "schemaYaml11BooleanType", "yaml11Boolean")] code: &str,
    ) {
        let diag = Diagnostic {
            code: Some(NumberOrString::String(code.to_string())),
            ..stale
        };

        assert_eq!(fixes(text, diag), []);
    }

    #[test]
    fn the_exact_range_of_the_value_offers_both_fixes() {
        assert_eq!(
            fixes(
                "flag: yes\n",
                make_diagnostic(0, 6, 9, "schemaYaml11Boolean")
            ),
            [
                titled("Quote value", "flag: \"yes\"\n"),
                titled("Convert to boolean", "flag: true\n")
            ]
        );
    }

    // ---- A scalar that is the whole document ----

    // Only the scalar's token changes: what stands around it stays.
    #[rstest]
    #[case::alone("yes\n", 0, 0, "\"yes\"\n", "true\n")]
    #[case::marker_anchor_and_comment(
        "--- &a yes # c\n",
        0,
        7,
        "--- &a \"yes\" # c\n",
        "--- &a true # c\n"
    )]
    #[case::comment_above("# c\nyes\n", 1, 0, "# c\n\"yes\"\n", "# c\ntrue\n")]
    #[case::byte_order_mark("\u{feff}yes\n", 0, 1, "\u{feff}\"yes\"\n", "\u{feff}true\n")]
    #[case::crlf("yes\r\n", 0, 0, "\"yes\"\r\n", "true\r\n")]
    #[case::second_of_two_documents(
        "a: 1\n---\nyes\n",
        2,
        0,
        "a: 1\n---\n\"yes\"\n",
        "a: 1\n---\ntrue\n"
    )]
    #[case::first_of_two_documents("yes\n---\nno\n", 0, 0, "\"yes\"\n---\nno\n", "true\n---\nno\n")]
    fn a_scalar_that_is_its_document_gets_its_fixes(
        #[case] text: &str,
        #[case] line: u32,
        #[case] start: u32,
        #[case] quoted: &str,
        #[case] converted: &str,
    ) {
        let diag = make_diagnostic(line, start, start + 3, "yaml11Boolean");

        assert_eq!(
            fixes(text, diag),
            [
                titled("Quote value", quoted),
                titled("Convert to boolean", converted)
            ]
        );
    }

    #[rstest]
    #[case::read_as_yaml_1_1("%YAML 1.1\n---\nyes\n", 2, 0, 3)]
    #[case::written_tag("!!str yes\n", 0, 6, 9)]
    #[case::quoted("\"yes\"\n", 0, 0, 5)]
    fn a_scalar_that_is_its_document_gets_no_fix_where_the_hint_does_not_hold(
        #[case] text: &str,
        #[case] line: u32,
        #[case] start: u32,
        #[case] end: u32,
    ) {
        assert_eq!(
            fixes(text, make_diagnostic(line, start, end, "yaml11Boolean")),
            []
        );
    }

    // ---- Multi-bool-per-line column-awareness regression tests ----

    #[test]
    fn yaml11_bool_flow_seq_second_bool_quote_action_targets_correct_scalar() {
        let text = "items: [yes, no]\n";
        let diag = make_diagnostic(0, 13, 15, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions.iter().find(|a| a.title == "Quote value").unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "\"no\"", "must quote `no`, not `yes`");
        assert_eq!(
            edits[0].range.start.character, 13,
            "edit must start at col 13 (`no`)"
        );
    }

    #[test]
    fn yaml11_bool_flow_seq_second_bool_convert_action_targets_correct_scalar() {
        let text = "items: [yes, no]\n";
        let diag = make_diagnostic(0, 13, 15, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "false", "must convert `no` → `false`");
        assert_eq!(edits[0].range.start.character, 13);
    }

    #[test]
    fn yaml11_bool_flow_seq_first_bool_not_displaced_when_second_is_targeted() {
        let text = "items: [yes, no]\n";
        let diag = make_diagnostic(0, 8, 11, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions.iter().find(|a| a.title == "Quote value").unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "\"yes\"", "must quote `yes`, not `no`");
        assert_eq!(edits[0].range.start.character, 8);
    }

    #[test]
    fn yaml11_bool_flow_seq_second_of_three_bools_targeted_correctly() {
        let text = "flags: [yes, no, on]\n";
        let diag = make_diagnostic(0, 13, 15, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "false", "must convert `no` → `false`");
        assert_eq!(edits[0].range.start.character, 13);
    }

    #[test]
    fn yaml11_bool_flow_map_second_bool_quote_action_targets_correct_scalar() {
        let text = "{a: yes, b: no}\n";
        let diag = make_diagnostic(0, 12, 14, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions.iter().find(|a| a.title == "Quote value").unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "\"no\"", "must quote `no`, not `yes`");
        assert_eq!(edits[0].range.start.character, 12);
    }

    #[test]
    fn yaml11_bool_flow_map_second_bool_convert_action_targets_correct_scalar() {
        let text = "{a: yes, b: no}\n";
        let diag = make_diagnostic(0, 12, 14, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "false");
        assert_eq!(edits[0].range.start.character, 12);
    }

    #[test]
    fn yaml11_bool_flow_map_first_bool_not_displaced_when_second_is_targeted() {
        let text = "{a: yes, b: no}\n";
        let diag = make_diagnostic(0, 4, 7, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions.iter().find(|a| a.title == "Quote value").unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "\"yes\"");
        assert_eq!(edits[0].range.start.character, 4);
    }

    #[test]
    fn yaml11_bool_nested_flow_seq_second_bool_targeted_correctly() {
        let text = "x:\n  flags: [yes, no]\n";
        let diag = make_diagnostic(1, 15, 17, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(1),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "false", "must convert `no` → `false`");
        assert_eq!(edits[0].range.start.character, 15);
    }

    #[test]
    fn yaml11_bool_on_line_other_than_zero() {
        let text = "key: value\nflag: yes\n";
        let diag = make_diagnostic(1, 6, 9, "yaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(1),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        let action = actions.iter().find(|a| a.title == "Quote value").unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].range.start.line, 1, "edit must target line 1");
        assert_eq!(
            edits[0].range.start.character, 6,
            "edit must start at scalar col"
        );
        assert_eq!(edits[0].new_text, "\"yes\"");
    }

    #[test]
    fn yaml11_bool_diagnostic_not_triggered_by_other_codes() {
        let text = "enabled: yes\n";
        let diag = make_diagnostic(0, 0, 12, "flowMap");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );

        assert!(actions.iter().all(|a| a.title != "Quote value"));
        assert!(actions.iter().all(|a| a.title != "Convert to boolean"));
    }

    // ════════════════════════════════════════════════════════════════════
    // Group E: schemaYaml11Boolean code actions
    // ════════════════════════════════════════════════════════════════════

    #[test]
    fn schema_yaml11_boolean_quote_value_action() {
        let text = "flag: yes\n";
        let diag = make_diagnostic(0, 6, 9, "schemaYaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions.iter().find(|a| a.title == "Quote value").unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "\"yes\"");
        assert_eq!(edits[0].range.start.character, 6);
    }

    #[test]
    fn schema_yaml11_boolean_convert_to_boolean_action() {
        let text = "flag: yes\n";
        let diag = make_diagnostic(0, 6, 9, "schemaYaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "true");
        assert_eq!(edits[0].range.start.character, 6);
    }

    #[test]
    fn schema_yaml11_boolean_offers_exactly_two_actions() {
        let text = "flag: yes\n";
        let diag = make_diagnostic(0, 6, 9, "schemaYaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let count = actions
            .iter()
            .filter(|a| a.title == "Quote value" || a.title == "Convert to boolean")
            .count();
        assert_eq!(count, 2);
    }

    #[test]
    fn schema_yaml11_boolean_actions_attach_diagnostic() {
        let text = "flag: yes\n";
        let diag = make_diagnostic(0, 6, 9, "schemaYaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            std::slice::from_ref(&diag),
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        for action in actions
            .iter()
            .filter(|a| a.title == "Quote value" || a.title == "Convert to boolean")
        {
            let diags = action.diagnostics.as_ref().unwrap();
            assert_eq!(diags.len(), 1);
            assert_eq!(
                diagnostic_code(&diags[0]),
                Some("schemaYaml11Boolean"),
                "action '{}' should attach schemaYaml11Boolean diagnostic",
                action.title
            );
        }
    }

    #[test]
    fn schema_yaml11_boolean_converts_false_family_to_false() {
        let text = "flag: NO\n";
        let diag = make_diagnostic(0, 6, 8, "schemaYaml11Boolean");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "false");
        assert_eq!(edits[0].range.start.character, 6);
    }

    // ════════════════════════════════════════════════════════════════════
    // Group G: enhanced schemaYaml11BooleanType code action
    // ════════════════════════════════════════════════════════════════════

    #[test]
    fn schema_yaml11_boolean_type_convert_to_boolean_action() {
        let text = "enabled: yes\n";
        let diag = make_diagnostic(0, 9, 12, "schemaYaml11BooleanType");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "true");
        assert_eq!(edits[0].range.start.character, 9);
    }

    #[test]
    fn schema_yaml11_boolean_type_converts_false_family_correctly() {
        let text = "enabled: OFF\n";
        let diag = make_diagnostic(0, 9, 12, "schemaYaml11BooleanType");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        let action = actions
            .iter()
            .find(|a| a.title == "Convert to boolean")
            .unwrap();
        let edits = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()];
        assert_eq!(edits[0].new_text, "false");
        assert_eq!(edits[0].range.start.character, 9);
    }

    #[test]
    fn schema_type_generic_no_convert_to_boolean_action() {
        let text = "enabled: hello\n";
        let diag = make_diagnostic(0, 9, 14, "schemaType");
        let actions = code_actions(
            &docs_for(text),
            text,
            line_range(0),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        );
        assert!(
            actions.iter().all(|a| a.title != "Convert to boolean"),
            "generic schemaType should not offer 'Convert to boolean': {actions:?}"
        );
    }
}
