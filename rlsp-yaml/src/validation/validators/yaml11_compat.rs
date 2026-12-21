// SPDX-License-Identifier: MIT

use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{LineIndex, Span};
use tower_lsp::lsp_types::{Diagnostic, DiagnosticSeverity, NumberOrString, Position, Range};

use crate::scalar_helpers::{
    OctalReadings, without_leading_zeros, yaml11_octal_readings, yaml12_octal_spelling,
};

use super::truncate_name;
use crate::server::YamlVersion;

/// Validate YAML 1.1 compatibility for plain scalars.
///
/// Returns diagnostics for plain scalar values that have different semantics in
/// YAML 1.1 vs YAML 1.2:
/// - YAML 1.1 boolean forms (`yes`, `no`, `on`, `off`, `y`, `n`, and their
///   case variants) → `yaml11Boolean` WARNING
/// - C-style octal literals that the versions read as different numbers
///   (`0755`: 493 in YAML 1.1, 755 in YAML 1.2) → `yaml11Octal` INFORMATION;
///   `007` is 7 in both and gets none, and neither does a scalar with a tag
///   the author wrote
///
/// Only plain (unquoted) scalars are checked. Quoted scalars are already
/// unambiguously strings in both versions.
///
/// Walks the whole tree, so its stack use follows the nesting depth, which the
/// loader bounds. Pass documents from a nesting-limited, non-`Resolved` load.
#[must_use]
pub fn validate_yaml11_compat(docs: &[Document<Span>]) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    // A hint about the other version is for a document read as YAML 1.2.
    for doc in docs
        .iter()
        .filter(|doc| YamlVersion::of(doc) == YamlVersion::V1_2)
    {
        let idx = doc.line_index();
        collect_yaml11_diagnostics(&doc.root, &mut diagnostics, idx);
    }
    diagnostics
}

/// Recursively walk a YAML node and emit diagnostics for YAML 1.1 compatibility issues.
fn collect_yaml11_diagnostics(
    node: &Node<Span>,
    diagnostics: &mut Vec<Diagnostic>,
    idx: &LineIndex,
) {
    match node {
        Node::Scalar {
            value, style, loc, ..
        } => {
            if *style == rlsp_yaml_parser::ScalarStyle::Plain {
                if crate::scalar_helpers::is_yaml11_bool(value) {
                    let canonical = crate::scalar_helpers::yaml11_bool_canonical(value);
                    let (start_line_1based, start_col) = idx.line_column(loc.start);
                    let (_, end_col) = idx.line_column(loc.end);
                    let start_line = start_line_1based.saturating_sub(1);
                    diagnostics.push(Diagnostic {
                        range: Range::new(
                            Position::new(start_line, start_col),
                            Position::new(start_line, end_col),
                        ),
                        severity: Some(DiagnosticSeverity::WARNING),
                        code: Some(NumberOrString::String("yaml11Boolean".to_string())),
                        message: format!(
                            "\"{value}\" is a boolean in YAML 1.1 but a string in YAML 1.2. \
                             Most tools use 1.1 parsers and will interpret this as {canonical}. \
                             Quote it (\"{value}\") or use {canonical}."
                        ),
                        source: Some("rlsp-yaml".to_string()),
                        ..Diagnostic::default()
                    });
                } else if let Some(readings) = yaml11_octal_readings(node) {
                    let (start_line_1based, start_col) = idx.line_column(loc.start);
                    let (_, end_col) = idx.line_column(loc.end);
                    let start_line = start_line_1based.saturating_sub(1);
                    diagnostics.push(Diagnostic {
                        range: Range::new(
                            Position::new(start_line, start_col),
                            Position::new(start_line, end_col),
                        ),
                        severity: Some(DiagnosticSeverity::INFORMATION),
                        code: Some(NumberOrString::String("yaml11Octal".to_string())),
                        message: octal_message(value, readings),
                        source: Some("rlsp-yaml".to_string()),
                        ..Diagnostic::default()
                    });
                }
            }
        }
        Node::Mapping { entries, .. } => {
            for (key, value) in entries {
                collect_yaml11_diagnostics(key, diagnostics, idx);
                collect_yaml11_diagnostics(value, diagnostics, idx);
            }
        }
        Node::Sequence { items, .. } => {
            for item in items {
                collect_yaml11_diagnostics(item, diagnostics, idx);
            }
        }
        Node::Alias { .. } => {}
    }
}

/// The message of the `yaml11Octal` hint: what each version reads in the
/// scalar text `value`, and the spelling for each thing the author may have
/// meant.
fn octal_message(value: &str, readings: OctalReadings) -> String {
    let number = |read: Option<i64>| read.map_or_else(String::new, |read| format!(" {read}"));
    format!(
        "\"{}\" is the octal number{} in YAML 1.1 and the decimal number{} in YAML 1.2. \
         Write {} for the octal number in YAML 1.2, {} for the decimal number, or quote it \
         for the text.",
        truncate_name(value),
        number(readings.yaml11),
        number(readings.yaml12),
        truncate_name(&yaml12_octal_spelling(value).unwrap_or_default()),
        truncate_name(&without_leading_zeros(value)),
    )
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use tower_lsp::lsp_types::{DiagnosticSeverity, NumberOrString};

    use super::*;
    use crate::test_utils::{
        assert_loads, nested_flow, parse_docs, parse_docs_as, staircase, text_of,
    };
    use crate::validation::ValidationSettings;

    fn parse_yaml11(text: &str) -> Vec<Diagnostic> {
        let docs = parse_docs(text);
        validate_yaml11_compat(&docs)
    }

    #[test]
    fn yaml11_bool_plain_yes_emits_warning() {
        let result = parse_yaml11("value: yes\n");

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String("yaml11Boolean".to_string()))
        );
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::WARNING));
        let msg = &result[0].message;
        assert!(msg.contains("yes"), "message should contain the value");
        assert!(
            msg.contains("true"),
            "message should mention canonical form (yes → true)"
        );
    }

    #[rstest]
    #[case::yes_lowercase("yes")]
    #[case::yes_titlecase("Yes")]
    #[case::yes_uppercase("YES")]
    #[case::on_lowercase("on")]
    #[case::on_titlecase("On")]
    #[case::on_uppercase("ON")]
    #[case::y_lowercase("y")]
    #[case::y_uppercase("Y")]
    fn yaml11_bool_all_true_forms_emit_warning(#[case] value: &str) {
        let text = format!("k: {value}\n");
        let result = parse_yaml11(&text);

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String("yaml11Boolean".to_string()))
        );
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::WARNING));
    }

    #[rstest]
    #[case::no_lowercase("no")]
    #[case::no_titlecase("No")]
    #[case::no_uppercase("NO")]
    #[case::off_lowercase("off")]
    #[case::off_titlecase("Off")]
    #[case::off_uppercase("OFF")]
    #[case::n_lowercase("n")]
    #[case::n_uppercase("N")]
    fn yaml11_bool_all_false_forms_emit_warning(#[case] value: &str) {
        let text = format!("k: {value}\n");
        let result = parse_yaml11(&text);

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String("yaml11Boolean".to_string()))
        );
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::WARNING));
    }

    #[test]
    fn yaml11_bool_quoted_double_no_diagnostic() {
        let result = parse_yaml11("value: \"yes\"\n");

        assert!(result.is_empty());
    }

    #[test]
    fn yaml11_bool_quoted_single_no_diagnostic() {
        let result = parse_yaml11("value: 'yes'\n");

        assert!(result.is_empty());
    }

    #[test]
    fn yaml11_bool_as_mapping_key_emits_diagnostic() {
        // Keys are Node::Scalar too — all plain scalars are walked.
        let result = parse_yaml11("yes: value\n");

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String("yaml11Boolean".to_string()))
        );
    }

    #[test]
    fn yaml11_bool_yaml12_true_no_diagnostic() {
        let result = parse_yaml11("value: true\n");

        assert!(result.is_empty());
    }

    #[test]
    fn yaml11_bool_multiple_in_one_document() {
        let result = parse_yaml11("a: yes\nb: no\nc: on\n");

        assert_eq!(result.len(), 3);
        assert!(
            result
                .iter()
                .all(|d| d.code == Some(NumberOrString::String("yaml11Boolean".to_string())))
        );
        assert!(
            result
                .iter()
                .all(|d| d.severity == Some(DiagnosticSeverity::WARNING))
        );
    }

    #[test]
    fn yaml11_bool_diagnostic_message_canonical_true() {
        let result = parse_yaml11("value: yes\n");

        assert_eq!(result.len(), 1);
        let msg = &result[0].message;
        assert!(msg.contains("yes"), "message should include the value");
        assert!(
            msg.contains("true"),
            "message should include canonical YAML 1.2 form"
        );
        assert!(
            msg.contains("\"yes\""),
            "message should suggest quoting as \"yes\""
        );
    }

    #[test]
    fn yaml11_bool_diagnostic_message_canonical_false() {
        let result = parse_yaml11("value: no\n");

        assert_eq!(result.len(), 1);
        let msg = &result[0].message;
        assert!(msg.contains("no"), "message should include the value");
        assert!(
            msg.contains("false"),
            "message should include canonical YAML 1.2 form"
        );
        assert!(
            msg.contains("\"no\""),
            "message should suggest quoting as \"no\""
        );
    }

    #[test]
    fn yaml11_octal_plain_emits_information() {
        let result = parse_yaml11("mode: 0755\n");

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String("yaml11Octal".to_string()))
        );
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::INFORMATION));
    }

    #[test]
    fn yaml11_octal_single_zero_no_diagnostic() {
        let result = parse_yaml11("count: 0\n");

        assert!(result.is_empty());
    }

    #[test]
    fn yaml11_octal_quoted_double_no_diagnostic() {
        let result = parse_yaml11("mode: \"0755\"\n");

        assert!(result.is_empty());
    }

    #[test]
    fn yaml11_octal_yaml12_notation_no_diagnostic() {
        let result = parse_yaml11("mode: 0o755\n");

        assert!(result.is_empty());
    }

    // "Diagnostics" in `rlsp-yaml/AGENTS.md`: the hint says what each version
    // reads.
    #[test]
    fn yaml11_octal_message_says_what_each_version_reads() {
        let result = parse_yaml11("mode: 0755\n");

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].message,
            "\"0755\" is the octal number 493 in YAML 1.1 and the decimal number 755 in \
             YAML 1.2. Write 0o755 for the octal number in YAML 1.2, 755 for the decimal \
             number, or quote it for the text."
        );
    }

    // Rule 5 of "The Type of a Scalar": a hint about the other version needs
    // the versions to disagree.
    #[rstest]
    #[case::seven("file: 007\n")]
    #[case::zero("file: 00\n")]
    fn a_leading_zero_number_both_versions_read_alike_gets_no_hint(#[case] text: &str) {
        assert_eq!(parse_yaml11(text), []);
    }

    // `0899` is no octal number of YAML 1.1, which reads a string there: the
    // octal hint does not apply to it.
    #[test]
    fn a_leading_zero_text_that_is_no_yaml11_octal_gets_no_octal_hint() {
        let result = parse_yaml11("file: 0899\n");

        assert!(
            result
                .iter()
                .all(|d| d.code != Some(NumberOrString::String("yaml11Octal".to_string()))),
            "{result:?}"
        );
    }

    // Rule 1 of "The Type of a Scalar": a written tag fixes the type, and no
    // hint about the other version applies to it.
    #[rstest]
    #[case::int_tag("mode: !!int 0755\n")]
    #[case::string_tag("mode: !!str 0755\n")]
    #[case::local_tag("mode: !mode 0755\n")]
    fn a_scalar_with_a_written_tag_gets_no_octal_hint(#[case] text: &str) {
        assert_eq!(parse_yaml11(text), []);
    }

    #[test]
    fn an_octal_too_long_for_a_value_is_named_without_one() {
        let digits = "7".repeat(40);
        let result = parse_yaml11(&format!("mode: 0{digits}\n"));

        assert_eq!(result.len(), 1);
        assert!(
            result[0]
                .message
                .contains("is the octal number in YAML 1.1 and the decimal number in YAML 1.2."),
            "{}",
            result[0].message
        );
    }

    #[test]
    fn the_octal_message_shortens_a_long_text() {
        let result = parse_yaml11(&format!("mode: 0{}\n", "7".repeat(5000)));

        assert_eq!(result.len(), 1);
        assert!(result[0].message.len() < 600, "{}", result[0].message.len());
    }

    #[test]
    fn yaml11_bool_and_octal_in_same_document() {
        let result = parse_yaml11("flag: yes\nmode: 0755\n");

        assert_eq!(result.len(), 2);
        let codes: Vec<_> = result.iter().map(|d| d.code.as_ref().unwrap()).collect();
        assert!(
            codes
                .iter()
                .any(|c| *c == &NumberOrString::String("yaml11Boolean".to_string()))
        );
        assert!(
            codes
                .iter()
                .any(|c| *c == &NumberOrString::String("yaml11Octal".to_string()))
        );
    }

    #[test]
    fn yaml11_empty_document_no_diagnostics() {
        let result = parse_yaml11("");

        assert!(result.is_empty());
    }

    #[test]
    fn yaml11_in_nested_mapping() {
        let result = parse_yaml11("outer:\n  inner: yes\n");

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String("yaml11Boolean".to_string()))
        );
    }

    #[test]
    fn yaml11_in_sequence() {
        let result = parse_yaml11("items:\n  - yes\n  - no\n");

        assert_eq!(result.len(), 2);
        assert!(
            result
                .iter()
                .all(|d| d.code == Some(NumberOrString::String("yaml11Boolean".to_string())))
        );
    }

    // ---- A document read as YAML 1.1 gets no hint about YAML 1.1 ----

    #[test]
    fn a_document_read_as_yaml_1_1_gets_no_hint() {
        let text = "%YAML 1.1\n---\na: yes\nb: 0755\n...\n%YAML 1.2\n---\na: yes\nb: 0755\n";
        let docs = parse_docs_as(text, YamlVersion::V1_2);

        let lines: Vec<u32> = validate_yaml11_compat(&docs)
            .iter()
            .map(|d| d.range.start.line)
            .collect();

        // The hints are for the second document alone.
        assert_eq!(lines, [7, 8]);
    }

    #[test]
    fn a_yaml_1_2_document_in_a_file_of_yaml_1_1_gets_its_hints() {
        let text = "a: yes\n...\n%YAML 1.2\n---\na: yes\n";
        let docs = parse_docs_as(text, YamlVersion::V1_1);

        let lines: Vec<u32> = validate_yaml11_compat(&docs)
            .iter()
            .map(|d| d.range.start.line)
            .collect();

        assert_eq!(lines, [4]);
    }

    // ---- Validators that read no scalar type ----
    //
    // The validators checked below compare keys as text and look at styles:
    // what the YAML version of a document reads in a scalar does not change
    // their diagnostics.

    #[test]
    fn validators_that_read_no_type_ignore_yaml_1_1_words() {
        let text_with_v1_1_keywords = "on: push\nyes: true\n";
        let text_plain = "push_trigger: push\nenabled: true\n";

        // validate_duplicate_keys: no duplicates in either text.
        let default_settings = ValidationSettings::default();
        assert_eq!(
            crate::validation::validators::validate_duplicate_keys(
                &rlsp_yaml_parser::load(text_with_v1_1_keywords).unwrap_or_default(),
                &default_settings,
            )
            .len(),
            crate::validation::validators::validate_duplicate_keys(
                &rlsp_yaml_parser::load(text_plain).unwrap_or_default(),
                &default_settings,
            )
            .len(),
            "duplicate-key diagnostics must not differ based on v1.1 keyword presence"
        );

        // validate_flow_style: no flow collections in either text.
        assert_eq!(
            crate::validation::validators::validate_flow_style(
                &rlsp_yaml_parser::load(text_with_v1_1_keywords).unwrap_or_default(),
                &default_settings,
            )
            .len(),
            crate::validation::validators::validate_flow_style(
                &rlsp_yaml_parser::load(text_plain).unwrap_or_default(),
                &default_settings,
            )
            .len(),
            "flow-style diagnostics must not differ based on v1.1 keyword presence"
        );
    }

    // ---- YAML 1.1 Compatibility Validator: Nesting Depth ----
    //
    // The validator reads whole documents: a scalar is checked wherever it
    // sits.  `d` is the number of collections around the node.

    fn yaml11_diagnostics(yaml: &str) -> Vec<Diagnostic> {
        assert_loads(yaml);
        validate_yaml11_compat(&parse_docs(yaml))
    }

    #[rstest]
    #[case::boolean("yes", "yaml11Boolean")]
    #[case::octal("0755", "yaml11Octal")]
    fn a_yaml11_scalar_at_any_depth_is_reported(
        #[case] value: &str,
        #[case] code: &str,
        #[values(0, 99, 100, 101, 255)] d: usize,
    ) {
        let yaml = format!("a: {}\n", nested_flow(d, value));
        let result = yaml11_diagnostics(&yaml);

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String(code.to_string()))
        );
        assert_eq!(result[0].range.start.line, 0);
        assert_eq!(
            result[0].range.start.character,
            u32::try_from(3 + d).unwrap()
        );
        assert_eq!(text_of(&yaml, result[0].range), value);
    }

    fn yes_in_flow(d: usize) -> String {
        format!("a: {}\n", nested_flow(d, "yes"))
    }

    fn yes_as_block_mapping_value(d: usize) -> String {
        format!("{}{}k: yes\n", staircase(d, "k:"), "  ".repeat(d))
    }

    fn yes_as_block_mapping_key(d: usize) -> String {
        format!("{}{}yes: 1\n", staircase(d, "k:"), "  ".repeat(d))
    }

    fn yes_in_block_sequence(d: usize) -> String {
        format!("{}{}- yes\n", staircase(d, "-"), "  ".repeat(d))
    }

    #[rstest]
    #[case::flow_sequences(yes_in_flow)]
    #[case::block_mapping_value(yes_as_block_mapping_value)]
    #[case::block_mapping_key(yes_as_block_mapping_key)]
    #[case::block_sequences(yes_in_block_sequence)]
    fn a_yaml11_scalar_is_reported_in_each_nesting_form(
        #[case] build: fn(usize) -> String,
        #[values(101, 200)] d: usize,
    ) {
        let result = yaml11_diagnostics(&build(d));

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String("yaml11Boolean".to_string()))
        );
    }

    #[test]
    fn a_quoted_yaml11_scalar_at_depth_gives_no_diagnostic() {
        let yaml = format!("a: {}\n", nested_flow(255, "\"yes\""));

        assert!(yaml11_diagnostics(&yaml).is_empty());
    }
}
