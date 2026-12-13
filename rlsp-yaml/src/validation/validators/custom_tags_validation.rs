// SPDX-License-Identifier: MIT

use std::collections::HashMap;

use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{LineIndex, Span};
use tower_lsp::lsp_types::{Diagnostic, DiagnosticSeverity, NumberOrString};

use crate::lsp_util::span_to_lsp;

use super::custom_tag::{CustomTag, TagNodeType};

/// Validate custom YAML tags against an allowed set.
///
/// Returns warning diagnostics for any `!tag` found in the YAML documents that is not
/// listed in `allowed`. When `allowed` is empty, validation is skipped and an empty
/// vec is returned — no tags configured means no warnings.
///
/// When a tag name matches an entry that carries an `expected_type`, the node's actual
/// structure is compared against the expected type. A mismatch emits a `tagTypeMismatch`
/// diagnostic. Tags without a type annotation only emit `unknownTag` on non-match.
///
/// The range of a diagnostic is the tag as written in the source
/// (`Node::tag_loc`), not the node it tags; a tag without a source position
/// falls back to the node's span. Quoted scalars are never flagged because the
/// parser stores `tag: None` for them.
///
/// Walks the whole tree, so its stack use follows the nesting depth, which the
/// loader bounds. Pass documents from a nesting-limited, non-`Resolved` load.
#[must_use]
pub fn validate_custom_tags(docs: &[Document<Span>], allowed: &[CustomTag]) -> Vec<Diagnostic> {
    if allowed.is_empty() {
        return Vec::new();
    }

    // Build a name-keyed lookup. First entry for a given name wins (modeline dedup
    // happens upstream in server.rs).
    let tag_map: HashMap<&str, &CustomTag> =
        allowed.iter().rev().map(|t| (t.name.as_str(), t)).collect();

    let mut diagnostics = Vec::new();

    for doc in docs {
        let idx = doc.line_index();
        collect_tag_diagnostics(&doc.root, &tag_map, &mut diagnostics, idx);
    }

    diagnostics
}

/// Recursively walk a YAML node and emit diagnostics for unknown or mismatched tags.
fn collect_tag_diagnostics<'a>(
    node: &'a Node<Span>,
    tag_map: &HashMap<&str, &'a CustomTag>,
    diagnostics: &mut Vec<Diagnostic>,
    idx: &LineIndex,
) {
    // Check the tag and loc fields on this node (all non-Alias variants carry them).
    let tag_and_loc = match node {
        Node::Scalar { tag, loc, .. }
        | Node::Mapping { tag, loc, .. }
        | Node::Sequence { tag, loc, .. } => tag.as_deref().map(|t| (t, loc)),
        Node::Alias { .. } => None,
    };
    if let Some((tag_str, loc)) = tag_and_loc {
        let range = span_to_lsp(node.tag_loc().unwrap_or(*loc), idx);
        // Skip tags injected by the Core schema resolver — these are never user-supplied.
        if tag_str.starts_with("tag:yaml.org,2002:") {
            // Fall through to child recursion only.
        } else if let Some(custom_tag) = tag_map.get(tag_str) {
            // Tag is in the allowed set — check type annotation if present.
            if let Some(expected) = custom_tag.expected_type {
                let actual_matches = match expected {
                    TagNodeType::Scalar => matches!(node, Node::Scalar { .. }),
                    TagNodeType::Mapping => matches!(node, Node::Mapping { .. }),
                    TagNodeType::Sequence => matches!(node, Node::Sequence { .. }),
                };
                if !actual_matches {
                    let expected_name = match expected {
                        TagNodeType::Scalar => "scalar",
                        TagNodeType::Mapping => "mapping",
                        TagNodeType::Sequence => "sequence",
                    };
                    let actual_name = match node {
                        Node::Scalar { .. } => "scalar",
                        Node::Mapping { .. } => "mapping",
                        Node::Sequence { .. } => "sequence",
                        Node::Alias { .. } => "alias",
                    };
                    diagnostics.push(Diagnostic {
                        range,
                        severity: Some(DiagnosticSeverity::WARNING),
                        code: Some(NumberOrString::String("tagTypeMismatch".to_string())),
                        message: format!(
                            "Tag {tag_str} expects a {expected_name} but got a {actual_name}"
                        ),
                        source: Some("rlsp-yaml".to_string()),
                        ..Diagnostic::default()
                    });
                }
            }
        } else {
            diagnostics.push(Diagnostic {
                range,
                severity: Some(DiagnosticSeverity::WARNING),
                code: Some(NumberOrString::String("unknownTag".to_string())),
                message: format!("Unknown tag: {tag_str}"),
                source: Some("rlsp-yaml".to_string()),
                ..Diagnostic::default()
            });
        }
    }

    // Recurse into children.
    match node {
        Node::Mapping { entries, .. } => {
            for (key, value) in entries {
                collect_tag_diagnostics(key, tag_map, diagnostics, idx);
                collect_tag_diagnostics(value, tag_map, diagnostics, idx);
            }
        }
        Node::Sequence { items, .. } => {
            for item in items {
                collect_tag_diagnostics(item, tag_map, diagnostics, idx);
            }
        }
        Node::Scalar { .. } | Node::Alias { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use tower_lsp::lsp_types::Position;

    use super::*;
    use crate::test_utils::{assert_loads, nested_flow, parse_docs, staircase, text_of};

    fn tags_no_type(names: &[&str]) -> Vec<CustomTag> {
        names
            .iter()
            .map(|&n| CustomTag {
                name: n.to_string(),
                expected_type: None,
            })
            .collect()
    }

    // ---- Custom Tags Validator: Happy Paths / Multi-document / Nested ----

    #[rstest]
    #[case::allowed_tag_no_diagnostic("value: !include foo.yaml\n", &["!include"] as &[&str])]
    #[case::empty_allowed_skips_validation("value: !include foo.yaml\n", &[])]
    #[case::no_tags_in_document("key: value\nother: 123\n", &["!include"])]
    #[case::multi_doc_both_allowed("a: !include foo.yaml\n---\nb: !ref bar.yaml\n", &["!include", "!ref"])]
    fn custom_tags_returns_empty(#[case] input: &str, #[case] allowed_names: &[&str]) {
        let docs = parse_docs(input);
        let allowed = tags_no_type(allowed_names);
        let result = validate_custom_tags(&docs, &allowed);

        assert!(result.is_empty());
    }

    #[rstest]
    #[case::unknown_tag("value: !include foo.yaml\n", &["!other"] as &[&str])]
    #[case::multiple_tags_only_unknown_flagged("a: !include foo.yaml\nb: !ref bar.yaml\n", &["!include"])]
    #[case::nested_tagged_value("outer:\n  inner: !include nested.yaml\n", &["!other"])]
    fn custom_tags_single_diagnostic(#[case] input: &str, #[case] allowed_names: &[&str]) {
        let docs = parse_docs(input);
        let allowed = tags_no_type(allowed_names);
        let result = validate_custom_tags(&docs, &allowed);

        assert_eq!(result.len(), 1);
    }

    // ---- Custom Tags Validator: standalone ----

    #[test]
    fn unknown_tag_produces_warning_with_unknown_tag_code() {
        let text = "value: !include foo.yaml\n";
        let docs = parse_docs(text);
        let allowed = tags_no_type(&["!other"]);
        let result = validate_custom_tags(&docs, &allowed);

        assert_eq!(result.len(), 1);
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::WARNING));
        assert!(
            matches!(result[0].code.as_ref(), Some(NumberOrString::String(s)) if s == "unknownTag")
        );
        assert!(result[0].message.contains("!include"));
        assert_eq!(result[0].source.as_deref(), Some("rlsp-yaml"));
    }

    #[test]
    fn tags_in_multi_document_yaml_are_all_checked() {
        let text = "a: !include foo.yaml\n---\nb: !ref bar.yaml\n";
        let docs = parse_docs(text);

        // Neither allowed
        let neither = tags_no_type(&["!other"]);
        let result = validate_custom_tags(&docs, &neither);
        assert_eq!(result.len(), 2);

        // Both allowed
        let both = tags_no_type(&["!include", "!ref"]);
        let result = validate_custom_tags(&docs, &both);
        assert!(result.is_empty());
    }

    // ---- Custom Tags Validator: the range is the tag ----
    //
    // LSP 3.17, `Diagnostic.range`: "The range at which the message applies".
    // The message is about the tag, so the range is the tag as written.

    const HANDLE: &str = "%TAG !e! tag:example.com,2000:\n---\n";

    #[rstest]
    #[case::tag_on_the_line_of_its_scalar("k: !t v\n", "!t", (0, 3), "!t")]
    #[case::tag_on_a_sequence_item("items:\n  - !t v\n", "!t", (1, 4), "!t")]
    #[case::tag_on_its_own_line_above_a_collection("k: !t\n  a: 1\n", "!t", (0, 3), "!t")]
    #[case::tag_on_an_empty_block_node("k: !t\n", "!t", (0, 3), "!t")]
    #[case::tag_on_an_empty_flow_node("[!t]\n", "!t", (0, 1), "!t")]
    #[case::tag_written_with_a_handle(
        &format!("{HANDLE}!e!x a\n"),
        "tag:example.com,2000:x",
        (2, 0),
        "!e!x"
    )]
    #[case::verbatim_tag("k: !<tag:example.com,2000:x> v\n", "tag:example.com,2000:x", (0, 3), "!<tag:example.com,2000:x>")]
    fn both_diagnostics_have_the_range_of_the_tag(
        #[case] yaml: &str,
        #[case] name: &str,
        #[case] start: (u32, u32),
        #[case] written: &str,
    ) {
        let unknown = tag_diagnostics(yaml, &tags_no_type(&["!other"]));
        // No node is both a mapping and a sequence, so one of the two types
        // mismatches whatever the node is.
        let mismatch: Vec<Diagnostic> = [TagNodeType::Mapping, TagNodeType::Sequence]
            .into_iter()
            .flat_map(|expected_type| {
                let allowed = CustomTag {
                    name: name.to_string(),
                    expected_type: Some(expected_type),
                };
                tag_diagnostics(yaml, &[allowed])
            })
            .take(1)
            .collect();

        for (diagnostics, code) in [(unknown, "unknownTag"), (mismatch, "tagTypeMismatch")] {
            assert_eq!(diagnostics.len(), 1, "{code}");
            let diagnostic = &diagnostics[0];
            assert_eq!(
                diagnostic.code,
                Some(NumberOrString::String(code.to_string()))
            );
            assert_eq!(
                diagnostic.range.start,
                Position::new(start.0, start.1),
                "{code}"
            );
            assert_eq!(text_of(yaml, diagnostic.range), written, "{code}");
        }
    }

    #[test]
    fn a_tag_without_a_source_position_is_reported_on_its_node() {
        let yaml = "!t value\n";
        let mut docs = parse_docs(yaml);
        let Node::Scalar { meta, .. } = &mut docs[0].root else {
            panic!("the root is a scalar");
        };
        meta.as_mut().expect("the tag has a position").tag_loc = None;

        let unknown = validate_custom_tags(&docs, &tags_no_type(&["!other"]));
        let mismatch = validate_custom_tags(&docs, &[sequence_tag_named("!t")]);

        for diagnostics in [unknown, mismatch] {
            assert_eq!(diagnostics.len(), 1);
            assert_eq!(text_of(yaml, diagnostics[0].range), "value");
        }
    }

    #[test]
    fn repeated_tag_strings_each_emit_own_diagnostic() {
        let text = "a: !include file1.yaml\nb: !include file2.yaml\n";
        let docs = parse_docs(text);
        let allowed = tags_no_type(&["!other"]);
        let result = validate_custom_tags(&docs, &allowed);

        assert_eq!(result.len(), 2);
        assert_eq!(result[0].range.start.line, 0, "first node on line 0");
        assert_eq!(result[1].range.start.line, 1, "second node on line 1");
    }

    #[test]
    fn quoted_scalar_text_containing_tag_syntax_not_flagged() {
        let text = "note: \"use !include for files\"\n";
        let docs = parse_docs(text);
        let allowed = tags_no_type(&["!other"]);
        let result = validate_custom_tags(&docs, &allowed);

        assert!(
            result.is_empty(),
            "quoted scalar has tag: None — no diagnostic expected"
        );
    }

    // ---- validate_custom_tags: new type-annotation tests ----

    #[test]
    fn validate_custom_tags_empty_slice_skips_validation() {
        let docs = parse_docs("value: !include foo\n");
        let result = validate_custom_tags(&docs, &[]);
        assert!(result.is_empty());
    }

    #[test]
    fn validate_custom_tags_tag_in_allowed_no_type_annotation_no_diagnostic() {
        let docs = parse_docs("value: !include foo\n");
        let allowed = [CustomTag {
            name: "!include".to_string(),
            expected_type: None,
        }];
        let result = validate_custom_tags(&docs, &allowed);
        assert!(result.is_empty());
    }

    #[test]
    fn validate_custom_tags_tag_not_in_allowed_emits_unknown_tag() {
        let docs = parse_docs("value: !include foo\n");
        let allowed = tags_no_type(&["!ref"]);
        let result = validate_custom_tags(&docs, &allowed);
        assert_eq!(result.len(), 1);
        assert!(
            matches!(result[0].code.as_ref(), Some(NumberOrString::String(s)) if s == "unknownTag")
        );
    }

    #[test]
    fn validate_custom_tags_type_match_scalar_no_diagnostic() {
        let docs = parse_docs("value: !include foo\n");
        let allowed = [CustomTag {
            name: "!include".to_string(),
            expected_type: Some(TagNodeType::Scalar),
        }];
        let result = validate_custom_tags(&docs, &allowed);
        assert!(result.is_empty());
    }

    #[test]
    fn validate_custom_tags_type_match_mapping_no_diagnostic() {
        let docs = parse_docs("value: !include {key: val}\n");
        let allowed = [CustomTag {
            name: "!include".to_string(),
            expected_type: Some(TagNodeType::Mapping),
        }];
        let result = validate_custom_tags(&docs, &allowed);
        assert!(result.is_empty());
    }

    #[test]
    fn validate_custom_tags_type_match_sequence_no_diagnostic() {
        let docs = parse_docs("value: !include [a, b]\n");
        let allowed = [CustomTag {
            name: "!include".to_string(),
            expected_type: Some(TagNodeType::Sequence),
        }];
        let result = validate_custom_tags(&docs, &allowed);
        assert!(result.is_empty());
    }

    #[test]
    fn validate_custom_tags_type_mismatch_scalar_expected_mapping_emits_tag_type_mismatch() {
        // scalar node tagged !include, but allowed expects mapping
        let docs = parse_docs("value: !include foo\n");
        let allowed = [CustomTag {
            name: "!include".to_string(),
            expected_type: Some(TagNodeType::Mapping),
        }];
        let result = validate_custom_tags(&docs, &allowed);
        assert_eq!(result.len(), 1);
        assert!(
            matches!(result[0].code.as_ref(), Some(NumberOrString::String(s)) if s == "tagTypeMismatch")
        );
        assert!(result[0].message.contains("!include"));
    }

    #[test]
    fn validate_custom_tags_type_mismatch_mapping_expected_sequence_emits_tag_type_mismatch() {
        let docs = parse_docs("value: !include {key: val}\n");
        let allowed = [CustomTag {
            name: "!include".to_string(),
            expected_type: Some(TagNodeType::Sequence),
        }];
        let result = validate_custom_tags(&docs, &allowed);
        assert_eq!(result.len(), 1);
        assert!(
            matches!(result[0].code.as_ref(), Some(NumberOrString::String(s)) if s == "tagTypeMismatch")
        );
    }

    #[test]
    fn validate_custom_tags_type_mismatch_sequence_expected_scalar_emits_tag_type_mismatch() {
        let docs = parse_docs("value: !include [a, b]\n");
        let allowed = [CustomTag {
            name: "!include".to_string(),
            expected_type: Some(TagNodeType::Scalar),
        }];
        let result = validate_custom_tags(&docs, &allowed);
        assert_eq!(result.len(), 1);
        assert!(
            matches!(result[0].code.as_ref(), Some(NumberOrString::String(s)) if s == "tagTypeMismatch")
        );
    }

    #[test]
    fn validate_custom_tags_tag_type_mismatch_severity_and_code() {
        let docs = parse_docs("value: !include foo\n");
        let allowed = [CustomTag {
            name: "!include".to_string(),
            expected_type: Some(TagNodeType::Mapping),
        }];
        let result = validate_custom_tags(&docs, &allowed);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::WARNING));
        assert!(
            matches!(result[0].code.as_ref(), Some(NumberOrString::String(s)) if s == "tagTypeMismatch")
        );
        assert_eq!(result[0].source.as_deref(), Some("rlsp-yaml"));
    }

    #[test]
    fn validate_custom_tags_duplicate_tag_names_first_entry_wins() {
        // Two entries for "!include" — first has Scalar, second has Mapping.
        // YAML has !include on a scalar. First entry wins → type matches → no diagnostic.
        let docs = parse_docs("value: !include foo\n");
        let allowed = vec![
            CustomTag {
                name: "!include".to_string(),
                expected_type: Some(TagNodeType::Scalar),
            },
            CustomTag {
                name: "!include".to_string(),
                expected_type: Some(TagNodeType::Mapping),
            },
        ];
        let result = validate_custom_tags(&docs, &allowed);
        assert!(
            result.is_empty(),
            "first entry (Scalar) should win; scalar node matches → no diagnostic"
        );
    }

    #[test]
    fn validate_custom_tags_alias_node_not_flagged() {
        let docs = parse_docs("a: &anchor value\nb: *anchor\n");
        let allowed = tags_no_type(&["!ref"]);
        let result = validate_custom_tags(&docs, &allowed);
        // No tags in this document — only anchors/aliases, no tagged nodes.
        assert!(result.is_empty());
    }

    #[test]
    fn validate_custom_tags_yaml_org_tag_not_flagged() {
        // tag:yaml.org,2002: tags are injected by Core schema and must be silently skipped.
        // The parser may inject these; we verify no diagnostic is emitted even when they appear.
        let docs = parse_docs("key: value\n");
        let allowed = tags_no_type(&["!ref"]);
        let result = validate_custom_tags(&docs, &allowed);
        // No user-supplied tags in this document.
        assert!(result.is_empty());
    }

    #[test]
    fn validate_custom_tags_nested_type_mismatch_in_mapping_value() {
        // !include on a nested mapping value when scalar is expected → tagTypeMismatch
        let docs = parse_docs("outer:\n  inner: !include {key: val}\n");
        let allowed = [CustomTag {
            name: "!include".to_string(),
            expected_type: Some(TagNodeType::Scalar),
        }];
        let result = validate_custom_tags(&docs, &allowed);
        assert_eq!(result.len(), 1);
        assert!(
            matches!(result[0].code.as_ref(), Some(NumberOrString::String(s)) if s == "tagTypeMismatch")
        );
        assert_eq!(result[0].range.start.line, 1, "inner is on line 1");
    }

    // ---- Custom Tags Validator: Nesting Depth ----
    //
    // The validator reads whole documents: a tag is checked wherever it sits.
    // `d` is the number of collections around the node.

    fn tag_diagnostics(yaml: &str, allowed: &[CustomTag]) -> Vec<Diagnostic> {
        assert_loads(yaml);
        validate_custom_tags(&parse_docs(yaml), allowed)
    }

    fn sequence_tag() -> CustomTag {
        sequence_tag_named("!seq")
    }

    fn sequence_tag_named(name: &str) -> CustomTag {
        CustomTag {
            name: name.to_string(),
            expected_type: Some(TagNodeType::Sequence),
        }
    }

    #[rstest]
    fn an_unknown_tag_at_any_depth_is_reported(#[values(0, 99, 100, 101, 255)] d: usize) {
        let yaml = format!("a: {}\n", nested_flow(d, "!bad x"));
        let result = tag_diagnostics(&yaml, &tags_no_type(&["!ok"]));

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String("unknownTag".to_string()))
        );
        assert_eq!(result[0].message, "Unknown tag: !bad");
        assert_eq!(result[0].range.start.line, 0);
        let column = u32::try_from("a: ".len() + d).unwrap();
        assert_eq!(result[0].range.start.character, column);
        assert_eq!(text_of(&yaml, result[0].range), "!bad");
    }

    #[rstest]
    fn a_tag_type_mismatch_at_any_depth_is_reported(#[values(0, 101, 255)] d: usize) {
        let yaml = format!("a: {}\n", nested_flow(d, "!seq x"));
        let result = tag_diagnostics(&yaml, &[sequence_tag()]);

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String("tagTypeMismatch".to_string()))
        );
        assert_eq!(
            result[0].message,
            "Tag !seq expects a sequence but got a scalar"
        );
        assert_eq!(text_of(&yaml, result[0].range), "!seq");
    }

    #[rstest]
    fn an_allowed_tag_at_depth_gives_no_diagnostic(#[values(101, 255)] d: usize) {
        let yaml = format!("a: {}\n", nested_flow(d, "!ok x"));

        assert!(tag_diagnostics(&yaml, &tags_no_type(&["!ok"])).is_empty());
    }

    fn tag_in_flow(d: usize) -> String {
        format!("a: {}\n", nested_flow(d, "!bad x"))
    }

    fn tag_in_block_mapping_value(d: usize) -> String {
        format!("{}{}k: !bad x\n", staircase(d, "k:"), "  ".repeat(d))
    }

    fn tag_on_block_mapping_key(d: usize) -> String {
        format!("{}{}!bad k: 1\n", staircase(d, "k:"), "  ".repeat(d))
    }

    fn tag_in_block_sequence(d: usize) -> String {
        format!("{}{}- !bad x\n", staircase(d, "-"), "  ".repeat(d))
    }

    #[rstest]
    #[case::flow_sequences(tag_in_flow)]
    #[case::block_mapping_value(tag_in_block_mapping_value)]
    #[case::block_mapping_key(tag_on_block_mapping_key)]
    #[case::block_sequences(tag_in_block_sequence)]
    fn an_unknown_tag_is_reported_in_each_nesting_form(
        #[case] build: fn(usize) -> String,
        #[values(101, 200)] d: usize,
    ) {
        let yaml = build(d);
        let result = tag_diagnostics(&yaml, &tags_no_type(&["!ok"]));

        assert_eq!(result.len(), 1);
        assert_eq!(result[0].message, "Unknown tag: !bad");
    }
}
