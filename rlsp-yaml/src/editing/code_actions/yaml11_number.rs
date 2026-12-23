// SPDX-License-Identifier: MIT

//! The quick fixes for a scalar that one YAML version reads as a number and
//! the other as a string.

use tower_lsp::lsp_types::{CodeAction, Diagnostic};

use rlsp_yaml_parser::{Document, ScalarValue, Span};

use crate::editing::formatter::YamlFormatOptions;
use crate::server::YamlVersion;
use crate::version_readings::{Difference, decimal_spelling, diverging};

use super::CheckedKeys;
use super::diagnosed_scalar::{DiagnosedScalar, FixContext, find_plain_scalar, title};

/// The scalar that `diag` points at, with the version that reads a number in
/// it and that number, when it is a plain scalar without a written tag that
/// exactly one YAML version reads as a number.
fn find_number_in_one<'a>(
    docs: &'a [Document<Span>],
    text: &str,
    diag: &Diagnostic,
    checked: &CheckedKeys,
) -> Option<(DiagnosedScalar<'a>, YamlVersion, ScalarValue)> {
    let found = find_plain_scalar(
        docs,
        text,
        diag,
        |node| matches!(diverging(node), Some(Difference::NumberInOne { .. })),
        checked,
    )?;
    match diverging(found.node()) {
        Some(Difference::NumberInOne { version, value }) => Some((found, version, value)),
        _ => None,
    }
}

/// The quick fix of the `yaml11Number` hint: a spelling that both versions
/// read as YAML 1.2 reads the scalar.  Quotes where YAML 1.2 reads text, the
/// decimal where it reads a number.  The hint is for a document read as YAML
/// 1.2; in any other the fix would change what the document's own readers
/// load.
pub(super) fn yaml11_number_actions(
    docs: &[Document<Span>],
    text: &str,
    diag: &Diagnostic,
    uri: &tower_lsp::lsp_types::Url,
    options: &YamlFormatOptions,
    checked: &CheckedKeys,
) -> Vec<CodeAction> {
    let Some((found, version, number)) = find_number_in_one(docs, text, diag, checked) else {
        return vec![];
    };
    if found.yaml_version() != YamlVersion::V1_2 {
        return vec![];
    }
    let cx = FixContext {
        text,
        diag,
        uri,
        options,
    };
    match version {
        YamlVersion::V1_1 => {
            let quoted = format!("\"{}\"", found.value());
            vec![found.quote_action(&title("Text", &quoted), &cx)]
        }
        YamlVersion::V1_2 => decimal_spelling(number)
            .map(|decimal| found.plain_action(&title("Decimal number", &decimal), &decimal, &cx))
            .into_iter()
            .collect(),
    }
}

/// The quick fix of `schemaYaml11NumberType`: the decimal of the number that
/// the other YAML version reads, which both versions read as that number.
/// The error is for a scalar its own document reads as a string.
pub(super) fn schema_yaml11_number_type_actions(
    docs: &[Document<Span>],
    text: &str,
    diag: &Diagnostic,
    uri: &tower_lsp::lsp_types::Url,
    options: &YamlFormatOptions,
    checked: &CheckedKeys,
) -> Vec<CodeAction> {
    let Some((found, version, number)) = find_number_in_one(docs, text, diag, checked) else {
        return vec![];
    };
    if found.yaml_version() == version {
        return vec![];
    }
    let cx = FixContext {
        text,
        diag,
        uri,
        options,
    };
    decimal_spelling(number)
        .map(|decimal| found.plain_action(&format!("Write as {decimal}"), &decimal, &cx))
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use tower_lsp::lsp_types::{CodeAction, Diagnostic, TextEdit};

    use rlsp_yaml_parser::node::Node;
    use rlsp_yaml_parser::schema::scalar_value;

    use super::super::code_actions;
    use super::super::test_helpers::{line_range, make_diagnostic};
    use super::*;
    use crate::test_utils::{parse_docs_as, test_uri};

    /// The quick fixes for `diag` in `yaml`, read as `version` where no
    /// directive says otherwise.
    fn fixes(yaml: &str, version: YamlVersion, diag: Diagnostic) -> Vec<CodeAction> {
        let line = diag.range.start.line;
        code_actions(
            &parse_docs_as(yaml, version),
            yaml,
            line_range(line),
            &[diag],
            &test_uri(),
            &YamlFormatOptions::default(),
        )
        .into_iter()
        .filter(|action| action.diagnostics.is_some())
        .collect()
    }

    fn titles(actions: &[CodeAction]) -> Vec<&str> {
        actions.iter().map(|a| a.title.as_str()).collect()
    }

    /// A diagnostic of `code` on the value of the one-line mapping `yaml`,
    /// which starts in column 3.
    fn on_value(yaml: &str, code: &str) -> Diagnostic {
        let end = u32::try_from(yaml.trim_end().chars().count()).unwrap();
        make_diagnostic(0, 3, end, code)
    }

    /// `yaml`, a one-line mapping, with the one fix for `diag` applied.
    fn fixed(yaml: &str, version: YamlVersion, diag: Diagnostic, title: &str) -> String {
        let found = fixes(yaml, version, diag);
        assert_eq!(titles(&found), [title], "{yaml}");
        let TextEdit { range, new_text } =
            &found[0].edit.as_ref().unwrap().changes.as_ref().unwrap()[&test_uri()][0];
        let (start, end) = (range.start.character as usize, range.end.character as usize);
        let chars: Vec<char> = yaml.chars().collect();
        let before: String = chars[..start].iter().collect();
        let after: String = chars[end..].iter().collect();
        format!("{before}{new_text}{after}")
    }

    /// The type and value that `version` reads in the value of the one-line
    /// mapping `yaml`.
    fn reading(yaml: &str, version: YamlVersion) -> (String, Option<ScalarValue>) {
        let docs = parse_docs_as(yaml, version);
        let Node::Mapping { entries, .. } = &docs[0].root else {
            panic!("a mapping expected: {yaml}");
        };
        let Node::Scalar { value, tag, .. } = &entries[0].1 else {
            panic!("a scalar expected: {yaml}");
        };
        let tag = tag.as_deref().unwrap_or_default().to_string();
        let read = scalar_value(docs[0].schema, &tag, value);
        (tag, read)
    }

    // The fix of the hint keeps what YAML 1.2 reads, and YAML 1.1 reads the
    // same afterwards.
    #[rstest]
    #[case::underscores("a: 1_000\n", "Text: \"1_000\"", "a: \"1_000\"\n")]
    #[case::base_60("a: 22:22\n", "Text: \"22:22\"", "a: \"22:22\"\n")]
    #[case::binary("a: 0b101\n", "Text: \"0b101\"", "a: \"0b101\"\n")]
    #[case::binary_without_a_value("a: 0b_\n", "Text: \"0b_\"", "a: \"0b_\"\n")]
    #[case::octal_of_yaml_1_2("a: 0o17\n", "Decimal number: 15", "a: 15\n")]
    #[case::exponent_without_dot("a: 1e3\n", "Decimal number: 1000.0", "a: 1000.0\n")]
    #[case::no_octal_digits("a: 0899\n", "Decimal number: 899", "a: 899\n")]
    #[case::comment_kept("a: 0o17 # mode\n", "Decimal number: 15", "a: 15 # mode\n")]
    fn the_fix_of_the_hint_keeps_the_yaml_1_2_reading_for_both_versions(
        #[case] yaml: &str,
        #[case] title: &str,
        #[case] expected: &str,
    ) {
        let end = u32::try_from(yaml.split(" #").next().unwrap().trim_end().len()).unwrap();
        let diag = make_diagnostic(0, 3, end, "yaml11Number");

        let result = fixed(yaml, YamlVersion::V1_2, diag, title);

        assert_eq!(result, expected);
        let kept = reading(yaml, YamlVersion::V1_2);
        assert_eq!(reading(&result, YamlVersion::V1_2), kept);
        assert_eq!(reading(&result, YamlVersion::V1_1), kept);
    }

    // "Write as N" writes the number of the other version, which both read
    // afterwards.
    #[rstest]
    #[case::underscores("a: 1_000\n", YamlVersion::V1_2, "Write as 1000", "a: 1000\n")]
    #[case::base_60("a: 22:22\n", YamlVersion::V1_2, "Write as 1342", "a: 1342\n")]
    #[case::base_60_float("a: 1:30.5\n", YamlVersion::V1_2, "Write as 90.5", "a: 90.5\n")]
    #[case::binary("a: -0b101\n", YamlVersion::V1_2, "Write as -5", "a: -5\n")]
    #[case::octal_of_yaml_1_2("a: 0o17\n", YamlVersion::V1_1, "Write as 15", "a: 15\n")]
    #[case::exponent("a: 1e3\n", YamlVersion::V1_1, "Write as 1000.0", "a: 1000.0\n")]
    #[case::no_octal_digits("a: 0899\n", YamlVersion::V1_1, "Write as 899", "a: 899\n")]
    #[case::greatest_integer(
        "a: 9_223_372_036_854_775_807\n",
        YamlVersion::V1_2,
        "Write as 9223372036854775807",
        "a: 9223372036854775807\n"
    )]
    #[case::least_integer(
        "a: -9_223_372_036_854_775_808\n",
        YamlVersion::V1_2,
        "Write as -9223372036854775808",
        "a: -9223372036854775808\n"
    )]
    fn write_as_writes_the_number_of_the_other_version_for_both(
        #[case] yaml: &str,
        #[case] document: YamlVersion,
        #[case] title: &str,
        #[case] expected: &str,
    ) {
        let other = match document {
            YamlVersion::V1_1 => YamlVersion::V1_2,
            YamlVersion::V1_2 => YamlVersion::V1_1,
        };
        let diag = on_value(yaml, "schemaYaml11NumberType");

        let result = fixed(yaml, document, diag, title);

        assert_eq!(result, expected);
        let meant = reading(yaml, other);
        assert!(matches!(
            meant.1,
            Some(ScalarValue::Int(Some(_)) | ScalarValue::Float(_))
        ));
        assert_eq!(reading(&result, YamlVersion::V1_2), meant);
        assert_eq!(reading(&result, YamlVersion::V1_1), meant);
    }

    // No number is written that the two versions would not read back as the
    // one meant.
    #[rstest]
    #[case::integer_without_a_value("a: 0x_\n", YamlVersion::V1_2)]
    #[case::integer_too_large("a: 9_223_372_036_854_775_808\n", YamlVersion::V1_2)]
    #[case::float_that_needs_an_exponent("a: 1e20\n", YamlVersion::V1_1)]
    #[case::small_float_that_needs_an_exponent("a: 1e-7\n", YamlVersion::V1_1)]
    #[case::float_too_large("a: 1e400\n", YamlVersion::V1_1)]
    fn write_as_is_not_offered_without_a_spelling_for_both_versions(
        #[case] yaml: &str,
        #[case] document: YamlVersion,
    ) {
        let found = fixes(yaml, document, on_value(yaml, "schemaYaml11NumberType"));

        assert_eq!(titles(&found), [""; 0], "{yaml}");
    }

    #[test]
    fn a_base_60_float_too_large_gets_no_write_as() {
        let yaml = format!("a: {}:00.5\n", "9".repeat(400));

        let found = fixes(
            &yaml,
            YamlVersion::V1_2,
            on_value(&yaml, "schemaYaml11NumberType"),
        );

        assert_eq!(titles(&found), [""; 0]);
    }

    // A diagnostic comes from the client: a fix is offered only where the
    // condition of its diagnostic holds for the scalar in the document as the
    // server holds it.
    #[rstest]
    // A hint at the other version is for a document read as YAML 1.2.
    #[case::number_hint_in_yaml_1_1("a: 0o17\n", YamlVersion::V1_1, "yaml11Number")]
    #[case::number_hint_on_a_yaml_1_1_number("a: 1_000\n", YamlVersion::V1_1, "yaml11Number")]
    #[case::octal_hint_in_yaml_1_1("a: 0755\n", YamlVersion::V1_1, "yaml11Octal")]
    #[case::boolean_hint_in_yaml_1_1("a: yes\n", YamlVersion::V1_1, "yaml11Boolean")]
    #[case::schema_boolean_hint_in_yaml_1_1("a: yes\n", YamlVersion::V1_1, "schemaYaml11Boolean")]
    #[case::boolean_type_in_yaml_1_1("a: yes\n", YamlVersion::V1_1, "schemaYaml11BooleanType")]
    #[case::hint_under_a_directive("%YAML 1.1\n---\na: 0o17\n", YamlVersion::V1_2, "yaml11Number")]
    // The number-site error is for a scalar its own document reads as text.
    #[case::number_of_the_document_1_2("a: 0o17\n", YamlVersion::V1_2, "schemaYaml11NumberType")]
    #[case::number_of_the_document_1_1("a: 1_000\n", YamlVersion::V1_1, "schemaYaml11NumberType")]
    // A written tag fixes the type in both versions, and so do quotes.
    #[case::tagged_number("a: !!str 0o17\n", YamlVersion::V1_2, "yaml11Number")]
    #[case::tagged_number_site("a: !!str 1_000\n", YamlVersion::V1_2, "schemaYaml11NumberType")]
    #[case::tagged_octal("a: !!int 0755\n", YamlVersion::V1_2, "yaml11Octal")]
    #[case::tagged_boolean("a: !x yes\n", YamlVersion::V1_2, "yaml11Boolean")]
    #[case::tagged_boolean_site("a: !!str yes\n", YamlVersion::V1_2, "schemaYaml11BooleanType")]
    #[case::tagged_string_site("a: !!int 0644\n", YamlVersion::V1_2, "schemaUnquotedString")]
    #[case::quoted_number("a: \"0o17\"\n", YamlVersion::V1_2, "yaml11Number")]
    #[case::quoted_boolean("a: 'yes'\n", YamlVersion::V1_2, "yaml11Boolean")]
    // Both versions read these alike.
    #[case::plain_number("a: 8080\n", YamlVersion::V1_2, "yaml11Number")]
    #[case::plain_number_site("a: 8080\n", YamlVersion::V1_2, "schemaYaml11NumberType")]
    #[case::word("a: push\n", YamlVersion::V1_2, "schemaYaml11NumberType")]
    #[case::date("a: 2001-12-14\n", YamlVersion::V1_2, "yaml11Number")]
    // Another kind of difference than the diagnostic names.
    #[case::boolean_for_a_number_code("a: yes\n", YamlVersion::V1_2, "yaml11Number")]
    #[case::octal_for_a_number_code("a: 0755\n", YamlVersion::V1_2, "schemaYaml11NumberType")]
    #[case::number_for_an_octal_code("a: 0o17\n", YamlVersion::V1_2, "yaml11Octal")]
    #[case::number_for_a_boolean_code("a: 1_000\n", YamlVersion::V1_2, "yaml11Boolean")]
    fn no_fix_where_the_condition_of_the_diagnostic_does_not_hold(
        #[case] yaml: &str,
        #[case] version: YamlVersion,
        #[case] code: &str,
    ) {
        let line = u32::try_from(yaml.lines().count()).unwrap() - 1;
        let last = yaml.lines().last().unwrap();
        let start = u32::try_from(last.rfind(' ').unwrap()).unwrap() + 1;
        let end = u32::try_from(last.len()).unwrap();

        let found = fixes(yaml, version, make_diagnostic(line, start, end, code));

        assert_eq!(titles(&found), [""; 0], "{yaml}");
    }

    #[test]
    fn a_fix_is_offered_in_the_document_whose_version_fits_alone() {
        let yaml = "%YAML 1.1\n---\na: 0o17\n...\n---\na: 0o17\n";
        let hint = |line| make_diagnostic(line, 3, 7, "yaml11Number");
        let error = |line| make_diagnostic(line, 3, 7, "schemaYaml11NumberType");

        assert_eq!(titles(&fixes(yaml, YamlVersion::V1_2, hint(2))), [""; 0]);
        assert_eq!(
            titles(&fixes(yaml, YamlVersion::V1_2, hint(5))),
            ["Decimal number: 15"]
        );
        assert_eq!(
            titles(&fixes(yaml, YamlVersion::V1_2, error(2))),
            ["Write as 15"]
        );
        assert_eq!(titles(&fixes(yaml, YamlVersion::V1_2, error(5))), [""; 0]);
    }

    #[test]
    fn a_diagnostic_inside_the_scalar_finds_nothing() {
        let found = fixes(
            "a: 1_000\n",
            YamlVersion::V1_2,
            make_diagnostic(0, 4, 6, "yaml11Number"),
        );

        assert_eq!(titles(&found), [""; 0]);
    }
}
