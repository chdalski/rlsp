// SPDX-License-Identifier: MIT

//! How YAML 1.2 and YAML 1.1 read one plain scalar.
//!
//! The parser reads a text under a schema.  This module asks it for both
//! readings and says how they differ; it knows no spelling of its own, except
//! the leading zero of a decimal integer, which both versions read and which
//! is lost when the number is loaded.  Every part of the server that asks
//! "does the other version read this differently" asks here.

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::schema::{resolve_scalar, scalar_value};
use rlsp_yaml_parser::{ResolvedTag, ScalarStyle, ScalarValue, Schema, Span};

use crate::server::YamlVersion;

/// How the readings of one plain scalar text differ between the versions.
///
/// A text that YAML 1.1 reads as a timestamp and YAML 1.2 as a string differs
/// in nothing: both count as a string for what the server reports.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Difference {
    /// YAML 1.1 reads this boolean, YAML 1.2 a string (`yes`).
    BooleanInYaml11(bool),
    /// Both read a number, and not the same one (`0755`).
    NumberInBoth {
        /// The number YAML 1.2 reads.
        yaml12: ScalarValue,
        /// The number YAML 1.1 reads.
        yaml11: ScalarValue,
    },
    /// One version reads a number, the other a string (`0o17`, `1_000`).
    NumberInOne {
        /// The version that reads the number.
        version: YamlVersion,
        /// The number it reads.
        value: ScalarValue,
    },
}

/// The boolean or number that `schema` reads in the plain scalar text `scalar`, or
/// `None` when it reads another type.
fn boolean_or_number(schema: Schema, scalar: &str) -> Option<ScalarValue> {
    let tag = resolve_scalar(schema, ScalarStyle::Plain, scalar, None)
        .ok()
        .flatten()?;
    match scalar_value(schema, tag.as_str(), scalar)? {
        value @ (ScalarValue::Bool(_) | ScalarValue::Int(_) | ScalarValue::Float(_)) => Some(value),
        ScalarValue::Null | ScalarValue::Str | _ => None,
    }
}

/// The boolean that `schema` reads in the plain scalar text `scalar`, or `None`
/// when it reads another type.
#[must_use]
pub fn boolean(schema: Schema, scalar: &str) -> Option<bool> {
    match boolean_or_number(schema, scalar)? {
        ScalarValue::Bool(boolean) => Some(boolean),
        ScalarValue::Null | ScalarValue::Int(_) | ScalarValue::Float(_) | ScalarValue::Str | _ => {
            None
        }
    }
}

/// How the readings of the plain scalar text `scalar` differ between YAML 1.2 and
/// YAML 1.1, or `None` when they do not.
#[must_use]
pub fn difference(scalar: &str) -> Option<Difference> {
    let yaml12 = boolean_or_number(Schema::Core, scalar);
    let yaml11 = boolean_or_number(Schema::Yaml11, scalar);
    match (yaml12, yaml11) {
        (None, Some(ScalarValue::Bool(boolean))) => Some(Difference::BooleanInYaml11(boolean)),
        (Some(yaml12), Some(yaml11)) if is_number(yaml12) && is_number(yaml11) => {
            (!same_number(scalar, yaml12, yaml11))
                .then_some(Difference::NumberInBoth { yaml12, yaml11 })
        }
        (Some(value), None) if is_number(value) => Some(Difference::NumberInOne {
            version: YamlVersion::V1_2,
            value,
        }),
        (None, Some(value)) if is_number(value) => Some(Difference::NumberInOne {
            version: YamlVersion::V1_1,
            value,
        }),
        _ => None,
    }
}

/// The tag that YAML 1.2 and YAML 1.1 both give the plain scalar text `scalar`,
/// when they also read the same value in it; `None` where tag or value differ,
/// or where one of the two readings is not known.
///
/// What the formatter removes on its own rests on this answer: a text that
/// has a common tag is the same data for both versions without its quotes or
/// its tag.  An integer whose value is not known (outside 64 bits, or a
/// prefix without a digit) has none, since nothing says that both versions
/// read the same number, and neither has a text that one version reads as a
/// timestamp and the other as a string.
#[must_use]
pub fn common_tag(scalar: &str) -> Option<ResolvedTag> {
    let reading = |schema| {
        let tag = resolve_scalar(schema, ScalarStyle::Plain, scalar, None)
            .ok()
            .flatten()?;
        Some((tag, scalar_value(schema, tag.as_str(), scalar)?))
    };
    let (yaml12_tag, yaml12) = reading(Schema::Core)?;
    let (yaml11_tag, yaml11) = reading(Schema::Yaml11)?;
    (yaml12_tag == yaml11_tag && is_same_known_value(yaml12, yaml11)).then_some(yaml12_tag)
}

/// Whether the two values of one text are known and the same.  The value of
/// a string is its text, so two strings are the same; two integers are the
/// same only when both have a value.
const fn is_same_known_value(yaml12: ScalarValue, yaml11: ScalarValue) -> bool {
    match (yaml12, yaml11) {
        (ScalarValue::Null, ScalarValue::Null) | (ScalarValue::Str, ScalarValue::Str) => true,
        (ScalarValue::Bool(a), ScalarValue::Bool(b)) => a == b,
        (ScalarValue::Int(Some(a)), ScalarValue::Int(Some(b))) => a == b,
        (ScalarValue::Float(a), ScalarValue::Float(b)) => {
            a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
        }
        // Different types, an integer without a value, or a value this code
        // does not know: not the same.
        _ => false,
    }
}

/// How the readings of `node` differ between the versions, when it is a plain
/// scalar without a tag the author wrote.  A written tag fixes the type in
/// both versions, and so do quotes.
#[must_use]
pub fn diverging(node: &Node<Span>) -> Option<Difference> {
    let Node::Scalar { value, .. } = node else {
        return None;
    };
    if is_plain_and_untagged(node) {
        difference(value)
    } else {
        None
    }
}

const fn is_number(value: ScalarValue) -> bool {
    matches!(value, ScalarValue::Int(_) | ScalarValue::Float(_))
}

/// Whether the two versions read the same number in `scalar`.
///
/// Two integers whose values are not known are the same number unless the
/// text has a leading zero: without one both versions read the same digits in
/// the same notation, with one YAML 1.2 reads a decimal and YAML 1.1 an octal
/// number.  Two floats without a finite value are the same when both are the
/// same infinity or both are not-a-number.
fn same_number(scalar: &str, yaml12: ScalarValue, yaml11: ScalarValue) -> bool {
    match (yaml12, yaml11) {
        (ScalarValue::Int(None), ScalarValue::Int(None)) => !has_leading_zero(scalar),
        (ScalarValue::Float(a), ScalarValue::Float(b)) if !a.is_finite() || !b.is_finite() => {
            a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
        }
        _ => known_number(yaml12)
            .zip(known_number(yaml11))
            .is_some_and(|(a, b)| a == b),
    }
}

/// A number with a value that is known and finite, in a form that compares
/// integers as integers.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Known {
    Int(i64),
    Float(f64),
}

const fn known_number(value: ScalarValue) -> Option<Known> {
    match value {
        ScalarValue::Int(Some(int)) => Some(Known::Int(int)),
        ScalarValue::Float(float) if float.is_finite() => Some(Known::Float(float)),
        ScalarValue::Int(None)
        | ScalarValue::Float(_)
        | ScalarValue::Bool(_)
        | ScalarValue::Null
        | ScalarValue::Str
        | _ => None,
    }
}

/// Whether `node` is a plain scalar without a tag the author wrote.
fn is_plain_and_untagged(node: &Node<Span>) -> bool {
    matches!(
        node,
        Node::Scalar {
            style: ScalarStyle::Plain,
            ..
        }
    ) && node.tag_loc().is_none()
}

/// Whether the digits of `scalar`, after its sign, start with a zero that
/// another digit follows.
fn has_leading_zero(scalar: &str) -> bool {
    let digits = scalar.strip_prefix(['-', '+']).unwrap_or(scalar);
    matches!(digits.as_bytes(), [b'0', b'0'..=b'9', ..])
}

/// Whether `node` is an integer spelled with a leading zero.
///
/// It is one when it is a plain scalar without a written tag that the parser
/// reads as an integer (`0644`, `007`, `-0644`): the zero is lost when the
/// scalar is read.
#[must_use]
pub fn is_leading_zero_number(node: &Node<Span>) -> bool {
    let Node::Scalar { value, tag, .. } = node else {
        return false;
    };
    // The parser has matched the text as an integer, so two bytes tell a
    // leading zero from `0`, `0o17` and `0x1F`.
    is_plain_and_untagged(node)
        && tag.as_deref() == Some(ResolvedTag::Int.as_str())
        && has_leading_zero(value)
}

/// Whether `node` is an integer too large for the programs that read it to
/// agree on, under `schema`, the schema of its document.
///
/// It is one when it is a plain scalar without a written tag that the schema
/// reads as an integer without a value, and whose text the float form of
/// YAML 1.2 reads as a number (`99999999999999999999`): a program that has no
/// integer of that size reads the text as such a float and rounds it.  A
/// spelling the float form does not read (`0x1FFFFFFFFFFFFFFFFF`, `0b_`)
/// is none.
#[must_use]
pub fn is_large_integer(schema: Schema, node: &Node<Span>) -> bool {
    let Node::Scalar { value, tag, .. } = node else {
        return false;
    };
    let int = ResolvedTag::Int.as_str();
    // The tag first: it rules out nearly every key at the least cost.
    tag.as_deref() == Some(int)
        && is_plain_and_untagged(node)
        && scalar_value(schema, int, value) == Some(ScalarValue::Int(None))
        && matches!(
            scalar_value(Schema::Core, ResolvedTag::Float.as_str(), value),
            Some(ScalarValue::Float(_))
        )
}

/// Whether `node` is a number or a boolean with an ambiguous spelling.
///
/// It is one when it is a plain scalar without a written tag that its
/// document reads as a number or boolean, and that the other YAML version
/// reads as another type or value (`0o17` and `1e3` in a YAML 1.2 document,
/// `yes` and `22:22` in a YAML 1.1 document, `0755` in both) or that is an
/// integer with a leading zero (`007`).
///
/// A string site explains such a scalar and offers to quote it, where a
/// number or boolean of another spelling gets the ordinary type error.  Reads
/// the text under both versions.
#[must_use]
pub fn is_ambiguous_number_or_boolean(node: &Node<Span>) -> bool {
    let Node::Scalar { tag, .. } = node else {
        return false;
    };
    let reads_as_one = [ResolvedTag::Int, ResolvedTag::Float, ResolvedTag::Bool]
        .iter()
        .any(|typed| tag.as_deref() == Some(typed.as_str()));
    is_plain_and_untagged(node)
        && reads_as_one
        && (is_leading_zero_number(node) || diverging(node).is_some())
}

/// The number `value` as text for a message: its digits, or `None` for an
/// integer whose value is not known.
#[must_use]
pub fn number_text(value: ScalarValue) -> Option<String> {
    match value {
        ScalarValue::Int(int) => int.map(|int| int.to_string()),
        ScalarValue::Float(float) => Some(format!("{float:?}")),
        ScalarValue::Bool(_) | ScalarValue::Null | ScalarValue::Str | _ => None,
    }
}

/// A plain spelling of the number `value` that both YAML versions read as
/// that number.
///
/// The digits of an integer, a decimal with a fraction for a float.  `None`
/// when the value is not known or not finite, and when the spelling Rust
/// gives it is not read so by both versions (`1e20`).
#[must_use]
pub fn decimal_spelling(value: ScalarValue) -> Option<String> {
    let spelling = number_text(value)?;
    reads_in_both_versions_as(&spelling, value).then_some(spelling)
}

/// Whether both YAML versions read the plain scalar text `scalar` as `target`.
///
/// `target` is a boolean or a number with a known, finite value.  An integer
/// and a float are never the same value here: the two are different types for
/// a schema.
#[must_use]
pub fn reads_in_both_versions_as(scalar: &str, target: ScalarValue) -> bool {
    [Schema::Core, Schema::Yaml11]
        .into_iter()
        .all(|schema| reads_as(schema, scalar, target))
}

/// Whether `schema` reads the plain scalar text `scalar` as `target`, a boolean or a
/// number with a known, finite value.
#[must_use]
pub fn reads_as(schema: Schema, scalar: &str, target: ScalarValue) -> bool {
    let Some(read) = boolean_or_number(schema, scalar) else {
        return false;
    };
    match (read, target) {
        (ScalarValue::Bool(read), ScalarValue::Bool(target)) => read == target,
        _ => known_number(read)
            .zip(known_number(target))
            .is_some_and(|(read, target)| read == target),
    }
}

/// The YAML 1.2 spelling (`0o755`) of the octal number `yaml11` that YAML 1.1
/// reads in the scalar text `scalar` (`0755`).
///
/// `None` when the text does not start with the `0` of one, and when YAML 1.2
/// does not read the spelling as that number, which it cannot when the
/// number's value is not known.
#[must_use]
pub fn yaml12_octal_spelling(scalar: &str, yaml11: ScalarValue) -> Option<String> {
    let spelling = scalar
        .strip_prefix('0')
        .map(|digits| format!("0o{digits}"))?;
    reads_as(Schema::Core, &spelling, yaml11).then_some(spelling)
}

/// The spelling of the decimal number in the scalar text `value` without its
/// leading zeros (`0755` gives `755`, `-007` gives `-7`, `000` gives `0`).
#[must_use]
pub fn without_leading_zeros(value: &str) -> String {
    let digits = value.trim_start_matches(['-', '+']);
    let sign = if value.starts_with('-') { "-" } else { "" };
    let significant = digits.trim_start_matches('0');
    if significant.is_empty() {
        "0".to_string()
    } else {
        format!("{sign}{significant}")
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::test_utils::parse_docs;

    // The tag both versions read, with the same value (YAML 1.2.2 section
    // 10.3.2; https://yaml.org/type/).
    #[rstest]
    #[case::word("abc", ResolvedTag::Str)]
    #[case::integer("1", ResolvedTag::Int)]
    #[case::hex_integer("0x1F", ResolvedTag::Int)]
    #[case::leading_zeros_of_one_value("007", ResolvedTag::Int)]
    #[case::largest_integer("9223372036854775807", ResolvedTag::Int)]
    #[case::float("1.5", ResolvedTag::Float)]
    #[case::infinity(".inf", ResolvedTag::Float)]
    #[case::not_a_number(".nan", ResolvedTag::Float)]
    #[case::boolean("true", ResolvedTag::Bool)]
    #[case::null("~", ResolvedTag::Null)]
    #[case::string_for_both_that_looks_like_a_number("1.2.3", ResolvedTag::Str)]
    fn common_tag_is_the_tag_both_versions_read(#[case] scalar: &str, #[case] tag: ResolvedTag) {
        assert_eq!(common_tag(scalar), Some(tag));
    }

    #[rstest]
    #[case::boolean_of_yaml_1_1("yes")]
    #[case::number_of_yaml_1_1("1_000")]
    #[case::timestamp_of_yaml_1_1("2001-12-14")]
    #[case::number_of_yaml_1_2("0o17")]
    #[case::float_of_yaml_1_2("1e3")]
    #[case::decimal_in_yaml_1_2_and_octal_in_yaml_1_1("0644")]
    // An integer without a known value: nothing says both read the same one.
    #[case::above_the_largest_integer("9223372036854775808")]
    #[case::forty_digits("9999999999999999999999999999999999999999")]
    #[case::hex_outside_64_bits("0xFFFFFFFFFFFFFFFF")]
    fn common_tag_is_none_where_tag_or_value_differ_or_are_not_known(#[case] scalar: &str) {
        assert_eq!(common_tag(scalar), None);
    }

    /// The value of the first entry of the mapping `yaml`.
    fn first_value(yaml: &str) -> Node<Span> {
        let docs = parse_docs(yaml);
        let Node::Mapping { entries, .. } = &docs[0].root else {
            panic!("a mapping expected: {yaml}");
        };
        entries[0].1.clone()
    }

    const fn one(version: YamlVersion, value: ScalarValue) -> Difference {
        Difference::NumberInOne { version, value }
    }

    const fn both(yaml12: i64, yaml11: i64) -> Difference {
        Difference::NumberInBoth {
            yaml12: ScalarValue::Int(Some(yaml12)),
            yaml11: ScalarValue::Int(Some(yaml11)),
        }
    }

    #[rstest]
    // A boolean in YAML 1.1 only.
    #[case::yes("yes", Some(Difference::BooleanInYaml11(true)))]
    #[case::upper_off("OFF", Some(Difference::BooleanInYaml11(false)))]
    #[case::single_letter("n", Some(Difference::BooleanInYaml11(false)))]
    // A number in both versions, with different values.
    #[case::octal("0755", Some(both(755, 493)))]
    #[case::octal_with_many_zeros("000755", Some(both(755, 493)))]
    #[case::signed_octal("-0755", Some(both(-755, -493)))]
    // A number in YAML 1.1 only.
    #[case::underscores("1_000", Some(one(YamlVersion::V1_1, ScalarValue::Int(Some(1000)))))]
    #[case::binary("0b101", Some(one(YamlVersion::V1_1, ScalarValue::Int(Some(5)))))]
    #[case::base_60("22:22", Some(one(YamlVersion::V1_1, ScalarValue::Int(Some(1342)))))]
    #[case::base_60_float("1:30.5", Some(one(YamlVersion::V1_1, ScalarValue::Float(90.5))))]
    #[case::binary_without_digits("0b_", Some(one(YamlVersion::V1_1, ScalarValue::Int(None))))]
    // A number in YAML 1.2 only.
    #[case::octal_of_yaml_1_2("0o17", Some(one(YamlVersion::V1_2, ScalarValue::Int(Some(15)))))]
    #[case::exponent_without_dot("1e3", Some(one(YamlVersion::V1_2, ScalarValue::Float(1000.0))))]
    #[case::no_octal_digits("0899", Some(one(YamlVersion::V1_2, ScalarValue::Int(Some(899)))))]
    // Both versions read alike.
    #[case::boolean_of_both("true", None)]
    #[case::integer("8080", None)]
    #[case::negative_integer("-12", None)]
    #[case::hex("0x1F", None)]
    #[case::float("0.5", None)]
    #[case::infinity(".inf", None)]
    #[case::not_a_number(".nan", None)]
    #[case::float_too_large("1.0e+400", None)]
    #[case::same_octal_and_decimal("007", None)]
    #[case::zeros_only("00", None)]
    #[case::zero("0", None)]
    #[case::null("null", None)]
    #[case::tilde("~", None)]
    #[case::empty("", None)]
    #[case::word("push", None)]
    #[case::mixed_case_word("yEs", None)]
    // A timestamp of YAML 1.1 counts as a string, as in YAML 1.2.
    #[case::date("2001-12-14", None)]
    #[case::date_and_time("2001-12-14 21:59:43.10 -5", None)]
    fn difference_cases(#[case] text: &str, #[case] expected: Option<Difference>) {
        assert_eq!(difference(text), expected);
    }

    // An integer too large for 64 bits has no known value in either version.
    // Without a leading zero both read the same decimal; with one the versions
    // read different notations.
    #[rstest]
    #[case::decimal("9".repeat(40), false)]
    #[case::hex(format!("0x{}", "F".repeat(40)), false)]
    #[case::octal(format!("0{}", "7".repeat(40)), true)]
    fn a_number_too_large_differs_only_with_a_leading_zero(
        #[case] text: String,
        #[case] differs: bool,
    ) {
        let expected = differs.then_some(Difference::NumberInBoth {
            yaml12: ScalarValue::Int(None),
            yaml11: ScalarValue::Int(None),
        });
        assert_eq!(difference(&text), expected);
    }

    // Rule 1 of "The Type of a Scalar": a written tag fixes the type, and
    // quotes make a string in both versions.
    #[rstest]
    #[case::plain("a: yes", true)]
    #[case::plain_number("a: 0755", true)]
    #[case::in_a_sequence("a: [0755]", false)]
    #[case::written_string_tag("a: !!str yes", false)]
    #[case::written_int_tag("a: !!int 0755", false)]
    #[case::written_local_tag("a: !mytag yes", false)]
    #[case::double_quoted("a: \"yes\"", false)]
    #[case::single_quoted("a: 'yes'", false)]
    #[case::literal_block("a: |-\n  yes", false)]
    fn diverging_needs_a_plain_scalar_without_a_written_tag(
        #[case] yaml: &str,
        #[case] expected: bool,
    ) {
        assert_eq!(diverging(&first_value(yaml)).is_some(), expected);
    }

    #[rstest]
    #[case::octal_looking("a: 0644", true)]
    #[case::not_octal("a: 0899", true)]
    #[case::same_value_in_both_versions("a: 007", true)]
    #[case::negative("a: -0644", true)]
    #[case::positive("a: +0644", true)]
    #[case::zeros_only("a: 00", true)]
    #[case::zero("a: 0", false)]
    #[case::no_leading_zero("a: 644", false)]
    #[case::yaml12_octal("a: 0o17", false)]
    #[case::hex("a: 0x1F", false)]
    #[case::float("a: 0.5", false)]
    #[case::float_with_leading_zeros("a: 01.5", false)]
    #[case::string("a: 0644x", false)]
    #[case::quoted("a: \"0644\"", false)]
    #[case::written_int_tag("a: !!int 0644", false)]
    #[case::written_string_tag("a: !!str 0644", false)]
    fn is_leading_zero_number_cases(#[case] yaml: &str, #[case] expected: bool) {
        assert_eq!(is_leading_zero_number(&first_value(yaml)), expected);
    }

    #[rstest]
    #[case::leading_zero("a: 0644", true)]
    #[case::leading_zero_alike_in_both("a: 007", true)]
    #[case::octal_of_yaml_1_2("a: 0o17", true)]
    #[case::exponent_without_dot("a: 1e3", true)]
    #[case::number_of_both("a: 8080", false)]
    #[case::hex_of_both("a: 0x1F", false)]
    #[case::boolean_of_both("a: true", false)]
    // A string in YAML 1.2: no number or boolean that quotes would change.
    #[case::boolean_of_yaml_1_1("a: yes", false)]
    #[case::number_of_yaml_1_1("a: 1_000", false)]
    #[case::written_tag("a: !!int 0644", false)]
    #[case::quoted("a: \"0644\"", false)]
    fn is_ambiguous_number_or_boolean_in_a_yaml_1_2_document(
        #[case] yaml: &str,
        #[case] expected: bool,
    ) {
        assert_eq!(is_ambiguous_number_or_boolean(&first_value(yaml)), expected);
    }

    #[rstest]
    #[case::integer(ScalarValue::Int(Some(15)), Some("15"))]
    #[case::negative_integer(ScalarValue::Int(Some(-493)), Some("-493"))]
    #[case::least_integer(ScalarValue::Int(Some(i64::MIN)), Some("-9223372036854775808"))]
    #[case::greatest_integer(ScalarValue::Int(Some(i64::MAX)), Some("9223372036854775807"))]
    #[case::float(ScalarValue::Float(90.5), Some("90.5"))]
    #[case::whole_float(ScalarValue::Float(1000.0), Some("1000.0"))]
    #[case::negative_float(ScalarValue::Float(-0.25), Some("-0.25"))]
    // Rust writes an exponent, which YAML 1.1 reads as a string.
    #[case::large_float(ScalarValue::Float(1e20), None)]
    #[case::small_float(ScalarValue::Float(1e-7), None)]
    #[case::infinity(ScalarValue::Float(f64::INFINITY), None)]
    #[case::not_a_number(ScalarValue::Float(f64::NAN), None)]
    #[case::integer_without_a_value(ScalarValue::Int(None), None)]
    #[case::boolean(ScalarValue::Bool(true), None)]
    #[case::string(ScalarValue::Str, None)]
    fn decimal_spelling_cases(#[case] value: ScalarValue, #[case] expected: Option<&str>) {
        assert_eq!(decimal_spelling(value).as_deref(), expected);
    }

    #[rstest]
    #[case::boolean("true", ScalarValue::Bool(true), true)]
    #[case::other_boolean("false", ScalarValue::Bool(true), false)]
    #[case::boolean_of_yaml_1_1_only("yes", ScalarValue::Bool(true), false)]
    #[case::integer("15", ScalarValue::Int(Some(15)), true)]
    #[case::other_integer("16", ScalarValue::Int(Some(15)), false)]
    #[case::different_readings("0755", ScalarValue::Int(Some(755)), false)]
    #[case::number_of_yaml_1_2_only("0o17", ScalarValue::Int(Some(15)), false)]
    // An integer is no float for a schema.
    #[case::integer_for_a_float("1000", ScalarValue::Float(1000.0), false)]
    // A value that is not known equals nothing, not even itself.
    #[case::unknown(&"9".repeat(40), ScalarValue::Int(None), false)]
    #[case::infinity(".inf", ScalarValue::Float(f64::INFINITY), false)]
    fn reads_in_both_versions_as_cases(
        #[case] text: &str,
        #[case] target: ScalarValue,
        #[case] expected: bool,
    ) {
        assert_eq!(reads_in_both_versions_as(text, target), expected);
    }

    #[rstest]
    #[case::octal_looking("0755", Some(493), Some("0o755"))]
    #[case::many_zeros("000755", Some(493), Some("0o00755"))]
    // YAML 1.2 gives a sign to a decimal alone.
    #[case::signed("-0755", Some(-493), None)]
    #[case::no_leading_zero("755", Some(493), None)]
    #[case::another_number("0755", Some(492), None)]
    #[case::value_not_known("0755", None, None)]
    fn yaml12_octal_spelling_cases(
        #[case] text: &str,
        #[case] yaml11: Option<i64>,
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(
            yaml12_octal_spelling(text, ScalarValue::Int(yaml11)).as_deref(),
            expected
        );
    }

    #[rstest]
    #[case::octal_looking("0755", "755")]
    #[case::many_zeros("000755", "755")]
    #[case::negative("-007", "-7")]
    #[case::positive("+007", "7")]
    #[case::zeros_only("000", "0")]
    #[case::negative_zeros("-00", "0")]
    #[case::no_leading_zero("755", "755")]
    fn without_leading_zeros_cases(#[case] value: &str, #[case] expected: &str) {
        assert_eq!(without_leading_zeros(value), expected);
    }
}
