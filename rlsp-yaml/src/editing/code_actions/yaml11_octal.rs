// SPDX-License-Identifier: MIT

use tower_lsp::lsp_types::{CodeAction, Diagnostic};

use rlsp_yaml_parser::{Document, Span};

use crate::editing::formatter::YamlFormatOptions;
use crate::server::YamlVersion;
use crate::version_readings::{
    Difference, diverging, is_ambiguous_number_or_boolean, reads_in_both_versions_as,
    without_leading_zeros, yaml12_octal_spelling,
};

use super::CheckedKeys;
use super::diagnosed_scalar::{FixContext, find_plain_scalar, title};

/// The quick fixes of the `yaml11Octal` hint, one for each thing the author
/// may have meant by a number such as `0755`.  The scalar is looked up by the
/// condition of the hint, so a diagnostic that points anywhere else gets none.
///
/// A key gets no `0o` spelling: YAML 1.1 reads that as text, so the key would
/// differ between the versions as before, only the other way round.
pub(super) fn yaml11_octal_actions(
    docs: &[Document<Span>],
    text: &str,
    diag: &Diagnostic,
    uri: &tower_lsp::lsp_types::Url,
    options: &YamlFormatOptions,
    checked: &CheckedKeys,
) -> Vec<CodeAction> {
    let Some(found) = find_plain_scalar(
        docs,
        text,
        diag,
        |node| matches!(diverging(node), Some(Difference::NumberInBoth { .. })),
        checked,
    ) else {
        return vec![];
    };
    let Some(Difference::NumberInBoth { yaml12, yaml11 }) = diverging(found.node()) else {
        return vec![];
    };
    // The hint is for a document read as YAML 1.2.
    if found.yaml_version() != YamlVersion::V1_2 {
        return vec![];
    }
    let cx = FixContext {
        text,
        diag,
        uri,
        options,
    };
    let value = found.value();
    // YAML 1.1 reads this spelling as text: the title names the version.
    let octal = yaml12_octal_spelling(value, yaml11)
        .filter(|_| !found.is_a_key())
        .map(|octal| found.plain_action(&title("Octal number for YAML 1.2", &octal), &octal, &cx));
    // Offered when both versions read the shorter spelling as the decimal.
    let decimal = Some(without_leading_zeros(value))
        .filter(|decimal| reads_in_both_versions_as(decimal, yaml12))
        .map(|decimal| found.plain_action(&title("Decimal number", &decimal), &decimal, &cx));
    let quoted = found.quote_action(&title("Text", &format!("\"{value}\"")), &cx);
    octal.into_iter().chain(decimal).chain([quoted]).collect()
}

/// The quick fix of `schemaUnquotedString`: the text in quotes.  The scalar is
/// looked up by the condition of the diagnostic.
pub(super) fn schema_unquoted_string_actions(
    docs: &[Document<Span>],
    text: &str,
    diag: &Diagnostic,
    uri: &tower_lsp::lsp_types::Url,
    options: &YamlFormatOptions,
    checked: &CheckedKeys,
) -> Vec<CodeAction> {
    let Some(found) = find_plain_scalar(docs, text, diag, is_ambiguous_number_or_boolean, checked)
    else {
        return vec![];
    };
    let cx = FixContext {
        text,
        diag,
        uri,
        options,
    };
    vec![found.quote_action("Quote as string", &cx)]
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use tower_lsp::lsp_types::{CodeAction, Diagnostic, NumberOrString};

    use rlsp_yaml_parser::node::Node;

    use super::super::code_actions;
    use super::super::test_helpers::{
        apply_first_action_edit, docs_for, every_quote_setting, line_range, make_diagnostic,
    };
    use crate::editing::formatter::YamlFormatOptions;
    use crate::test_utils::test_uri;

    const OCTAL: &str = "Octal number for YAML 1.2";
    const DECIMAL: &str = "Decimal number";
    const TEXT: &str = "Text";

    fn actions_with(yaml: &str, diag: Diagnostic, options: &YamlFormatOptions) -> Vec<CodeAction> {
        code_actions(
            &docs_for(yaml),
            yaml,
            line_range(diag.range.start.line),
            &[diag],
            &test_uri(),
            options,
        )
    }

    fn actions(yaml: &str, diag: Diagnostic) -> Vec<CodeAction> {
        actions_with(yaml, diag, &YamlFormatOptions::default())
    }

    fn titles(actions: &[CodeAction]) -> Vec<&str> {
        actions.iter().map(|a| a.title.as_str()).collect()
    }

    /// The tag and the text of the value of the first entry of `yaml`.
    fn first_value(yaml: &str) -> (String, String) {
        let docs = docs_for(yaml);
        let Node::Mapping { entries, .. } = &docs[0].root else {
            panic!("a mapping: {yaml}");
        };
        let Node::Scalar { value, tag, .. } = &entries[0].1 else {
            panic!("a scalar value: {yaml}");
        };
        (
            tag.as_deref().unwrap_or_default().to_string(),
            value.clone(),
        )
    }

    // ── yaml11Octal ──────────────────────────────────────────────────────────

    #[test]
    fn the_hint_offers_one_fix_for_each_thing_the_number_can_mean() {
        let found = actions("mode: 0755\n", make_diagnostic(0, 6, 10, "yaml11Octal"));

        assert_eq!(
            titles(&found),
            [
                "Octal number for YAML 1.2: 0o755",
                "Decimal number: 755",
                "Text: \"0755\""
            ]
        );
        for action in &found {
            assert_eq!(
                action.diagnostics.as_ref().unwrap()[0].code,
                Some(NumberOrString::String("yaml11Octal".to_string()))
            );
        }
    }

    // Each fix writes what its title names, and the result loads as that: the
    // quotes stay whatever the settings do to quotes.
    #[rstest]
    #[case::octal("Octal number for YAML 1.2: 0o755", "mode: 0o755\n", "int", "0o755")]
    #[case::decimal("Decimal number: 755", "mode: 755\n", "int", "755")]
    #[case::text("Text: \"0755\"", "mode: \"0755\"\n", "str", "0755")]
    fn each_fix_writes_what_its_title_names(
        #[case] title: &str,
        #[case] result: &str,
        #[case] tag: &str,
        #[case] value: &str,
    ) {
        let text = "mode: 0755\n";
        for options in every_quote_setting() {
            let found = actions_with(text, make_diagnostic(0, 6, 10, "yaml11Octal"), &options);
            let action = found.iter().find(|a| a.title == title).unwrap();
            let edit = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()][0];
            assert_eq!(
                edit.range,
                make_diagnostic(0, 6, 10, "").range,
                "{options:?}"
            );
            let applied = format!("mode: {}\n", edit.new_text);
            assert_eq!(applied, result, "{options:?}");
            assert_eq!(
                first_value(&applied),
                (format!("tag:yaml.org,2002:{tag}"), value.to_string()),
                "{options:?}"
            );
        }
    }

    #[rstest]
    #[case::anchor(
        "mode: &a 0755\n",
        9,
        "mode: &a 0o755\n",
        "mode: &a 755\n",
        "mode: &a \"0755\"\n"
    )]
    #[case::trailing_comment(
        "mode: 0755 # rwx\n",
        6,
        "mode: 0o755 # rwx\n",
        "mode: 755 # rwx\n",
        "mode: \"0755\" # rwx\n"
    )]
    fn a_fix_replaces_the_scalar_and_nothing_around_it(
        #[case] text: &str,
        #[case] column: u32,
        #[case] octal: &str,
        #[case] decimal: &str,
        #[case] quoted: &str,
    ) {
        let diag = || make_diagnostic(0, column, column + 4, "yaml11Octal");
        assert_eq!(
            apply_first_action_edit(text, diag(), "Octal number for YAML 1.2: 0o755").0,
            octal
        );
        assert_eq!(
            apply_first_action_edit(text, diag(), "Decimal number: 755").0,
            decimal
        );
        assert_eq!(
            apply_first_action_edit(text, diag(), "Text: \"0755\"").0,
            quoted
        );
    }

    #[test]
    fn a_fix_on_a_sequence_item_replaces_the_item() {
        let text = "modes:\n  - 0755\n";
        let found = actions(text, make_diagnostic(1, 4, 8, "yaml11Octal"));
        let action = found.iter().find(|a| a.title == "Text: \"0755\"").unwrap();
        let edit = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()][0];

        assert_eq!(edit.range, make_diagnostic(1, 4, 8, "").range);
        assert_eq!(edit.new_text, "\"0755\"");
    }

    #[test]
    fn the_fix_goes_to_the_scalar_the_diagnostic_covers() {
        let text = "a: [0755, 0644]\n";
        let found = actions(text, make_diagnostic(0, 10, 14, "yaml11Octal"));

        assert_eq!(
            titles(&found),
            [
                "Octal number for YAML 1.2: 0o644",
                "Decimal number: 644",
                "Text: \"0644\""
            ]
        );
    }

    // The fixes are offered for the scalar the hint is given to, and for no
    // other: a diagnostic the client sends may be stale or point elsewhere.
    #[rstest]
    #[case::written_int_tag("mode: !!int 0755\n", 12, 16)]
    #[case::written_local_tag("mode: !mode 0755\n", 12, 16)]
    #[case::same_value_in_both_versions("mode: 007\n", 6, 9)]
    #[case::not_octal_in_yaml11("mode: 0899\n", 6, 10)]
    #[case::quoted("mode: \"0755\"\n", 6, 12)]
    #[case::yaml12_octal("mode: 0o755\n", 6, 11)]
    #[case::another_scalar("mode: 0755\nname: abcd\n", 16, 20)]
    #[case::columns_inside_the_scalar("mode: 0755\n", 7, 9)]
    #[case::columns_beyond_the_line("mode: 0755\n", 100, 104)]
    fn no_fix_where_the_hint_does_not_apply(
        #[case] text: &str,
        #[case] start: u32,
        #[case] end: u32,
    ) {
        let line = u32::from(text.starts_with("mode: 0755\nname"));
        let found = actions(text, make_diagnostic(line, start, end, "yaml11Octal"));

        assert!(
            found.iter().all(|a| {
                !a.title.starts_with(OCTAL)
                    && !a.title.starts_with(DECIMAL)
                    && !a.title.starts_with(TEXT)
            }),
            "{:?}",
            titles(&found)
        );
    }

    #[test]
    fn the_text_of_a_fix_comes_from_the_document_not_from_the_diagnostic() {
        let mut diag = make_diagnostic(0, 6, 10, "yaml11Octal");
        diag.message = "\"0777\" is the octal number 511".to_string();
        diag.data = Some(serde_json::json!({ "value": "0777", "newText": "evil" }));
        let found = actions("mode: 0755\n", diag);

        assert_eq!(
            titles(&found),
            [
                "Octal number for YAML 1.2: 0o755",
                "Decimal number: 755",
                "Text: \"0755\""
            ]
        );
    }

    #[test]
    fn a_number_too_large_for_a_value_gets_the_text_fix_alone_with_a_short_title() {
        let digits = "7".repeat(60);
        let text = format!("mode: 0{digits}\n");
        let found = actions(&text, make_diagnostic(0, 6, 67, "yaml11Octal"));

        // No number is written that cannot be read back as the one meant.  The
        // scalar is long enough for the block-scalar actions, which follow.
        assert_eq!(titles(&found)[..1], [TEXT]);
        assert!(
            found
                .iter()
                .all(|a| !a.title.starts_with(DECIMAL) && !a.title.starts_with(OCTAL))
        );
    }

    #[test]
    fn the_decimal_fix_drops_every_leading_zero() {
        let found = actions("mode: 000755\n", make_diagnostic(0, 6, 12, "yaml11Octal"));

        assert_eq!(
            titles(&found),
            [
                "Octal number for YAML 1.2: 0o00755",
                "Decimal number: 755",
                "Text: \"000755\""
            ]
        );
    }

    #[test]
    fn no_fix_for_another_code_on_the_same_scalar() {
        let found = actions("mode: 0755\n", make_diagnostic(0, 6, 10, "someOtherCode"));

        assert!(
            found
                .iter()
                .all(|a| !a.title.starts_with(OCTAL) && a.title != "Quote as string"),
            "{:?}",
            titles(&found)
        );
    }

    // ── schemaUnquotedString ─────────────────────────────────────────────────

    #[rstest]
    #[case::octal_looking("mode: 0644\n", 10, "mode: \"0644\"\n")]
    #[case::not_octal("mode: 0899\n", 10, "mode: \"0899\"\n")]
    #[case::same_value_in_both_versions("mode: 007\n", 9, "mode: \"007\"\n")]
    #[case::negative("mode: -0644\n", 11, "mode: \"-0644\"\n")]
    #[case::octal_of_yaml_1_2("mode: 0o17\n", 10, "mode: \"0o17\"\n")]
    #[case::exponent_without_dot("mode: 1e3\n", 9, "mode: \"1e3\"\n")]
    fn quote_as_string_writes_the_text_in_quotes(
        #[case] text: &str,
        #[case] end: u32,
        #[case] result: &str,
    ) {
        for options in every_quote_setting() {
            let found = actions_with(
                text,
                make_diagnostic(0, 6, end, "schemaUnquotedString"),
                &options,
            );
            assert_eq!(titles(&found), ["Quote as string"], "{options:?}");
            let edit = &found[0].edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()][0];
            let applied = format!("mode: {}\n", edit.new_text);
            assert_eq!(applied, result, "{options:?}");
            assert_eq!(
                first_value(&applied).0,
                "tag:yaml.org,2002:str",
                "{options:?}"
            );
        }
    }

    #[rstest]
    #[case::written_int_tag("mode: !!int 0644\n", 12, 16)]
    #[case::no_leading_zero("mode: 8080\n", 6, 10)]
    #[case::hex("mode: 0x1F\n", 6, 10)]
    #[case::boolean("mode: true\n", 6, 10)]
    #[case::string("mode: abcd\n", 6, 10)]
    // A string in YAML 1.2: quotes change nothing there.
    #[case::boolean_of_yaml_1_1("mode: yes\n", 6, 9)]
    #[case::number_of_yaml_1_1("mode: 1_000\n", 6, 11)]
    #[case::quoted("mode: \"0644\"\n", 6, 12)]
    #[case::columns_inside_the_scalar("mode: 0644\n", 7, 9)]
    fn no_quote_as_string_where_the_diagnostic_does_not_apply(
        #[case] text: &str,
        #[case] start: u32,
        #[case] end: u32,
    ) {
        let found = actions(text, make_diagnostic(0, start, end, "schemaUnquotedString"));

        assert!(
            found.iter().all(|a| a.title != "Quote as string"),
            "{:?}",
            titles(&found)
        );
    }
}
