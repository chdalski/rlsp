// SPDX-License-Identifier: MIT

use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{CollectionStyle, LineIndex, Span};
use tower_lsp::lsp_types::{Diagnostic, DiagnosticSeverity, NumberOrString, Position, Range};

use crate::validation::{DiagnosticCategory, ValidationSettings};

/// Validate flow style usage in YAML documents.
///
/// Returns diagnostics for:
/// - Flow mappings (`{...}`) with code `flowMap`
/// - Flow sequences (`[...]`) with code `flowSeq`
///
/// Severity is taken from `settings`; returns an empty vec when
/// `settings.severity_for(FlowStyle)` is `None` (disabled). Empty collections
/// (`{}`, `[]`) produce no diagnostic. Uses the parser AST so plain scalars
/// containing `{`/`[` (e.g. `${{ env.VAR }}`) are never false-flagged.
///
/// Walks the whole tree, so its stack use follows the nesting depth, which the
/// loader bounds. Pass documents from a nesting-limited, non-`Resolved` load.
#[must_use]
pub fn validate_flow_style(
    docs: &[Document<Span>],
    settings: &ValidationSettings,
) -> Vec<Diagnostic> {
    let Some(severity) = settings.severity_for(DiagnosticCategory::FlowStyle) else {
        return Vec::new();
    };
    let mut diagnostics = Vec::new();
    for doc in docs {
        let idx = doc.line_index();
        collect_flow_style_diagnostics(&doc.root, Holder::Other, &mut diagnostics, severity, idx);
    }
    diagnostics
}

/// What holds a node, as far as the range of a flow collection needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Holder {
    /// A flow sequence: the node is one of its items and can be a single pair.
    FlowSequence,
    /// Anything else.
    Other,
}

impl Holder {
    /// The holder that the sequence `node` is for its items.
    pub(crate) const fn of_items(node: &Node<Span>) -> Self {
        match node {
            Node::Sequence {
                style: CollectionStyle::Flow,
                ..
            } => Self::FlowSequence,
            Node::Sequence { .. }
            | Node::Mapping { .. }
            | Node::Scalar { .. }
            | Node::Alias { .. } => Self::Other,
        }
    }
}

/// The range of the flow-style warning for the flow collection at `loc`.
///
/// The span of a flow collection ends at its closing bracket, the bracket not
/// included, so the range ends one column later.  A single pair in a flow
/// sequence (`a: 1` in `[a: 1, b]`) has no bracket: its span ends at the `,` or
/// `]` that follows it, and so does the range.
pub(crate) fn flow_collection_range(
    node: &Node<Span>,
    loc: Span,
    holder: Holder,
    idx: &LineIndex,
) -> Range {
    let (start_line, start_col) = idx.line_column(loc.start);
    let (end_line, end_col) = idx.line_column(loc.end);
    let closing_bracket =
        u32::from(!(holder == Holder::FlowSequence && starts_at_its_key(node, loc)));
    Range::new(
        Position::new(start_line.saturating_sub(1), start_col),
        Position::new(end_line.saturating_sub(1), end_col + closing_bracket),
    )
}

/// Whether the mapping `node` starts where its first key starts: a `{` or the
/// `?` of an explicit key would stand before the key.  In a flow sequence this
/// is a single pair with an implicit key.  (A property of the key stands before
/// the span of the key and of the pair alike.)
fn starts_at_its_key(node: &Node<Span>, loc: Span) -> bool {
    let Node::Mapping { entries, .. } = node else {
        return false;
    };
    entries.first().is_some_and(|(key, _)| {
        let key_loc = match key {
            Node::Scalar { loc, .. }
            | Node::Mapping { loc, .. }
            | Node::Sequence { loc, .. }
            | Node::Alias { loc, .. } => loc,
        };
        key_loc.start == loc.start
    })
}

/// Recursively walk a node and emit diagnostics for non-empty flow collections.
fn collect_flow_style_diagnostics(
    node: &Node<Span>,
    holder: Holder,
    diagnostics: &mut Vec<Diagnostic>,
    severity: DiagnosticSeverity,
    idx: &LineIndex,
) {
    let code_and_message = match node {
        Node::Mapping {
            style: CollectionStyle::Flow,
            entries,
            ..
        } if !entries.is_empty() => {
            Some(("flowMap", "Flow mapping style: use block style instead"))
        }
        Node::Sequence {
            style: CollectionStyle::Flow,
            items,
            ..
        } if !items.is_empty() => Some(("flowSeq", "Flow sequence style: use block style instead")),
        Node::Mapping { .. } | Node::Sequence { .. } | Node::Scalar { .. } | Node::Alias { .. } => {
            None
        }
    };
    match node {
        Node::Mapping { entries, loc, .. } => {
            if let Some((code, message)) = code_and_message {
                let range = flow_collection_range(node, *loc, holder, idx);
                diagnostics.push(flow_diagnostic(code, message, severity, range));
            }
            for (key, value) in entries {
                collect_flow_style_diagnostics(key, Holder::Other, diagnostics, severity, idx);
                collect_flow_style_diagnostics(value, Holder::Other, diagnostics, severity, idx);
            }
        }
        Node::Sequence { items, loc, .. } => {
            if let Some((code, message)) = code_and_message {
                let range = flow_collection_range(node, *loc, holder, idx);
                diagnostics.push(flow_diagnostic(code, message, severity, range));
            }
            let holder = Holder::of_items(node);
            for item in items {
                collect_flow_style_diagnostics(item, holder, diagnostics, severity, idx);
            }
        }
        Node::Scalar { .. } | Node::Alias { .. } => {}
    }
}

fn flow_diagnostic(
    code: &str,
    message: &str,
    severity: DiagnosticSeverity,
    range: Range,
) -> Diagnostic {
    Diagnostic {
        range,
        severity: Some(severity),
        code: Some(NumberOrString::String(code.to_string())),
        message: message.to_string(),
        source: Some("rlsp-yaml".to_string()),
        ..Diagnostic::default()
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use tower_lsp::lsp_types::DiagnosticSeverity;

    use super::*;
    use crate::test_utils::{assert_loads, parse_docs, staircase, text_of};
    use crate::validation::ValidationSettings;

    // ---- Flow Style Validator: Happy Paths / Edge Cases / Empty Collections ----

    #[rstest]
    #[case::block_only("key:\n  nested: value\n")]
    #[case::empty_document("")]
    #[case::brackets_in_double_quotes("message: \"array is [1,2,3]\"\n")]
    #[case::braces_in_single_quotes("message: 'object is {a: 1}'\n")]
    #[case::empty_flow_mapping("status: {}\n")]
    #[case::empty_flow_sequence("items: []\n")]
    #[case::flow_mapping_spaces_only("status: { }\n")]
    #[case::flow_mapping_multiple_spaces("status: {  }\n")]
    #[case::flow_sequence_spaces_only("items: [  ]\n")]
    #[case::multiple_empty_collections_one_line("a: {}\nb: []\n")]
    #[case::braces_inside_single_quoted_string("msg: 'value with {braces}'\n")]
    fn flow_style_returns_empty(#[case] input: &str) {
        let docs = parse_docs(input);
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert!(result.is_empty());
    }

    #[rstest]
    #[case::flow_mapping("config: {key: value}\n", 1)]
    #[case::flow_sequence("items: [one, two, three]\n", 1)]
    #[case::both_types_on_two_lines("config: {key: value}\nitems: [a, b]\n", 2)]
    #[case::nested_flow_styles("data: {outer: [inner]}\n", 2)]
    #[case::multi_document("doc1: {a: 1}\n---\ndoc2: [x]\n", 2)]
    #[case::sibling_sequences_in_flow_sequence("data: [[1, 2], [3, 4]]\n", 3)]
    #[case::outer_nonempty_inner_empty("data: {a: {}}\n", 1)]
    #[case::mixed_empty_nonempty("a: {}\nb: {x: 1}\n", 1)]
    #[case::flow_detected_after_single_quote_ends("msg: 'quoted' \nreal: {a: 1}\n", 1)]
    fn flow_style_count(#[case] input: &str, #[case] expected: usize) {
        let docs = parse_docs(input);
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(result.len(), expected);
    }

    #[rstest]
    #[case::flow_mapping("config: {key: value}\n")]
    #[case::flow_sequence("items: [a, b]\n")]
    fn flow_style_range_start_line_zero(#[case] input: &str) {
        let docs = parse_docs(input);
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(result.len(), 1);
        assert_eq!(result[0].range.start.line, 0);
    }

    // ---- Flow Style Validator: standalone ----

    #[test]
    fn should_detect_flow_mapping() {
        let docs = parse_docs("config: {key: value}\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(result.len(), 1);
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::WARNING));
        assert!(
            matches!(result[0].code.as_ref(), Some(NumberOrString::String(s)) if s == "flowMap")
        );
    }

    #[test]
    fn should_detect_flow_sequence() {
        let docs = parse_docs("items: [one, two, three]\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(result.len(), 1);
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::WARNING));
        assert!(
            matches!(result[0].code.as_ref(), Some(NumberOrString::String(s)) if s == "flowSeq")
        );
    }

    #[test]
    fn should_detect_both_flow_mapping_and_sequence() {
        let docs = parse_docs("config: {key: value}\nitems: [a, b]\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(result.len(), 2);
        let has_flow_map = result
            .iter()
            .any(|d| matches!(d.code.as_ref(), Some(NumberOrString::String(s)) if s == "flowMap"));
        let has_flow_seq = result
            .iter()
            .any(|d| matches!(d.code.as_ref(), Some(NumberOrString::String(s)) if s == "flowSeq"));
        assert!(has_flow_map);
        assert!(has_flow_seq);
    }

    #[test]
    fn should_warn_on_outer_but_not_inner_empty_flow_mapping() {
        // Outer `{a: {}}` is non-empty → warns; inner `{}` is empty → no extra warn.
        let docs = parse_docs("data: {a: {}}\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(result.len(), 1);
        assert!(
            matches!(result[0].code.as_ref(), Some(NumberOrString::String(s)) if s == "flowMap")
        );
    }

    #[test]
    fn should_warn_only_on_non_empty_when_mixed_with_empty() {
        let docs = parse_docs("a: {}\nb: {x: 1}\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(result.len(), 1);
        assert_eq!(result[0].range.start.line, 1);
    }

    // ---- Flow Style Validator: API contract — diagnostic field identity ----

    #[test]
    fn flow_map_diagnostic_message_text() {
        let docs = parse_docs("config: {key: value}\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(
            result[0].message,
            "Flow mapping style: use block style instead"
        );
    }

    #[test]
    fn flow_seq_diagnostic_message_text() {
        let docs = parse_docs("items: [a, b]\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(
            result[0].message,
            "Flow sequence style: use block style instead"
        );
    }

    #[test]
    fn flow_map_diagnostic_source() {
        let docs = parse_docs("config: {key: value}\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(result[0].source.as_deref(), Some("rlsp-yaml"));
    }

    #[test]
    fn flow_seq_diagnostic_source() {
        let docs = parse_docs("items: [a, b]\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(result[0].source.as_deref(), Some("rlsp-yaml"));
    }

    // ---- Flow Style Validator: GHA-style plain scalar expressions ----

    #[test]
    fn gha_expression_in_plain_scalar_no_diagnostic() {
        // `${{ … }}` is a plain scalar in block context — AST does not see a flow mapping.
        let docs = parse_docs("token: ${{ secrets.GITHUB_TOKEN }}\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert!(result.is_empty());
    }

    #[test]
    fn gha_expression_double_brace_no_diagnostic() {
        let docs = parse_docs("run: echo ${{ env.MY_VAR }}\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert!(result.is_empty());
    }

    #[test]
    fn gha_expression_nested_no_diagnostic() {
        let docs = parse_docs("env:\n  TOKEN: ${{ secrets.TOKEN }}\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert!(result.is_empty());
    }

    #[test]
    fn gha_expression_alongside_real_flow_map() {
        // GHA expression line: zero diagnostics; real flow map line: one diagnostic.
        let docs = parse_docs("token: ${{ secrets.TOKEN }}\nconfig: {key: value}\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(result.len(), 1);
        assert!(
            matches!(result[0].code.as_ref(), Some(NumberOrString::String(s)) if s == "flowMap")
        );
    }

    // ---- Flow Style Validator: multi-line flow collections ----

    #[test]
    fn multiline_flow_map_detected() {
        // Current text scanner misses multi-line flow maps; AST walk finds them.
        // Closing `}` must be indented >= the key column per YAML 1.2 flow rules.
        let docs = parse_docs("foo: {\n       a: 1,\n     }\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(result.len(), 1);
        assert!(
            matches!(result[0].code.as_ref(), Some(NumberOrString::String(s)) if s == "flowMap")
        );
    }

    #[test]
    fn multiline_flow_seq_detected() {
        let docs = parse_docs("items: [\n         a,\n         b,\n       ]\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(result.len(), 1);
        assert!(
            matches!(result[0].code.as_ref(), Some(NumberOrString::String(s)) if s == "flowSeq")
        );
    }

    #[test]
    fn multiline_flow_map_range_starts_on_opening_line() {
        let docs = parse_docs("foo: {\n       a: 1,\n     }\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(result[0].range.start.line, 0);
    }

    // ---- Flow Style Validator: no double-reporting ----

    #[test]
    fn nested_nonempty_flow_maps_no_double_report() {
        // outer {outer: {inner: 1}} → 2 diagnostics (one each), not more.
        let docs = parse_docs("data: {outer: {inner: 1}}\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(result.len(), 2);
        assert!(
            result.iter().all(
                |d| matches!(d.code.as_ref(), Some(NumberOrString::String(s)) if s == "flowMap")
            )
        );
    }

    // ---- Flow Style Validator: empty-collection edge cases ----

    #[test]
    fn empty_nested_seq_inside_nonempty_map_no_extra_diagnostic() {
        // {a: []} → 1 diagnostic for the outer map; inner empty seq: none.
        let docs = parse_docs("data: {a: []}\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        assert_eq!(result.len(), 1);
        assert!(
            matches!(result[0].code.as_ref(), Some(NumberOrString::String(s)) if s == "flowMap")
        );
    }

    // ---- Flow Style Validator: GHA expression regression (Task 3) ----

    #[test]
    fn flow_style_ignores_github_actions_expressions() {
        // Regression guard: all four expression forms must produce zero diagnostics;
        // the real flow mapping in the same document must still be detected.
        let yaml = "\
jobs:
  build:
    env:
      TOKEN: ${{ secrets.GITHUB_TOKEN }}
      MATRIX_JSON: ${{ fromJSON(needs.x.outputs.y) }}
      COMBINED: ${{ x }} and ${{ y }}
    strategy:
      matrix: { target: linux, os: ubuntu }
";
        let docs = parse_docs(yaml);
        let result = validate_flow_style(&docs, &ValidationSettings::default());

        // Only the real flow mapping on the `matrix:` line should be reported.
        assert_eq!(
            result.len(),
            1,
            "expected exactly 1 diagnostic (matrix line), got: {result:?}"
        );
        assert!(
            matches!(result[0].code.as_ref(), Some(NumberOrString::String(s)) if s == "flowMap"),
            "expected flowMap diagnostic on matrix line, got: {:?}",
            result[0].code,
        );
    }

    // ---- Flow Style Validator: severity propagation ----

    #[test]
    fn validate_flow_style_none_returns_empty_on_triggering_input() {
        let docs = parse_docs("config: {key: value}\n");
        let settings = ValidationSettings {
            flow_style: None,
            duplicate_keys: None,
        };
        let result = validate_flow_style(&docs, &settings);
        assert!(
            result.is_empty(),
            "disabled flow_style must suppress all diagnostics"
        );
    }

    #[test]
    fn validate_flow_style_error_severity_produces_error_diagnostics() {
        let docs = parse_docs("config: {key: value}\n");
        let settings = ValidationSettings {
            flow_style: Some(DiagnosticSeverity::ERROR),
            duplicate_keys: None,
        };
        let result = validate_flow_style(&docs, &settings);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::ERROR));
    }

    #[test]
    fn validate_flow_style_default_settings_produces_warning() {
        let docs = parse_docs("config: {key: value}\n");
        let result = validate_flow_style(&docs, &ValidationSettings::default());
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::WARNING));
    }

    // ---- Flow Style Validator: Nesting Depth ----
    //
    // The validator reads whole documents: a flow collection is reported
    // wherever it sits.  `d` is the number of collections around the node.

    /// The code and the range of every flow-style warning for `yaml`, the range
    /// as `(start column, end column)` on line 0.
    fn flow_codes_and_columns(yaml: &str) -> Vec<(String, u32, u32)> {
        validate_flow_style(&parse_docs(yaml), &ValidationSettings::default())
            .into_iter()
            .map(|d| {
                let code = match d.code {
                    Some(NumberOrString::String(code)) => code,
                    Some(NumberOrString::Number(_)) | None => String::new(),
                };
                assert_eq!((d.range.start.line, d.range.end.line), (0, 0), "{yaml:?}");
                (code, d.range.start.character, d.range.end.character)
            })
            .collect()
    }

    // The range of a flow collection ends after its closing bracket.  A single
    // pair in a flow sequence has no bracket of its own: its range ends where
    // the `,` or `]` after it starts.
    #[rstest]
    #[case::two_single_pairs("[a: 1, b: 2]\n", &[("flowSeq", 0, 12), ("flowMap", 1, 5), ("flowMap", 7, 11)])]
    #[case::single_pair_before_the_closing_bracket("[a: 1]\n", &[("flowSeq", 0, 6), ("flowMap", 1, 5)])]
    #[case::single_pair_with_a_key_property("[&x a: 1, b]\n", &[("flowSeq", 0, 12), ("flowMap", 4, 8)])]
    #[case::flow_mapping_in_a_flow_sequence("[{a: 1}, b]\n", &[("flowSeq", 0, 11), ("flowMap", 1, 7)])]
    #[case::flow_mapping_as_a_value("k: {a: 1}\n", &[("flowMap", 3, 9)])]
    #[case::flow_mapping_in_a_block_sequence("- {a: 1}\n", &[("flowMap", 2, 8)])]
    fn the_range_of_a_flow_collection_ends_after_its_last_character(
        #[case] yaml: &str,
        #[case] expected: &[(&str, u32, u32)],
    ) {
        let expected: Vec<(String, u32, u32)> = expected
            .iter()
            .map(|&(code, start, end)| (code.to_string(), start, end))
            .collect();

        assert_eq!(flow_codes_and_columns(yaml), expected);
    }

    // Decisions entry "Single pair in a flow sequence": the AST does not tell a
    // pair with an explicit key from a flow mapping in braces, so its range
    // stays one column too long and covers the `,` or `]` after it.
    #[test]
    fn the_range_of_a_single_pair_with_an_explicit_key_covers_one_column_more() {
        assert_eq!(
            flow_codes_and_columns("[? a : 1]\n"),
            [("flowSeq".to_string(), 0, 9), ("flowMap".to_string(), 1, 9)]
        );
    }

    fn flow_codes_and_texts(yaml: &str) -> Vec<(String, String)> {
        assert_loads(yaml);
        validate_flow_style(&parse_docs(yaml), &ValidationSettings::default())
            .into_iter()
            .map(|d| {
                let Some(NumberOrString::String(code)) = d.code else {
                    panic!("a code is set");
                };
                (code, text_of(yaml, d.range))
            })
            .collect()
    }

    #[rstest]
    #[case::sequences("flowSeq", "[", "]", "[1]")]
    #[case::mappings("flowMap", "{k: ", "}", "{k: 1}")]
    fn flow_collections_at_every_depth_are_all_reported(
        #[case] code: &str,
        #[case] open: &str,
        #[case] close: &str,
        #[case] deepest: &str,
        #[values(0, 99, 100, 101, 255)] d: usize,
    ) {
        let yaml = format!("a: {}1{}\n", open.repeat(d), close.repeat(d));
        let found = flow_codes_and_texts(&yaml);

        assert_eq!(found.len(), d);
        assert!(found.iter().all(|(c, _)| c == code));
        if d > 0 {
            assert_eq!(found.last().unwrap().1, deepest);
        }
    }

    #[rstest]
    #[case::block_mappings("k:", "k: {a: 1}", "flowMap", "{a: 1}")]
    #[case::block_sequences("-", "- [a]", "flowSeq", "[a]")]
    fn a_flow_collection_below_block_nesting_is_reported(
        #[case] step: &str,
        #[case] last: &str,
        #[case] code: &str,
        #[case] shown: &str,
        #[values(0, 99, 100, 101, 254)] d: usize,
    ) {
        let yaml = format!("{}{}{last}\n", staircase(d, step), "  ".repeat(d));
        let found = flow_codes_and_texts(&yaml);

        assert_eq!(found, [(code.to_string(), shown.to_string())]);
    }

    #[test]
    fn a_flow_collection_inside_a_complex_key_at_depth_is_reported() {
        let indent = "  ".repeat(101);
        let yaml = format!("{}{indent}? {{a: 1}}\n{indent}: v\n", staircase(101, "k:"));

        assert_eq!(
            flow_codes_and_texts(&yaml),
            [("flowMap".to_string(), "{a: 1}".to_string())]
        );
    }
}
