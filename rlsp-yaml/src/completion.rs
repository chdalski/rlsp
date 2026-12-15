// SPDX-License-Identifier: MIT

use std::collections::HashSet;

use rlsp_yaml_parser::Span;
use rlsp_yaml_parser::node::Document;
use tower_lsp::lsp_types::{CompletionItem, Position};

use crate::schema::ParsedSchema;
use crate::schema::path::{SchemaPathSegment, resolve_schema_path};

mod completion_drivers;
mod completion_items;
mod cursor_location;
#[cfg(test)]
mod false_schema_tests;
mod formatting;
#[cfg(test)]
mod key_pattern_tests;
mod navigation;
#[cfg(test)]
mod reference_tests;
mod schema_completions;
mod support;

use completion_drivers::{complete_in_sequence_item, complete_on_key, complete_on_value};
use completion_items::keys_to_items;
use cursor_location::{CursorLocation, locate_cursor};
use navigation::{collect_sequence_sibling_keys, collect_sibling_keys_ast, present_keys};
use schema_completions::{schema_has_properties, schema_key_completions};
use support::MAX_COMPLETION_ITEMS;

/// Compute completion items for the given cursor position within the AST.
///
/// When `schema` is provided, schema-defined properties and enum values are
/// merged with structural (document-based) suggestions. Falls back to structural
/// completion when `schema` is `None` or has no relevant properties.
///
/// Returns an empty list when `docs` is empty, the cursor is outside any node,
/// or the cursor is on a comment or document separator.
#[must_use]
pub fn complete_at(
    docs: &[Document<Span>],
    position: Position,
    schema: Option<&ParsedSchema>,
) -> Vec<CompletionItem> {
    let cursor_line = position.line as usize;
    let mut items = match locate_cursor(docs, position) {
        CursorLocation::OutsideAny => Vec::new(),
        CursorLocation::OnKey {
            key,
            enclosing_path,
            mapping,
            sequence,
        } => complete_on_key(
            docs,
            cursor_line,
            key,
            &enclosing_path,
            mapping,
            sequence,
            schema,
        ),
        CursorLocation::OnValue {
            key,
            enclosing_path,
            ..
        } => complete_on_value(docs, cursor_line, &key, enclosing_path, schema),
        CursorLocation::InSequenceItem {
            enclosing_path,
            sequence,
            index,
            current_item,
        } => complete_in_sequence_item(enclosing_path, sequence, index, current_item, schema),
        CursorLocation::InBlankSequence {
            enclosing_path,
            sequence,
            index,
        } => {
            if let Some(s) = schema {
                let mut items_path = enclosing_path;
                items_path.push(SchemaPathSegment::Item(index));
                if let Some(items_schema) = resolve_schema_path(s, &s.root, &items_path)
                    && schema_has_properties(s, items_schema)
                {
                    return schema_key_completions(s, items_schema, &HashSet::new());
                }
            }
            keys_to_items(collect_sequence_sibling_keys(sequence))
        }
        CursorLocation::InBlankMapping {
            enclosing_path,
            mapping,
        } => {
            let present = docs.first().map_or_else(HashSet::new, |d| {
                present_keys(mapping, cursor_line, d.line_index())
            });
            if let Some(s) = schema
                && let Some(resolved_schema) = resolve_schema_path(s, &s.root, &enclosing_path)
                && schema_has_properties(s, resolved_schema)
            {
                return schema_key_completions(s, resolved_schema, &present);
            }
            keys_to_items(
                collect_sibling_keys_ast(mapping)
                    .into_iter()
                    .filter(|k| !present.contains(k.as_str()))
                    .collect(),
            )
        }
    };
    items.truncate(MAX_COMPLETION_ITEMS);
    items
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;
    use tower_lsp::lsp_types::CompletionItemKind;

    use super::support::test_fixtures::{
        integer_schema, labels, object_schema, pos, string_schema,
    };
    use super::*;
    use crate::schema::test_support::{
        any_of, array_of, denying_additional_items, null_schema, tuple_of,
    };
    use crate::schema::{JsonSchema, SchemaType};
    use crate::test_utils::parse_docs;

    // ══════════════════════════════════════════════════════════════════════════
    // Backward-Compatibility Tests (Tests 1–15): None schema
    // ══════════════════════════════════════════════════════════════════════════

    // Tests 1, 3, 4, 5 — sibling key suggestions and exclusions
    #[rstest]
    #[case::sibling_keys(
        "name: Alice\nage: 30\n",
        pos(0, 0),
        &["age"][..],
        &["name"][..]
    )]
    #[case::nested_sibling_keys(
        "server:\n  host: localhost\n  port: 8080\n",
        pos(1, 2),
        &["port"][..],
        &["server", "host"][..]
    )]
    #[case::deeply_nested_keys(
        "a:\n  b:\n    c: 1\n    d: 2\n",
        pos(2, 4),
        &["d"][..],
        &["a", "b", "c"][..]
    )]
    #[case::sequence_item_sibling(
        "items:\n  - name: Alice\n    age: 30\n  - name: Bob\n",
        pos(3, 4),
        &["age"][..],
        &[][..]
    )]
    fn sibling_key_suggests_and_excludes(
        #[case] text: &str,
        #[case] cursor: tower_lsp::lsp_types::Position,
        #[case] expected: &[&str],
        #[case] absent: &[&str],
    ) {
        let docs = parse_docs(text);
        let result = complete_at(&docs, cursor, None);
        let ls = labels(&result);
        for key in expected {
            assert!(ls.contains(key), "should suggest {key:?}, got: {ls:?}");
        }
        for key in absent {
            assert!(!ls.contains(key), "should not suggest {key:?}, got: {ls:?}");
        }
        assert!(
            result
                .iter()
                .all(|i| i.kind == Some(CompletionItemKind::FIELD)),
            "all no-schema key completions should have FIELD kind"
        );
    }

    #[test]
    fn should_not_suggest_keys_already_present_in_mapping() {
        let text = "name: Alice\nage: 30\n";
        let docs = parse_docs(text);
        let result = complete_at(&docs, pos(0, 0), None);

        let ls = labels(&result);
        assert!(
            !ls.contains(&"name"),
            "should not suggest 'name' which is at the cursor line"
        );
    }

    #[test]
    fn should_not_suggest_keys_already_in_current_sequence_item() {
        let text = "items:\n  - name: Alice\n    age: 30\n  - name: Bob\n";
        let docs = parse_docs(text);
        let result = complete_at(&docs, pos(3, 4), None);

        let ls = labels(&result);
        assert!(
            !ls.contains(&"name"),
            "should not suggest 'name' already present in current sequence item"
        );
    }

    #[test]
    fn should_suggest_values_seen_for_same_key_name() {
        let text = "items:\n  - env: production\n  - env: staging\n  - env: \n";
        let docs = parse_docs(text);
        let result = complete_at(&docs, pos(3, 10), None);

        let ls = labels(&result);
        assert!(
            ls.contains(&"production"),
            "should suggest value 'production', got: {ls:?}"
        );
        assert!(
            ls.contains(&"staging"),
            "should suggest value 'staging', got: {ls:?}"
        );
        assert!(
            result
                .iter()
                .all(|i| i.kind == Some(CompletionItemKind::VALUE)),
            "value completions should have VALUE kind"
        );
    }

    #[test]
    fn should_not_suggest_duplicate_values() {
        let text = "items:\n  - env: production\n  - env: production\n  - env: \n";
        let docs = parse_docs(text);
        let result = complete_at(&docs, pos(3, 10), None);

        let ls = labels(&result);
        let production_count = ls.iter().filter(|&&l| l == "production").count();
        assert_eq!(
            production_count, 1,
            "should deduplicate: 'production' should appear only once, got: {ls:?}"
        );
    }

    #[test]
    fn should_return_empty_when_ast_is_none() {
        let result = complete_at(&[], pos(0, 0), None);

        assert!(
            result.is_empty(),
            "should return empty when AST is None (failed parse)"
        );
    }

    // Tests 9, 11, 12, 13, 14 — empty result for various degenerate inputs (no schema)
    #[rstest]
    #[case::empty_document("", pos(0, 0))]
    #[case::comment_line("# comment\nkey: value\n", pos(0, 0))]
    #[case::document_separator("key1: v1\n---\nkey2: v2\n", pos(1, 0))]
    #[case::position_beyond_lines("key: value\n", pos(10, 0))]
    #[case::position_beyond_line_length("key: value\n", pos(0, 100))]
    fn returns_empty_for_structural_no_schema(
        #[case] text: &str,
        #[case] cursor: tower_lsp::lsp_types::Position,
    ) {
        let docs = parse_docs(text);
        let result = complete_at(&docs, cursor, None);
        assert!(result.is_empty(), "should return empty, got: {result:?}");
    }

    #[test]
    fn should_return_empty_for_no_documents() {
        use rlsp_yaml_parser::Span;
        use rlsp_yaml_parser::node::Document;
        let empty: Vec<Document<Span>> = Vec::new();
        let result = complete_at(&empty, pos(0, 0), None);

        assert!(
            result.is_empty(),
            "should return empty for empty documents vector"
        );
    }

    // ══════════════════════════════════════════════════════════════════════════
    // Group F — Fallback (structural-only subset)
    // ══════════════════════════════════════════════════════════════════════════

    #[test]
    fn should_fall_back_to_structural_completion_when_schema_is_none() {
        let text = "name: Alice\nage: 30\n";
        let docs = parse_docs(text);
        let result = complete_at(&docs, pos(0, 0), None);

        let ls = labels(&result);
        assert!(
            ls.contains(&"age"),
            "structural sibling 'age' should appear when schema is None"
        );
    }

    // ══════════════════════════════════════════════════════════════════════════
    // Group H — Multi-Document Boundary Tests
    // ══════════════════════════════════════════════════════════════════════════

    // Tests 51, 52, 54 — cross-document label contamination prevention
    #[rstest]
    #[case::sibling_not_cross_dash("alpha: 1\n---\nbeta: 2\n", pos(2, 0), None, "alpha")]
    #[case::sibling_not_cross_ellipsis("alpha: 1\n...\nbeta: 2\n", pos(2, 0), None, "alpha")]
    #[case::values_not_from_other_doc(
        "env: production\n---\nenv: \n",
        pos(2, 5),
        None,
        "production"
    )]
    fn cross_document_label_not_contaminated(
        #[case] text: &str,
        #[case] cursor: tower_lsp::lsp_types::Position,
        #[case] schema: Option<&ParsedSchema>,
        #[case] absent_label: &str,
    ) {
        let docs = parse_docs(text);
        let result = complete_at(&docs, cursor, schema);
        let ls = labels(&result);
        assert!(
            !ls.contains(&absent_label),
            "should not suggest {absent_label:?} from other document, got: {ls:?}"
        );
    }

    #[test]
    fn should_not_suppress_schema_key_present_only_in_other_document() {
        let schema = object_schema(vec![("name", string_schema()), ("age", integer_schema())]);
        let text = "name: Alice\n---\nage: 30\n";
        let docs = parse_docs(text);
        let result = complete_at(&docs, pos(2, 0), Some(&ParsedSchema::new(schema)));

        let ls = labels(&result);
        assert!(
            ls.contains(&"name"),
            "should suggest 'name' because it is absent from document 2, got: {ls:?}"
        );
    }

    #[test]
    fn should_not_detect_sequence_context_from_other_document() {
        let text = "items:\n  - name: Alice\n---\nhost: local\nport: 8080\n";
        let docs = parse_docs(text);
        let result = complete_at(&docs, pos(3, 0), None);

        let ls = labels(&result);
        assert!(
            ls.contains(&"port"),
            "should suggest sibling key 'port' in document 2, got: {ls:?}"
        );
        assert!(
            !ls.contains(&"name"),
            "should not suggest 'name' from the sequence in document 1, got: {ls:?}"
        );
    }

    #[test]
    fn should_handle_cursor_on_first_line_of_multi_doc_file() {
        let text = "alpha: 1\n---\nbeta: 2\n";
        let docs = parse_docs(text);
        let result = complete_at(&docs, pos(0, 0), None);

        let ls = labels(&result);
        assert!(
            !ls.contains(&"beta"),
            "should not suggest 'beta' from document 2 when cursor is on line 0, got: {ls:?}"
        );
    }

    #[test]
    fn should_handle_cursor_on_last_line_of_multi_doc_file() {
        let text = "alpha: 1\n---\nbeta: 2\ngamma: 3\n";
        let docs = parse_docs(text);
        let result = complete_at(&docs, pos(3, 0), None);

        let ls = labels(&result);
        assert!(
            ls.contains(&"beta"),
            "should suggest sibling 'beta' from the same document, got: {ls:?}"
        );
        assert!(
            !ls.contains(&"alpha"),
            "should not suggest 'alpha' from document 1, got: {ls:?}"
        );
    }

    #[test]
    fn should_handle_consecutive_document_separators() {
        let text = "alpha: 1\n---\n---\nbeta: 2\n";
        let docs = parse_docs(text);
        let result = complete_at(&docs, pos(3, 0), None);

        let ls = labels(&result);
        assert!(
            !ls.contains(&"alpha"),
            "should not suggest 'alpha' from document 1 through empty middle document, got: {ls:?}"
        );
    }

    // ══════════════════════════════════════════════════════════════════════════
    // Group J — structural/blank-line subset
    // ══════════════════════════════════════════════════════════════════════════

    #[rstest]
    #[case::no_schema("key: value\n\n", pos(1, 0), None)]
    #[case::schema_no_properties("\n", pos(0, 0), Some(JsonSchema::default()))]
    fn blank_line_returns_empty(
        #[case] text: &str,
        #[case] cursor: tower_lsp::lsp_types::Position,
        #[case] schema: Option<JsonSchema>,
    ) {
        let docs = parse_docs(text);
        let schema = schema.map(ParsedSchema::new);
        let result = complete_at(&docs, cursor, schema.as_ref());
        assert!(
            result.is_empty(),
            "blank line should return empty, got: {result:?}"
        );
    }

    // ── C tests: complete_at branch coverage ─────────────────────────────────

    // C-1: OutsideAny returns empty
    #[test]
    fn complete_at_outside_any_returns_empty() {
        let docs = parse_docs("name: Alice\n");
        let result = complete_at(&docs, pos(5, 0), None);
        assert!(
            result.is_empty(),
            "OutsideAny should return empty, got: {result:?}"
        );
    }

    // C-2: OnKey no schema, no siblings
    #[test]
    fn complete_at_on_key_with_no_siblings_returns_empty() {
        let docs = parse_docs("only: val\n");
        let result = complete_at(&docs, pos(0, 0), None);
        assert!(
            result.is_empty(),
            "single key with no siblings should return empty, got: {result:?}"
        );
    }

    // C-3: OnKey with schema, present key excluded
    #[test]
    fn complete_at_on_key_schema_excludes_present_keys() {
        let docs = parse_docs("name: Alice\nage: 30\n");
        let schema = object_schema(vec![
            ("name", string_schema()),
            ("age", integer_schema()),
            ("city", string_schema()),
        ]);
        let result = complete_at(&docs, pos(0, 0), Some(&ParsedSchema::new(schema)));
        let ls = labels(&result);
        assert!(ls.contains(&"city"), "should suggest 'city', got: {ls:?}");
        assert!(
            !ls.contains(&"name"),
            "should exclude cursor key 'name', got: {ls:?}"
        );
        assert!(
            !ls.contains(&"age"),
            "should exclude present key 'age', got: {ls:?}"
        );
    }

    // C-4: OnValue with schema enum
    #[test]
    fn complete_at_on_value_schema_enum() {
        let docs = parse_docs("env: \n");
        let schema = object_schema(vec![(
            "env",
            JsonSchema {
                enum_values: Some(vec![json!("prod"), json!("staging")]),
                ..JsonSchema::default()
            },
        )]);
        let result = complete_at(&docs, pos(0, 5), Some(&ParsedSchema::new(schema)));
        let ls = labels(&result);
        assert!(ls.contains(&"prod"), "should suggest 'prod', got: {ls:?}");
        assert!(
            ls.contains(&"staging"),
            "should suggest 'staging', got: {ls:?}"
        );
        assert!(
            result
                .iter()
                .all(|i| i.kind == Some(CompletionItemKind::VALUE)),
            "enum suggestions should have VALUE kind"
        );
    }

    // C-5: OnValue no schema, structural fallback
    #[test]
    fn complete_at_on_value_no_schema_structural_fallback() {
        let docs = parse_docs("kind: app\nkind: \n");
        let result = complete_at(&docs, pos(1, 6), None);
        let ls = labels(&result);
        assert!(
            ls.contains(&"app"),
            "should suggest existing value 'app', got: {ls:?}"
        );
        assert!(
            result
                .iter()
                .all(|i| i.kind == Some(CompletionItemKind::VALUE)),
            "structural value suggestions should have VALUE kind"
        );
    }

    // C-6: InSequenceItem, sibling keys minus current-item keys
    #[test]
    fn complete_at_in_sequence_item_suggests_missing_sibling_keys() {
        let docs = parse_docs("items:\n  - name: Alice\n    age: 30\n  - name: Bob\n");
        let result = complete_at(&docs, pos(3, 4), None);
        let ls = labels(&result);
        assert!(
            ls.contains(&"age"),
            "should suggest sibling key 'age', got: {ls:?}"
        );
        assert!(
            !ls.contains(&"name"),
            "should exclude current item key 'name', got: {ls:?}"
        );
    }

    #[rstest]
    #[case::on_key_in_first_item("servers:\n  - host: a\n  - host: b\n", pos(1, 4))]
    #[case::on_key_in_second_item("servers:\n  - host: a\n  - host: b\n", pos(2, 4))]
    #[case::blank_between_mapping_items("servers:\n  - host: a\n  \n  - host: b\n", pos(2, 2))]
    #[case::blank_after_last_mapping_item("servers:\n  - host: a\n  - host: b\n  \n", pos(3, 2))]
    #[case::blank_after_last_scalar_item("servers:\n  - x\n  - y\n  \n", pos(3, 2))]
    fn schema_item_keys_do_not_depend_on_the_item_index(
        #[case] yaml: &str,
        #[case] cursor: Position,
    ) {
        let docs = parse_docs(yaml);
        let schema = object_schema(vec![(
            "servers",
            array_of(object_schema(vec![
                ("host", string_schema()),
                ("port", integer_schema()),
            ])),
        )]);

        let result = complete_at(&docs, cursor, Some(&ParsedSchema::new(schema)));

        let ls = labels(&result);
        assert!(
            ls.contains(&"port"),
            "should suggest 'port' for yaml={yaml:?}, got: {ls:?}"
        );
    }

    // C-7: InBlankMapping with schema suggests missing schema key
    #[test]
    fn complete_at_in_blank_mapping_with_schema_suggests_keys() {
        let docs = parse_docs("server:\n  host: localhost\n  \n");
        let schema = object_schema(vec![(
            "server",
            object_schema(vec![("host", string_schema()), ("port", integer_schema())]),
        )]);
        let result = complete_at(&docs, pos(2, 2), Some(&ParsedSchema::new(schema)));
        let ls = labels(&result);
        assert!(
            ls.contains(&"port"),
            "should suggest schema key 'port', got: {ls:?}"
        );
        assert!(
            !ls.contains(&"host"),
            "should exclude present key 'host', got: {ls:?}"
        );
    }

    // C-8: InBlankMapping without schema — suggests nothing when all keys present.
    #[test]
    fn complete_at_in_blank_mapping_no_schema_structural_keys() {
        let docs = parse_docs("name: Alice\nage: 30\n\n");
        let result = complete_at(&docs, pos(2, 0), None);
        assert!(
            result.is_empty(),
            "all keys already present — blank-line no-schema should return empty, got: {result:?}"
        );
    }

    // C-9: InBlankSequence with schema descends via an item path segment
    #[test]
    fn complete_at_in_blank_sequence_with_schema_descends_items() {
        let docs = parse_docs("servers:\n  - host: localhost\n  \n");
        let schema = object_schema(vec![(
            "servers",
            JsonSchema {
                schema_type: Some(SchemaType::Single("array".to_string())),
                items: Some(Box::new(object_schema(vec![
                    ("host", string_schema()),
                    ("port", integer_schema()),
                ]))),
                ..JsonSchema::default()
            },
        )]);
        let result = complete_at(&docs, pos(2, 2), Some(&ParsedSchema::new(schema)));
        let ls = labels(&result);
        assert!(
            ls.contains(&"port"),
            "should suggest schema item key 'port', got: {ls:?}"
        );
    }

    // ── Item keys by position ────────────────────────────────────────────────

    /// A sequence under `servers` whose first item declares `alpha` and `beta`
    /// and whose second declares `gamma` and `delta`.
    fn positional_servers_schema(rest: impl FnOnce(JsonSchema) -> JsonSchema) -> ParsedSchema {
        let tuple = tuple_of(vec![
            object_schema(vec![("alpha", string_schema()), ("beta", string_schema())]),
            object_schema(vec![("gamma", string_schema()), ("delta", string_schema())]),
        ]);
        ParsedSchema::new(object_schema(vec![("servers", rest(tuple))]))
    }

    #[rstest]
    #[case::left_of_the_second_mapping_item("servers:\n  - alpha: 1\n  - gamma: 2\n", pos(2, 0))]
    #[case::blank_line_between_scalar_items("servers:\n  - a\n  \n  - b\n", pos(2, 2))]
    #[case::blank_line_after_the_first_scalar_item("servers:\n  - a\n  \n", pos(2, 2))]
    fn complete_at_in_a_blank_sequence_offers_the_keys_of_the_tuple_item_at_that_position(
        #[case] yaml: &str,
        #[case] cursor: Position,
    ) {
        let docs = parse_docs(yaml);
        let schema = positional_servers_schema(|tuple| tuple);

        let result = complete_at(&docs, cursor, Some(&schema));

        let ls = labels(&result);
        assert!(
            ls.contains(&"gamma") && ls.contains(&"delta"),
            "should suggest the keys of item 1, got: {ls:?}"
        );
        assert!(
            !ls.contains(&"alpha") && !ls.contains(&"beta"),
            "should not suggest the keys of item 0, got: {ls:?}"
        );
    }

    #[test]
    fn complete_at_on_a_blank_line_after_the_first_tuple_item_offers_the_keys_of_that_item() {
        let docs = parse_docs("servers:\n  - alpha: 1\n  \n");
        let schema = positional_servers_schema(|tuple| tuple);

        let result = complete_at(&docs, pos(2, 2), Some(&schema));

        let ls = labels(&result);
        assert!(
            ls.contains(&"beta"),
            "should suggest the missing key of item 0, got: {ls:?}"
        );
        assert!(
            !ls.contains(&"delta"),
            "should not suggest the keys of item 1, got: {ls:?}"
        );
    }

    #[test]
    fn complete_at_on_a_key_of_the_second_tuple_item_offers_the_keys_of_that_position() {
        let docs = parse_docs("servers:\n  - alpha: 1\n  - gamma: 2\n");
        let schema = positional_servers_schema(|tuple| tuple);

        let result = complete_at(&docs, pos(2, 4), Some(&schema));

        let ls = labels(&result);
        assert!(
            ls.contains(&"delta"),
            "should suggest the missing key of item 1, got: {ls:?}"
        );
        assert!(
            !ls.contains(&"beta"),
            "should not suggest a key only item 0 declares, got: {ls:?}"
        );
    }

    #[test]
    fn complete_at_in_the_second_tuple_item_offers_the_keys_of_that_position() {
        let docs = parse_docs("servers:\n  - alpha: 1\n  - gamma: 2\n    \n");
        let schema = positional_servers_schema(|tuple| tuple);

        let result = complete_at(&docs, pos(3, 4), Some(&schema));

        let ls = labels(&result);
        assert!(
            ls.contains(&"delta"),
            "should suggest the missing key of item 1, got: {ls:?}"
        );
        assert!(
            !ls.contains(&"beta"),
            "should not suggest a key only item 0 declares, got: {ls:?}"
        );
    }

    #[test]
    fn complete_at_in_a_blank_sequence_beyond_the_prefix_offers_the_keys_of_items() {
        let docs = parse_docs("servers:\n  - alpha: 1\n  - gamma: 2\n  - zeta: 3\n");
        let schema = positional_servers_schema(|tuple| JsonSchema {
            items: Some(Box::new(object_schema(vec![("omega", string_schema())]))),
            ..tuple
        });

        let result = complete_at(&docs, pos(3, 0), Some(&schema));

        let ls = labels(&result);
        assert!(
            ls.contains(&"omega"),
            "should suggest the keys of items, got: {ls:?}"
        );
        assert!(
            !ls.contains(&"beta") && !ls.contains(&"delta"),
            "should not suggest the keys of the prefix, got: {ls:?}"
        );
    }

    #[test]
    fn complete_at_in_a_blank_sequence_beyond_a_tuple_that_denies_additional_items_offers_no_schema_keys()
     {
        let docs = parse_docs("servers:\n  - alpha: 1\n  - gamma: 2\n  - zeta: 3\n");
        let schema = positional_servers_schema(denying_additional_items);

        let result = complete_at(&docs, pos(3, 0), Some(&schema));

        let ls = labels(&result);
        assert!(
            !ls.contains(&"beta") && !ls.contains(&"delta"),
            "should suggest no schema keys, got: {ls:?}"
        );
    }

    // C-10: InSequenceItem — cursor on blank within a sequence item returns keys
    // from sibling items that are absent from the current item.
    #[test]
    fn complete_at_in_blank_sequence_no_schema_union_of_sibling_keys() {
        let docs =
            parse_docs("items:\n  - name: Alice\n    age: 30\n  \n  - name: Bob\n    city: NY\n");
        let result = complete_at(&docs, pos(3, 2), None);
        let ls = labels(&result);
        assert!(
            ls.contains(&"city"),
            "should suggest 'city' from sibling item, got: {ls:?}"
        );
        assert!(
            result
                .iter()
                .all(|i| i.kind == Some(CompletionItemKind::FIELD)),
            "structural key suggestions should have FIELD kind"
        );
    }

    // ══════════════════════════════════════════════════════════════════════════
    // A mapping key spelled `[]` is a key, not an array item
    // ══════════════════════════════════════════════════════════════════════════

    /// A schema with both a property named `[]` (that declares `viaProperty`)
    /// and `items` (that declare `viaItems`), so the labels tell which one a
    /// path followed.
    fn brackets_property_and_items_schema() -> ParsedSchema {
        ParsedSchema::new(JsonSchema {
            items: Some(Box::new(object_schema(vec![("viaItems", string_schema())]))),
            ..object_schema(vec![(
                "[]",
                object_schema(vec![("viaProperty", string_schema())]),
            )])
        })
    }

    #[rstest]
    #[case::on_key("\"[]\":\n  a: 1\n", pos(1, 2))]
    #[case::in_blank_mapping("\"[]\":\n  a: 1\n  \n", pos(2, 2))]
    fn under_a_brackets_key_the_schema_of_that_property_applies(
        #[case] text: &str,
        #[case] position: Position,
    ) {
        let docs = parse_docs(text);
        let schema = brackets_property_and_items_schema();

        let result = complete_at(&docs, position, Some(&schema));

        let ls = labels(&result);
        assert!(ls.contains(&"viaProperty"), "got: {ls:?}");
        assert!(!ls.contains(&"viaItems"), "got: {ls:?}");
    }

    #[test]
    fn under_a_brackets_key_without_a_property_the_items_schema_does_not_apply() {
        let docs = parse_docs("\"[]\":\n  a: 1\n  b: 2\n");
        let schema =
            ParsedSchema::new(array_of(object_schema(vec![("viaItems", string_schema())])));

        let result = complete_at(&docs, pos(1, 2), Some(&schema));

        let ls = labels(&result);
        assert!(ls.contains(&"b"), "got: {ls:?}");
        assert!(!ls.contains(&"viaItems"), "got: {ls:?}");
    }

    #[test]
    fn under_a_brackets_key_structural_keys_come_from_its_own_mapping() {
        let docs = parse_docs("- p: 1\n---\n\"[]\":\n  a: 1\n  b: 2\n");

        let result = complete_at(&docs, pos(3, 2), None);

        let ls = labels(&result);
        assert!(ls.contains(&"b"), "got: {ls:?}");
        assert!(!ls.contains(&"p"), "got: {ls:?}");
    }

    #[test]
    fn on_the_value_of_a_brackets_key_the_enum_of_that_property_applies() {
        let docs = parse_docs("\"[]\": x\n");
        let schema = ParsedSchema::new(JsonSchema {
            items: Some(Box::new(string_schema())),
            ..object_schema(vec![(
                "[]",
                JsonSchema {
                    enum_values: Some(vec![json!("x"), json!("y")]),
                    ..JsonSchema::default()
                },
            )])
        });

        let result = complete_at(&docs, pos(0, 6), Some(&schema));

        let ls = labels(&result);
        assert!(ls.contains(&"x") && ls.contains(&"y"), "got: {ls:?}");
    }

    #[rstest]
    #[case::in_blank_sequence("\"[]\":\n  - host: a\n  \n", pos(2, 2))]
    #[case::in_sequence_item("\"[]\":\n  - x\n", pos(1, 4))]
    fn a_sequence_under_a_brackets_key_descends_into_the_items_of_that_property(
        #[case] text: &str,
        #[case] position: Position,
    ) {
        let docs = parse_docs(text);
        let schema = ParsedSchema::new(object_schema(vec![(
            "[]",
            array_of(object_schema(vec![
                ("host", string_schema()),
                ("port", integer_schema()),
            ])),
        )]));

        let result = complete_at(&docs, position, Some(&schema));

        let ls = labels(&result);
        assert!(ls.contains(&"port"), "got: {ls:?}");
    }

    #[rstest]
    #[case::without_schema(None, &["b", "c"][..])]
    #[case::with_schema(
        Some(ParsedSchema::new(array_of(array_of(object_schema(vec![
            ("a", string_schema()),
            ("b", string_schema()),
            ("d", string_schema()),
        ]))))),
        &["c", "d"][..]
    )]
    fn on_a_key_in_a_nested_sequence_item_the_keys_of_the_innermost_sequence_apply(
        #[case] schema: Option<ParsedSchema>,
        #[case] expected: &[&str],
    ) {
        let docs = parse_docs("- - a: 1\n    b: 2\n  - c: 3\n");

        let result = complete_at(&docs, pos(0, 4), schema.as_ref());

        assert_eq!(sorted_labels(&result), expected);
    }

    #[rstest]
    #[case::on_a_key_of_a_mapping("c: 1\na: 2\nb: 3\n", pos(1, 0), "OnKey", &["c", "b"][..])]
    #[case::a_duplicate_key_once_at_its_first_occurrence(
        "b: 1\na: 2\nb: 3\nc: 4\n",
        pos(3, 0),
        "OnKey",
        &["b", "a"][..]
    )]
    #[case::on_a_key_of_a_sequence_item(
        "items:\n  - b: 1\n    a: 2\n  - c: 3\n    a: 4\n  - d: 5\n",
        pos(5, 4),
        "OnKey",
        &["b", "a", "c"][..]
    )]
    #[case::in_a_sequence_item_without_its_own_keys(
        "items:\n  - b: 1\n    a: 2\n  - c: 3\n    a: 4\n  - b: 5\n    \n",
        pos(6, 4),
        "InSequenceItem",
        &["a", "c"][..]
    )]
    #[case::in_a_sequence_outside_its_items(
        "items:\n  - b: 1\n    a: 2\n  - c: 3\n    a: 4\n",
        pos(3, 0),
        "InBlankSequence",
        &["b", "a", "c"][..]
    )]
    fn keys_of_the_document_come_in_the_order_of_their_first_occurrence(
        #[case] yaml: &str,
        #[case] position: Position,
        #[case] location: &str,
        #[case] expected: &[&str],
    ) {
        let docs = parse_docs(yaml);
        assert!(
            location_summary(&docs, position).starts_with(location),
            "the case must reach the {location} path"
        );

        let result = complete_at(&docs, position, None);

        assert_eq!(labels(&result), expected);
    }

    #[rstest]
    #[case::a_blank_line_of_a_mapping_with_a_duplicate_key("a: 1\nb: 2\na: 3\n\n", pos(3, 0))]
    #[case::a_key_whose_only_siblings_are_not_scalars("? [x]\n: 1\nb: 2\n", pos(2, 0))]
    #[case::a_sequence_of_scalars("items:\n  - foo\n  - bar\n", pos(2, 0))]
    fn a_position_without_a_key_to_offer_returns_nothing(
        #[case] yaml: &str,
        #[case] position: Position,
    ) {
        let docs = parse_docs(yaml);

        let result = complete_at(&docs, position, None);

        assert!(result.is_empty(), "got: {:?}", labels(&result));
    }

    /// More distinct keys than `MAX_COMPLETION_ITEMS`, named so that their
    /// document order is their numeric order.
    fn numbered_keys() -> Vec<String> {
        (0..MAX_COMPLETION_ITEMS + 50)
            .map(|i| format!("key{i:03}"))
            .collect()
    }

    #[test]
    fn on_a_key_a_mapping_with_more_keys_than_the_cap_keeps_the_first_ones() {
        let keys = numbered_keys();
        let entries: Vec<String> = keys.iter().map(|k| format!("{k}: 1\n")).collect();
        let docs = parse_docs(&format!("{}last: 1\n", entries.concat()));
        let last_line = u32::try_from(keys.len()).unwrap();

        let result = complete_at(&docs, pos(last_line, 0), None);

        assert_eq!(labels(&result), &keys[..MAX_COMPLETION_ITEMS]);
    }

    #[test]
    fn outside_its_items_a_sequence_with_more_keys_than_the_cap_keeps_the_first_ones() {
        let keys = numbered_keys();
        let items: Vec<String> = keys.iter().map(|k| format!("  - {k}: 1\n")).collect();
        let docs = parse_docs(&format!("items:\n{}", items.concat()));
        let last_item_line = u32::try_from(keys.len()).unwrap();

        let result = complete_at(&docs, pos(last_item_line, 0), None);

        assert_eq!(labels(&result), &keys[..MAX_COMPLETION_ITEMS]);
    }

    /// The labels of `items`, sorted: keys from a schema come from a `HashMap`,
    /// so their order is not stable.
    fn sorted_labels(items: &[CompletionItem]) -> Vec<&str> {
        let mut ls = labels(items);
        ls.sort_unstable();
        ls
    }

    // ══════════════════════════════════════════════════════════════════════════
    // Sibling keys come from the sequence the cursor is in
    // ══════════════════════════════════════════════════════════════════════════

    #[rstest]
    #[case::first_doc_has_a_sequence_at_the_same_key_path(
        "items:\n  - p: 1\n  - q: 2\n---\nitems:\n  - x: 1\n  - y: 2\n",
        pos(5, 4),
        &["y"][..]
    )]
    #[case::first_doc_has_a_mapping_at_the_key_path(
        "items:\n  p: 1\n---\nitems:\n  - x: 1\n  - y: 2\n",
        pos(4, 4),
        &["y"][..]
    )]
    #[case::first_doc_is_a_mapping_root(
        "a: 1\n---\n- x: 1\n- y: 2\n",
        pos(2, 2),
        &["y"][..]
    )]
    #[case::first_doc_is_empty(
        "---\n---\n- x: 1\n- y: 2\n",
        pos(2, 2),
        &["y"][..]
    )]
    #[case::first_doc_has_a_brackets_key_with_a_mapping(
        "\"[]\":\n  a: 1\n---\n\"[]\":\n  - x: 1\n  - y: 2\n",
        pos(4, 4),
        &["y"][..]
    )]
    #[case::third_document(
        "- a: 1\n---\n- b: 1\n---\n- c: 1\n- d: 1\n",
        pos(4, 2),
        &["d"][..]
    )]
    #[case::explicit_start_in_every_document(
        "---\n- a: 1\n- p: 2\n---\n- x: 1\n- y: 2\n",
        pos(4, 2),
        &["y"][..]
    )]
    #[case::after_an_explicit_document_end(
        "- a: 1\n- p: 2\n...\n---\n- x: 1\n- y: 2\n",
        pos(4, 2),
        &["y"][..]
    )]
    #[case::nested_sequence_in_a_later_document(
        "items:\n  - p: 1\n---\n- items:\n    - a: 1\n    - b: 2\n",
        pos(4, 6),
        &["b"][..]
    )]
    fn a_key_in_a_later_document_gets_the_sibling_keys_of_its_own_sequence(
        #[case] text: &str,
        #[case] position: Position,
        #[case] expected: &[&str],
    ) {
        let docs = parse_docs(text);

        let result = complete_at(&docs, position, None);

        assert_eq!(sorted_labels(&result), expected);
    }

    #[rstest]
    #[case::sequence_directly_inside_an_item(
        "- - a: 1\n  - b: 2\n    c: 3\n- d: 4\n",
        pos(0, 4),
        &["b", "c"][..]
    )]
    #[case::sequence_under_a_key_inside_an_item_first_item(
        "containers:\n  - name: web\n    image: nginx\n    ports:\n      - containerPort: 80\n      - protocol: TCP\n",
        pos(4, 8),
        &["protocol"][..]
    )]
    #[case::sequence_under_a_key_inside_an_item_second_item(
        "containers:\n  - name: web\n    image: nginx\n    ports:\n      - containerPort: 80\n      - protocol: TCP\n",
        pos(5, 8),
        &["containerPort"][..]
    )]
    #[case::enclosing_sequence_decides_not_an_ancestor(
        "- items:\n    - a: 1\n    - b: 2\n  other: 3\n- items:\n    - c: 4\n",
        pos(1, 6),
        &["b"][..]
    )]
    #[case::outer_sequence_still_decides_for_a_key_of_the_outer_item(
        "- items:\n    - a: 1\n    - b: 2\n  other: 3\n- items:\n    - c: 4\n",
        pos(3, 2),
        &["items"][..]
    )]
    #[case::mapping_under_a_key_inside_an_item_offers_its_own_keys_only(
        "servers:\n  - name: x\n    meta:\n      a: 1\n      b: 2\n  - name: y\n    other: 1\n",
        pos(3, 6),
        &["b"][..]
    )]
    #[case::duplicate_keys_on_the_path_follow_the_cursor(
        "a:\n  - x: 1\na:\n  - y: 1\n  - z: 2\n",
        pos(3, 4),
        &["z"][..]
    )]
    #[case::complex_key_on_the_path_follows_the_cursor(
        "? [k]\n: - a: 1\n  - b: 2\n",
        pos(1, 4),
        &["b"][..]
    )]
    #[case::scalar_items_contribute_no_keys(
        "- x\n- a: 1\n- b: 2\n",
        pos(1, 2),
        &["b"][..]
    )]
    #[case::an_alias_item_is_not_expanded(
        "m: &m\n  z: 1\nlist:\n  - *m\n  - a: 1\n  - b: 2\n",
        pos(4, 4),
        &["b"][..]
    )]
    #[case::flow_sequence_items(
        "items: [{a: 1}, {b: 2}]\n",
        pos(0, 9),
        &["b"][..]
    )]
    fn a_key_in_a_sequence_item_gets_the_keys_of_the_innermost_sequence(
        #[case] text: &str,
        #[case] position: Position,
        #[case] expected: &[&str],
    ) {
        let docs = parse_docs(text);

        let result = complete_at(&docs, position, None);

        assert_eq!(sorted_labels(&result), expected);
    }

    #[rstest]
    #[case::root_array(
        "- p: 1\n---\n- host: a\n- extra: 1\n",
        pos(2, 2),
        ParsedSchema::new(array_of(object_schema(vec![
            ("host", string_schema()),
            ("port", integer_schema()),
        ])))
    )]
    #[case::array_under_a_key(
        "items:\n  - p: 1\n---\nitems:\n  - host: a\n  - extra: 1\n",
        pos(4, 4),
        ParsedSchema::new(object_schema(vec![(
            "items",
            array_of(object_schema(vec![
                ("host", string_schema()),
                ("port", integer_schema()),
            ])),
        )]))
    )]
    fn a_schema_in_a_later_document_adds_to_the_sibling_keys_of_its_own_sequence(
        #[case] text: &str,
        #[case] position: Position,
        #[case] schema: ParsedSchema,
    ) {
        let docs = parse_docs(text);

        let result = complete_at(&docs, position, Some(&schema));

        assert_eq!(sorted_labels(&result), ["extra", "port"]);
    }

    // ══════════════════════════════════════════════════════════════════════════
    // Items of an array schema declared in a composition branch
    // ══════════════════════════════════════════════════════════════════════════

    /// A schema for the `servers` key that reaches its `items` only through a
    /// composition branch, either an `anyOf` next to a null branch or an `allOf`
    /// of a `$ref` target.
    fn servers_items_reached_through_a_branch(through_reference: bool) -> ParsedSchema {
        let items = json!({
            "type": "object",
            "properties": {
                "host": { "type": "string" },
                "port": { "type": "integer" },
                "env": { "enum": ["prod", "staging"] },
                "app": { "type": "object", "properties": {
                    "name": { "type": "string" },
                    "version": { "type": "string" }
                } }
            }
        });
        let schema = if through_reference {
            json!({
                "properties": { "servers": { "$ref": "#/definitions/List" } },
                "definitions": { "List": { "allOf": [{ "type": "array", "items": items }] } }
            })
        } else {
            json!({ "properties": { "servers": {
                "anyOf": [{ "type": "array", "items": items }, { "type": "null" }]
            } } })
        };
        crate::schema::parse_schema(&schema).expect("parses")
    }

    #[rstest]
    #[case::in_an_any_of_branch(false)]
    #[case::in_an_all_of_branch_of_a_reference(true)]
    fn a_key_in_an_item_of_a_sequence_declared_in_a_branch_gets_the_other_item_keys(
        #[case] through_reference: bool,
    ) {
        let docs = parse_docs("servers:\n  - host: a\n");
        let schema = servers_items_reached_through_a_branch(through_reference);

        let result = complete_at(&docs, pos(1, 4), Some(&schema));

        let ls = labels(&result);
        assert!(ls.contains(&"port") && ls.contains(&"env"), "got: {ls:?}");
        assert!(!ls.contains(&"host"), "got: {ls:?}");
    }

    #[rstest]
    #[case::in_an_any_of_branch(false)]
    #[case::in_an_all_of_branch_of_a_reference(true)]
    fn a_blank_line_in_a_sequence_declared_in_a_branch_gets_the_item_keys(
        #[case] through_reference: bool,
    ) {
        let docs = parse_docs("servers:\n  - host: a\n  \n");
        let schema = servers_items_reached_through_a_branch(through_reference);

        let result = complete_at(&docs, pos(2, 2), Some(&schema));

        let ls = labels(&result);
        assert!(
            ls.contains(&"port") && ls.contains(&"env") && ls.contains(&"app"),
            "got: {ls:?}"
        );
    }

    #[rstest]
    #[case::on_a_key("servers:\n  - app:\n      name: x\n", pos(2, 6))]
    #[case::on_a_blank_line("servers:\n  - app:\n      name: x\n      \n", pos(3, 6))]
    fn a_key_below_an_item_of_a_sequence_declared_in_a_branch_gets_the_keys_of_its_schema(
        #[case] text: &str,
        #[case] position: Position,
    ) {
        let docs = parse_docs(text);

        for through_reference in [false, true] {
            let schema = servers_items_reached_through_a_branch(through_reference);

            let result = complete_at(&docs, position, Some(&schema));

            assert_eq!(labels(&result), ["version"]);
        }
    }

    #[test]
    fn a_value_below_an_item_of_a_sequence_declared_in_a_branch_gets_the_enum_of_the_item_schema() {
        let docs = parse_docs("servers:\n  - env: \n");

        for through_reference in [false, true] {
            let schema = servers_items_reached_through_a_branch(through_reference);

            let result = complete_at(&docs, pos(1, 9), Some(&schema));

            let ls = labels(&result);
            assert!(
                ls.contains(&"prod") && ls.contains(&"staging"),
                "got: {ls:?}"
            );
            assert!(
                result
                    .iter()
                    .all(|i| i.kind == Some(CompletionItemKind::VALUE)),
                "enum suggestions should have VALUE kind"
            );
        }
    }

    #[test]
    fn a_sequence_without_items_in_any_branch_leaves_only_structural_keys() {
        let docs =
            parse_docs("servers:\n  - host: a\n    port: 1\n  \n  - host: b\n    city: NY\n");
        let schema = ParsedSchema::new(object_schema(vec![(
            "servers",
            any_of(vec![null_schema(), string_schema()]),
        )]));

        let result = complete_at(&docs, pos(3, 2), Some(&schema));

        assert_eq!(
            labels(&result),
            labels(&complete_at(&docs, pos(3, 2), None))
        );
        assert!(
            labels(&result).contains(&"city"),
            "got: {:?}",
            labels(&result)
        );
    }

    #[test]
    fn own_items_win_over_items_in_a_branch_in_completion() {
        let docs = parse_docs("servers:\n  - host: a\n  \n");
        let schema = ParsedSchema::new(object_schema(vec![(
            "servers",
            JsonSchema {
                items: Some(Box::new(object_schema(vec![("own_key", string_schema())]))),
                any_of: Some(vec![array_of(object_schema(vec![(
                    "branch_key",
                    string_schema(),
                )]))]),
                ..JsonSchema::default()
            },
        )]));

        let result = complete_at(&docs, pos(2, 2), Some(&schema));

        let ls = labels(&result);
        assert!(ls.contains(&"own_key"), "got: {ls:?}");
        assert!(!ls.contains(&"branch_key"), "got: {ls:?}");
    }

    // ══════════════════════════════════════════════════════════════════════════
    // Multi-line quoted scalars: the scalar's span ends at its closing quote
    // ══════════════════════════════════════════════════════════════════════════

    /// The cursor location of `docs` at `position` without the nodes it holds
    /// (their spans differ between a quoted and a plain scalar).
    fn location_summary(docs: &[Document<Span>], position: Position) -> String {
        match locate_cursor(docs, position) {
            CursorLocation::OnKey {
                key,
                enclosing_path,
                ..
            } => format!("OnKey {key} {enclosing_path:?}"),
            CursorLocation::OnValue {
                key,
                enclosing_path,
            } => format!("OnValue {key} {enclosing_path:?}"),
            CursorLocation::InBlankMapping { enclosing_path, .. } => {
                format!("InBlankMapping {enclosing_path:?}")
            }
            CursorLocation::InSequenceItem {
                enclosing_path,
                index,
                ..
            } => format!("InSequenceItem {index} {enclosing_path:?}"),
            CursorLocation::InBlankSequence {
                enclosing_path,
                index,
                ..
            } => format!("InBlankSequence {index} {enclosing_path:?}"),
            CursorLocation::OutsideAny => "OutsideAny".to_owned(),
        }
    }

    /// Every cursor position of `text` from `first_line` to one line past its
    /// end, at columns 0, 2 and 4.
    fn cursor_positions(yaml: &str, first_line: u32) -> Vec<Position> {
        let lines = u32::try_from(yaml.lines().count()).expect("small test input");
        (first_line..=lines + 1)
            .flat_map(|line| [0, 2, 4].map(|column| pos(line, column)))
            .collect()
    }

    // A document whose root is a multi-line quoted scalar completes nothing on
    // any of its lines, `...` line included, as the plain scalar does.
    #[rstest]
    #[case::double_quoted("\"a\n b\"\n", "a\n b\n")]
    #[case::single_quoted("'a\n b'\n", "a\n b\n")]
    #[case::with_document_end("\"a\n b\"\n...\n", "a\n b\n...\n")]
    #[case::with_document_end_and_next("\"a\n b\"\n...\nk: v\n", "a\n b\n...\nk: v\n")]
    fn multi_line_quoted_root_completes_like_the_plain_root(
        #[case] quoted: &str,
        #[case] plain: &str,
    ) {
        let schema = ParsedSchema::new(object_schema(vec![("z", string_schema())]));
        let quoted_docs = parse_docs(quoted);
        let plain_docs = parse_docs(plain);
        for position in cursor_positions(quoted, 0) {
            assert_eq!(
                location_summary(&quoted_docs, position),
                location_summary(&plain_docs, position),
                "location at {position:?} in {quoted:?}"
            );
            assert_eq!(
                labels(&complete_at(&quoted_docs, position, Some(&schema))),
                labels(&complete_at(&plain_docs, position, Some(&schema))),
                "items at {position:?} in {quoted:?}"
            );
        }
    }

    // Below a mapping whose last entry is a multi-line quoted scalar, the cursor
    // is placed as below the same mapping with a plain scalar.
    #[rstest]
    #[case::document_end("k: \"a\n b\"\n...\n", "k: a\n b\n...\n")]
    #[case::blank_line("k: \"a\n b\"\n\n", "k: a\n b\n\n")]
    #[case::next_entry("k: \"a\n b\"\nz: 1\n", "k: a\n b\nz: 1\n")]
    #[case::single_quoted("k: 'a\n b'\n\n", "k: a\n b\n\n")]
    #[case::nested("p:\n  k: \"a\n   b\"\n\n", "p:\n  k: a\n   b\n\n")]
    fn mapping_with_multi_line_quoted_last_entry_completes_like_the_plain_one(
        #[case] quoted: &str,
        #[case] plain: &str,
    ) {
        let schema = ParsedSchema::new(object_schema(vec![
            ("k", string_schema()),
            ("z", string_schema()),
            ("p", string_schema()),
        ]));
        let quoted_docs = parse_docs(quoted);
        let plain_docs = parse_docs(plain);
        // The lines below the scalar; the scalar's own lines differ in columns.
        let first_line = if quoted.starts_with("p:") { 3 } else { 2 };
        for position in cursor_positions(quoted, first_line) {
            assert_eq!(
                location_summary(&quoted_docs, position),
                location_summary(&plain_docs, position),
                "location at {position:?} in {quoted:?}"
            );
            assert_eq!(
                labels(&complete_at(&quoted_docs, position, Some(&schema))),
                labels(&complete_at(&plain_docs, position, Some(&schema))),
                "items at {position:?} in {quoted:?}"
            );
        }
    }
}
