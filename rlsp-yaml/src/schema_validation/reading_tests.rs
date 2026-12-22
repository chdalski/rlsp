// SPDX-License-Identifier: MIT

//! The schema checks take the type and the value of a scalar from one reading:
//! the tag the parser gives it and the value the parser computes for it.

use rstest::rstest;
use serde_json::{Value, json};

use super::support::test_fixtures::code_of;
use super::*;
use crate::schema::parse_schema;
use crate::server::YamlVersion;
use crate::test_utils::{parse_docs, parse_docs_as};

/// The codes of the diagnostics that `text` gets under `schema`, sorted.
fn codes(schema: &Value, text: &str) -> Vec<String> {
    let schema = parse_schema(schema).expect("the schema parses");
    let mut codes: Vec<_> = validate_schema(&parse_docs(text), &schema, true)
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
    let diagnostics = validate_schema(&parse_docs("a: 1.0"), &schema, true).diagnostics;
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

// ── A leading-zero number at a string site ───────────────────────────────────

/// The diagnostics that `text` gets under `schema`, as `(code, message)`.
fn found(schema: &Value, text: &str) -> Vec<(String, String)> {
    let schema = parse_schema(schema).expect("the schema parses");
    validate_schema(&parse_docs(text), &schema, true)
        .diagnostics
        .into_iter()
        .map(|d| (code_of(&d).to_string(), d.message))
        .collect()
}

// YAML 1.2.2 section 10.3.2 reads a decimal with leading zeros as an integer.
// Rule 3 of "The Type of a Scalar": where the schema wants a string and the
// text in quotes satisfies it, the server says what the version reads.
#[rstest]
#[case::octal_looking("0644", "644")]
#[case::not_octal("0899", "899")]
#[case::same_value_in_both_versions("007", "7")]
#[case::negative("-0644", "-644")]
fn a_leading_zero_number_at_a_string_site_is_explained(#[case] text: &str, #[case] read: &str) {
    let expected = [(
        "schemaUnquotedString".to_string(),
        format!(
            "Value at a is the number {read} in YAML 1.2, and the schema expects a string. \
             Quote it to keep the text \"{text}\"."
        ),
    )];
    for keywords in [
        json!({ "type": "string" }),
        json!({ "type": ["null", "string"] }),
        json!({ "enum": ["x", text] }),
        json!({ "const": text }),
        json!({ "type": "string", "enum": [text], "const": text }),
        // Both keywords hold the text: the scalar is explained once.
        json!({ "enum": [text], "const": text }),
    ] {
        assert_eq!(
            found(&on_a(&keywords), &format!("a: {text}")),
            expected,
            "{keywords}"
        );
    }
}

#[test]
fn a_leading_zero_number_too_large_for_a_value_is_explained_without_one() {
    let text = format!("0{}", "9".repeat(30));
    assert_eq!(
        found(&on_a(&json!({ "type": "string" })), &format!("a: {text}")),
        [(
            "schemaUnquotedString".to_string(),
            format!(
                "Value at a is a number in YAML 1.2, and the schema expects a string. \
                 Quote it to keep the text \"{text}\"."
            ),
        )]
    );
}

// The table "Which code an ambiguous spelling gets where" of the plan: outside
// its rows the ordinary code stands.
#[rstest]
#[case::number_without_leading_zero("a: 8080", json!({ "type": "string" }), "schemaType")]
#[case::zero("a: 0", json!({ "type": "string" }), "schemaType")]
#[case::hex("a: 0x1F", json!({ "type": "string" }), "schemaType")]
#[case::enum_that_does_not_hold_the_text("a: 0644", json!({ "enum": ["0755"] }), "schemaEnum")]
#[case::enum_of_numbers("a: 0644", json!({ "enum": [1, 2] }), "schemaEnum")]
#[case::const_of_another_text("a: 0644", json!({ "const": "0755" }), "schemaConst")]
#[case::object_site("a: 0644", json!({ "type": "object" }), "schemaType")]
// Rule 1: a written tag fixes the type, and the server explains nothing.
#[case::written_int_tag("a: !!int 0644", json!({ "type": "string" }), "schemaType")]
#[case::written_int_tag_against_enum("a: !!int 0644", json!({ "enum": ["0644"] }), "schemaEnum")]
fn a_number_outside_the_explained_cases_keeps_the_ordinary_code(
    #[case] text: &str,
    #[case] keywords: Value,
    #[case] code: &str,
) {
    assert_eq!(codes(&on_a(&keywords), text), [code]);
}

#[rstest]
#[case::written_string_tag("a: !!str 0644")]
#[case::quoted("a: \"0644\"")]
fn a_leading_zero_text_that_is_a_string_satisfies_a_string_site(#[case] text: &str) {
    assert_eq!(
        codes(&on_a(&json!({ "type": "string", "enum": ["0644"] })), text),
        Vec::<String>::new()
    );
}

#[rstest]
#[case::at_an_integer_site(json!({ "type": "integer" }), &[])]
#[case::at_a_number_site(json!({ "type": "number", "enum": [644] }), &[])]
#[case::within_the_maximum(json!({ "type": "integer", "maximum": 644 }), &[])]
// The value is the decimal 644, not the octal 420.
#[case::above_the_maximum(json!({ "type": "integer", "maximum": 643 }), &["schemaMaximum"])]
#[case::above_the_octal_value(json!({ "minimum": 421 }), &[])]
fn a_leading_zero_number_is_an_integer_with_its_decimal_value(
    #[case] keywords: Value,
    #[case] expected: &[&str],
) {
    assert_eq!(codes(&on_a(&keywords), "a: 0644"), expected);
}

// A number is no string: the string keywords do not apply to it, at a string
// site or without one.
#[rstest]
#[case::at_a_string_site(
    json!({ "type": "string", "pattern": "^x", "minLength": 10, "maxLength": 1, "format": "date" }),
    &["schemaUnquotedString"]
)]
#[case::without_a_type(
    json!({ "pattern": "^x", "minLength": 10, "maxLength": 1, "format": "date" }),
    &[]
)]
fn a_leading_zero_number_gets_no_string_check(#[case] keywords: Value, #[case] expected: &[&str]) {
    let schema = parse_schema(&on_a(&keywords)).expect("the schema parses");
    let mut codes: Vec<_> = validate_schema(&parse_docs("a: 0644"), &schema, true)
        .diagnostics
        .iter()
        .map(|d| code_of(d).to_string())
        .collect();
    codes.sort();
    assert_eq!(codes, expected);
}

#[test]
fn unique_items_takes_a_leading_zero_number_and_its_value_for_duplicates() {
    assert_eq!(
        codes(&on_a(&json!({ "uniqueItems": true })), "a: [0644, 644]"),
        ["schemaUniqueItems"]
    );
}

// ── A document read as YAML 1.1 ─────────────────────────────────────────────

/// The codes of the diagnostics that `text` gets under `schema` in a file of
/// YAML version 1.1, sorted.
fn codes_1_1(schema: &Value, text: &str) -> Vec<String> {
    let schema = parse_schema(schema).expect("the schema parses");
    let docs = parse_docs_as(text, YamlVersion::V1_1);
    assert!(!docs.is_empty(), "the text loads: {text}");
    let mut codes: Vec<_> = validate_schema(&docs, &schema, true)
        .diagnostics
        .iter()
        .map(|d| code_of(d).to_string())
        .collect();
    codes.sort();
    codes
}

const NONE: [&str; 0] = [];

// The YAML 1.1 type pages for bool and int: `yes` is the boolean true, `0755`
// the octal number 493 and `22:22` the base 60 number 1342.
#[rstest]
#[case::yes_is_a_boolean("a: yes", json!({ "type": "boolean" }), &NONE)]
#[case::yes_is_in_an_enum_of_booleans("a: yes", json!({ "enum": [true, false] }), &NONE)]
#[case::yes_is_true("a: yes", json!({ "const": false }), &["schemaConst"])]
#[case::octal_is_an_integer("a: 0755", json!({ "type": "integer" }), &NONE)]
#[case::octal_at_its_value("a: 0755", json!({ "maximum": 493 }), &NONE)]
#[case::octal_above_the_maximum("a: 0755", json!({ "maximum": 492 }), &["schemaMaximum"])]
#[case::octal_is_no_decimal("a: 0755", json!({ "const": 755 }), &["schemaConst"])]
#[case::base_60_at_its_value("a: 22:22", json!({ "type": "integer", "const": 1342 }), &NONE)]
#[case::base_60_above_the_maximum("a: 22:22", json!({ "maximum": 1341 }), &["schemaMaximum"])]
#[case::underscores_are_dropped("a: 1_000", json!({ "const": 1000 }), &NONE)]
// `0899` has no octal digits: YAML 1.1 reads a string, and YAML 1.2 the
// number that the site wants.
#[case::no_octal_is_no_integer("a: 0899", json!({ "type": "integer" }), &["schemaYaml11NumberType"])]
// Rule 1: a written tag fixes the type.
#[case::written_string_tag("a: !!str yes", json!({ "type": "boolean" }), &["schemaType"])]
// YAML 1.1 does not know the `0o` spelling: the tag stands, the value is not
// known, and no numeric check runs.
#[case::int_tag_on_a_yaml12_octal("a: !!int 0o17", json!({ "type": "integer", "maximum": 3, "minimum": 100 }), &NONE)]
fn a_yaml_1_1_document_is_checked_by_its_yaml_1_1_reading(
    #[case] text: &str,
    #[case] keywords: Value,
    #[case] expected: &[&str],
) {
    assert_eq!(codes_1_1(&on_a(&keywords), text), expected);
}

// A number or boolean that YAML 1.2 reads as another type or value is
// explained at a string site, with the reading of YAML 1.1.
#[rstest]
#[case::boolean("yes", "the boolean true")]
#[case::octal("0755", "the number 493")]
#[case::underscores("1_000", "the number 1000")]
#[case::base_60("22:22", "the number 1342")]
#[case::base_60_float("1:30.5", "the number 90.5")]
fn a_yaml_1_1_reading_is_explained_at_a_string_site(#[case] scalar: &str, #[case] reading: &str) {
    let schema = parse_schema(&on_a(&json!({ "type": "string" }))).expect("the schema parses");
    let docs = parse_docs_as(&format!("a: {scalar}"), YamlVersion::V1_1);
    let diagnostics = validate_schema(&docs, &schema, true).diagnostics;
    let found: Vec<_> = diagnostics
        .iter()
        .map(|d| (code_of(d), d.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [(
            "schemaUnquotedString",
            format!(
                "Value at a is {reading} in YAML 1.1, and the schema expects a string. \
                 Quote it to keep the text \"{scalar}\"."
            )
            .as_str()
        )]
    );
}

#[rstest]
#[case::enum_that_holds_the_text("a: yes", json!({ "enum": ["yes", "no"] }), &["schemaUnquotedString"])]
#[case::const_that_holds_the_text("a: 0755", json!({ "const": "0755" }), &["schemaUnquotedString"])]
#[case::enum_of_other_texts("a: yes", json!({ "enum": ["ja"] }), &["schemaEnum"])]
// YAML 1.1 reads no octal in `0899`: it is a string.
#[case::no_octal_digits("a: 0899", json!({ "type": "string" }), &NONE)]
// Both versions read the same number: the ordinary error stands.
#[case::number_of_both_versions("a: 8080", json!({ "type": "string" }), &["schemaType"])]
#[case::hex_of_both_versions("a: 0x1F", json!({ "type": "string" }), &["schemaType"])]
#[case::boolean_of_both_versions("a: true", json!({ "type": "string" }), &["schemaType"])]
#[case::written_tag("a: !!bool yes", json!({ "type": "string" }), &["schemaType"])]
fn a_string_site_in_a_yaml_1_1_document(
    #[case] text: &str,
    #[case] keywords: Value,
    #[case] expected: &[&str],
) {
    assert_eq!(codes_1_1(&on_a(&keywords), text), expected);
}

// The string keywords apply to a string, and a scalar that YAML 1.1 reads as a
// boolean or a number is none.
#[rstest]
#[case::boolean("a: yes")]
#[case::octal("a: 0755")]
#[case::base_60("a: 22:22")]
fn the_string_keywords_skip_a_boolean_or_number_of_yaml_1_1(#[case] text: &str) {
    let keywords = json!({
        "pattern": "^x$", "minLength": 100, "maxLength": 0, "format": "date"
    });
    assert_eq!(codes_1_1(&on_a(&keywords), text), NONE);
}

// Decisions, "A YAML 1.1 timestamp counts as a string": every schema check
// sees the text of a plain date.
#[rstest]
#[case::string_site(json!({ "type": "string" }), &NONE)]
#[case::pattern_that_matches(json!({ "pattern": "^\\d{4}-\\d{2}-\\d{2}$" }), &NONE)]
#[case::pattern_that_does_not_match(json!({ "pattern": "^x$" }), &["schemaPattern"])]
#[case::format_date(json!({ "format": "date" }), &NONE)]
#[case::format_that_does_not_fit(json!({ "format": "ipv4" }), &["schemaFormat"])]
#[case::max_length(json!({ "maxLength": 3 }), &["schemaMaxLength"])]
#[case::enum_that_holds_the_text(json!({ "enum": ["2001-12-14"] }), &NONE)]
#[case::enum_of_other_texts(json!({ "enum": ["2001-12-15"] }), &["schemaEnum"])]
#[case::integer_site(json!({ "type": "integer" }), &["schemaType"])]
#[case::numeric_keywords(json!({ "maximum": 3 }), &NONE)]
fn a_plain_date_is_a_string_in_both_versions(#[case] keywords: Value, #[case] expected: &[&str]) {
    let text = "a: 2001-12-14";
    assert_eq!(codes_1_1(&on_a(&keywords), text), expected);
    assert_eq!(codes(&on_a(&keywords), text), expected);
}

// Rule 4: compared with the schema, a key is the text as written, in both
// versions.
#[test]
fn a_key_matches_a_property_by_its_text_in_a_yaml_1_1_document() {
    let schema = json!({
        "properties": { "on": { "type": "integer" } },
        "additionalProperties": false
    });
    assert_eq!(codes_1_1(&schema, "on: 1"), NONE);
    assert_eq!(codes_1_1(&schema, "on: x"), ["schemaType"]);
    assert_eq!(codes_1_1(&schema, "true: 1"), ["schemaAdditionalProperty"]);
}

// Each document follows its own `%YAML` directive, and one without follows the
// version of the file.
#[rstest]
#[case::file_of_yaml_1_2(YamlVersion::V1_2, &[1, 2])]
#[case::file_of_yaml_1_1(YamlVersion::V1_1, &[2])]
fn each_document_is_checked_by_its_own_version(
    #[case] file: YamlVersion,
    #[case] failing: &[usize],
) {
    let text = "%YAML 1.1\n---\na: yes\n...\n---\na: yes\n...\n%YAML 1.2\n---\na: yes\n";
    let schema = parse_schema(&on_a(&json!({ "type": "boolean" }))).expect("the schema parses");
    let docs = parse_docs_as(text, file);
    assert_eq!(docs.len(), 3);

    let found: Vec<_> = validate_schema(&docs, &schema, true)
        .diagnostics
        .iter()
        .map(|d| (d.range.start.line as usize, code_of(d).to_string()))
        .collect();

    // The `a: yes` lines of the three documents.
    let lines = [2, 5, 9];
    let expected: Vec<_> = failing
        .iter()
        .map(|&document| (lines[document], "schemaYaml11BooleanType".to_string()))
        .collect();
    assert_eq!(found, expected);
}

// A value that is too large to compute is not known: no range check runs on
// it, and the walk ends.
#[rstest]
#[case::binary(format!("0b{}", "1".repeat(10_000)))]
#[case::underscores(format!("1{}", "_0".repeat(10_000)))]
#[case::base_60(format!("1{}", ":59".repeat(10_000)))]
fn a_huge_number_of_yaml_1_1_gets_no_range_check(#[case] scalar: String) {
    let text = format!("a: {scalar}");
    let range = json!({ "type": "integer", "maximum": 3, "minimum": 100 });
    assert_eq!(codes_1_1(&on_a(&range), &text), NONE);
    assert_eq!(
        codes_1_1(&on_a(&json!({ "type": "string" })), &text),
        ["schemaUnquotedString"]
    );
}

// ── A number or boolean of the other version ─────────────────────────────────

/// The diagnostics that `text`, read as `version`, gets under `schema`, as
/// `(code, message)`.
fn found_as(schema: &Value, text: &str, version: YamlVersion) -> Vec<(String, String)> {
    let schema = parse_schema(schema).expect("the schema parses");
    validate_schema(&parse_docs_as(text, version), &schema, true)
        .diagnostics
        .into_iter()
        .filter(|d| d.severity == Some(tower_lsp::lsp_types::DiagnosticSeverity::ERROR))
        .map(|d| (code_of(&d).to_string(), d.message))
        .collect()
}

// Rule 3 of "The Type of a Scalar": where the schema wants a number and the
// other version reads one that the site takes, the server says what each
// version reads.  The YAML 1.1 type pages for int and float give the numbers
// of `1_000`, `22:22`, `0b101` and `1:30.5`; YAML 1.2.2 section 10.3.2 those of
// `0o17`, `1e3` and `0899`.
#[rstest]
#[case::underscores("1_000", json!({ "type": "integer" }), YamlVersion::V1_2, "1000")]
#[case::underscores_at_a_number("1_000", json!({ "type": "number" }), YamlVersion::V1_2, "1000")]
#[case::base_60("22:22", json!({ "type": ["integer", "null"] }), YamlVersion::V1_2, "1342")]
#[case::binary("0b101", json!({ "type": "integer" }), YamlVersion::V1_2, "5")]
#[case::base_60_float("1:30.5", json!({ "type": "number" }), YamlVersion::V1_2, "90.5")]
#[case::listed_by_enum("1_000", json!({ "enum": [10, 100, 1000] }), YamlVersion::V1_2, "1000")]
#[case::listed_as_a_float("1_000", json!({ "enum": [1000.0] }), YamlVersion::V1_2, "1000")]
#[case::named_by_const("22:22", json!({ "const": 1342 }), YamlVersion::V1_2, "1342")]
#[case::enum_and_const("1_000", json!({ "enum": [1000], "const": 1000 }), YamlVersion::V1_2, "1000")]
#[case::octal_of_yaml_1_2("0o17", json!({ "type": "integer" }), YamlVersion::V1_1, "15")]
#[case::exponent_without_dot("1e3", json!({ "type": "number" }), YamlVersion::V1_1, "1000.0")]
#[case::no_octal_digits("0899", json!({ "type": "integer" }), YamlVersion::V1_1, "899")]
#[case::listed_in_yaml_1_1("0o17", json!({ "enum": [15, 16] }), YamlVersion::V1_1, "15")]
#[case::named_in_yaml_1_1("1e3", json!({ "const": 1000 }), YamlVersion::V1_1, "1000.0")]
fn a_number_of_the_other_version_at_a_number_site_is_explained(
    #[case] scalar: &str,
    #[case] keywords: Value,
    #[case] document: YamlVersion,
    #[case] decimal: &str,
) {
    let (reads, text_in) = match document {
        YamlVersion::V1_2 => ("1.1", "1.2"),
        YamlVersion::V1_1 => ("1.2", "1.1"),
    };
    assert_eq!(
        found_as(&on_a(&keywords), &format!("a: {scalar}"), document),
        [(
            "schemaYaml11NumberType".to_string(),
            format!(
                "Value at a is the number {decimal} in YAML {reads} and a string in YAML \
                 {text_in}, which the schema does not accept. Write {decimal} for the number \
                 in both versions."
            ),
        )]
    );
}

// The table "Which code an ambiguous spelling gets where" of the plan: outside
// its rows the ordinary code stands.
#[rstest]
// The number of the other version does not satisfy the site.
#[case::float_at_an_integer_site("a: 1:30.5", json!({ "type": "integer" }), YamlVersion::V1_2, "schemaType")]
#[case::float_at_an_integer_site_1_1("a: 1e3", json!({ "type": "integer" }), YamlVersion::V1_1, "schemaType")]
#[case::number_at_a_boolean_site("a: 1_000", json!({ "type": "boolean" }), YamlVersion::V1_2, "schemaType")]
#[case::number_at_an_object_site("a: 1_000", json!({ "type": "object" }), YamlVersion::V1_2, "schemaType")]
#[case::enum_without_the_number("a: 1_000", json!({ "enum": [1, 2] }), YamlVersion::V1_2, "schemaEnum")]
#[case::const_of_another_number("a: 22:22", json!({ "const": 2222 }), YamlVersion::V1_2, "schemaConst")]
#[case::enum_without_the_number_1_1("a: 0o17", json!({ "enum": [17] }), YamlVersion::V1_1, "schemaEnum")]
// No spelling that both versions read as the number: nothing to offer.
#[case::number_without_a_value("a: 0x_", json!({ "type": "integer" }), YamlVersion::V1_2, "schemaType")]
#[case::number_too_large("a: 9_223_372_036_854_775_808", json!({ "type": "integer" }), YamlVersion::V1_2, "schemaType")]
#[case::float_that_needs_an_exponent("a: 1e20", json!({ "type": "number" }), YamlVersion::V1_1, "schemaType")]
#[case::float_too_large("a: 1e400", json!({ "type": "number" }), YamlVersion::V1_1, "schemaType")]
// Both versions read a string.
#[case::word("a: push", json!({ "type": "integer" }), YamlVersion::V1_2, "schemaType")]
#[case::date("a: 2001-12-14", json!({ "type": "integer" }), YamlVersion::V1_1, "schemaType")]
// Rule 1: a written tag fixes the type, and so do quotes.
#[case::written_string_tag("a: !!str 1_000", json!({ "type": "integer" }), YamlVersion::V1_2, "schemaType")]
#[case::written_local_tag("a: !n 1_000", json!({ "type": "integer" }), YamlVersion::V1_2, "schemaType")]
#[case::written_tag_against_enum("a: !!str 1_000", json!({ "enum": [1000] }), YamlVersion::V1_2, "schemaEnum")]
#[case::quoted("a: \"1_000\"", json!({ "type": "integer" }), YamlVersion::V1_2, "schemaType")]
#[case::written_tag_on_a_boolean("a: !!str yes", json!({ "type": "boolean" }), YamlVersion::V1_2, "schemaType")]
#[case::local_tag_on_a_boolean("a: !mytag yes", json!({ "type": "boolean" }), YamlVersion::V1_2, "schemaType")]
#[case::written_tag_on_a_listed_boolean("a: !!str yes", json!({ "enum": [true] }), YamlVersion::V1_2, "schemaEnum")]
// `yes` is the boolean true of YAML 1.1.
#[case::boolean_at_an_integer_site("a: yes", json!({ "type": "integer" }), YamlVersion::V1_2, "schemaType")]
#[case::the_other_boolean("a: yes", json!({ "const": false }), YamlVersion::V1_2, "schemaConst")]
#[case::enum_without_the_boolean("a: no", json!({ "enum": [true, 1] }), YamlVersion::V1_2, "schemaEnum")]
// The plan's own examples.
#[case::boolean_at_an_integer_site_1_1("a: yes", json!({ "type": "integer" }), YamlVersion::V1_1, "schemaType")]
#[case::enum_of_other_strings("a: 0644", json!({ "enum": ["0755", "0600"] }), YamlVersion::V1_2, "schemaEnum")]
#[case::enum_of_other_strings_1_1("a: 0644", json!({ "enum": ["0755", "0600"] }), YamlVersion::V1_1, "schemaEnum")]
fn an_ambiguous_spelling_outside_the_explained_cases_keeps_the_ordinary_code(
    #[case] text: &str,
    #[case] keywords: Value,
    #[case] document: YamlVersion,
    #[case] code: &str,
) {
    let found = found_as(&on_a(&keywords), text, document);
    let codes: Vec<_> = found.iter().map(|(code, _)| code.as_str()).collect();
    assert_eq!(codes, [code]);
}

#[test]
fn a_yaml_1_1_boolean_at_an_integer_site_is_named_a_boolean_in_yaml_1_1() {
    assert_eq!(
        found_as(
            &on_a(&json!({ "type": "integer" })),
            "a: yes",
            YamlVersion::V1_1
        ),
        [(
            "schemaType".to_string(),
            "Value at a does not match type: expected integer, got boolean".to_string(),
        )]
    );
}

// `yes` is the boolean true of YAML 1.1 and `no` its false (YAML 1.1 type
// page for bool).
#[rstest]
#[case::enum_of_booleans("yes", json!({ "enum": [true, false] }), "true")]
#[case::const_true("on", json!({ "const": true }), "true")]
#[case::const_false("no", json!({ "const": false }), "false")]
#[case::enum_and_const("Off", json!({ "enum": [false], "const": false }), "false")]
fn a_yaml_1_1_boolean_against_listed_booleans_is_explained_in_yaml_1_2(
    #[case] scalar: &str,
    #[case] keywords: Value,
    #[case] boolean: &str,
) {
    assert_eq!(
        found_as(&on_a(&keywords), &format!("a: {scalar}"), YamlVersion::V1_2),
        [(
            "schemaYaml11BooleanType".to_string(),
            format!(
                "Value at a is a string in YAML 1.2, which the schema does not accept. \
                 \"{scalar}\" is not a boolean in YAML 1.2 — use {boolean} instead. \
                 (In YAML 1.1, \"{scalar}\" was a boolean.)"
            ),
        )]
    );
}

// YAML 1.2.2 section 10.3.2 reads `0o17` as the integer 15 and `1e3` as the
// float 1000; YAML 1.1 reads text in both.
#[rstest]
#[case::octal_of_yaml_1_2("0o17", json!({ "type": "string" }), "the number 15")]
#[case::exponent_without_dot("1e3", json!({ "type": "string" }), "the number 1000.0")]
#[case::listed_text("0o17", json!({ "enum": ["0o17", "0o20"] }), "the number 15")]
#[case::named_text("1e3", json!({ "const": "1e3" }), "the number 1000.0")]
fn a_number_of_yaml_1_2_alone_at_a_string_site_is_explained(
    #[case] scalar: &str,
    #[case] keywords: Value,
    #[case] reading: &str,
) {
    assert_eq!(
        found_as(&on_a(&keywords), &format!("a: {scalar}"), YamlVersion::V1_2),
        [(
            "schemaUnquotedString".to_string(),
            format!(
                "Value at a is {reading} in YAML 1.2, and the schema expects a string. \
                 Quote it to keep the text \"{scalar}\"."
            ),
        )]
    );
}

// Rule 1: a written tag fixes the type, and the string it makes is no boolean
// for any reader.
#[rstest]
#[case::string_tag("a: !!str yes")]
#[case::local_tag("a: !mytag yes")]
#[case::quoted("a: \"yes\"")]
fn a_string_by_tag_or_quotes_at_a_string_site_gets_no_boolean_warning(#[case] text: &str) {
    assert_eq!(codes(&on_a(&json!({ "type": "string" })), text), NONE);
}

#[test]
fn a_plain_yaml_1_1_boolean_at_a_string_site_gets_the_boolean_warning_in_yaml_1_2() {
    assert_eq!(
        codes(&on_a(&json!({ "type": "string" })), "a: yes"),
        ["schemaYaml11Boolean"]
    );
    assert_eq!(
        codes_1_1(&on_a(&json!({ "type": "string" })), "a: \"yes\""),
        NONE
    );
}

#[test]
fn a_long_scalar_of_the_other_version_ends_with_a_short_message() {
    for (scalar, version) in [
        (format!("1_{}", "0".repeat(1_000_000)), YamlVersion::V1_2),
        (format!("0b{}", "1".repeat(1_000_000)), YamlVersion::V1_2),
        (format!("1{}", ":22".repeat(300_000)), YamlVersion::V1_2),
        (format!("1_0.{}", "5".repeat(1_000_000)), YamlVersion::V1_2),
        (format!("0o{}", "7".repeat(1_000_000)), YamlVersion::V1_1),
    ] {
        for keywords in [json!({ "type": "number" }), json!({ "enum": [1, 2.5] })] {
            let found = found_as(&on_a(&keywords), &format!("a: {scalar}"), version);

            assert_eq!(found.len(), 1);
            assert!(found[0].1.len() < 600, "{}", found[0].1.len());
        }
    }
}
