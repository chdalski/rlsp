// SPDX-License-Identifier: MIT

//! An alias in a key that `propertyNames` checks stands for the node it
//! refers to: the last node before it with that anchor (YAML 1.2.2 section
//! 7.1).  What is found about that node stands on the alias, as an ordinary
//! error.

use rstest::rstest;
use serde_json::{Value, json};
use tower_lsp::lsp_types::Range;

use super::context::work_steps;
use super::support::MAX_DESCRIPTION_LEN;
use super::support::test_fixtures::code_of;
use super::*;
use crate::schema::parse_schema;
use crate::schema::pattern::WORK_PER_STEP;
use crate::server::YamlVersion;
use crate::test_utils::parse_docs_as;

use YamlVersion::{V1_1, V1_2};

fn parsed(schema: &Value) -> ParsedSchema {
    parse_schema(schema).expect("the schema parses")
}

fn validation(schema: &Value, text: &str, version: YamlVersion) -> Validation {
    let docs = parse_docs_as(text, version);
    assert!(!docs.is_empty(), "the text loads: {text}");
    validate_schema(&docs, &parsed(schema), true)
}

/// The diagnostics of `text`, ordered by place, as `(line, character, code)`.
fn found(schema: &Value, text: &str, version: YamlVersion) -> Vec<(u32, u32, String)> {
    let mut found: Vec<_> = validation(schema, text, version)
        .diagnostics
        .iter()
        .map(|d| {
            (
                d.range.start.line,
                d.range.start.character,
                code_of(d).to_string(),
            )
        })
        .collect();
    found.sort();
    found
}

fn codes(schema: &Value, text: &str, version: YamlVersion) -> Vec<String> {
    found(schema, text, version)
        .into_iter()
        .map(|(.., code)| code)
        .collect()
}

/// A schema for a document with the anchors under `anchors` and the checked
/// keys in the mapping `map`.
fn keys_of_map(key_schema: &Value) -> Value {
    json!({ "properties": { "anchors": {}, "map": { "propertyNames": key_schema } } })
}

/// The codes for the alias key `*a`, with `anchors` as the anchors before it.
fn for_the_alias(key_schema: &Value, anchors: &str, version: YamlVersion) -> Vec<String> {
    codes(
        &keys_of_map(key_schema),
        &format!("anchors: {anchors}\nmap:\n  *a : 1\n"),
        version,
    )
}

const NONE: [&str; 0] = [];

// ---- what the alias stands for ----

#[rstest]
#[case::text("[&a x]", V1_2, &[])]
#[case::number("[&a 12]", V1_2, &["schemaType"])]
#[case::quoted_number("[&a \"12\"]", V1_2, &[])]
#[case::number_tagged_as_text("[&a !!str 12]", V1_2, &[])]
#[case::boolean_of_yaml_1_1("[&a on]", V1_2, &[])]
#[case::boolean_of_yaml_1_1_in_its_version("[&a on]", V1_1, &["schemaType"])]
#[case::sequence("[&a [k]]", V1_2, &["schemaType"])]
// YAML 1.2.2 section 7.1: the most recent preceding node with the anchor.
#[case::anchor_defined_anew_before_the_alias("[&a 12, &a x]", V1_2, &[])]
#[case::anchor_defined_anew_as_a_number("[&a x, &a 12]", V1_2, &["schemaType"])]
fn an_alias_key_under_type_string_is_the_node_it_refers_to(
    #[case] anchors: &str,
    #[case] version: YamlVersion,
    #[case] expected: &[&str],
) {
    assert_eq!(
        for_the_alias(&json!({ "type": "string" }), anchors, version),
        expected
    );
}

#[test]
fn an_anchor_after_the_alias_does_not_count() {
    let schema = keys_of_map(&json!({ "type": "string" }));

    // The alias refers to the text, not to the number defined after it.
    assert_eq!(
        codes(
            &schema,
            "anchors: [&a x]\nmap:\n  *a : 1\nlater: &a 12\n",
            V1_2
        ),
        NONE
    );
    assert_eq!(
        codes(
            &schema,
            "anchors: [&a 12]\nmap:\n  *a : 1\nlater: &a x\n",
            V1_2
        ),
        ["schemaType"]
    );
}

#[rstest]
#[case::a_type(json!({ "type": "integer" }), &[])]
#[case::a_type_not(json!({ "not": { "type": "integer" } }), &[])]
#[case::any_of(json!({ "anyOf": [{ "type": "integer" }, { "type": "boolean" }] }), &[])]
#[case::one_of(json!({ "oneOf": [{ "type": "integer" }, { "type": "boolean" }] }), &[])]
#[case::a_condition(json!({ "if": { "type": "integer" }, "then": false, "else": false }), &[])]
#[case::a_listed_value(json!({ "enum": [1] }), &[])]
// No value satisfies `false`, whatever the alias stands for.
#[case::the_schema_false(json!(false), &["schemaNotAllowed"])]
#[case::the_schema_false_not(json!({ "not": false }), &[])]
fn an_alias_without_an_anchor_before_it_is_not_checked(
    #[case] key_schema: Value,
    #[case] expected: &[&str],
) {
    let schema = keys_of_map(&key_schema);

    assert_eq!(codes(&schema, "map:\n  *a : 1\n", V1_2), expected);
    // An anchor that only follows the alias is none for it.
    assert_eq!(
        codes(&schema, "map:\n  *a : 1\nlater: &a x\n", V1_2),
        expected
    );
}

#[test]
fn the_schema_false_reports_every_alias_key() {
    assert_eq!(
        found(
            &keys_of_map(&json!(false)),
            "anchors: [&a x, &s [1]]\nmap:\n  *a : 1\n  *s : 2\n  *none : 3\n",
            V1_2
        ),
        [
            (2, 2, "schemaNotAllowed".to_string()),
            (3, 2, "schemaNotAllowed".to_string()),
            (4, 2, "schemaNotAllowed".to_string()),
        ]
    );
}

// ---- where a finding stands and what it is ----

/// The diagnostics of `text` as `(range, code, message)`.
fn reported(schema: &Value, text: &str) -> Vec<(Range, String, String)> {
    validation(schema, text, V1_2)
        .diagnostics
        .into_iter()
        .map(|d| (d.range, code_of(&d).to_string(), d.message))
        .collect()
}

fn range(line: u32, start: u32, end: u32) -> Range {
    Range::new(
        tower_lsp::lsp_types::Position::new(line, start),
        tower_lsp::lsp_types::Position::new(line, end),
    )
}

#[test]
fn a_finding_about_the_target_stands_on_the_alias_with_the_key_in_its_path() {
    assert_eq!(
        reported(
            &keys_of_map(&json!({ "type": "string" })),
            "anchors: [&a 12]\nmap:\n  *a : 1\n"
        ),
        [(
            range(2, 2, 4),
            "schemaType".to_string(),
            "Value at map.(key) does not match type: expected string, got integer".to_string()
        )]
    );
}

#[test]
fn a_target_that_is_a_collection_with_two_wrong_items_gives_two_errors_on_the_alias() {
    assert_eq!(
        reported(
            &keys_of_map(&json!({ "items": { "type": "integer" } })),
            "anchors: [&a [1, x, 2, y]]\nmap:\n  *a : 1\n"
        ),
        [
            (
                range(2, 2, 4),
                "schemaType".to_string(),
                "Value at map.(key)[1] does not match type: expected integer, got string"
                    .to_string()
            ),
            (
                range(2, 2, 4),
                "schemaType".to_string(),
                "Value at map.(key)[3] does not match type: expected integer, got string"
                    .to_string()
            ),
        ]
    );
}

// No quick fix can rewrite the anchored node through the alias, so the
// ordinary error stands where a key itself gets the explained one, and the
// target gets no warning about the other version.
#[rstest]
#[case::leading_zero_where_text_is_wanted(json!({ "type": "string" }), "[&a 0755]", &["schemaType"])]
#[case::boolean_of_yaml_1_1_where_a_boolean_is_wanted(
    json!({ "type": "boolean" }), "[&a on]", &["schemaType"])]
#[case::number_of_yaml_1_1_where_a_number_is_wanted(
    json!({ "type": "integer" }), "[&a 1_000]", &["schemaType"])]
#[case::leading_zero_where_its_text_is_listed(json!({ "enum": ["0755"] }), "[&a 0755]", &["schemaEnum"])]
#[case::boolean_of_yaml_1_1_where_text_is_wanted(json!({ "type": "string" }), "[&a on]", &[])]
#[case::boolean_of_yaml_1_1_in_a_target_that_is_a_sequence(
    json!({ "items": { "type": "string" } }), "[&a [on]]", &[])]
fn the_target_of_an_alias_key_gets_no_diagnostic_that_explains_a_version(
    #[case] key_schema: Value,
    #[case] anchors: &str,
    #[case] expected: &[&str],
) {
    assert_eq!(for_the_alias(&key_schema, anchors, V1_2), expected);
}

// After the alias the walk reports at each node's own place again, with the
// explained error.
#[test]
fn the_key_after_an_alias_key_is_reported_at_its_own_place() {
    assert_eq!(
        found(
            &keys_of_map(&json!({ "type": "string" })),
            "anchors: [&a 12]\nmap:\n  *a : 1\n  0755: 2\n",
            V1_2
        ),
        [
            (2, 2, "schemaType".to_string()),
            (3, 2, "schemaUnquotedString".to_string()),
        ]
    );
}

#[test]
fn the_item_after_an_alias_in_a_key_is_reported_at_its_own_place() {
    assert_eq!(
        found(
            &keys_of_map(&json!({ "items": { "type": "string" } })),
            "anchors: [&a 12]\nmap:\n  ? [*a, 0755, on]\n  : 1\n",
            V1_2
        ),
        [
            (2, 5, "schemaType".to_string()),
            (2, 9, "schemaUnquotedString".to_string()),
            (2, 15, "schemaYaml11Boolean".to_string()),
        ]
    );
}

// ---- aliases inside a key and inside a target ----

#[rstest]
#[case::an_item_of_a_sequence_key(
    json!({ "items": { "type": "integer" } }), "[&a x]", "[*a, y, 1]",
    &[(2, 5, "schemaType"), (2, 9, "schemaType")])]
#[case::a_value_in_a_mapping_key(
    json!({ "additionalProperties": { "type": "integer" } }), "[&a x]", "{k: *a}",
    &[(2, 8, "schemaType")])]
// The alias in the target is resolved too; the finding stands on the alias
// of the key, the outermost one.
#[case::an_alias_in_the_target(
    json!({ "items": { "type": "string" } }), "[&b 12, &a [*b, x]]", "*a",
    &[(2, 4, "schemaType")])]
#[case::an_alias_in_the_target_of_an_alias_in_a_key(
    json!({ "items": { "items": { "type": "string" } } }), "[&b 12, &a [*b, x]]", "[*a]",
    &[(2, 5, "schemaType")])]
#[case::duplicates_by_alias(json!({ "uniqueItems": true }), "[&a x]", "[*a, *a]",
    &[(2, 4, "schemaUniqueItems")])]
#[case::a_duplicate_of_what_an_alias_stands_for(json!({ "uniqueItems": true }), "[&a x]", "[*a, x]",
    &[(2, 4, "schemaUniqueItems")])]
#[case::no_duplicates_by_alias(json!({ "uniqueItems": true }), "[&a x, &b y]", "[*a, *b]", &[])]
#[case::no_duplicates_by_alias_under_a_tried_schema(
    json!({ "not": { "uniqueItems": true } }), "[&a x, &b y]", "[*a, *b]",
    &[(2, 4, "schemaNot")])]
fn an_alias_inside_a_key_or_a_target_is_the_node_it_refers_to(
    #[case] key_schema: Value,
    #[case] anchors: &str,
    #[case] key: &str,
    #[case] expected: &[(u32, u32, &str)],
) {
    let text = format!("anchors: {anchors}\nmap:\n  ? {key}\n  : 1\n");

    let expected: Vec<_> = expected
        .iter()
        .map(|(line, character, code)| (*line, *character, (*code).to_string()))
        .collect();
    assert_eq!(found(&keys_of_map(&key_schema), &text, V1_2), expected);
}

// Content embedded in a target stands where the target's findings stand.
#[test]
fn content_embedded_in_the_target_is_reported_on_the_alias() {
    let schema = keys_of_map(&json!({
        "contentMediaType": "application/yaml",
        "contentSchema": { "type": "integer" }
    }));

    assert_eq!(
        reported(&schema, "anchors: [&a \"[1]\"]\nmap:\n  *a : 1\n"),
        [(
            range(2, 2, 4),
            "schemaType".to_string(),
            "Value at map.(key).(content) does not match type: expected integer, got array"
                .to_string()
        )]
    );
}

// What is undecided beside an alias key stays so: the lookups by name do not
// ask what the alias stands for.
#[rstest]
#[case::a_required_name(json!({ "required": ["x"] }))]
#[case::a_required_name_not_tried(json!({ "not": { "required": ["x"] } }))]
#[case::no_other_property(json!({ "not": { "additionalProperties": false } }))]
fn a_lookup_by_name_beside_an_alias_key_inside_a_key_stays_undecided(#[case] key_schema: Value) {
    let text = "anchors: [&a x]\nmap:\n  ? {*a : 1}\n  : 1\n";

    assert_eq!(codes(&keys_of_map(&key_schema), text, V1_2), NONE);
}

// A value is not a key: an alias there keeps the type every alias has.
#[test]
fn an_alias_that_is_a_value_is_not_resolved() {
    let schema = json!({ "properties": { "v": { "type": "string" } } });

    let found = validation(&schema, "anchors: [&a x]\nv: *a\n", V1_2).diagnostics;

    let messages: Vec<&str> = found.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(
        messages,
        ["Value at v does not match type: expected string, got unknown"]
    );
}

// ---- each document has its own anchors ----

#[rstest]
// The alias of the second document has no anchor there.
#[case::an_anchor_of_an_earlier_document("anchors: [&a 12]\n---\nmap:\n  *a : 1\n", &[])]
#[case::each_document_with_its_own(
    "anchors: [&a 12]\nmap:\n  *a : 1\n---\nanchors: [&a x]\nmap:\n  *a : 1\n",
    &[(2, 2, "schemaType")])]
fn an_alias_refers_to_an_anchor_of_its_own_document(
    #[case] text: &str,
    #[case] expected: &[(u32, u32, &str)],
) {
    let expected: Vec<_> = expected
        .iter()
        .map(|(line, character, code)| (*line, *character, (*code).to_string()))
        .collect();
    assert_eq!(
        found(&keys_of_map(&json!({ "type": "string" })), text, V1_2),
        expected
    );
}

#[rstest]
// The content has its own `a`, a number; the document's `a` is a text.
#[case::the_same_name_inside_and_outside(
    "anchors: [&a x]\nc: \"k: &a 12\\n*a : 1\\n\"\n", &["schemaType"])]
#[case::the_same_name_with_text_inside(
    "anchors: [&a 12]\nc: \"k: &a x\\n*a : 1\\n\"\n", &[])]
fn an_alias_in_embedded_content_refers_to_an_anchor_of_the_content(
    #[case] text: &str,
    #[case] expected: &[&str],
) {
    let schema = json!({ "properties": { "anchors": {}, "c": {
        "contentMediaType": "application/yaml",
        "contentSchema": { "propertyNames": { "type": "string" } }
    } } });

    assert_eq!(codes(&schema, text, V1_2), expected);
}

// ---- the anchor table ----

/// Whether validating `text` against `schema` collected the anchors of its
/// document.
fn collects_anchors(schema: &Value, text: &str) -> bool {
    let docs = parse_docs_as(text, V1_2);
    let anchors = MappingKeys::of(&docs[0]);
    let budget = Budget::new(step_budget(&docs));
    let mut diagnostics = Vec::new();
    validate_document(
        &docs[0],
        &anchors,
        &parsed(schema),
        true,
        &budget,
        &mut diagnostics,
    );
    anchors.has_collected_anchors()
}

#[rstest]
#[case::an_alias_key_under_property_names(
    json!({ "propertyNames": { "type": "string" } }), "a: &a x\n*a : 1\n", true)]
#[case::an_alias_inside_a_checked_key(
    json!({ "propertyNames": { "items": {} } }), "a: &a x\n? [*a]\n: 1\n", true)]
#[case::alias_keys_under_a_tried_schema(
    json!({ "propertyNames": { "anyOf": [{ "type": "integer" }, { "type": "string" }] } }),
    "a: &a x\n*a : 1\n*a : 2\n", true)]
#[case::an_alias_key_without_property_names(
    json!({ "additionalProperties": { "type": "integer" } }), "a: &a 1\n*a : 1\n", false)]
#[case::an_alias_that_is_a_value(
    json!({ "propertyNames": { "type": "string" } }), "a: &a x\nb: *a\n", false)]
#[case::no_alias(json!({ "propertyNames": { "type": "string" } }), "a: &a x\nb: 1\n", false)]
fn the_anchors_are_collected_only_for_an_alias_in_a_checked_key(
    #[case] schema: Value,
    #[case] text: &str,
    #[case] expected: bool,
) {
    assert_eq!(collects_anchors(&schema, text), expected);
}

// ---- the limits of a run ----

/// A schema under which a key is sequences of sequences, down to integers.
fn sequences_of_integers(key_schema: &Value) -> Value {
    json!({
        "$defs": { "node": {
            "type": ["array", "integer"],
            "items": { "$ref": "#/$defs/node" }
        } },
        "properties": { "anchors": {}, "map": { "propertyNames": key_schema } }
    })
}

/// Anchors `a1` to `a<hops>`, each a sequence of an alias to the one before
/// it, the first one `innermost`; and the key `*a<hops>`.
fn chain(hops: usize, innermost: &str) -> String {
    let anchors: String = (1..=hops).fold(String::new(), |text, hop| {
        let held = if hop == 1 {
            innermost.to_string()
        } else {
            format!("[*a{}]", hop - 1)
        };
        format!("{text}  - &a{hop} {held}\n")
    });
    format!("anchors:\n{anchors}map:\n  *a{hops} : 1\n")
}

// The key stands two levels below the root. Each alias and the sequence it
// refers to are one level each, so the text in `[x]` of the first anchor is
// `2 * hops + 2` levels deep.
#[rstest]
#[case::one_below_the_limit(MAX_VALIDATION_DEPTH / 2 - 2, "[[x]]", &["schemaType"])]
#[case::at_the_limit(MAX_VALIDATION_DEPTH / 2 - 1, "[x]", &["schemaType"])]
#[case::beyond_the_limit(MAX_VALIDATION_DEPTH / 2 - 1, "[[x]]", &[])]
fn a_key_is_validated_through_alias_hops_down_to_the_depth_limit(
    #[case] hops: usize,
    #[case] innermost: &str,
    #[case] expected: &[&str],
) {
    let schema = sequences_of_integers(&json!({ "$ref": "#/$defs/node" }));

    assert_eq!(codes(&schema, &chain(hops, innermost), V1_2), expected);
}

// A schema tried on a target that is cut off at the limit has not passed.
// `not` tries its schema one level below the key.
#[rstest]
#[case::at_the_limit(MAX_VALIDATION_DEPTH / 2 - 2, "[[1]]", &["schemaNot"])]
#[case::beyond_the_limit(MAX_VALIDATION_DEPTH / 2 - 1, "[1]", &[])]
fn a_tried_schema_reports_nothing_for_a_target_beyond_the_depth_limit(
    #[case] hops: usize,
    #[case] innermost: &str,
    #[case] expected: &[&str],
) {
    let not_it = sequences_of_integers(&json!({ "not": { "$ref": "#/$defs/node" } }));
    let one_of = sequences_of_integers(&json!({
        "anyOf": [{ "$ref": "#/$defs/node" }, { "type": "string" }]
    }));

    assert_eq!(codes(&not_it, &chain(hops, innermost), V1_2), expected);
    assert_eq!(codes(&one_of, &chain(hops, innermost), V1_2), NONE);
}

/// A schema that checks the keys of a mapping with itself, and wants no key
/// that is the text `bad`.
fn recursive_keys() -> Value {
    json!({ "propertyNames": { "$ref": "#" }, "pattern": "^good" })
}

// The key refers to the mapping it stands in. Each hop is the alias and the
// mapping, two levels, so the walk ends at the depth limit: the key `bad` is
// reported once at its own place and once for each time the walk comes back
// to the mapping.
#[test]
fn a_key_that_refers_to_its_own_mapping_ends_at_the_depth_limit() {
    let result = validation(&recursive_keys(), "&a\n*a : 1\nbad: 2\n", V1_2);

    assert_eq!(result.completeness, Completeness::Complete);
    let on_the_alias = result
        .diagnostics
        .iter()
        .filter(|d| d.range == range(1, 0, 2))
        .count();
    let on_the_key = result
        .diagnostics
        .iter()
        .filter(|d| d.range == range(2, 0, 3))
        .count();
    // The keys of the root are one level deep, and the walk comes back to
    // the root two levels deeper each time.
    assert_eq!(on_the_key, 1);
    assert_eq!(on_the_alias, (MAX_VALIDATION_DEPTH - 2) / 2);
    assert_eq!(result.diagnostics.len(), on_the_key + on_the_alias);
}

// Two such keys double the work with every hop: the run ends at its steps.
#[test]
fn two_keys_that_refer_to_their_own_mapping_end_at_the_step_limit() {
    let result = validation(&recursive_keys(), "&a\n*a : 1\n? *a\n: 2\n", V1_2);

    assert_eq!(result.completeness, Completeness::StoppedEarly);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
}

#[test]
fn the_diagnostics_of_alias_keys_end_at_the_limit() {
    let entries =
        (0..=MAX_DIAGNOSTICS).fold(String::new(), |text, n| text + &format!("  *a : {n}\n"));
    let text = format!("anchors: [&a 12]\nmap:\n{entries}");

    let result = validation(&keys_of_map(&json!({ "type": "string" })), &text, V1_2);

    assert_eq!(result.completeness, Completeness::StoppedEarly);
    assert_eq!(result.diagnostics.len(), MAX_DIAGNOSTICS);
}

// ---- text read through an alias is paid for ----

/// The steps a run spends on `aliases` alias keys that refer to `target`.
fn steps_spent(key_schema: &Value, target: &str, aliases: usize) -> usize {
    let entries = (0..aliases).fold(String::new(), |text, n| text + &format!("  *a : {n}\n"));
    let docs = parse_docs_as(&format!("anchors: [&a {target}]\nmap:\n{entries}"), V1_2);
    let budget = Budget::new(usize::MAX);
    let result = validate_documents(&docs, &parsed(&keys_of_map(key_schema)), true, &budget);
    assert_eq!(result.completeness, Completeness::Complete);
    budget.spent()
}

#[rstest]
// The mapping's key text is read for every keyword that looks a key up.
#[case::the_keys_of_a_target(json!({ "minProperties": 1 }), "{? \"TEXT\" : 1}")]
#[case::the_keys_of_a_target_under_unevaluated_properties(
    json!({ "unevaluatedProperties": true }), "{? \"TEXT\" : 1}")]
#[case::the_items_of_a_target_under_unique_items(json!({ "uniqueItems": true }), "[\"TEXT\", 1]")]
fn the_text_read_in_a_target_costs_steps_for_each_alias(
    #[case] key_schema: Value,
    #[case] target: &str,
) {
    const LONG: usize = 64_000;
    const ALIASES: usize = 10;
    let short = steps_spent(&key_schema, &target.replace("TEXT", "t"), ALIASES);

    let long = steps_spent(
        &key_schema,
        &target.replace("TEXT", &"t".repeat(LONG)),
        ALIASES,
    );

    assert!(
        long - short >= ALIASES * work_steps(LONG - 1),
        "{short} steps with a short text, {long} with a long one"
    );
}

// The path of a node is not copied for its children, so a node below a long
// key costs the same steps as one below a short key, however many aliases
// refer to it.
#[test]
fn a_long_key_above_the_items_of_a_target_costs_its_text_once_for_each_alias() {
    const LONG: usize = 64_000;
    const ITEMS: usize = 20;
    const ALIASES: usize = 10;
    let key_schema = json!({ "additionalProperties": { "items": { "type": "integer" } } });
    let target = |key: &str| format!("{{? \"{key}\" : [{}]}}", vec!["1"; ITEMS].join(", "));
    let short = steps_spent(&key_schema, &target("t"), ALIASES);

    let long = steps_spent(&key_schema, &target(&"t".repeat(LONG)), ALIASES);

    // Reading the key of the mapping is what each alias pays for.
    assert_eq!(long - short, ALIASES * work_steps(LONG));
}

// A message names the path from the root, cut where every message is cut.
#[test]
fn a_finding_below_a_long_key_in_a_target_names_the_start_of_its_path() {
    let key = "k".repeat(1_000);
    let schema =
        keys_of_map(&json!({ "additionalProperties": { "items": { "type": "integer" } } }));
    let text = format!("anchors: [&a {{? \"{key}\" : [x]}}]\nmap:\n  *a : 1\n");

    let messages: Vec<String> = validation(&schema, &text, V1_2)
        .diagnostics
        .into_iter()
        .map(|d| d.message)
        .collect();

    let uncut =
        format!("Value at map.(key).{key}[0] does not match type: expected integer, got string");
    let cut: String = uncut
        .chars()
        .take(MAX_DESCRIPTION_LEN)
        .chain(['…'])
        .collect();
    assert_eq!(messages, [cut]);
}

// A target with a long key under many aliases: the run ends at its steps and
// does not copy the text for every alias.
#[test]
fn many_aliases_to_a_mapping_with_a_long_key_end_the_run_early() {
    let key = "t".repeat(1_000_000);
    let entries = (0..20_000).fold(String::new(), |text, n| text + &format!("  *a : {n}\n"));
    let text = format!("anchors: [&a {{? \"{key}\" : 1}}]\nmap:\n{entries}");
    let schema = keys_of_map(&json!({ "pattern": "^[a-z]+$" }));

    let result = validation(&schema, &text, V1_2);

    assert_eq!(result.completeness, Completeness::StoppedEarly);
}

// ---- what a tried schema costs ----

// A tried schema only decides whether it fails: it writes no message, whose
// text can be as long as the schema makes it.
#[rstest]
#[case::report(Mode::Report, 2, 2)]
#[case::probe(Mode::Probe, 1, 0)]
fn a_probe_keeps_one_diagnostic_and_writes_no_message(
    #[case] mode: Mode,
    #[case] kept: usize,
    #[case] written: usize,
) {
    let docs = parse_docs_as("a: 1\n", V1_2);
    let schema = parsed(&json!({}));
    let anchors = MappingKeys::of(&docs[0]);
    let budget = Budget::new(usize::MAX);
    let mut diagnostics = Vec::new();
    let mut ctx = Ctx::new(
        &mut diagnostics,
        true,
        docs[0].schema,
        docs[0].line_index(),
        &anchors,
        &budget,
        &schema,
    );
    ctx.mode = mode;
    let mut messages = 0;

    for _ in 0..2 {
        ctx.report(
            range(0, 0, 1),
            DiagnosticSeverity::ERROR,
            "schemaType",
            || {
                messages += 1;
                "a message".to_string()
            },
        );
    }

    assert_eq!(diagnostics.len(), kept);
    assert_eq!(messages, written);
}

// ---- lists of a schema that every visit of a target would walk ----

fn names(count: usize) -> Vec<String> {
    (0..count).map(|n| format!("name{n}")).collect()
}

// An empty mapping holds no trigger: the lists of triggers are not walked,
// which would cost time and no step.
#[rstest]
#[case::dependent_required(json!({"dependentRequired": names(2000)
    .into_iter()
    .map(|name| (name, json!(["other"])))
    .collect::<serde_json::Map<_, _>>()}))]
#[case::dependent_schemas(json!({"dependentSchemas": names(2000)
    .into_iter()
    .map(|name| (name, json!(false)))
    .collect::<serde_json::Map<_, _>>()}))]
fn an_empty_mapping_in_a_target_costs_nothing_for_the_triggers_of_a_schema(#[case] items: Value) {
    let target = "[{}, {}, {}]";

    let with_triggers = steps_spent(&json!({ "items": items }), target, 3);

    assert_eq!(with_triggers, steps_spent(&json!({"items": {}}), target, 3));
    assert_eq!(
        codes(
            &keys_of_map(&json!({ "not": { "items": items } })),
            "anchors: [&a [{}]]\nmap:\n  *a : 1\n",
            V1_2
        ),
        ["schemaNot"]
    );
}

// A list of types is searched on every visit, and a target is visited once
// for each alias: the search costs steps, below one step for a short list.
#[rstest]
#[case::below_one_step(WORK_PER_STEP - 1, 0)]
#[case::one_step(WORK_PER_STEP, 1)]
fn a_list_of_types_costs_steps_on_every_visit_of_a_target(
    #[case] types: usize,
    #[case] steps_for_each_visit: usize,
) {
    const ALIASES: usize = 5;
    let listed: Vec<String> = std::iter::once("integer".to_string())
        .chain(names(types - 1))
        .collect();
    let target = "[1, 2, 3, 4]";

    let with_a_list = steps_spent(&json!({"items": {"type": listed}}), target, ALIASES);

    assert_eq!(
        with_a_list - steps_spent(&json!({"items": {"type": "integer"}}), target, ALIASES),
        ALIASES * 4 * steps_for_each_visit
    );
}

#[test]
fn a_list_of_types_that_the_step_limit_does_not_cover_ends_the_run_early_without_a_finding() {
    let listed = names(WORK_PER_STEP * 10);
    let docs = parse_docs_as("anchors: [&a x]\nmap:\n  *a : 1\n", V1_2);
    let budget = Budget::new(8);

    let result = validate_documents(
        &docs,
        &parsed(&keys_of_map(&json!({"type": listed}))),
        true,
        &budget,
    );

    assert_eq!(result.completeness, Completeness::StoppedEarly);
    assert_eq!(result.diagnostics, []);
}
