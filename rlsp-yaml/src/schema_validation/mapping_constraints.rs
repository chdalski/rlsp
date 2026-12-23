// SPDX-License-Identifier: MIT

use rlsp_yaml_parser::Span;
use rlsp_yaml_parser::node::Node;
use tower_lsp::lsp_types::DiagnosticSeverity;

use crate::schema::JsonSchema;
use crate::schema::pattern::MAX_PATTERN_LEN;

use super::context::{Ctx, node_weight};
use super::support::{
    MAX_ENUM_DISPLAY, Path, PatternUnavailable, collect_evaluated_properties, compile_pattern,
    entries_contains_key, format_path, node_key_str, node_loc,
};
use super::validate_node;

pub(super) fn validate_unevaluated_properties(
    entries: &[(Node<Span>, Node<Span>)],
    schema: &JsonSchema,
    path: Path<'_>,
    ctx: &mut Ctx<'_>,
    depth: usize,
) {
    if !ctx.budget.spend(entries.len()) || !pays_for_key_texts(entries, ctx) {
        return;
    }
    for (k, v) in entries {
        // A probe that has recorded a diagnostic is decided.
        if ctx.probe_decided() {
            break;
        }
        let Some(key_str) = node_key_str(k) else {
            // A key without a text is looked up by no keyword, so whether it
            // is evaluated is not asked; in a checked key that is not known.
            ctx.undecided |= ctx.is_in_a_checked_key() && schema.unevaluated_properties.is_some();
            continue;
        };
        match collect_evaluated_properties(ctx.parsed, schema, &key_str, ctx.budget, depth) {
            Some(true) => continue,
            Some(false) => {}
            None => {
                // Whether the key is evaluated is unknown: report nothing for it.
                ctx.undecided = true;
                continue;
            }
        }
        let Some(extra_schema) = &schema.unevaluated_properties else {
            continue;
        };
        if ctx.parsed.resolve(extra_schema).always_fails {
            let range = ctx.range_of(node_loc(k));
            ctx.report(
                range,
                DiagnosticSeverity::WARNING,
                "schemaUnevaluatedProperty",
                || {
                    format!(
                        "Unevaluated property '{}' is not allowed at {}",
                        key_str,
                        format_path(path)
                    )
                },
            );
        } else {
            validate_node(v, extra_schema, path.name(&key_str), ctx, depth + 1);
        }
    }
}

pub(super) fn validate_mapping_constraints(
    entries: &[(Node<Span>, Node<Span>)],
    mapping_loc: Span,
    schema: &JsonSchema,
    path: Path<'_>,
    ctx: &mut Ctx<'_>,
) {
    let len = entries.len() as u64;

    if let Some(min) = schema.min_properties
        && len < min
    {
        let range = ctx.range_of(mapping_loc);
        ctx.report(
            range,
            DiagnosticSeverity::ERROR,
            "schemaMinProperties",
            || {
                format!(
                    "Object at {} has {} properties, minimum is {}",
                    format_path(path),
                    len,
                    min
                )
            },
        );
    }

    if let Some(max) = schema.max_properties
        && len > max
    {
        let range = ctx.range_of(mapping_loc);
        ctx.report(
            range,
            DiagnosticSeverity::ERROR,
            "schemaMaxProperties",
            || {
                format!(
                    "Object at {} has {} properties, maximum is {}",
                    format_path(path),
                    len,
                    max
                )
            },
        );
    }
}

pub(super) fn validate_mapping(
    entries: &[(Node<Span>, Node<Span>)],
    mapping_loc: Span,
    schema: &JsonSchema,
    path: Path<'_>,
    ctx: &mut Ctx<'_>,
    depth: usize,
) {
    // Every entry is visited here whether or not the schema constrains it.
    if !ctx.budget.spend(entries.len()) || !pays_for_key_texts(entries, ctx) {
        return;
    }
    validate_mapping_constraints(entries, mapping_loc, schema, path, ctx);

    let properties = schema.properties.as_ref();

    // Required properties. Each one is looked up among the entries, so the scan
    // costs steps in proportion to required keys times entries.
    if let Some(required) = &schema.required
        && ctx
            .budget
            .spend_work(required.len().saturating_mul(entries.len()))
    {
        let range = ctx.range_of(mapping_loc);
        let mut missing = required
            .iter()
            .filter(|req_key| !entries_contains_key(entries, req_key))
            .peekable();
        if missing.peek().is_some() && may_hold_a_key_by_alias(entries, ctx) {
            ctx.undecided = true;
        } else {
            for req_key in missing {
                // A probe that has recorded a diagnostic is decided.
                if ctx.probe_decided() {
                    break;
                }
                ctx.report(range, DiagnosticSeverity::ERROR, "schemaRequired", || {
                    format!(
                        "Object at {} is missing required property '{}'. Expected: {}.",
                        format_path(path),
                        req_key,
                        listed_names(required)
                    )
                });
            }
        }
    }

    // `propertyNames` checks every key; its path is the same for all of them.
    let key_check = schema
        .property_names
        .as_deref()
        .map(|key_schema| (key_schema, path.name("(key)")));

    // Validate known properties and check for additional properties
    for (k, v) in entries {
        // A probe that has recorded a diagnostic is decided.
        if ctx.budget.is_exhausted() || ctx.probe_decided() {
            break;
        }
        // The other keywords look a key up by its text, which only a scalar
        // has.
        let Some(key_str) = node_key_str(k) else {
            // In a checked key, the keywords that would apply to this entry
            // under some name, or under none, have not judged it.
            let by_any_name = schema.additional_properties.is_some();
            let by_its_name = properties.is_some() || schema.pattern_properties.is_some();
            ctx.undecided |= ctx.is_in_a_checked_key()
                && (by_any_name || (by_its_name && matches!(k, Node::Alias { .. })));
            validate_key(k, key_check, ctx, depth);
            continue;
        };

        let is_known = properties.is_some_and(|p| p.contains_key(&key_str));

        if let Some(prop_schema) = properties.and_then(|p| p.get(&key_str)) {
            validate_node(v, prop_schema, path.name(&key_str), ctx, depth + 1);
        } else {
            // Check patternProperties for keys not in properties
            let matched_by_pattern =
                validate_pattern_properties(v, &key_str, schema, path, ctx, depth);

            // A pattern the budget could not pay for leaves `matched_by_pattern`
            // unknown, so the key is not reported as additional.
            if !is_known && !matched_by_pattern && !ctx.budget.is_exhausted() {
                // Check additionalProperties
                if let Some(extra_schema) = &schema.additional_properties {
                    if ctx.parsed.resolve(extra_schema).always_fails {
                        let range = ctx.range_of(node_loc(k));
                        ctx.report(
                            range,
                            DiagnosticSeverity::WARNING,
                            "schemaAdditionalProperty",
                            || {
                                format!(
                                    "Additional property '{}' is not allowed at {}",
                                    key_str,
                                    format_path(path)
                                )
                            },
                        );
                    } else {
                        validate_node(v, extra_schema, path.name(&key_str), ctx, depth + 1);
                    }
                }
            }
        }

        validate_key(k, key_check, ctx, depth);
    }

    validate_dependencies(entries, mapping_loc, schema, path, ctx, depth);
}

/// The first names of `required` for a message, with their number where the
/// message does not list them all.
fn listed_names(required: &[String]) -> String {
    let listed: Vec<&str> = required
        .iter()
        .take(MAX_ENUM_DISPLAY)
        .map(String::as_str)
        .collect();
    if required.len() > MAX_ENUM_DISPLAY {
        format!("{}, ... ({} total)", listed.join(", "), required.len())
    } else {
        listed.join(", ")
    }
}

/// Pays for reading the texts of the keys of `entries`, where the step for
/// each entry does not cover it: in a key that `propertyNames` checks, a
/// mapping can be the target of many aliases, and each of them reads the
/// texts anew. Returns `false`, and marks the run as ended early, when the
/// budget does not cover them.
fn pays_for_key_texts(entries: &[(Node<Span>, Node<Span>)], ctx: &Ctx<'_>) -> bool {
    !ctx.is_in_a_checked_key()
        || ctx.budget.spend_work(
            entries
                .iter()
                .map(|(key, _)| match key {
                    Node::Scalar { value, .. } => value.len(),
                    Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => 0,
                })
                .fold(0, usize::saturating_add),
        )
}

/// Whether a name that is not among the keys of `entries` may be there all the
/// same: in a key that `propertyNames` checks, where an alias is a key.  The
/// lookups by name do not ask what the alias refers to.
fn may_hold_a_key_by_alias(entries: &[(Node<Span>, Node<Span>)], ctx: &Ctx<'_>) -> bool {
    ctx.is_in_a_checked_key()
        && entries
            .iter()
            .any(|(key, _)| matches!(key, Node::Alias { .. }))
}

/// Validate the key `key` against the schema of `propertyNames`, when the
/// mapping's schema has one: `key_check` holds it with the path of a key.
///
/// The key node itself is validated, so a scalar has the type its document's
/// YAML version reads, with its style and written tag, and a collection is
/// walked in full, within the depth and the steps of the run.
fn validate_key(
    key: &Node<Span>,
    key_check: Option<(&JsonSchema, Path<'_>)>,
    ctx: &mut Ctx<'_>,
    depth: usize,
) {
    let Some((key_schema, key_path)) = key_check else {
        return;
    };
    let around = ctx.enter_key(key);
    validate_node(key, key_schema, key_path, ctx, depth + 1);
    ctx.leave_key(around);
}

pub(super) fn validate_dependencies(
    entries: &[(Node<Span>, Node<Span>)],
    mapping_loc: Span,
    schema: &JsonSchema,
    path: Path<'_>,
    ctx: &mut Ctx<'_>,
    depth: usize,
) {
    // A mapping without entries holds no trigger, and the lookups below cost
    // nothing for it: it must not walk the schema's lists.
    if entries.is_empty() {
        return;
    }

    // dependentRequired: if trigger key is present, listed keys must also be present.
    // Every trigger and listed key is looked up among the entries.
    if let Some(dep_req) = &schema.dependent_required
        && ctx.budget.spend_work(
            dep_req
                .values()
                .map(|required_keys| required_keys.len().saturating_add(1))
                .fold(0, usize::saturating_add)
                .saturating_mul(entries.len()),
        )
    {
        let by_alias = may_hold_a_key_by_alias(entries, ctx);
        for (trigger, required_keys) in dep_req {
            // A probe that has recorded a diagnostic is decided.
            if ctx.probe_decided() {
                break;
            }
            if !entries_contains_key(entries, trigger) {
                // The trigger may be the key an alias stands for.
                ctx.undecided |= by_alias;
                continue;
            }
            for missing in required_keys {
                if ctx.probe_decided() {
                    break;
                }
                if entries_contains_key(entries, missing) {
                    continue;
                }
                if by_alias {
                    ctx.undecided = true;
                    continue;
                }
                let range = ctx.range_of(mapping_loc);
                ctx.report(
                    range,
                    DiagnosticSeverity::ERROR,
                    "schemaDependentRequired",
                    || {
                        format!(
                            "Property '{}' is required when '{}' is present at {}",
                            missing,
                            trigger,
                            format_path(path)
                        )
                    },
                );
            }
        }
    }

    // dependentSchemas: if trigger key is present, validate the whole mapping.
    // Looking up each trigger scans the entries.
    if let Some(dep_sch) = &schema.dependent_schemas
        && ctx
            .budget
            .spend_work(dep_sch.len().saturating_mul(entries.len()))
    {
        let by_alias = may_hold_a_key_by_alias(entries, ctx);
        for (trigger, dep_schema) in dep_sch {
            // The trigger may be the key an alias stands for.
            ctx.undecided |= by_alias && !entries_contains_key(entries, trigger);
            if entries_contains_key(entries, trigger) {
                // Rebuilding the mapping node copies every node under it.
                let copied_nodes = entries
                    .iter()
                    .map(|(key, value)| node_weight(key).saturating_add(node_weight(value)))
                    .fold(0, usize::saturating_add);
                if !ctx.budget.spend_work(copied_nodes) {
                    break;
                }
                // Reconstruct a mapping node to validate against the dep schema.
                let mapping_node = Node::Mapping {
                    entries: entries.to_vec(),
                    style: rlsp_yaml_parser::CollectionStyle::Block,
                    tag: None,
                    loc: mapping_loc,
                    meta: None,
                };
                validate_node(&mapping_node, dep_schema, path, ctx, depth + 1);
            }
        }
    }
}

/// Validate `value` against any `patternProperties` patterns that match `key`.
/// Returns `true` if the key was matched by at least one pattern.
pub(super) fn validate_pattern_properties(
    value: &Node<Span>,
    key: &str,
    schema: &JsonSchema,
    path: Path<'_>,
    ctx: &mut Ctx<'_>,
    depth: usize,
) -> bool {
    let Some(pattern_props) = &schema.pattern_properties else {
        return false;
    };

    let mut matched = false;
    for (pattern, pat_schema) in pattern_props {
        // A probe that has recorded a diagnostic is decided.
        if ctx.probe_decided() {
            break;
        }
        if pattern.len() > MAX_PATTERN_LEN {
            let range = ctx.range_of(node_loc(value));
            ctx.report(range, DiagnosticSeverity::WARNING, "schemaPatternLimit", || format!(
                    "Pattern at {} exceeds maximum length ({MAX_PATTERN_LEN} chars) and was not validated",
                    format_path(path),
                ));
            continue;
        }
        match compile_pattern(pattern, key.len(), ctx.budget) {
            Ok(re) => {
                if re.is_match(key) {
                    matched = true;
                    validate_node(value, pat_schema, path.name(key), ctx, depth + 1);
                }
            }
            Err(PatternUnavailable::Invalid) => {
                let range = ctx.range_of(node_loc(value));
                ctx.report(
                    range,
                    DiagnosticSeverity::WARNING,
                    "schemaPatternLimit",
                    || {
                        format!(
                            "Pattern at {} could not be compiled and was not validated",
                            format_path(path),
                        )
                    },
                );
            }
            Err(PatternUnavailable::OverBudget) => break,
        }
    }
    matched
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use tower_lsp::lsp_types::{DiagnosticSeverity, Position, Range};

    use crate::schema::{JsonSchema, ParsedSchema, SchemaType};
    use crate::test_utils::parse_docs;
    use serde_json::json;

    use super::super::support::test_fixtures::{
        code_of, integer_schema, object_schema_with_props, string_schema,
    };
    use super::super::validate_schema;

    // ══════════════════════════════════════════════════════════════════════════
    // Required properties
    // ══════════════════════════════════════════════════════════════════════════

    #[test]
    fn should_produce_no_diagnostics_when_required_property_present() {
        let schema = JsonSchema {
            required: Some(vec!["name".to_string()]),
            properties: Some([("name".to_string(), string_schema())].into()),
            ..JsonSchema::default()
        };
        let docs = parse_docs("name: Alice");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.is_empty());
    }

    #[test]
    fn should_produce_error_for_missing_required_property() {
        let schema = JsonSchema {
            required: Some(vec!["name".to_string()]),
            ..JsonSchema::default()
        };
        let docs = parse_docs("age: 30");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        assert_eq!(code_of(&result[0]), "schemaRequired");
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::ERROR));
        assert!(result[0].message.contains("name"));
    }

    #[test]
    fn should_produce_one_diagnostic_per_missing_required_property() {
        let schema = JsonSchema {
            required: Some(vec![
                "name".to_string(),
                "age".to_string(),
                "email".to_string(),
            ]),
            ..JsonSchema::default()
        };
        let docs = parse_docs("other: value");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 3);
        assert!(result.iter().all(|d| code_of(d) == "schemaRequired"));
    }

    #[test]
    fn should_produce_no_diagnostics_when_all_required_present() {
        let schema = JsonSchema {
            required: Some(vec!["a".to_string(), "b".to_string()]),
            ..JsonSchema::default()
        };
        let docs = parse_docs("a: 1\nb: 2");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.is_empty());
    }

    #[test]
    fn should_produce_no_diagnostics_for_empty_required_array() {
        let schema = JsonSchema {
            required: Some(vec![]),
            ..JsonSchema::default()
        };
        let docs = parse_docs("key: value");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.is_empty());
    }

    #[test]
    fn should_validate_required_in_nested_mapping() {
        let spec_schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            required: Some(vec!["name".to_string()]),
            properties: Some([("name".to_string(), string_schema())].into()),
            ..JsonSchema::default()
        };
        let schema = object_schema_with_props(vec![("spec", spec_schema)]);
        let text = "spec:\n  other: value";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        assert_eq!(code_of(&result[0]), "schemaRequired");
        assert!(result[0].message.contains("name"));
        assert!(result[0].message.contains("spec"));
    }

    // ══════════════════════════════════════════════════════════════════════════
    // Enum violations
    // ══════════════════════════════════════════════════════════════════════════

    // Tests 19, 21, 23: enum match → no diagnostics
    #[rstest]
    #[case::string_value_in_string_enum(
        object_schema_with_props(vec![("env", JsonSchema {
            schema_type: Some(SchemaType::Single("string".to_string())),
            enum_values: Some(vec![json!("prod"), json!("staging"), json!("dev")]),
            ..JsonSchema::default()
        })]),
        "env: staging"
    )]
    #[case::integer_value_in_integer_enum(
        object_schema_with_props(vec![("level", JsonSchema {
            enum_values: Some(vec![json!(1), json!(2), json!(3)]),
            ..JsonSchema::default()
        })]),
        "level: 2"
    )]
    #[case::string_value_in_mixed_type_enum(
        object_schema_with_props(vec![("value", JsonSchema {
            enum_values: Some(vec![json!("auto"), json!(0), serde_json::Value::Null]),
            ..JsonSchema::default()
        })]),
        "value: auto"
    )]
    fn enum_match_produces_no_diagnostics(#[case] schema: JsonSchema, #[case] text: &str) {
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.is_empty());
    }

    // enum value missing — message lists valid values (unique assertion shape)
    #[test]
    fn should_produce_error_when_value_not_in_enum() {
        let schema = object_schema_with_props(vec![(
            "env",
            JsonSchema {
                enum_values: Some(vec![json!("prod"), json!("staging"), json!("dev")]),
                ..JsonSchema::default()
            },
        )]);
        let docs = parse_docs("env: testing");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        assert_eq!(code_of(&result[0]), "schemaEnum");
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::ERROR));
        // Message should list valid values
        assert!(
            result[0].message.contains("prod"),
            "message should contain 'prod'"
        );
        assert!(
            result[0].message.contains("staging"),
            "message should contain 'staging'"
        );
        assert!(
            result[0].message.contains("dev"),
            "message should contain 'dev'"
        );
    }

    // integer enum mismatch → schemaEnum error
    #[rstest]
    #[case::integer_value_not_in_enum(
        object_schema_with_props(vec![("level", JsonSchema {
            enum_values: Some(vec![json!(1), json!(2), json!(3)]),
            ..JsonSchema::default()
        })]),
        "level: 5"
    )]
    fn enum_mismatch_produces_schemaenum_error(#[case] schema: JsonSchema, #[case] text: &str) {
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        assert_eq!(code_of(&result[0]), "schemaEnum");
    }

    // ══════════════════════════════════════════════════════════════════════════
    // additionalProperties
    // ══════════════════════════════════════════════════════════════════════════

    #[test]
    fn should_produce_no_diagnostics_when_additional_properties_absent() {
        let schema = object_schema_with_props(vec![("name", string_schema())]);
        let text = "name: Alice\nextra: value";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.is_empty());
    }

    #[test]
    fn should_produce_warning_for_extra_key_when_additional_properties_false() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            properties: Some([("name".to_string(), string_schema())].into()),
            additional_properties: Some(Box::new(JsonSchema::always_failing())),
            ..JsonSchema::default()
        };
        let text = "name: Alice\nextra: value";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        assert_eq!(code_of(&result[0]), "schemaAdditionalProperty");
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::WARNING));
        assert!(result[0].message.contains("extra"));
    }

    #[test]
    fn should_produce_no_diagnostics_for_known_keys_when_additional_properties_false() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            properties: Some([("name".to_string(), string_schema())].into()),
            additional_properties: Some(Box::new(JsonSchema::always_failing())),
            ..JsonSchema::default()
        };
        let docs = parse_docs("name: Alice");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.is_empty());
    }

    #[test]
    fn should_produce_one_warning_per_extra_key() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            properties: Some([("name".to_string(), string_schema())].into()),
            additional_properties: Some(Box::new(JsonSchema::always_failing())),
            ..JsonSchema::default()
        };
        let text = "name: Alice\nextra1: a\nextra2: b";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 2);
        assert!(
            result
                .iter()
                .all(|d| code_of(d) == "schemaAdditionalProperty")
        );
    }

    #[test]
    fn should_validate_extra_properties_against_additional_properties_schema() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            properties: Some([("name".to_string(), string_schema())].into()),
            additional_properties: Some(Box::new(integer_schema())),
            ..JsonSchema::default()
        };
        let text = "name: Alice\nextra: not-an-int";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        assert_eq!(code_of(&result[0]), "schemaType");
    }

    // ══════════════════════════════════════════════════════════════════════════
    // patternProperties
    // ══════════════════════════════════════════════════════════════════════════

    #[test]
    fn should_validate_value_against_pattern_properties_schema() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            pattern_properties: Some(vec![("^str_".to_string(), string_schema())]),
            ..JsonSchema::default()
        };
        // str_name should be validated as string — integer is a type violation
        let text = "str_name: 42";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        assert_eq!(code_of(&result[0]), "schemaType");
    }

    #[test]
    fn should_produce_no_diagnostics_when_pattern_property_value_is_valid() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            pattern_properties: Some(vec![("^str_".to_string(), string_schema())]),
            ..JsonSchema::default()
        };
        let text = "str_name: hello";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.is_empty());
    }

    #[test]
    fn should_not_trigger_additional_properties_for_key_matched_by_pattern() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            pattern_properties: Some(vec![("^str_".to_string(), string_schema())]),
            additional_properties: Some(Box::new(JsonSchema::always_failing())),
            ..JsonSchema::default()
        };
        let text = "str_name: hello";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        // str_name matches the pattern — no additionalProperty diagnostic
        assert!(
            result
                .iter()
                .all(|d| code_of(d) != "schemaAdditionalProperty")
        );
    }

    #[test]
    fn should_trigger_additional_properties_for_key_not_matched_by_pattern() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            pattern_properties: Some(vec![("^str_".to_string(), string_schema())]),
            additional_properties: Some(Box::new(JsonSchema::always_failing())),
            ..JsonSchema::default()
        };
        // "other" doesn't match "^str_" and there are no properties
        let text = "other: value";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        assert_eq!(code_of(&result[0]), "schemaAdditionalProperty");
    }

    #[test]
    fn should_prefer_properties_over_pattern_properties_for_known_key() {
        // "name" is in properties (integer), and also matches pattern (string).
        // properties takes precedence — integer schema applies.
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            properties: Some([("name".to_string(), integer_schema())].into()),
            pattern_properties: Some(vec![("^name$".to_string(), string_schema())]),
            ..JsonSchema::default()
        };
        // "name" is an integer — valid against properties schema (integer), but
        // patternProperties schema (string) is not applied for known properties.
        let text = "name: 42";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.is_empty());
    }

    #[test]
    fn should_match_key_against_multiple_patterns_and_validate_all() {
        // "x_num" matches both "^x_" (string) and ".*num.*" (integer).
        // Both schemas validate the value — integer value fails string check.
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            pattern_properties: Some(vec![
                ("^x_".to_string(), string_schema()),
                ("num".to_string(), integer_schema()),
            ]),
            ..JsonSchema::default()
        };
        // value is integer — fails string pattern, passes integer pattern
        let text = "x_num: 42";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        // One type violation from the string pattern
        assert_eq!(
            result.iter().filter(|d| code_of(d) == "schemaType").count(),
            1
        );
    }

    #[test]
    fn should_emit_warning_for_over_length_pattern_and_fall_through_to_additional_properties() {
        let long_pattern = "a".repeat(1025);
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            pattern_properties: Some(vec![(long_pattern, string_schema())]),
            additional_properties: Some(Box::new(JsonSchema::always_failing())),
            ..JsonSchema::default()
        };
        // The pattern is too long — emits a PatternLimit warning.
        // "key" also falls through to additionalProperties (not matched by any pattern).
        let text = "key: value";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.iter().any(|d| code_of(d) == "schemaPatternLimit"
            && d.severity == Some(DiagnosticSeverity::WARNING)));
        assert!(
            result
                .iter()
                .any(|d| code_of(d) == "schemaAdditionalProperty")
        );
    }

    // ══════════════════════════════════════════════════════════════════════════
    // Regex security hardening (patternProperties)
    // ══════════════════════════════════════════════════════════════════════════

    #[test]
    fn should_emit_warning_when_pattern_limit_exceeded_in_pattern_properties() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            pattern_properties: Some(vec![("[invalid".to_string(), string_schema())]),
            ..JsonSchema::default()
        };
        // Invalid regex in patternProperties — warning emitted
        let text = "key: value";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.iter().any(|d| code_of(d) == "schemaPatternLimit"
            && d.severity == Some(DiagnosticSeverity::WARNING)));
    }

    #[test]
    fn should_still_match_valid_pattern_property_after_hardening() {
        // Regression: hardening must not break valid patternProperties matching
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            pattern_properties: Some(vec![("^str_".to_string(), string_schema())]),
            ..JsonSchema::default()
        };
        let text = "str_name: 42";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        assert_eq!(code_of(&result[0]), "schemaType");
    }

    // ══════════════════════════════════════════════════════════════════════════
    // propertyNames
    // ══════════════════════════════════════════════════════════════════════════

    #[test]
    fn should_produce_no_diagnostics_when_all_keys_match_property_names_pattern() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            property_names: Some(Box::new(JsonSchema {
                pattern: Some("^[a-z_]+$".to_string()),
                ..JsonSchema::default()
            })),
            ..JsonSchema::default()
        };
        let text = "foo: 1\nbar_baz: 2";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.is_empty());
    }

    #[test]
    fn should_produce_diagnostic_when_key_violates_property_names_pattern() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            property_names: Some(Box::new(JsonSchema {
                pattern: Some("^[a-z_]+$".to_string()),
                ..JsonSchema::default()
            })),
            ..JsonSchema::default()
        };
        // "BadKey" contains uppercase — violates pattern
        let text = "BadKey: value";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        assert_eq!(code_of(&result[0]), "schemaPattern");
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::ERROR));
    }

    #[test]
    fn should_produce_diagnostic_when_key_violates_property_names_min_length() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            property_names: Some(Box::new(JsonSchema {
                min_length: Some(3),
                ..JsonSchema::default()
            })),
            ..JsonSchema::default()
        };
        let text = "ab: value";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        assert_eq!(code_of(&result[0]), "schemaMinLength");
    }

    #[test]
    fn should_produce_diagnostic_when_key_not_in_property_names_enum() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            property_names: Some(Box::new(JsonSchema {
                enum_values: Some(vec![json!("foo"), json!("bar")]),
                ..JsonSchema::default()
            })),
            ..JsonSchema::default()
        };
        let text = "baz: value";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        assert_eq!(code_of(&result[0]), "schemaEnum");
    }

    #[test]
    fn should_apply_property_names_to_all_keys_regardless_of_properties() {
        // "name" is in properties, "extra" is not — propertyNames applies to both
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            properties: Some([("name".to_string(), string_schema())].into()),
            property_names: Some(Box::new(JsonSchema {
                pattern: Some("^[a-z]+$".to_string()),
                ..JsonSchema::default()
            })),
            ..JsonSchema::default()
        };
        // Both keys are lowercase — no violations
        let text = "name: Alice\nextra: value";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.is_empty());
    }

    #[test]
    fn should_produce_diagnostics_for_all_violating_keys_with_property_names() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            property_names: Some(Box::new(JsonSchema {
                pattern: Some("^[a-z]+$".to_string()),
                ..JsonSchema::default()
            })),
            ..JsonSchema::default()
        };
        let text = "UPPER: 1\nAlso_Bad: 2\ngood: 3";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(
            result
                .iter()
                .filter(|d| code_of(d) == "schemaPattern")
                .count(),
            2
        );
    }

    // ══════════════════════════════════════════════════════════════════════════
    // dependentRequired / dependentSchemas
    // ══════════════════════════════════════════════════════════════════════════

    #[test]
    fn should_produce_error_when_trigger_present_and_dependent_required_missing() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            dependent_required: Some(
                [(
                    "credit_card".to_string(),
                    vec!["billing_address".to_string()],
                )]
                .into(),
            ),
            ..JsonSchema::default()
        };
        // credit_card present but billing_address absent
        let text = "credit_card: 1234";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        assert_eq!(code_of(&result[0]), "schemaDependentRequired");
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::ERROR));
        assert!(result[0].message.contains("billing_address"));
        assert!(result[0].message.contains("credit_card"));
    }

    #[test]
    fn should_produce_no_diagnostics_when_trigger_and_dependency_both_present() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            dependent_required: Some(
                [(
                    "credit_card".to_string(),
                    vec!["billing_address".to_string()],
                )]
                .into(),
            ),
            ..JsonSchema::default()
        };
        let text = "credit_card: 1234\nbilling_address: 123 Main St";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.is_empty());
    }

    #[test]
    fn should_produce_no_diagnostics_when_trigger_absent_in_dependent_required() {
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            dependent_required: Some(
                [(
                    "credit_card".to_string(),
                    vec!["billing_address".to_string()],
                )]
                .into(),
            ),
            ..JsonSchema::default()
        };
        // trigger absent — no check performed
        let text = "name: Alice";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.is_empty());
    }

    #[test]
    fn should_produce_diagnostic_when_trigger_present_and_dependent_schema_fails() {
        // When "name" is present, the mapping must also have "age" (required by dep schema)
        let dep_schema = JsonSchema {
            required: Some(vec!["age".to_string()]),
            ..JsonSchema::default()
        };
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            dependent_schemas: Some([("name".to_string(), dep_schema)].into()),
            ..JsonSchema::default()
        };
        let text = "name: Alice";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(!result.is_empty());
        assert_eq!(code_of(&result[0]), "schemaRequired");
    }

    #[test]
    fn should_produce_no_diagnostics_when_dependent_schema_passes() {
        let dep_schema = JsonSchema {
            required: Some(vec!["age".to_string()]),
            ..JsonSchema::default()
        };
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            dependent_schemas: Some([("name".to_string(), dep_schema)].into()),
            ..JsonSchema::default()
        };
        let text = "name: Alice\nage: 30";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.is_empty());
    }

    #[test]
    fn should_produce_no_diagnostics_when_dependent_schema_trigger_absent() {
        let dep_schema = JsonSchema {
            required: Some(vec!["age".to_string()]),
            ..JsonSchema::default()
        };
        let schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            dependent_schemas: Some([("name".to_string(), dep_schema)].into()),
            ..JsonSchema::default()
        };
        // trigger "name" absent — dep schema not checked
        let text = "other: value";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.is_empty());
    }

    // ══════════════════════════════════════════════════════════════════════════
    // Object cardinality — minProperties / maxProperties
    // ══════════════════════════════════════════════════════════════════════════

    fn object_schema_with_cardinality(min: Option<u64>, max: Option<u64>) -> JsonSchema {
        JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            min_properties: min,
            max_properties: max,
            ..JsonSchema::default()
        }
    }

    // Tests 203, 205: object property count violation → error with specific code
    #[rstest]
    #[case::fewer_than_min_properties(
        object_schema_with_cardinality(Some(2), None),
        "name: Alice",
        "schemaMinProperties"
    )]
    #[case::exceeds_max_properties(
        object_schema_with_cardinality(None, Some(1)),
        "name: Alice\nage: 30",
        "schemaMaxProperties"
    )]
    fn object_property_count_violated_produces_error(
        #[case] schema: JsonSchema,
        #[case] text: &str,
        #[case] expected_code: &str,
    ) {
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        assert_eq!(code_of(&result[0]), expected_code);
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::ERROR));
    }

    // Tests 204, 206: object property count within bounds → no diagnostics
    #[rstest]
    #[case::meets_min_properties(
        object_schema_with_cardinality(Some(2), None),
        "name: Alice\nage: 30"
    )]
    #[case::meets_max_properties(
        object_schema_with_cardinality(None, Some(2)),
        "name: Alice\nage: 30"
    )]
    fn object_property_count_satisfied_produces_no_diagnostics(
        #[case] schema: JsonSchema,
        #[case] text: &str,
    ) {
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.is_empty());
    }

    // ══════════════════════════════════════════════════════════════════════════
    // Required properties — message format (Tests 66–67, 229–231)
    // ══════════════════════════════════════════════════════════════════════════

    #[test]
    fn should_include_expected_properties_in_required_diagnostic_message() {
        let schema = JsonSchema {
            required: Some(vec![
                "name".to_string(),
                "age".to_string(),
                "email".to_string(),
            ]),
            ..JsonSchema::default()
        };
        let docs = parse_docs("other: value");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(!result.is_empty());
        let msg = &result[0].message;
        assert!(
            msg.contains("Expected:"),
            "message should contain 'Expected:', got: {msg}"
        );
        assert!(
            msg.contains("name"),
            "message should contain 'name', got: {msg}"
        );
        assert!(
            msg.contains("age"),
            "message should contain 'age', got: {msg}"
        );
        assert!(
            msg.contains("email"),
            "message should contain 'email', got: {msg}"
        );
    }

    #[test]
    fn should_truncate_expected_properties_list_when_more_than_max() {
        let schema = JsonSchema {
            required: Some(vec![
                "alpha".to_string(),
                "beta".to_string(),
                "gamma".to_string(),
                "delta".to_string(),
                "epsilon".to_string(),
                "zeta".to_string(),
                "eta".to_string(),
            ]),
            ..JsonSchema::default()
        };
        let docs = parse_docs("other: value");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(!result.is_empty());
        let msg = &result[0].message;
        assert!(
            msg.contains("(7 total)"),
            "message should contain total count, got: {msg}"
        );
        assert!(
            msg.contains("..."),
            "message should contain ellipsis for truncation, got: {msg}"
        );
    }

    #[test]
    fn required_property_message_uses_object_at_subject() {
        let schema = JsonSchema {
            required: Some(vec!["name".to_string()]),
            ..JsonSchema::default()
        };
        let docs = parse_docs("age: 30");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        let msg = &result[0].message;
        assert!(
            msg.contains("Object at"),
            "message should contain 'Object at', got: {msg}"
        );
        assert!(
            msg.contains("is missing required property"),
            "message should contain 'is missing required property', got: {msg}"
        );
        assert!(
            !msg.contains("Missing required property"),
            "message should not use old phrasing 'Missing required property', got: {msg}"
        );
    }

    #[test]
    fn required_property_message_uses_expected_label() {
        let schema = JsonSchema {
            required: Some(vec!["name".to_string(), "age".to_string()]),
            ..JsonSchema::default()
        };
        let docs = parse_docs("other: value");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(!result.is_empty());
        let msg = &result[0].message;
        assert!(
            msg.contains("Expected:"),
            "message should contain 'Expected:', got: {msg}"
        );
        assert!(
            !msg.contains("Expected properties:"),
            "message should not contain old label 'Expected properties:', got: {msg}"
        );
    }

    #[test]
    fn required_property_message_includes_nested_path() {
        let spec_schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            required: Some(vec!["replicas".to_string()]),
            ..JsonSchema::default()
        };
        let schema = object_schema_with_props(vec![("spec", spec_schema)]);
        let text = "spec:\n  other: value";
        let docs = parse_docs(text);
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        let msg = &result[0].message;
        assert!(
            msg.contains("Object at spec"),
            "message should contain 'Object at spec', got: {msg}"
        );
        assert!(
            msg.contains("replicas"),
            "message should contain the missing property name 'replicas', got: {msg}"
        );
    }

    // ── Diagnostic range — mapping constraints ──────────────────────────────

    #[test]
    fn diagnostic_range_missing_required_points_at_mapping() {
        // Required "name" is absent; diagnostic should span the mapping root.
        let schema = JsonSchema {
            required: Some(vec!["name".to_string()]),
            ..JsonSchema::default()
        };
        let docs = parse_docs("age: 30");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), false).diagnostics;
        let diag = result
            .iter()
            .find(|d| code_of(d) == "schemaRequired")
            .expect("expected a schemaRequired diagnostic");
        // Entire mapping starts at line 0, col 0
        assert_eq!(diag.range.start.line, 0, "start line");
        assert_eq!(diag.range.start.character, 0, "start column");
    }

    #[test]
    fn diagnostic_range_additional_property_points_at_key_node() {
        // "extra" key is not allowed; range should span the "extra" key node.
        let schema = JsonSchema {
            properties: Some([("name".to_string(), string_schema())].into()),
            additional_properties: Some(Box::new(JsonSchema::always_failing())),
            ..JsonSchema::default()
        };
        let docs = parse_docs("name: Alice\nextra: value");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), false).diagnostics;
        let diag = result
            .iter()
            .find(|d| code_of(d) == "schemaAdditionalProperty")
            .expect("expected a schemaAdditionalProperty diagnostic");
        // "extra" key: line 1 (0-based), col 0..5
        assert_eq!(diag.range.start.line, 1, "start line");
        assert_eq!(diag.range.start.character, 0, "start column");
        assert_eq!(diag.range.end.line, 1, "end line");
        assert_eq!(diag.range.end.character, 5, "end column");
    }

    // T-R3: missing required property range derived from AST root
    #[test]
    fn diagnostic_range_missing_required_uses_ast_mapping_loc() {
        let schema = JsonSchema {
            required: Some(vec!["name".to_string()]),
            ..JsonSchema::default()
        };
        let text = "age: 30";
        let docs = parse_docs(text);
        let idx = docs[0].line_index();
        let result = validate_schema(&docs, &ParsedSchema::new(schema), false).diagnostics;
        let diag = result
            .iter()
            .find(|d| code_of(d) == "schemaRequired")
            .expect("expected a schemaRequired diagnostic");
        // Derive expected range from the AST directly
        let root_loc = super::super::support::node_loc(&docs[0].root);
        let expected_start = Position::new(
            idx.line_column(root_loc.start).0.saturating_sub(1),
            idx.line_column(root_loc.start).1,
        );
        assert_eq!(
            diag.range.start, expected_start,
            "range must match mapping loc"
        );
    }

    // T-R4: missing required at nested path points to nested mapping
    #[test]
    fn diagnostic_range_missing_required_nested_mapping() {
        let spec_schema = JsonSchema {
            required: Some(vec!["name".to_string()]),
            ..JsonSchema::default()
        };
        let schema = object_schema_with_props(vec![("spec", spec_schema)]);
        let docs = parse_docs("spec:\n  other: value");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), false).diagnostics;
        let diag = result
            .iter()
            .find(|d| code_of(d) == "schemaRequired")
            .expect("expected a schemaRequired diagnostic");
        // The nested mapping `spec` starts at line 2 (0-indexed line 1)
        assert_eq!(
            diag.range.start.line, 1,
            "nested mapping is on 0-indexed line 1"
        );
    }

    // ── Diagnostic range — propertyNames and dependentSchemas ───────────────

    type Pos = (u32, u32);

    fn range_of(start: Pos, end: Pos) -> Range {
        Range::new(Position::new(start.0, start.1), Position::new(end.0, end.1))
    }

    fn object_schema_with(configure: impl FnOnce(&mut JsonSchema)) -> JsonSchema {
        let mut schema = JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            ..JsonSchema::default()
        };
        configure(&mut schema);
        schema
    }

    fn lowercase_names() -> JsonSchema {
        JsonSchema {
            pattern: Some("^[a-z]+$".to_string()),
            ..JsonSchema::default()
        }
    }

    fn requires_age() -> JsonSchema {
        JsonSchema {
            required: Some(vec!["age".to_string()]),
            ..JsonSchema::default()
        }
    }

    /// Codes and ranges of all diagnostics, in report order.
    fn codes_and_ranges(schema: JsonSchema, text: &str) -> Vec<(String, Range)> {
        let docs = parse_docs(text);
        validate_schema(&docs, &ParsedSchema::new(schema), false)
            .diagnostics
            .iter()
            .map(|d| (code_of(d).to_string(), d.range))
            .collect()
    }

    fn property_names_schema(names: JsonSchema) -> JsonSchema {
        object_schema_with(|s| s.property_names = Some(Box::new(names)))
    }

    fn dependent_name_schema(dep: JsonSchema) -> JsonSchema {
        object_schema_with(|s| s.dependent_schemas = Some([("name".to_string(), dep)].into()))
    }

    #[rstest]
    #[case::key_on_later_line("good: 1\nBadKey: 2", &[((1, 0), (1, 6))])]
    #[case::key_on_first_line("BadKey: 1", &[((0, 0), (0, 6))])]
    #[case::later_document("good: 1\n---\nBadKey: 1", &[((2, 0), (2, 6))])]
    #[case::one_per_document("Bad1: 1\n---\ngood: 1\n---\nBad2: 2", &[((0, 0), (0, 4)), ((4, 0), (4, 4))])]
    #[case::each_violating_key("UPPER: 1\ngood: 3\nAlso_Bad: 2", &[((0, 0), (0, 5)), ((2, 0), (2, 8))])]
    #[case::quoted_keys("\"BadKey\": 1\n'Bad2': 2", &[((0, 0), (0, 8)), ((1, 0), (1, 6))])]
    #[case::flow_mapping("{BadKey: 1, ok: 2}", &[((0, 1), (0, 7))])]
    #[case::anchored_key("&k BadKey: 1", &[((0, 3), (0, 9))])]
    fn property_names_diagnostic_covers_the_key(
        #[case] text: &str,
        #[case] expected: &[(Pos, Pos)],
    ) {
        let result = codes_and_ranges(property_names_schema(lowercase_names()), text);
        let expected: Vec<(String, Range)> = expected
            .iter()
            .map(|&(start, end)| ("schemaPattern".to_string(), range_of(start, end)))
            .collect();
        assert_eq!(result, expected);
    }

    #[test]
    fn property_names_diagnostic_in_nested_mapping_covers_the_nested_key() {
        let inner = property_names_schema(lowercase_names());
        let schema = object_schema_with_props(vec![("spec", inner)]);
        let result = codes_and_ranges(schema, "spec:\n  BadKey: 1\n  good: 2");
        assert_eq!(
            result,
            vec![("schemaPattern".to_string(), range_of((1, 2), (1, 8)))]
        );
    }

    #[rstest]
    #[case::pattern(JsonSchema { pattern: Some("^[a-z_]+$".to_string()), ..JsonSchema::default() }, "schemaPattern")]
    #[case::min_length(JsonSchema { min_length: Some(7), ..JsonSchema::default() }, "schemaMinLength")]
    #[case::enum_values(
        JsonSchema { enum_values: Some(vec![json!("ok_key_x"), json!("bar")]), ..JsonSchema::default() },
        "schemaEnum"
    )]
    #[case::not(
        JsonSchema {
            not: Some(Box::new(JsonSchema {
                pattern: Some("^Bad".to_string()),
                ..JsonSchema::default()
            })),
            ..JsonSchema::default()
        },
        "schemaNot"
    )]
    fn property_names_diagnostic_of_every_keyword_covers_the_key(
        #[case] names: JsonSchema,
        #[case] code: &str,
    ) {
        let result = codes_and_ranges(property_names_schema(names), "ok_key_x: 1\nBadKey: 2");
        assert_eq!(result, vec![(code.to_string(), range_of((1, 0), (1, 6)))]);
    }

    #[rstest]
    #[case::first_line("name: Alice", (0, 0), (0, 11))]
    #[case::later_document("other: 1\n---\nname: Alice\nextra: 1", (2, 0), (3, 8))]
    #[case::middle_document("a: 1\n---\nname: Alice\n---\nb: 2", (2, 0), (3, 0))]
    fn dependent_schemas_diagnostic_covers_the_mapping(
        #[case] text: &str,
        #[case] start: Pos,
        #[case] end: Pos,
    ) {
        let result = codes_and_ranges(dependent_name_schema(requires_age()), text);
        assert_eq!(
            result,
            vec![("schemaRequired".to_string(), range_of(start, end))]
        );
    }

    #[test]
    fn dependent_schemas_diagnostic_in_nested_mapping_covers_the_nested_mapping() {
        let inner = dependent_name_schema(requires_age());
        let schema = object_schema_with_props(vec![("spec", inner)]);
        let result = codes_and_ranges(schema, "spec:\n  name: Alice\n  extra: 1");
        assert_eq!(
            result,
            vec![("schemaRequired".to_string(), range_of((1, 2), (2, 10)))]
        );
    }

    #[rstest]
    #[case::required(requires_age(), "schemaRequired")]
    #[case::max_properties(JsonSchema { max_properties: Some(0), ..JsonSchema::default() }, "schemaMaxProperties")]
    #[case::min_properties(JsonSchema { min_properties: Some(2), ..JsonSchema::default() }, "schemaMinProperties")]
    #[case::wrong_type(
        JsonSchema { schema_type: Some(SchemaType::Single("array".to_string())), ..JsonSchema::default() },
        "schemaType"
    )]
    fn dependent_schemas_diagnostic_of_every_keyword_covers_the_mapping(
        #[case] dep: JsonSchema,
        #[case] code: &str,
    ) {
        let result = codes_and_ranges(dependent_name_schema(dep), "name: Alice");
        assert_eq!(result, vec![(code.to_string(), range_of((0, 0), (0, 11)))]);
    }

    #[test]
    fn dependent_required_and_dependent_schemas_report_the_same_mapping_range() {
        let schema = object_schema_with(|s| {
            s.dependent_required = Some([("name".to_string(), vec!["age".to_string()])].into());
            s.dependent_schemas = Some([("name".to_string(), requires_age())].into());
        });
        let mut result = codes_and_ranges(schema, "other: 1\n---\nname: Alice");
        result.sort_by(|a, b| a.0.cmp(&b.0));
        let range = range_of((2, 0), (2, 11));
        assert_eq!(
            result,
            vec![
                ("schemaDependentRequired".to_string(), range),
                ("schemaRequired".to_string(), range),
            ]
        );
    }

    #[test]
    fn dependent_schemas_keeps_value_ranges_of_the_mapping_entries() {
        let dep = JsonSchema {
            properties: Some([("extra".to_string(), integer_schema())].into()),
            ..JsonSchema::default()
        };
        let result = codes_and_ranges(dependent_name_schema(dep), "name: Alice\nextra: x");
        assert_eq!(
            result,
            vec![("schemaType".to_string(), range_of((1, 7), (1, 8)))]
        );
    }

    #[test]
    fn dependent_schemas_keeps_key_ranges_of_denied_additional_properties() {
        let dep = JsonSchema {
            properties: Some([("name".to_string(), string_schema())].into()),
            additional_properties: Some(Box::new(JsonSchema::always_failing())),
            ..JsonSchema::default()
        };
        let result = codes_and_ranges(dependent_name_schema(dep), "name: Alice\nextra: 1");
        assert_eq!(
            result,
            vec![(
                "schemaAdditionalProperty".to_string(),
                range_of((1, 0), (1, 5))
            )]
        );
    }

    #[test]
    fn dependent_schemas_property_names_diagnostic_covers_the_key() {
        let dep = property_names_schema(lowercase_names());
        let result = codes_and_ranges(dependent_name_schema(dep), "name: Alice\nBad: 1");
        assert_eq!(
            result,
            vec![("schemaPattern".to_string(), range_of((1, 0), (1, 3)))]
        );
    }

    // ── unevaluatedProperties ────────────────────────────────────────────────

    // unevaluatedProperties: false with allOf — properties from allOf evaluated (pass)
    #[test]
    fn should_produce_no_diagnostics_when_allof_evaluates_all_properties() {
        let schema = JsonSchema {
            all_of: Some(vec![object_schema_with_props(vec![(
                "name",
                string_schema(),
            )])]),
            unevaluated_properties: Some(Box::new(JsonSchema::always_failing())),
            ..JsonSchema::default()
        };
        let docs = parse_docs("name: hello");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert!(result.is_empty());
    }

    // unevaluatedProperties: false — property not in any sub-schema (diagnostic)
    #[test]
    fn should_produce_diagnostic_for_unevaluated_property() {
        let schema = JsonSchema {
            properties: Some(
                vec![("name".to_string(), string_schema())]
                    .into_iter()
                    .collect(),
            ),
            unevaluated_properties: Some(Box::new(JsonSchema::always_failing())),
            ..JsonSchema::default()
        };
        let docs = parse_docs("name: hello\nextra: world");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("extra"));
    }

    // unevaluatedProperties with sub-schema — unevaluated validated against it
    #[test]
    fn should_validate_unevaluated_property_against_schema() {
        let schema = JsonSchema {
            properties: Some(
                vec![("name".to_string(), string_schema())]
                    .into_iter()
                    .collect(),
            ),
            unevaluated_properties: Some(Box::new(integer_schema())),
            ..JsonSchema::default()
        };
        // "extra" is unevaluated and not an integer — diagnostic
        let docs = parse_docs("name: hello\nextra: world");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("integer"));
    }

    // unevaluatedProperties with if/then — then branch properties evaluated
    #[test]
    fn should_evaluate_properties_from_then_branch() {
        let schema = JsonSchema {
            if_schema: Some(Box::new(JsonSchema {
                required: Some(vec!["name".to_string()]),
                ..JsonSchema::default()
            })),
            then_schema: Some(Box::new(object_schema_with_props(vec![(
                "extra",
                string_schema(),
            )]))),
            unevaluated_properties: Some(Box::new(JsonSchema::always_failing())),
            ..JsonSchema::default()
        };
        // "extra" is in then_schema — evaluated, no diagnostic
        let docs = parse_docs("name: hello\nextra: world");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        // "name" is not in then properties — it's unevaluated → diagnostic
        // "extra" IS in then properties → no diagnostic for extra
        assert!(
            result.iter().all(|d| !d.message.contains("extra")),
            "extra should be evaluated by then"
        );
    }

    // no unevaluated keywords — existing behavior unchanged (regression)
    #[test]
    fn should_not_change_behavior_when_no_unevaluated_keywords() {
        let schema = object_schema_with_props(vec![("name", string_schema())]);
        let docs = parse_docs("name: hello\nextra: world");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), true).diagnostics;
        // Without unevaluated keywords, extra property is allowed
        assert!(result.is_empty());
    }

    // T-R6: additional property on indented key
    #[test]
    fn diagnostic_range_additional_property_indented_key() {
        let inner_schema = JsonSchema {
            properties: Some([("name".to_string(), string_schema())].into()),
            additional_properties: Some(Box::new(JsonSchema::always_failing())),
            ..JsonSchema::default()
        };
        let schema = object_schema_with_props(vec![("spec", inner_schema)]);
        let docs = parse_docs("spec:\n  name: Alice\n  bad: x");
        let result = validate_schema(&docs, &ParsedSchema::new(schema), false).diagnostics;
        let diag = result
            .iter()
            .find(|d| code_of(d) == "schemaAdditionalProperty")
            .expect("expected a schemaAdditionalProperty diagnostic");
        // "bad" key: line 3 (0-indexed line 2), col 2
        assert_eq!(diag.range.start.line, 2, "start line");
        assert_eq!(diag.range.start.character, 2, "start column");
    }
}
