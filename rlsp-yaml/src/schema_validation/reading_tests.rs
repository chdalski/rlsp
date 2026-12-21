// SPDX-License-Identifier: MIT

//! The schema checks take the type and the value of a scalar from one reading:
//! the tag the parser gives it and the value the parser computes for it.

use rstest::rstest;
use serde_json::{Value, json};

use super::support::test_fixtures::code_of;
use super::*;
use crate::schema::parse_schema;
use crate::test_utils::parse_docs;

/// The codes of the diagnostics that `text` gets under `schema`, sorted.
fn codes(schema: &Value, text: &str) -> Vec<String> {
    let schema = parse_schema(schema).expect("the schema parses");
    let mut codes: Vec<_> = validate_schema(&parse_docs(text), &schema, true, YamlVersion::V1_2)
        .diagnostics
        .iter()
        .map(|d| code_of(d).to_string())
        .collect();
    codes.sort();
    codes
}

/// A schema that puts `keywords` on the property `a`.
fn on_a(keywords: &Value) -> Value {
    json!({ "properties": { "a": keywords } })
}

// ── The numeric keywords follow the reading, not the style ───────────────────

// Rule 1 of "The Type of a Scalar": a written tag fixes the type. YAML 1.2.2
// section 10.3.2 gives a sign to the decimal int row alone, so `-0o10` and
// `+0x1F` are strings.
#[rstest]
#[case::written_string_tag("a: !!str 5")]
#[case::written_tag_the_schema_does_not_know("a: !custom 5")]
#[case::signed_octal_is_a_string("a: -0o10")]
#[case::signed_hex_is_a_string("a: +0x1F")]
#[case::quoted("a: \"5\"")]
fn a_scalar_that_reads_as_no_number_gets_no_numeric_check(#[case] text: &str) {
    assert_eq!(
        codes(&on_a(&json!({ "minimum": 100, "maximum": -100 })), text),
        Vec::<String>::new()
    );
}

#[rstest]
#[case::plain_integer("a: 5")]
#[case::quoted_with_a_written_int_tag("a: !!int \"5\"")]
#[case::plus_infinity("a: +.inf")]
#[case::infinity("a: .inf")]
// The float row of section 10.3.2 matches `5`.
#[case::float_tag_on_digits("a: !!float 5")]
fn a_scalar_that_reads_as_a_number_gets_the_numeric_check(#[case] text: &str) {
    assert_eq!(
        codes(&on_a(&json!({ "maximum": 3 })), text),
        ["schemaMaximum"]
    );
}

#[test]
fn a_float_tag_on_digits_has_the_value_of_the_digits() {
    assert_eq!(
        codes(&on_a(&json!({ "const": 5 })), "a: !!float 5"),
        Vec::<String>::new()
    );
    assert_eq!(
        codes(&on_a(&json!({ "const": 6 })), "a: !!float 5"),
        ["schemaConst"]
    );
}

// Decisions, "A tag whose text the schema cannot read gives no value": the tag
// names the type, and the checks that need the value are skipped.
#[rstest]
#[case::int_tag_on_a_word("a: !!int abc", json!({ "type": "integer", "maximum": 3, "const": 1 }))]
#[case::bool_tag_on_a_yaml11_word("a: !!bool yes", json!({ "type": "boolean", "const": true }))]
#[case::null_tag_on_a_word("a: !!null x", json!({ "type": "null", "enum": [1] }))]
fn a_tag_whose_text_is_no_value_of_its_type_names_the_type_and_has_no_value(
    #[case] text: &str,
    #[case] keywords: Value,
) {
    assert_eq!(codes(&on_a(&keywords), text), Vec::<String>::new());
}

// An infinity is a number, and the bounds compare it as one; an exclusive
// bound reports under the code of its inclusive one.
#[rstest]
#[case::plus_infinity("a: +.inf", &["schemaMaximum", "schemaMaximum"])]
#[case::minus_infinity("a: -.inf", &["schemaMinimum", "schemaMinimum"])]
fn an_infinity_meets_the_bounds(#[case] text: &str, #[case] expected: &[&str]) {
    let keywords = json!({
        "minimum": 0, "maximum": 10, "exclusiveMinimum": 0, "exclusiveMaximum": 10
    });
    assert_eq!(codes(&on_a(&keywords), text), expected);
}

// A written tag of a type that JSON Schema does not know counts as a string
// ("The Type of a Scalar" in `rlsp-yaml/AGENTS.md`), for the string keywords
// as for `type`.
#[rstest]
#[case::tag_the_schema_does_not_know("a: !custom abc")]
#[case::written_string_tag("a: !!str 123")]
#[case::untagged("a: abc")]
fn a_scalar_that_counts_as_a_string_gets_the_string_checks(#[case] text: &str) {
    assert_eq!(
        codes(&on_a(&json!({ "type": "string", "minLength": 5 })), text),
        ["schemaMinLength"]
    );
}

// An integer outside the range the parser computes is still an integer.
#[rstest]
#[case::above_the_range("a: 99999999999999999999")]
#[case::below_the_range("a: -99999999999999999999")]
fn an_integer_outside_the_value_range_is_an_integer(#[case] text: &str) {
    assert_eq!(
        codes(&on_a(&json!({ "type": "integer" })), text),
        Vec::<String>::new()
    );
    assert_eq!(
        codes(&on_a(&json!({ "type": "string" })), text),
        ["schemaType"]
    );
}

// ── Numbers are equal by value ───────────────────────────────────────────────

// JSON Schema core, instance equality: two numbers are equal when their
// mathematical value is.
#[rstest]
#[case::float_against_integer_const("a: 1.0", json!({ "const": 1 }))]
#[case::float_against_integer_enum("a: 1.0", json!({ "enum": [2, 1] }))]
#[case::integer_against_float_const("a: 1", json!({ "const": 1.0 }))]
#[case::integer_against_float_enum("a: 1", json!({ "enum": [1.0] }))]
#[case::exponent_against_integer("a: 1e3", json!({ "const": 1000 }))]
#[case::hex_against_decimal("a: 0x10", json!({ "const": 16 }))]
#[case::zero_against_negative_zero("a: 0", json!({ "const": -0.0 }))]
#[case::negative_zero_against_zero("a: -0.0", json!({ "enum": [0] }))]
#[case::float_against_float("a: 1.50", json!({ "const": 1.5 }))]
fn numbers_of_equal_value_are_equal(#[case] text: &str, #[case] keywords: Value) {
    assert_eq!(codes(&on_a(&keywords), text), Vec::<String>::new());
}

#[rstest]
#[case::different_integers("a: 2", json!({ "const": 1 }), "schemaConst")]
#[case::float_beside_integer("a: 1.5", json!({ "const": 1 }), "schemaConst")]
#[case::not_listed("a: 1.5", json!({ "enum": [1, 2] }), "schemaEnum")]
#[case::number_against_string("a: 1", json!({ "const": "1" }), "schemaConst")]
#[case::string_against_number("a: \"1\"", json!({ "const": 1 }), "schemaConst")]
// Neighbours above 2^53 are one value as `f64`.
#[case::neighbours_above_two_to_the_53(
    "a: 9007199254740993",
    json!({ "const": 9_007_199_254_740_992_i64 }),
    "schemaConst"
)]
// 2^63 as a float is one above the largest `i64`.
#[case::largest_integer_against_the_float_above_it(
    "a: 9223372036854775807",
    json!({ "const": 9_223_372_036_854_775_808.0 }),
    "schemaConst"
)]
#[case::negative_against_the_largest_unsigned(
    "a: -1",
    json!({ "const": 18_446_744_073_709_551_615_u64 }),
    "schemaConst"
)]
#[case::number_against_an_array("a: 1", json!({ "const": [1] }), "schemaConst")]
fn numbers_of_different_value_are_different(
    #[case] text: &str,
    #[case] keywords: Value,
    #[case] code: &str,
) {
    assert_eq!(codes(&on_a(&keywords), text), [code]);
}

#[rstest]
#[case::integer_and_float("a: [1, 1.0]")]
#[case::zero_and_negative_zero("a: [0, -0.0]")]
#[case::hex_and_decimal("a: [3, 0x10, 16]")]
fn unique_items_takes_numbers_of_equal_value_for_duplicates(#[case] text: &str) {
    assert_eq!(
        codes(&on_a(&json!({ "uniqueItems": true })), text),
        ["schemaUniqueItems"]
    );
}

#[rstest]
#[case::different_numbers("a: [1, 1.5, 2]")]
#[case::number_and_its_text("a: [1, \"1\"]")]
// Not-a-number equals nothing, itself included.
#[case::not_a_number_twice("a: [.nan, .nan]")]
fn unique_items_keeps_different_values_apart(#[case] text: &str) {
    assert_eq!(
        codes(&on_a(&json!({ "uniqueItems": true })), text),
        Vec::<String>::new()
    );
}

// ── What counts as an integer ────────────────────────────────────────────────

// Decisions, "`1.0` stays no integer": Draft-04 and the later drafts disagree,
// and the server does not read the draft a schema declares yet.
#[test]
fn a_float_without_fraction_is_no_integer() {
    let schema = parse_schema(&on_a(&json!({ "type": "integer" }))).expect("the schema parses");
    let diagnostics =
        validate_schema(&parse_docs("a: 1.0"), &schema, true, YamlVersion::V1_2).diagnostics;
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(code_of(&diagnostics[0]), "schemaType");
    assert_eq!(
        diagnostics[0].message,
        "Value at a does not match type: expected integer, got number"
    );
}

#[rstest]
#[case::integer("a: 1")]
#[case::float("a: 1.5")]
#[case::float_without_fraction("a: 1.0")]
fn a_number_site_takes_integers_and_floats(#[case] text: &str) {
    assert_eq!(
        codes(&on_a(&json!({ "type": "number" })), text),
        Vec::<String>::new()
    );
}
