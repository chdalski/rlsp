// SPDX-License-Identifier: MIT

//! `propertyNames` checks the key node itself: a scalar as the YAML version
//! of its document reads it, a collection in full.  An alias in a checked key
//! is not followed, so nothing is known about it.

use rstest::rstest;
use serde_json::{Value, json};

use super::support::test_fixtures::code_of;
use super::*;
use crate::schema::parse_schema;
use crate::server::YamlVersion;
use crate::test_utils::parse_docs_as;

use YamlVersion::{V1_1, V1_2};

fn validation(schema: &Value, text: &str, version: YamlVersion) -> Validation {
    let docs = parse_docs_as(text, version);
    assert!(!docs.is_empty(), "the text loads: {text}");
    validate_schema(
        &docs,
        &parse_schema(schema).expect("the schema parses"),
        true,
    )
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

/// The codes of the diagnostics of `text`, ordered by place.
fn codes(schema: &Value, text: &str, version: YamlVersion) -> Vec<String> {
    found(schema, text, version)
        .into_iter()
        .map(|(.., code)| code)
        .collect()
}

fn names(schema: &Value) -> Value {
    json!({ "propertyNames": schema })
}

// ---- the type of a key ----

// The hints about the other version come from another validator; here a key
// that is text for the document's version gets nothing.
#[rstest]
#[case::boolean_of_yaml_1_1("on: 1\n", V1_2, &[])]
#[case::boolean_of_yaml_1_1_in_its_version("on: 1\n", V1_1, &["schemaUnquotedString"])]
#[case::quoted("\"off\": 1\n", V1_2, &[])]
#[case::quoted_in_yaml_1_1("\"off\": 1\n", V1_1, &[])]
#[case::tagged_as_text("!!str yes: 1\n", V1_2, &[])]
#[case::tagged_as_text_in_yaml_1_1("!!str yes: 1\n", V1_1, &[])]
#[case::leading_zero("0755: 1\n", V1_2, &["schemaUnquotedString"])]
#[case::leading_zero_in_yaml_1_1("0755: 1\n", V1_1, &["schemaUnquotedString"])]
#[case::number_of_yaml_1_1("1_000: 1\n", V1_2, &[])]
#[case::number_of_yaml_1_1_in_its_version("1_000: 1\n", V1_1, &["schemaUnquotedString"])]
#[case::boolean("true: 1\n", V1_2, &["schemaType"])]
#[case::boolean_in_yaml_1_1("true: 1\n", V1_1, &["schemaType"])]
#[case::integer("12: 1\n", V1_2, &["schemaType"])]
#[case::integer_in_yaml_1_1("12: 1\n", V1_1, &["schemaType"])]
#[case::sequence("? [k]\n: 1\n", V1_2, &["schemaType"])]
#[case::sequence_in_yaml_1_1("? [k]\n: 1\n", V1_1, &["schemaType"])]
#[case::mapping("? {k: v}\n: 1\n", V1_2, &["schemaType"])]
#[case::merge_key_is_text("<<: {a: 1}\n", V1_2, &[])]
#[case::merge_key_is_text_in_yaml_1_1("<<: {a: 1}\n", V1_1, &[])]
fn a_key_under_type_string_is_what_the_version_reads(
    #[case] text: &str,
    #[case] version: YamlVersion,
    #[case] expected: &[&str],
) {
    assert_eq!(
        codes(&names(&json!({ "type": "string" })), text, version),
        expected
    );
}

#[rstest]
#[case::integer_wanted_integer_key(json!({ "type": "integer" }), "12: 1\n", V1_2, &[])]
#[case::integer_wanted_text_key(json!({ "type": "integer" }), "a: 1\n", V1_2, &["schemaType"])]
#[case::integer_wanted_quoted_number(json!({ "type": "integer" }), "\"12\": 1\n", V1_2, &["schemaType"])]
#[case::integer_wanted_number_of_yaml_1_1(
    json!({ "type": "integer" }), "1_000: 1\n", V1_2, &["schemaYaml11NumberType"])]
#[case::integer_wanted_number_in_yaml_1_1(json!({ "type": "integer" }), "1_000: 1\n", V1_1, &[])]
#[case::boolean_wanted_boolean_key(json!({ "type": "boolean" }), "true: 1\n", V1_2, &[])]
#[case::boolean_wanted_boolean_of_yaml_1_1(
    json!({ "type": "boolean" }), "on: 1\n", V1_2, &["schemaYaml11BooleanType"])]
#[case::boolean_wanted_boolean_in_yaml_1_1(json!({ "type": "boolean" }), "on: 1\n", V1_1, &[])]
#[case::boolean_wanted_text_key(json!({ "type": "boolean" }), "a: 1\n", V1_2, &["schemaType"])]
#[case::array_wanted_sequence_key(json!({ "type": "array" }), "? [k]\n: 1\n", V1_2, &[])]
fn a_key_under_another_type_is_what_the_version_reads(
    #[case] schema: Value,
    #[case] text: &str,
    #[case] version: YamlVersion,
    #[case] expected: &[&str],
) {
    assert_eq!(codes(&names(&schema), text, version), expected);
}

// ---- the other keywords ----

#[rstest]
#[case::listed_text(json!({ "enum": ["a", "b"] }), "a: 1\n", &[])]
#[case::text_not_listed(json!({ "enum": ["a", "b"] }), "c: 1\n", &["schemaEnum"])]
#[case::listed_number(json!({ "enum": [1, 2] }), "1: 1\n", &[])]
#[case::number_not_listed(json!({ "enum": [1, 2] }), "3: 1\n", &["schemaEnum"])]
#[case::number_where_its_text_is_listed(json!({ "enum": ["12"] }), "12: 1\n", &["schemaEnum"])]
#[case::quoted_number_where_its_text_is_listed(json!({ "enum": ["12"] }), "\"12\": 1\n", &[])]
#[case::leading_zero_where_its_text_is_listed(
    json!({ "enum": ["0755"] }), "0755: 1\n", &["schemaUnquotedString"])]
#[case::the_named_text(json!({ "const": "a" }), "a: 1\n", &[])]
#[case::another_text(json!({ "const": "a" }), "b: 1\n", &["schemaConst"])]
#[case::the_named_number(json!({ "const": 12 }), "12: 1\n", &[])]
#[case::text_of_the_named_number(json!({ "const": 12 }), "\"12\": 1\n", &["schemaConst"])]
fn enum_and_const_compare_the_reading_of_a_key(
    #[case] schema: Value,
    #[case] text: &str,
    #[case] expected: &[&str],
) {
    assert_eq!(codes(&names(&schema), text, V1_2), expected);
}

// JSON Schema: the keywords for strings pass an instance that is no string.
#[rstest]
#[case::pattern_on_text(json!({ "pattern": "^[a-z]+$" }), "A: 1\n", &["schemaPattern"])]
#[case::pattern_on_a_number(json!({ "pattern": "^[a-z]+$" }), "12: 1\n", &[])]
#[case::pattern_on_a_boolean(json!({ "pattern": "^[a-z]+$" }), "true: 1\n", &[])]
#[case::pattern_on_a_quoted_number(json!({ "pattern": "^[a-z]+$" }), "\"12\": 1\n", &["schemaPattern"])]
#[case::pattern_on_a_sequence(json!({ "pattern": "^[a-z]+$" }), "? [K]\n: 1\n", &[])]
#[case::min_length_on_text(json!({ "minLength": 3 }), "ab: 1\n", &["schemaMinLength"])]
#[case::min_length_on_a_number(json!({ "minLength": 3 }), "12: 1\n", &[])]
#[case::max_length_on_text(json!({ "maxLength": 2 }), "abc: 1\n", &["schemaMaxLength"])]
#[case::max_length_on_a_number(json!({ "maxLength": 2 }), "123: 1\n", &[])]
#[case::format_on_text(json!({ "format": "ipv4" }), "abc: 1\n", &["schemaFormat"])]
#[case::format_on_a_number(json!({ "format": "ipv4" }), "123: 1\n", &[])]
fn the_keywords_for_strings_test_only_a_key_that_is_a_string(
    #[case] schema: Value,
    #[case] text: &str,
    #[case] expected: &[&str],
) {
    assert_eq!(codes(&names(&schema), text, V1_2), expected);
}

#[rstest]
#[case::not_text_on_text(json!({ "not": { "type": "string" } }), "a: 1\n", &["schemaNot"])]
#[case::not_text_on_a_number(json!({ "not": { "type": "string" } }), "12: 1\n", &[])]
#[case::not_text_on_a_boolean_of_yaml_1_1(
    json!({ "not": { "type": "string" } }), "on: 1\n", &["schemaNot"])]
#[case::not_text_on_a_sequence(json!({ "not": { "type": "string" } }), "? [k]\n: 1\n", &[])]
#[case::any_of_with_a_text_branch_on_text(
    json!({ "anyOf": [{ "type": "string" }, { "type": "integer" }] }), "a: 1\n", &[])]
#[case::any_of_with_a_text_branch_on_a_boolean_of_yaml_1_1(
    json!({ "anyOf": [{ "type": "string" }, { "type": "integer" }] }), "on: 1\n", &[])]
#[case::any_of_with_a_text_branch_on_a_boolean(
    json!({ "anyOf": [{ "type": "string" }, { "type": "integer" }] }), "true: 1\n", &["schemaType"])]
#[case::any_of_with_a_text_branch_on_a_sequence(
    json!({ "anyOf": [{ "type": "string" }, { "type": "integer" }] }), "? [k]\n: 1\n", &["schemaType"])]
#[case::false_on_text(json!(false), "a: 1\n", &["schemaNotAllowed"])]
#[case::false_on_a_sequence(json!(false), "? [k]\n: 1\n", &["schemaNotAllowed"])]
fn a_composed_schema_is_tried_on_the_reading_of_a_key(
    #[case] schema: Value,
    #[case] text: &str,
    #[case] expected: &[&str],
) {
    assert_eq!(codes(&names(&schema), text, V1_2), expected);
}

// A collection key is walked like a value.
#[test]
fn a_collection_key_is_validated_in_full() {
    let schema = names(&json!({
        "items": { "type": "integer" },
        "properties": { "a": { "type": "integer" } }
    }));

    assert_eq!(
        found(&schema, "? [1, x, 2, y]\n: 1\n? {a: z}\n: 2\n", V1_2),
        [
            (0, 6, "schemaType".to_string()),
            (0, 12, "schemaType".to_string()),
            (2, 6, "schemaType".to_string()),
        ]
    );
}

#[test]
fn a_message_about_a_key_names_the_key_in_its_path() {
    let schema = json!({ "properties": { "outer": names(&json!({ "type": "string" })) } });

    let messages: Vec<String> = validation(&schema, "outer:\n  12: 1\n  ? [k, l]\n  : 2\n", V1_2)
        .diagnostics
        .into_iter()
        .map(|d| d.message)
        .collect();

    assert_eq!(
        messages,
        [
            "Value at outer.(key) does not match type: expected string, got integer",
            "Value at outer.(key) does not match type: expected string, got array",
        ]
    );
}

#[test]
fn a_message_about_a_node_inside_a_key_names_its_place_in_the_key() {
    let schema = names(&json!({ "items": { "type": "integer" } }));

    let messages: Vec<String> = validation(&schema, "? [1, x]\n: 1\n", V1_2)
        .diagnostics
        .into_iter()
        .map(|d| d.message)
        .collect();

    assert_eq!(
        messages,
        ["Value at (key)[1] does not match type: expected integer, got string"]
    );
}

// ---- the warning of the schema ----

// The key itself gets the hint about YAML 1.1 and not the warning of the
// schema; a scalar inside a collection key is no key itself.
#[rstest]
#[case::the_key_itself(json!({ "type": "string" }), "on: x\n", &[])]
#[case::inside_a_sequence_key(
    json!({ "items": { "type": "string" } }), "? [on]\n: x\n", &[(0, 3, "schemaYaml11Boolean")])]
#[case::a_value_after_a_scalar_key(
    json!({ "type": "string" }), "a: on\n", &[(0, 3, "schemaYaml11Boolean")])]
#[case::a_value_after_a_collection_key(
    json!({}), "? [k]\n: x\nb: on\n", &[(2, 3, "schemaYaml11Boolean")])]
// The mapping in the key has keys of its own: the inner key gets no warning,
// the inner value gets one, and so does a value after the key.
#[case::a_key_inside_a_key(
    json!({ "additionalProperties": { "type": "string" } }), "? {on: on}\n: x\nb: on\n",
    &[(0, 7, "schemaYaml11Boolean"), (2, 3, "schemaYaml11Boolean")])]
fn the_warning_of_the_schema_is_for_every_scalar_but_a_key_itself(
    #[case] key_schema: Value,
    #[case] text: &str,
    #[case] expected: &[(u32, u32, &str)],
) {
    // Every mapping, also one in a key, checks its keys and wants text values.
    let schema = json!({
        "$defs": { "names": key_schema },
        "propertyNames": {
            "allOf": [{ "$ref": "#/$defs/names" }],
            "propertyNames": { "type": "string" }
        },
        "additionalProperties": { "type": "string" }
    });

    let expected: Vec<_> = expected
        .iter()
        .map(|(line, character, code)| (*line, *character, (*code).to_string()))
        .collect();
    assert_eq!(found(&schema, text, V1_2), expected);
}

// ---- a key without a known value ----

// `enum` and `const` compare JSON values.  A key without one fails where no
// listed value has its type; where one has, nothing is known.
#[rstest]
#[case::integer_too_large("12345678901234567890: 1\n")]
#[case::float_too_large("12e4567890: 1\n")]
#[case::infinity(".inf: 1\n")]
#[case::tag_that_does_not_read_the_text("!!int abc: 1\n")]
#[case::boolean_tag_that_does_not_read_the_text("!!bool foo: 1\n")]
#[case::null_tag_that_does_not_read_the_text("!!null foo: 1\n")]
#[case::sequence("? [k]\n: 1\n")]
#[case::mapping("? {a: b}\n: 1\n")]
fn a_key_without_a_known_value_is_none_of_the_listed_texts(#[case] text: &str) {
    assert_eq!(
        codes(&names(&json!({ "enum": ["reserved"] })), text, V1_2),
        ["schemaEnum"]
    );
    assert_eq!(
        codes(&names(&json!({ "const": "reserved" })), text, V1_2),
        ["schemaConst"]
    );
    assert_eq!(
        codes(
            &names(&json!({ "not": { "enum": ["reserved"] } })),
            text,
            V1_2
        ),
        [] as [&str; 0]
    );
    assert_eq!(
        codes(
            &names(&json!({ "not": { "const": "reserved" } })),
            text,
            V1_2
        ),
        [] as [&str; 0]
    );
}

#[rstest]
#[case::integer_too_large("12345678901234567890: 1\n", json!(1))]
#[case::float_too_large("12e4567890: 1\n", json!(1.5))]
#[case::infinity(".inf: 1\n", json!(1))]
#[case::boolean_tag_that_does_not_read_the_text("!!bool foo: 1\n", json!(true))]
#[case::null_tag_that_does_not_read_the_text("!!null foo: 1\n", json!(null))]
#[case::sequence("? [k]\n: 1\n", json!(["k"]))]
#[case::mapping("? {a: b}\n: 1\n", json!({ "a": "b" }))]
fn a_key_without_a_known_value_is_undecided_beside_a_listed_value_of_its_type(
    #[case] text: &str,
    #[case] listed: Value,
) {
    let listed = &listed;
    let none: [&str; 0] = [];
    assert_eq!(
        codes(&names(&json!({ "enum": [listed] })), text, V1_2),
        none
    );
    assert_eq!(codes(&names(&json!({ "const": listed })), text, V1_2), none);
    assert_eq!(
        codes(&names(&json!({ "not": { "enum": [listed] } })), text, V1_2),
        none
    );
    assert_eq!(
        codes(&names(&json!({ "not": { "const": listed } })), text, V1_2),
        none
    );
}

// Two items without a JSON value to compare may be duplicates: in a key
// `uniqueItems` is undecided on them.
#[rstest]
#[case::sequences("[[1], [1]]")]
#[case::mappings("[{a: 1}, {a: 1}]")]
#[case::infinities("[.inf, .inf]")]
#[case::integers_too_large("[12345678901234567890, 12345678901234567890]")]
fn items_without_a_known_value_leave_unique_items_undecided_in_a_key(#[case] key: &str) {
    let none: [&str; 0] = [];
    let text = format!("? {key}\n: 1\n");

    assert_eq!(
        codes(&names(&json!({ "uniqueItems": true })), &text, V1_2),
        none
    );
    assert_eq!(
        codes(
            &names(&json!({ "not": { "uniqueItems": true } })),
            &text,
            V1_2
        ),
        none
    );
}

#[rstest]
#[case::a_duplicate_beside_an_item_without_a_value(
    json!({ "uniqueItems": true }), "[[1], 1, 1]", &["schemaUniqueItems"])]
#[case::a_duplicate_under_a_tried_schema(json!({ "not": { "uniqueItems": true } }), "[[1], 1, 1]", &[])]
#[case::items_that_differ_under_a_tried_schema(
    json!({ "not": { "uniqueItems": true } }), "[1, 2]", &["schemaNot"])]
#[case::items_that_differ(json!({ "uniqueItems": true }), "[1, 2]", &[])]
fn unique_items_decides_in_a_key_what_it_can_compare(
    #[case] key_schema: Value,
    #[case] key: &str,
    #[case] expected: &[&str],
) {
    assert_eq!(
        codes(&names(&key_schema), &format!("? {key}\n: 1\n"), V1_2),
        expected
    );
}

// A number without a known value keeps or breaks a numeric keyword, which is
// not known: in a key the keyword is undecided on it.
#[rstest]
#[case::maximum(json!({ "maximum": 7 }))]
#[case::minimum(json!({ "minimum": 7 }))]
#[case::exclusive_maximum(json!({ "exclusiveMaximum": 7 }))]
#[case::exclusive_minimum(json!({ "exclusiveMinimum": 7 }))]
#[case::multiple_of(json!({ "multipleOf": 7 }))]
fn a_number_without_a_known_value_leaves_a_numeric_keyword_undecided_in_a_key(
    #[case] keyword: Value,
    #[values("12345678901234567890", "!!int foo")] number: &str,
) {
    let none: [&str; 0] = [];
    let tried = json!({ "not": keyword });

    // As the key itself, and as an item of a key.
    assert_eq!(codes(&names(&tried), &format!("{number}: 1\n"), V1_2), none);
    assert_eq!(
        codes(
            &names(&json!({ "items": tried })),
            &format!("? [{number}]\n: 1\n"),
            V1_2
        ),
        none
    );
    assert_eq!(
        codes(&names(&keyword), &format!("{number}: 1\n"), V1_2),
        none
    );
}

#[rstest]
#[case::a_number_within_the_maximum(json!({ "not": { "maximum": 7 } }), "3: 1\n", &["schemaNot"])]
#[case::a_number_above_the_maximum(json!({ "not": { "maximum": 7 } }), "9: 1\n", &[])]
#[case::a_number_above_the_maximum_reported(json!({ "maximum": 7 }), "9: 1\n", &["schemaMaximum"])]
// No numeric keyword: nothing about the number is asked.
#[case::a_number_without_a_known_value_under_another_keyword(
    json!({ "not": { "minLength": 1 } }), "12345678901234567890: 1\n", &["schemaNot"])]
fn a_numeric_keyword_decides_in_a_key_what_it_can_compare(
    #[case] key_schema: Value,
    #[case] text: &str,
    #[case] expected: &[&str],
) {
    assert_eq!(codes(&names(&key_schema), text, V1_2), expected);
}

// A value keeps what it had: `enum` and `const` do not compare a value
// without a known JSON value.
#[rstest]
#[case::integer_too_large("v: 12345678901234567890\n")]
#[case::sequence("v: [k]\n")]
fn a_value_without_a_known_value_is_not_compared(#[case] text: &str) {
    let schema = json!({ "properties": { "v": { "enum": ["reserved"], "const": "reserved" } } });

    assert_eq!(codes(&schema, text, V1_2), [] as [&str; 0]);
}

// ---- an alias in a key ----

const ANCHORS: &str = "- &a x\n- &s [1]\n";

/// A document whose second entry is a mapping with the key `key`, after a
/// sequence that holds the anchors `a` (the text `x`) and `s` (a sequence).
fn with_key(key: &str) -> (Value, String) {
    (
        json!({ "prefixItems": [{}, {}, {}] }),
        format!("{ANCHORS}- ? {key}\n  : 1\n"),
    )
}

fn under_names(key_schema: &Value, key: &str) -> Vec<String> {
    let (mut schema, text) = with_key(key);
    schema["prefixItems"][2] = names(key_schema);
    codes(&schema, &text, V1_2)
}

// An alias is the node it refers to: here the text `x`. `alias_key_tests.rs`
// has the cases of what an alias stands for; these are the keywords and the
// tried schemas over it.
#[rstest]
#[case::a_type(json!({ "type": "integer" }), &["schemaType"])]
#[case::no_type(json!({ "not": { "type": "integer" } }), &[])]
#[case::a_type_not_tried_twice(json!({ "not": { "not": { "type": "integer" } } }), &["schemaNot"])]
#[case::any_of(json!({ "anyOf": [{ "type": "integer" }, { "type": "boolean" }] }), &["schemaType"])]
#[case::one_of(json!({ "oneOf": [{ "type": "integer" }, { "type": "boolean" }] }), &["schemaType"])]
#[case::a_condition(
    json!({ "if": { "type": "integer" }, "then": {}, "else": false }), &["schemaNotAllowed"])]
#[case::a_listed_value(json!({ "enum": [1] }), &["schemaEnum"])]
#[case::the_named_value(json!({ "const": 1 }), &["schemaConst"])]
#[case::no_listed_value(json!({ "not": { "enum": [1] } }), &[])]
#[case::its_listed_value(json!({ "enum": ["x"] }), &[])]
#[case::the_schema_false(json!(false), &["schemaNotAllowed"])]
fn an_alias_as_a_key_is_checked_as_its_target(
    #[case] key_schema: Value,
    #[case] expected: &[&str],
) {
    assert_eq!(under_names(&key_schema, "*a"), expected);
}

#[rstest]
#[case::items(json!({ "items": { "type": "integer" } }), "[*a]", &["schemaType"])]
#[case::items_not(json!({ "not": { "items": { "type": "integer" } } }), "[*a]", &[])]
#[case::contains(json!({ "contains": { "type": "integer" } }), "[*a]", &["schemaContains"])]
#[case::contains_not(json!({ "not": { "contains": { "type": "integer" } } }), "[*a]", &[])]
#[case::any_of(
    json!({ "anyOf": [{ "items": { "type": "integer" } }, { "items": { "type": "boolean" } }] }),
    "[*a]", &["schemaType"])]
#[case::one_of(
    json!({ "oneOf": [{ "items": { "type": "integer" } }, { "items": { "type": "boolean" } }] }),
    "[*a]", &["schemaType"])]
#[case::a_condition(
    json!({ "if": { "items": { "type": "integer" } }, "then": {}, "else": false }), "[*a]",
    &["schemaNotAllowed"])]
#[case::a_value_in_a_mapping_key(
    json!({ "additionalProperties": { "type": "integer" } }), "{k: *a}", &["schemaType"])]
#[case::unique_items(json!({ "uniqueItems": true }), "[*a, *a]", &["schemaUniqueItems"])]
#[case::unique_items_not(json!({ "not": { "uniqueItems": true } }), "[*a, *a]", &[])]
#[case::unique_items_not_beside_other_items(
    json!({ "not": { "uniqueItems": true } }), "[*a, 1, 2]", &["schemaNot"])]
fn an_alias_inside_a_key_is_checked_as_its_target(
    #[case] key_schema: Value,
    #[case] key: &str,
    #[case] expected: &[&str],
) {
    assert_eq!(under_names(&key_schema, key), expected);
}

// A keyword that looks a key up by its text does not find an alias key, which
// may be any key: in a mapping inside a checked key the keyword is undecided.
#[rstest]
#[case::no_other_property(json!({ "not": { "additionalProperties": false } }), "{*a : 1}")]
#[case::other_properties_of_a_type(
    json!({ "not": { "additionalProperties": { "type": "integer" } } }), "{*a : v}")]
#[case::a_property(json!({ "not": { "properties": { "x": { "type": "integer" } } } }), "{*a : v}")]
#[case::a_property_by_pattern(
    json!({ "not": { "patternProperties": { "^x": { "type": "integer" } } } }), "{*a : v}")]
#[case::no_unevaluated_property(json!({ "not": { "unevaluatedProperties": false } }), "{*a : 1}")]
#[case::a_dependency_not_triggered(
    json!({ "not": { "dependentRequired": { "x": ["y"] } } }), "{*a : 1}")]
#[case::a_dependent_schema_not_triggered(
    json!({ "not": { "dependentSchemas": { "x": false } } }), "{*a : 1}")]
#[case::any_of_with_a_required_name(
    json!({ "anyOf": [{ "required": ["x"] }, { "type": "string" }] }), "{*a : 1}")]
#[case::one_of_with_no_other_property(
    json!({ "oneOf": [{ "additionalProperties": false }, { "minProperties": 1 }] }), "{*a : 1}")]
#[case::a_condition_on_no_other_property(
    json!({ "if": { "additionalProperties": false }, "then": false }), "{*a : 1}")]
#[case::a_condition_on_a_required_name(
    json!({ "if": { "required": ["x"] }, "else": false }), "{*a : 1}")]
#[case::a_required_name(json!({ "required": ["x"] }), "{*a : 1}")]
#[case::a_required_name_not_tried(json!({ "not": { "required": ["x"] } }), "{*a : 1}")]
#[case::a_dependency_triggered(json!({ "dependentRequired": { "k": ["x"] } }), "{*a : 1, k: 2}")]
#[case::a_dependency_triggered_not_tried(
    json!({ "not": { "dependentRequired": { "k": ["x"] } } }), "{*a : 1, k: 2}")]
fn an_alias_as_a_key_inside_a_key_leaves_the_lookups_by_name_undecided(
    #[case] key_schema: Value,
    #[case] key: &str,
) {
    assert_eq!(under_names(&key_schema, key), [] as [&str; 0]);
}

// A key that is a collection has no name: no property is looked up for it,
// and the keywords for the other properties have not judged its entry.
#[rstest]
#[case::no_other_property(json!({ "not": { "additionalProperties": false } }), "{? [z] : 1}")]
#[case::other_properties_of_a_type(
    json!({ "not": { "additionalProperties": { "type": "integer" } } }), "{? [z] : v}")]
#[case::no_unevaluated_property(json!({ "not": { "unevaluatedProperties": false } }), "{? [z] : 1}")]
fn a_collection_as_a_key_inside_a_key_leaves_the_other_properties_undecided(
    #[case] key_schema: Value,
    #[case] key: &str,
) {
    assert_eq!(under_names(&key_schema, key), [] as [&str; 0]);
}

// What does not depend on the name of such a key is decided.
#[rstest]
#[case::the_type_beside_an_alias_key(json!({ "not": { "type": "object" } }), "{*a : 1}", &["schemaNot"])]
#[case::the_size_beside_an_alias_key(json!({ "maxProperties": 0 }), "{*a : 1}", &["schemaMaxProperties"])]
#[case::a_name_that_is_there_beside_an_alias_key(
    json!({ "not": { "required": ["k"] } }), "{*a : 1, k: 2}", &["schemaNot"])]
#[case::a_dependency_kept_beside_an_alias_key(
    json!({ "not": { "dependentRequired": { "k": ["x"] } } }), "{*a : 1, k: 2, x: 3}", &["schemaNot"])]
#[case::a_required_name_beside_a_collection_key(
    json!({ "required": ["x"] }), "{? [z] : 1}", &["schemaRequired"])]
#[case::a_property_beside_a_collection_key(
    json!({ "not": { "properties": { "x": { "type": "integer" } } } }), "{? [z] : v}", &["schemaNot"])]
#[case::a_property_of_another_entry_beside_an_alias_key(
    json!({ "properties": { "k": { "type": "integer" } } }), "{*a : 1, k: v}", &["schemaType"])]
#[case::a_missing_name_without_an_alias_key(
    json!({ "required": ["x"] }), "{k: 1}", &["schemaRequired"])]
fn a_mapping_inside_a_key_is_decided_where_no_unknown_name_matters(
    #[case] key_schema: Value,
    #[case] key: &str,
    #[case] expected: &[&str],
) {
    assert_eq!(under_names(&key_schema, key), expected);
}

// A value keeps what it had: beside an alias key a missing name is reported.
#[test]
fn a_mapping_that_is_a_value_reports_a_missing_name_beside_an_alias_key() {
    let schema = json!({ "prefixItems": [{}, {}, { "required": ["x"] }] });

    assert_eq!(
        codes(&schema, &format!("{ANCHORS}- {{*a : 1}}\n"), V1_2),
        ["schemaRequired"]
    );
}

// What is wrong beside the alias is found as well.
#[rstest]
#[case::another_item(
    json!({ "items": { "type": "integer" } }), "[*a, y]", &["schemaType", "schemaType"])]
#[case::a_duplicate_among_the_other_items(
    json!({ "uniqueItems": true }), "[*a, 1, 1]", &["schemaUniqueItems"])]
#[case::a_duplicate_under_a_tried_schema(json!({ "not": { "uniqueItems": true } }), "[*a, 1, 1]", &[])]
#[case::the_type_of_the_key(json!({ "type": "string" }), "[*a]", &["schemaType"])]
fn a_violation_beside_an_alias_in_a_key_is_reported(
    #[case] key_schema: Value,
    #[case] key: &str,
    #[case] expected: &[&str],
) {
    assert_eq!(under_names(&key_schema, key), expected);
}

// The walk of a key ends with the key: a value that is an alias keeps the
// type the validator gives every alias.
#[rstest]
#[case::after_a_key_that_holds_an_alias("? [*a]\n  : 1\n  k: *a\n")]
#[case::after_a_key_that_is_an_alias("? *a\n  : 1\n  k: *a\n")]
fn an_alias_as_a_value_after_a_key_is_checked_as_before(#[case] entries: &str) {
    let schema = json!({ "prefixItems": [{}, {}, {
        "propertyNames": {},
        "additionalProperties": { "type": "integer" }
    }] });

    let found = validation(&schema, &format!("{ANCHORS}- {entries}"), V1_2).diagnostics;

    let messages: Vec<&str> = found.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(
        messages,
        ["Value at [2].k does not match type: expected integer, got unknown"]
    );
}

// Content embedded in a key is a document of its own: an alias in it keeps
// the type the validator gives every alias.
#[test]
fn an_alias_in_content_embedded_in_a_key_is_checked_as_before() {
    let schema = names(&json!({
        "contentMediaType": "application/yaml",
        "contentSchema": { "items": { "type": "integer" } }
    }));

    let found = validation(&schema, "\"[&b 1, *b]\": 1\n", V1_2).diagnostics;

    let messages: Vec<&str> = found.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(
        messages,
        ["Value at (key).(content)[1] does not match type: expected integer, got unknown"]
    );
}

// Embedded content is YAML 1.2 and gets no explanation of a version; its keys
// are read like the keys of a document.
#[rstest]
#[case::boolean_of_yaml_1_1("c: \"on: 1\"\n", &[])]
#[case::leading_zero("c: \"0755: 1\"\n", &["schemaType"])]
#[case::text("c: \"a: 1\"\n", &[])]
fn a_key_in_embedded_content_is_read_as_yaml_1_2(#[case] text: &str, #[case] expected: &[&str]) {
    let schema = json!({ "properties": { "c": {
        "contentMediaType": "application/yaml",
        "contentSchema": { "propertyNames": { "type": "string" } }
    } } });

    let found = found(&schema, text, V1_2);

    let codes: Vec<&str> = found.iter().map(|(.., code)| code.as_str()).collect();
    assert_eq!(codes, expected);
    // The diagnostic stands on the string that holds the content.
    assert!(
        found
            .iter()
            .all(|(line, character, _)| (*line, *character) == (0, 3))
    );
}

// ---- the limits of a run ----

/// A schema under which a key is sequences of sequences, down to integers.
fn sequences_of_integers() -> Value {
    json!({
        "type": ["array", "integer"],
        "items": { "$ref": "#/$defs/node" }
    })
}

/// A key of `levels` sequences around `innermost`.
fn nested_key(levels: usize, innermost: &str) -> String {
    format!(
        "? {}{innermost}{}\n: 1\n",
        "[".repeat(levels),
        "]".repeat(levels)
    )
}

// The key stands one level below its mapping, and each sequence adds one: the
// text in the middle is at the limit under one sequence less than the limit.
#[rstest]
#[case::one_below_the_limit(MAX_VALIDATION_DEPTH - 2, &["schemaType"])]
#[case::at_the_limit(MAX_VALIDATION_DEPTH - 1, &["schemaType"])]
#[case::beyond_the_limit(MAX_VALIDATION_DEPTH, &[])]
fn a_key_is_validated_down_to_the_depth_limit(#[case] levels: usize, #[case] expected: &[&str]) {
    let schema = json!({
        "$defs": { "node": sequences_of_integers() },
        "propertyNames": { "$ref": "#/$defs/node" }
    });

    assert_eq!(codes(&schema, &nested_key(levels, "text"), V1_2), expected);
    assert_eq!(
        codes(&schema, &nested_key(levels, "1"), V1_2),
        [] as [&str; 0]
    );
}

// A schema tried on a key that is cut off at the limit has not passed: `not`
// reports a key it has walked to the bottom, and no other.  `not` tries its
// schema one level below the key.
#[rstest]
#[case::one_below_the_limit(MAX_VALIDATION_DEPTH - 3, &["schemaNot"])]
#[case::at_the_limit(MAX_VALIDATION_DEPTH - 2, &["schemaNot"])]
#[case::beyond_the_limit(MAX_VALIDATION_DEPTH - 1, &[])]
fn a_tried_schema_reports_nothing_for_a_key_beyond_the_depth_limit(
    #[case] levels: usize,
    #[case] expected: &[&str],
) {
    let schema = json!({
        "$defs": { "node": sequences_of_integers() },
        "propertyNames": { "not": { "$ref": "#/$defs/node" } }
    });

    assert_eq!(codes(&schema, &nested_key(levels, "1"), V1_2), expected);
    // A key the tried schema fails on the way passes `not`.
    assert_eq!(codes(&schema, "? [[x], 1]\n: 1\n", V1_2), [] as [&str; 0]);
}

/// A document of `count` entries, each written by `entry` from its number.
fn keys(count: usize, entry: impl Fn(usize) -> String) -> String {
    (0..count).fold(String::new(), |text, n| text + &entry(n))
}

#[test]
fn collection_keys_under_a_wide_composition_end_the_run_early_without_a_finding() {
    let branches: Vec<Value> = (0..400)
        .map(|n| json!({ "items": { "const": format!("v{n}") } }))
        .chain([json!({ "type": "array" })])
        .collect();
    let schema = names(&json!({ "anyOf": branches }));
    let text = keys(20_000, |n| format!("? [k{n}]\n: 1\n"));

    let result = validation(&schema, &text, V1_2);

    assert_eq!(result.completeness, Completeness::StoppedEarly);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
}

#[test]
fn a_document_of_collection_keys_is_validated_in_full() {
    let schema = names(&json!({ "items": { "type": "string" } }));
    let text = keys(2_000, |n| format!("? [k{n}, {n}]\n: 1\n"));

    let result = validation(&schema, &text, V1_2);

    assert_eq!(result.completeness, Completeness::Complete);
    assert_eq!(result.diagnostics.len(), 2_000);
}

#[test]
fn the_diagnostics_of_collection_keys_end_at_the_limit() {
    let text = keys(MAX_DIAGNOSTICS + 1, |n| format!("? [k{n}]\n: 1\n"));

    let result = validation(&names(&json!(false)), &text, V1_2);

    assert_eq!(result.completeness, Completeness::StoppedEarly);
    assert_eq!(result.diagnostics.len(), MAX_DIAGNOSTICS);
}

// A schema whose `propertyNames` refers to itself ends: each key in a key is
// one level deeper.
#[test]
fn a_schema_whose_property_names_is_itself_checks_the_keys_in_a_key() {
    let schema = json!({ "propertyNames": { "$ref": "#" }, "pattern": "^good" });

    assert_eq!(
        found(
            &schema,
            "? {bad: 1, ? {bad: 2} : 3}\n: 4\nbad: 5\ngood: 6\n",
            V1_2
        ),
        [
            (0, 3, "schemaPattern".to_string()),
            (0, 14, "schemaPattern".to_string()),
            (2, 0, "schemaPattern".to_string()),
        ]
    );
}
