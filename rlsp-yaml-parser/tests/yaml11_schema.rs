// SPDX-License-Identifier: MIT
#![expect(clippy::panic, clippy::expect_used, reason = "test code")]

//! The YAML 1.1 schema ([`Schema::Yaml11`]) and the loader option that lets a
//! `%YAML` directive choose the schema of its document.
//!
//! The expected readings are those of the YAML 1.1 type pages
//! (<https://yaml.org/type/int.html>, `float.html`, `bool.html`, `null.html`,
//! `timestamp.html`), with the departures that
//! `docs/conformance/design-decisions.md` records under "YAML 1.1 schema".

use proptest::prelude::*;
use rlsp_yaml_parser::loader::LoaderBuilder;
use rlsp_yaml_parser::schema::{resolve_scalar, scalar_value};
use rlsp_yaml_parser::{LoadError, Node, ResolvedTag, ScalarStyle, ScalarValue, Schema, load};
use rstest::rstest;

const NULL: &str = "tag:yaml.org,2002:null";
const BOOL: &str = "tag:yaml.org,2002:bool";
const INT: &str = "tag:yaml.org,2002:int";
const FLOAT: &str = "tag:yaml.org,2002:float";
const STR: &str = "tag:yaml.org,2002:str";
const TIMESTAMP: &str = "tag:yaml.org,2002:timestamp";

/// The tag that the YAML 1.1 schema resolves the plain scalar `text` to.
fn tag_of(text: &str) -> &'static str {
    resolve_scalar(Schema::Yaml11, ScalarStyle::Plain, text, None)
        .expect("the YAML 1.1 schema resolves every scalar")
        .expect("a scalar without a tag is resolved")
        .as_str()
}

/// The tag and the value of the plain scalar `text` under the YAML 1.1 schema.
fn reading(text: &str) -> (&'static str, Option<ScalarValue>) {
    let tag = tag_of(text);
    (tag, scalar_value(Schema::Yaml11, tag, text))
}

// ---------------------------------------------------------------------------
// int.html
// ---------------------------------------------------------------------------

#[rstest]
// The examples of the page: all are 685230.
#[case::canonical("685230", 685_230)]
#[case::decimal("+685_230", 685_230)]
#[case::octal("02472256", 685_230)]
#[case::hexadecimal("0x_0A_74_AE", 685_230)]
#[case::binary("0b1010_0111_0100_1010_1110", 685_230)]
#[case::sexagesimal("190:20:30", 685_230)]
// Every row takes a sign.
#[case::negative_binary("-0b11", -3)]
#[case::negative_octal("-017", -15)]
#[case::negative_decimal("-12", -12)]
#[case::negative_hex("-0x1F", -31)]
#[case::negative_sexagesimal("-1:30", -90)]
#[case::positive_hex("+0x1f", 31)]
#[case::zero("0", 0)]
#[case::negative_zero("-0", 0)]
#[case::octal_zero("00", 0)]
#[case::octal_zero_and_underscore("0_", 0)]
#[case::octal_with_underscores("0_7_7", 63)]
#[case::decimal_with_underscores("1__0_", 10)]
#[case::clock_time("22:22", 1342)]
#[case::one_digit_group("1:5", 65)]
#[case::three_groups("1:00:00", 3600)]
// The limits of the value type, in every row.
#[case::decimal_max("9223372036854775807", i64::MAX)]
#[case::decimal_min("-9223372036854775808", i64::MIN)]
#[case::hex_max("0x7FFFFFFFFFFFFFFF", i64::MAX)]
#[case::hex_min("-0x8000000000000000", i64::MIN)]
#[case::octal_max("0777777777777777777777", i64::MAX)]
#[case::octal_min("-01000000000000000000000", i64::MIN)]
#[case::binary_max(
    "0b111111111111111111111111111111111111111111111111111111111111111",
    i64::MAX
)]
#[case::binary_min(
    "-0b1000000000000000000000000000000000000000000000000000000000000000",
    i64::MIN
)]
#[case::sexagesimal_max("15:15:13:34:32:31:55:20:15:30:07", i64::MAX)]
#[case::sexagesimal_min("-15:15:13:34:32:31:55:20:15:30:08", i64::MIN)]
#[case::sexagesimal_power("1:00:00:00:00:00:00:00:00:00:00", 604_661_760_000_000_000)]
fn an_integer_of_the_int_page_has_its_value(#[case] text: &str, #[case] value: i64) {
    assert_eq!(reading(text), (INT, Some(ScalarValue::Int(Some(value)))));
}

// An integer past the range of the value type, or one whose row matches
// without a digit, is an integer without a value.
#[rstest]
#[case::decimal_above_max("9223372036854775808")]
#[case::decimal_below_min("-9223372036854775809")]
#[case::hex_above_max("0x8000000000000000")]
#[case::hex_below_min("-0x8000000000000001")]
#[case::octal_above_max("01000000000000000000000")]
#[case::binary_above_max("0b1000000000000000000000000000000000000000000000000000000000000000")]
#[case::sexagesimal_above_max("15:15:13:34:32:31:55:20:15:30:08")]
#[case::sexagesimal_far_above_max(
    "1:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00"
)]
#[case::decimal_of_many_digits("99999999999999999999999999999999999999999999999999")]
#[case::binary_without_a_digit("0b_")]
#[case::hex_without_a_digit("0x_")]
#[case::negative_hex_without_a_digit("-0x__")]
fn an_integer_without_a_value(#[case] text: &str) {
    assert_eq!(reading(text), (INT, Some(ScalarValue::Int(None))));
}

// ---------------------------------------------------------------------------
// float.html
// ---------------------------------------------------------------------------

#[rstest]
#[case::canonical("6.8523015e+5", 685_230.15)]
// A departure from the pattern, which has no `_` in the fraction: every
// compared program reads a float ("YAML 1.1 Schema" in
// `docs/conformance/design-decisions.md`).
#[case::exponential("685.230_15e+03", 685_230.15)]
#[case::underscore_after_the_dot("1._5", 1.5)]
#[case::fixed("685_230.15", 685_230.15)]
#[case::sexagesimal("190:20:30.15", 685_230.15)]
#[case::no_integer_part(".5", 0.5)]
#[case::no_fraction("5.", 5.0)]
#[case::negative_without_a_fraction("-5.", -5.0)]
#[case::positive_without_an_integer_part("+.5", 0.5)]
#[case::exponent("1.5e+3", 1500.0)]
#[case::negative_exponent("1.5E-2", 0.015)]
#[case::exponent_without_a_fraction("1.e+2", 100.0)]
#[case::underscores_in_the_integer_part("1_0.5", 10.5)]
#[case::leading_zeros("007.5", 7.5)]
#[case::sexagesimal_minutes("1:30.5", 90.5)]
#[case::sexagesimal_from_zero("0:30.5", 30.5)]
#[case::sexagesimal_without_a_fraction("1:30.", 90.0)]
#[case::sexagesimal_with_underscores("1_0:30.2_5", 630.25)]
#[case::negative_sexagesimal("-1:30.5", -90.5)]
#[case::infinity(".inf", f64::INFINITY)]
#[case::positive_infinity("+.Inf", f64::INFINITY)]
#[case::negative_infinity("-.INF", f64::NEG_INFINITY)]
// A number past the range of the value type is infinite, as the standard
// conversion reads it.
#[case::huge_exponent("1.0e+99999", f64::INFINITY)]
fn a_float_of_the_float_page_has_its_value(#[case] text: &str, #[case] value: f64) {
    let (tag, read) = reading(text);

    assert_eq!(tag, FLOAT);
    let Some(ScalarValue::Float(read)) = read else {
        panic!("a float value: {read:?}");
    };
    let tolerance = value.abs() * 1e-12;
    assert!(
        read.to_bits() == value.to_bits() || (read - value).abs() <= tolerance,
        "{text}: {read} is not {value}"
    );
}

#[rstest]
#[case::lower(".nan")]
#[case::mixed(".NaN")]
#[case::upper(".NAN")]
fn not_a_number_of_the_float_page(#[case] text: &str) {
    let (tag, read) = reading(text);

    assert_eq!(tag, FLOAT);
    assert!(
        matches!(read, Some(ScalarValue::Float(value)) if value.is_nan()),
        "{read:?}"
    );
}

// ---------------------------------------------------------------------------
// bool.html and null.html
// ---------------------------------------------------------------------------

#[rstest]
#[case::y("y", true)]
#[case::y_upper("Y", true)]
#[case::yes("yes", true)]
#[case::yes_title("Yes", true)]
#[case::yes_upper("YES", true)]
#[case::n("n", false)]
#[case::n_upper("N", false)]
#[case::no("no", false)]
#[case::no_title("No", false)]
#[case::no_upper("NO", false)]
#[case::true_lower("true", true)]
#[case::true_title("True", true)]
#[case::true_upper("TRUE", true)]
#[case::false_lower("false", false)]
#[case::false_title("False", false)]
#[case::false_upper("FALSE", false)]
#[case::on("on", true)]
#[case::on_title("On", true)]
#[case::on_upper("ON", true)]
#[case::off("off", false)]
#[case::off_title("Off", false)]
#[case::off_upper("OFF", false)]
fn a_word_of_the_bool_page_is_a_boolean(#[case] text: &str, #[case] value: bool) {
    assert_eq!(reading(text), (BOOL, Some(ScalarValue::Bool(value))));
}

#[rstest]
#[case::canonical("~")]
#[case::lower("null")]
#[case::title("Null")]
#[case::upper("NULL")]
#[case::empty("")]
fn a_form_of_the_null_page_is_null(#[case] text: &str) {
    assert_eq!(reading(text), (NULL, Some(ScalarValue::Null)));
}

// ---------------------------------------------------------------------------
// timestamp.html
// ---------------------------------------------------------------------------

// The value of a timestamp is its text: no date is computed.
#[rstest]
// The examples of the page.
#[case::canonical("2001-12-15T02:59:43.1Z")]
#[case::iso8601("2001-12-14t21:59:43.10-05:00")]
#[case::no_time_zone("2001-12-15 2:59:43.10")]
#[case::date("2002-12-14")]
#[case::date_and_time("2001-12-14 21:59:43")]
#[case::several_blanks_before_the_time("2001-12-14 \t 21:59:43")]
#[case::short_month_and_day("2001-1-2 3:04:05")]
#[case::fraction_without_digits("2001-12-14T21:59:43.")]
#[case::blanks_before_z("2001-12-14T21:59:43 \tZ")]
#[case::blank_before_z_after_a_fraction("2001-12-14 21:59:43.10 Z")]
#[case::offset_of_one_digit("2001-12-14T21:59:43+5")]
#[case::offset_after_a_fraction_without_digits("2001-12-14T21:59:43.-5")]
#[case::offset_with_minutes("2001-12-14T21:59:43.5-05:30")]
// The pattern asks no calendar.
#[case::no_such_day("2001-13-45")]
fn a_text_of_the_timestamp_page_is_a_timestamp(#[case] text: &str) {
    assert_eq!(reading(text), (TIMESTAMP, Some(ScalarValue::Str)));
}

// ---------------------------------------------------------------------------
// Texts next to the patterns
// ---------------------------------------------------------------------------

#[rstest]
// No pattern of the int or float page matches these.
#[case::exponent_without_a_dot("1e3")]
#[case::leading_zero_and_a_digit_above_seven("0899")]
#[case::yaml12_octal("0o17")]
#[case::binary_prefix_alone("0b")]
#[case::hex_prefix_alone("0x")]
#[case::binary_with_another_digit("0b12")]
#[case::hex_with_another_letter("0xG")]
#[case::underscore_first("_1")]
#[case::sexagesimal_group_above_fifty_nine("1:60")]
#[case::sexagesimal_group_of_three_digits("1:000")]
#[case::sexagesimal_from_zero_without_a_dot("0:30")]
#[case::sexagesimal_with_an_empty_group("1::30")]
#[case::sexagesimal_ending_in_a_colon("1:")]
#[case::sign_alone("-")]
#[case::two_signs("--1")]
#[case::exponent_without_a_sign("1.5e3")]
#[case::exponent_without_digits("1.5e+")]
#[case::signed_not_a_number("-.nan")]
#[case::not_a_number_in_another_case(".Nan")]
#[case::infinity_in_another_case(".iNF")]
#[case::standard_library_infinity("inf")]
#[case::standard_library_not_a_number("NaN")]
#[case::underscores_and_no_digit("_._")]
#[case::dot_and_underscore("._")]
// The two departures from the float pattern.
#[case::more_than_one_dot("1.2.3")]
#[case::two_dots("1..")]
#[case::dot_alone(".")]
#[case::negative_dot_alone("-.")]
#[case::positive_dot_alone("+.")]
#[case::dot_and_exponent(".e+5")]
// Words next to the bool and null pages.
#[case::bool_in_another_case("yEs")]
#[case::bool_with_more_text("yess")]
#[case::null_in_another_case("nUll")]
#[case::tilde_with_more_text("~x")]
// The value and merge types of YAML 1.1 are not read.
#[case::value_key("=")]
#[case::merge_key("<<")]
// Texts next to the timestamp pattern.
#[case::date_with_more_text("2001-12-14x")]
#[case::date_with_a_short_month("2001-1-1")]
#[case::date_with_a_short_year("201-12-14")]
#[case::time_without_seconds("2001-12-14 21:59")]
#[case::separator_without_a_time("2001-12-14T")]
#[case::offset_without_digits("2001-12-14T21:59:43+")]
#[case::offset_of_three_digits("2001-12-14T21:59:43+123")]
#[case::blank_and_no_time_zone("2001-12-14T21:59:43 x")]
#[case::text_after_z("2001-12-14T21:59:43Zx")]
// The pattern of the timestamp page takes blanks before `Z` alone:
// `(([ \t]*)Z|[-+][0-9][0-9]?(:[0-9][0-9])?)?`.  The page's own example with
// a blank before its offset is no timestamp (rule 5 of "The Type of a
// Scalar": an example on the page decides nothing).
#[case::the_pages_example_with_a_blank_before_its_offset("2001-12-14 21:59:43.10 -5")]
#[case::blank_before_an_offset_with_minutes("2001-12-14 21:59:43 +05:30")]
#[case::tab_before_an_offset("2001-12-14 21:59:43\t-5")]
#[case::several_blanks_before_an_offset("2001-12-14 21:59:43 \t -5")]
#[case::t_separator_and_a_blank_before_an_offset("2001-12-14T21:59:43 -5")]
fn a_text_that_no_pattern_matches_is_a_string(#[case] text: &str) {
    assert_eq!(reading(text), (STR, Some(ScalarValue::Str)));
}

#[rstest]
#[case::single_quoted(ScalarStyle::SingleQuoted)]
#[case::double_quoted(ScalarStyle::DoubleQuoted)]
fn a_quoted_scalar_is_a_string(#[case] style: ScalarStyle) {
    for text in ["yes", "0755", "22:22", "2001-12-14", "~", ""] {
        assert_eq!(
            resolve_scalar(Schema::Yaml11, style, text, None),
            Ok(Some(ResolvedTag::Str)),
            "{text:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// A tag the author wrote
// ---------------------------------------------------------------------------

// The tag names the type; a text that is no value of the type has no value.
#[rstest]
#[case::int_tag_on_a_yaml12_octal(INT, "0o17", None)]
#[case::int_tag_on_a_word(INT, "abc", None)]
#[case::int_tag_on_an_octal(INT, "017", Some(ScalarValue::Int(Some(15))))]
#[case::float_tag_on_digits(FLOAT, "5", None)]
#[case::bool_tag_on_a_word_of_the_page(BOOL, "yes", Some(ScalarValue::Bool(true)))]
#[case::bool_tag_on_another_word(BOOL, "maybe", None)]
#[case::null_tag_on_text(NULL, "x", None)]
#[case::timestamp_tag_on_a_date(TIMESTAMP, "2001-12-14", Some(ScalarValue::Str))]
#[case::timestamp_tag_on_a_word(TIMESTAMP, "abc", None)]
#[case::timestamp_tag_on_a_blank_before_an_offset(TIMESTAMP, "2001-12-14 21:59:43.10 -5", None)]
#[case::string_tag_on_a_word_of_the_bool_page(STR, "yes", Some(ScalarValue::Str))]
#[case::unknown_tag("!t", "yes", Some(ScalarValue::Str))]
fn the_value_under_a_written_tag(
    #[case] tag: &str,
    #[case] text: &str,
    #[case] expected: Option<ScalarValue>,
) {
    assert_eq!(scalar_value(Schema::Yaml11, tag, text), expected);
}

// The Core schema does not know the timestamp tag: its scalar is a string.
#[test]
fn the_core_schema_reads_a_timestamp_tag_as_a_string() {
    assert_eq!(
        scalar_value(Schema::Core, TIMESTAMP, "abc"),
        Some(ScalarValue::Str)
    );
}

// ---------------------------------------------------------------------------
// Long texts
// ---------------------------------------------------------------------------

#[test]
fn a_long_text_is_read_without_a_panic() {
    const LENGTH: usize = 2_000_000;

    let groups = "1:".repeat(LENGTH / 2) + "1";
    assert_eq!(reading(&groups), (INT, Some(ScalarValue::Int(None))));

    let groups_and_fraction = groups + ".5";
    let (tag, value) = reading(&groups_and_fraction);
    assert_eq!(tag, FLOAT);
    assert!(
        matches!(value, Some(ScalarValue::Float(value)) if value.is_infinite()),
        "{value:?}"
    );

    let underscores = "1".to_owned() + &"_".repeat(LENGTH);
    assert_eq!(
        reading(&underscores),
        (INT, Some(ScalarValue::Int(Some(1))))
    );

    let digits = "9".repeat(LENGTH);
    assert_eq!(reading(&digits), (INT, Some(ScalarValue::Int(None))));

    let blanks = "2001-12-14".to_owned() + &" \t".repeat(LENGTH / 2) + "x";
    assert_eq!(reading(&blanks), (STR, Some(ScalarValue::Str)));

    let fraction = "2001-12-14T21:59:43.".to_owned() + &"0".repeat(LENGTH) + "x";
    assert_eq!(reading(&fraction), (STR, Some(ScalarValue::Str)));
}

proptest! {
    // A text of the characters the patterns are made of: it reaches the
    // matchers far more often than an arbitrary text does.
    #[test]
    fn no_text_makes_the_schema_panic_and_a_number_has_a_value(
        text in prop_oneof![
            "[-+]?[0-9a-fA-FxbeE_:.+\\- \tTtZ]{0,40}",
            "\\PC{0,20}",
        ]
    ) {
        let tag = tag_of(&text);
        let value = scalar_value(Schema::Yaml11, tag, &text);

        // What the schema resolves, it also reads.
        match tag {
            INT => prop_assert!(matches!(value, Some(ScalarValue::Int(_))), "{value:?}"),
            FLOAT => prop_assert!(matches!(value, Some(ScalarValue::Float(_))), "{value:?}"),
            BOOL => prop_assert!(matches!(value, Some(ScalarValue::Bool(_))), "{value:?}"),
            NULL => prop_assert_eq!(value, Some(ScalarValue::Null)),
            _ => prop_assert_eq!(value, Some(ScalarValue::Str)),
        }
        for written in [NULL, BOOL, INT, FLOAT, STR, TIMESTAMP, "!t"] {
            let _ = scalar_value(Schema::Yaml11, written, &text);
        }
    }
}

// ---------------------------------------------------------------------------
// The loader: a `%YAML` directive chooses the schema of its document
// ---------------------------------------------------------------------------

/// The schema and the tag of the root scalar of every document of `input`,
/// loaded with `loader`.
fn schemas_and_tags(loader: LoaderBuilder, input: &str) -> Vec<(Schema, String)> {
    loader
        .build()
        .load(input)
        .expect("the input loads")
        .iter()
        .map(|document| {
            let Node::Scalar { tag, .. } = &document.root else {
                panic!("a root scalar: {:?}", document.root);
            };
            (
                document.schema,
                tag.as_deref().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

fn by_directive() -> LoaderBuilder {
    LoaderBuilder::new().schema_from_yaml_directive(true)
}

#[test]
fn each_document_is_resolved_with_the_schema_of_its_directive() {
    let input =
        "%YAML 1.1\n---\nyes\n...\n---\nyes\n...\n%YAML 1.2\n---\nyes\n...\n%YAML 1.1\n---\n0755\n";

    assert_eq!(
        schemas_and_tags(by_directive(), input),
        [
            (Schema::Yaml11, BOOL.to_owned()),
            // No directive: the schema of the loader, not that of the
            // document before.
            (Schema::Core, STR.to_owned()),
            (Schema::Core, STR.to_owned()),
            (Schema::Yaml11, INT.to_owned()),
        ]
    );
}

#[rstest]
#[case::version_1_0("%YAML 1.0\n---\nyes\n", Schema::Yaml11, BOOL)]
#[case::version_1_1("%YAML 1.1\n---\nyes\n", Schema::Yaml11, BOOL)]
#[case::version_1_2("%YAML 1.2\n---\nyes\n", Schema::Core, STR)]
#[case::version_1_3("%YAML 1.3\n---\nyes\n", Schema::Core, STR)]
#[case::no_directive("---\nyes\n", Schema::Core, STR)]
fn the_declared_version_chooses_the_schema(
    #[case] input: &str,
    #[case] schema: Schema,
    #[case] tag: &str,
) {
    assert_eq!(
        schemas_and_tags(by_directive(), input),
        [(schema, tag.to_owned())]
    );
}

#[test]
fn a_document_without_a_directive_keeps_the_schema_of_the_loader() {
    let loader = by_directive().schema(Schema::Yaml11);

    assert_eq!(
        schemas_and_tags(loader, "yes\n"),
        [(Schema::Yaml11, BOOL.to_owned())]
    );
}

// Without the option the loader reads a version 1.1 document as version 1.2,
// as YAML 1.2.2 section 6.8.1 says.
#[test]
fn without_the_option_a_directive_chooses_nothing() {
    let input = "%YAML 1.1\n---\nyes\n";

    assert_eq!(
        schemas_and_tags(LoaderBuilder::new(), input),
        [(Schema::Core, STR.to_owned())]
    );
    let documents = load(input).expect("the input loads");
    assert_eq!(documents[0].schema, Schema::Core);
    assert_eq!(documents[0].version, Some((1, 1)));
}

// The directive replaces the schema of the loader for its document, a stricter
// one included.
#[test]
fn a_directive_replaces_the_json_schema_of_the_loader() {
    let json = || by_directive().schema(Schema::Json);

    assert_eq!(
        schemas_and_tags(json(), "%YAML 1.2\n---\nabc\n"),
        [(Schema::Core, STR.to_owned())]
    );
    assert!(matches!(
        json().build().load("abc\n"),
        Err(LoadError::UnresolvedScalar { .. })
    ));
}

// A tag the author wrote is never resolved again.
#[rstest]
#[case::string_tag("!!str yes", STR)]
#[case::int_tag_on_a_text_that_is_no_integer("!!int 0o17", INT)]
#[case::local_tag("!t yes", "!t")]
#[case::non_specific_tag("! yes", STR)]
#[case::quoted("\"yes\"", STR)]
fn a_written_tag_is_kept_under_either_schema(#[case] scalar: &str, #[case] tag: &str) {
    for version in ["1.1", "1.2"] {
        let input = format!("%YAML {version}\n---\n{scalar}\n");
        let tags: Vec<_> = schemas_and_tags(by_directive(), &input)
            .into_iter()
            .map(|(_, tag)| tag)
            .collect();
        assert_eq!(tags, [tag], "{input:?}");
    }
}

#[test]
fn an_expanded_alias_carries_the_tag_of_its_document() {
    let documents = by_directive()
        .resolved()
        .build()
        .load("%YAML 1.1\n---\n- &a yes\n- *a\n...\n---\n- &a yes\n- *a\n")
        .expect("the input loads");

    let tags: Vec<Vec<String>> = documents
        .iter()
        .map(|document| {
            let Node::Sequence { items, .. } = &document.root else {
                panic!("a sequence: {:?}", document.root);
            };
            items
                .iter()
                .map(|item| match item {
                    Node::Scalar { tag, .. } => tag.as_deref().unwrap_or_default().to_owned(),
                    other @ (Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. }) => {
                        panic!("a scalar: {other:?}")
                    }
                })
                .collect()
        })
        .collect();
    assert_eq!(
        tags,
        [
            [BOOL.to_owned(), BOOL.to_owned()],
            [STR.to_owned(), STR.to_owned()]
        ]
    );
}
