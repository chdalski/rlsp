// SPDX-License-Identifier: MIT

//! YAML 1.1 compatibility helpers.
//!
//! `rlsp_yaml_parser` resolves the tag of a scalar and gives its value.  This
//! module holds what the YAML 1.1 compatibility warnings ask about a text
//! (`is_yaml11_bool`, `yaml11_bool_canonical`, `is_yaml11_octal`) and about a
//! scalar with a leading zero (`yaml11_octal_readings`,
//! `is_leading_zero_number`).

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::schema::{resolve_scalar, scalar_value};
use rlsp_yaml_parser::{ResolvedTag, ScalarStyle, ScalarValue, Schema, Span};

/// Returns `true` if the value is a YAML 1.1 boolean form that is NOT a boolean in YAML 1.2.
///
/// The 16 forms: `yes`, `Yes`, `YES`, `no`, `No`, `NO`, `on`, `On`, `ON`,
/// `off`, `Off`, `OFF`, `y`, `Y`, `n`, `N`.
#[must_use]
pub fn is_yaml11_bool(value: &str) -> bool {
    matches!(
        value,
        "yes"
            | "Yes"
            | "YES"
            | "no"
            | "No"
            | "NO"
            | "on"
            | "On"
            | "ON"
            | "off"
            | "Off"
            | "OFF"
            | "y"
            | "Y"
            | "n"
            | "N"
    )
}

/// Returns `true` if the value is a C-style octal literal as parsed by YAML 1.1.
///
/// Matches strings that start with `0`, have length > 1, and contain only
/// digits `0`–`7`. The single character `"0"` is a valid YAML 1.2 integer and
/// is excluded.
#[must_use]
pub fn is_yaml11_octal(value: &str) -> bool {
    if value.len() <= 1 {
        return false;
    }
    let mut chars = value.chars();
    if chars.next() != Some('0') {
        return false;
    }
    chars.all(|c| matches!(c, '0'..='7'))
}

/// Map a YAML 1.1 boolean form to its canonical YAML 1.2 equivalent.
///
/// Returns `"true"` for the true-canonical forms (`yes`, `Yes`, `YES`, `on`,
/// `On`, `ON`, `y`, `Y`) and `"false"` for the false-canonical forms (`no`,
/// `No`, `NO`, `off`, `Off`, `OFF`, `n`, `N`).
///
/// The caller is responsible for ensuring `value` is a valid YAML 1.1 boolean
/// (i.e. `is_yaml11_bool(value)` returns `true`).
#[must_use]
pub fn yaml11_bool_canonical(value: &str) -> &'static str {
    match value {
        "yes" | "Yes" | "YES" | "on" | "On" | "ON" | "y" | "Y" => "true",
        _ => "false",
    }
}

/// The integer the Core schema reads in the scalar text `value`, or `None`
/// when it reads none or one whose value is not known.
fn core_integer(value: &str) -> Option<i64> {
    match scalar_value(Schema::Core, ResolvedTag::Int.as_str(), value) {
        Some(ScalarValue::Int(value)) => value,
        _ => None,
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

/// What the two YAML versions read in a scalar that YAML 1.1 takes for an
/// octal number.  A value is `None` when it does not fit an `i64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OctalReadings {
    /// The octal number YAML 1.1 reads.
    pub yaml11: Option<i64>,
    /// The decimal number YAML 1.2 reads.
    pub yaml12: Option<i64>,
}

/// The readings of `node` when it is a plain scalar without a written tag that
/// YAML 1.1 reads as an octal number and YAML 1.2 as another number.
///
/// `007` is 7 in both versions and gives `None`.
#[must_use]
pub fn yaml11_octal_readings(node: &Node<Span>) -> Option<OctalReadings> {
    let Node::Scalar { value, .. } = node else {
        return None;
    };
    if !is_plain_and_untagged(node) || !is_yaml11_octal(value) {
        return None;
    }
    let readings = OctalReadings {
        yaml11: core_integer(&yaml12_octal_spelling(value)?),
        yaml12: core_integer(value),
    };
    let same_value = readings.yaml11.is_some() && readings.yaml11 == readings.yaml12;
    (!same_value).then_some(readings)
}

/// The YAML 1.2 spelling (`0o755`) of the octal number that YAML 1.1 reads in
/// the scalar text `value` (`0755`), or `None` when `value` does not start
/// with the `0` of one.
#[must_use]
pub fn yaml12_octal_spelling(value: &str) -> Option<String> {
    value.strip_prefix('0').map(|digits| format!("0o{digits}"))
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

/// Whether `node` is a plain scalar without a written tag that the parser
/// reads as a number or a boolean: quotes would make it a string.
#[must_use]
pub fn is_unquoted_number_or_boolean(node: &Node<Span>) -> bool {
    let Node::Scalar { tag, .. } = node else {
        return false;
    };
    is_plain_and_untagged(node)
        && [ResolvedTag::Int, ResolvedTag::Float, ResolvedTag::Bool]
            .iter()
            .any(|typed| tag.as_deref() == Some(typed.as_str()))
}

/// Whether a string site explains `node`, a scalar of a document read with
/// `schema`, and offers to quote it, where a number or boolean of another
/// spelling gets the ordinary type error.
///
/// In a document read as YAML 1.2 that is a decimal integer with a leading
/// zero (`0644`).  In one read as YAML 1.1 it is that, and every plain scalar
/// without a written tag that YAML 1.1 reads as a number or a boolean and
/// YAML 1.2 as another type or value: `yes`, `0755`, `1_000`, `22:22`.
///
/// Reads the text once more, as YAML 1.2 reads it.
#[must_use]
pub fn is_explained_at_string_site(node: &Node<Span>, schema: Schema) -> bool {
    let Node::Scalar { value, tag, .. } = node else {
        return false;
    };
    if is_leading_zero_number(node) {
        return true;
    }
    if !matches!(schema, Schema::Yaml11) || !is_unquoted_number_or_boolean(node) {
        return false;
    }
    // A schema that resolves no tag for the text reads no number in it.
    let core_tag = resolve_scalar(Schema::Core, ScalarStyle::Plain, value, None)
        .ok()
        .flatten()
        .map_or(ResolvedTag::Str.as_str(), ResolvedTag::as_str);
    let Some(tag) = tag.as_deref() else {
        return false;
    };
    tag != core_tag
        || !same_value(
            scalar_value(schema, tag, value),
            scalar_value(Schema::Core, core_tag, value),
        )
}

/// Whether two readings of one text are the same value.  Not-a-number is the
/// same value as itself here, and a value that is not known is the same as
/// another that is not known.
fn same_value(a: Option<ScalarValue>, b: Option<ScalarValue>) -> bool {
    match (a, b) {
        (Some(ScalarValue::Float(a)), Some(ScalarValue::Float(b))) => {
            a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
        }
        (a, b) => a == b,
    }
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
    // The parser has matched the text as a decimal integer, so two bytes tell
    // a leading zero from `0`, `0o17` and `0x1F`.
    let digits = value.strip_prefix(['-', '+']).unwrap_or(value);
    is_plain_and_untagged(node)
        && tag.as_deref() == Some(ResolvedTag::Int.as_str())
        && matches!(digits.as_bytes(), [b'0', b'0'..=b'9', ..])
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::test_utils::parse_docs;

    /// The value of the first entry of the mapping `yaml`.
    fn first_value(yaml: &str) -> Node<Span> {
        let docs = parse_docs(yaml);
        let Node::Mapping { entries, .. } = &docs[0].root else {
            panic!("a mapping: {yaml}");
        };
        entries[0].1.clone()
    }

    // ── a scalar with a leading zero ──────────────────────────────────────────

    #[rstest]
    #[case::octal_looking("a: 0755", Some((Some(493), Some(755))))]
    #[case::many_zeros("a: 000755", Some((Some(493), Some(755))))]
    #[case::same_value_in_both_versions("a: 007", None)]
    #[case::zeros_only("a: 00", None)]
    #[case::not_octal_in_yaml11("a: 0899", None)]
    #[case::signed("a: -0755", None)]
    #[case::zero("a: 0", None)]
    #[case::yaml12_octal("a: 0o755", None)]
    #[case::quoted("a: \"0755\"", None)]
    #[case::written_int_tag("a: !!int 0755", None)]
    #[case::written_string_tag("a: !!str 0755", None)]
    #[case::sequence("a: [0755]", None)]
    fn yaml11_octal_readings_cases(
        #[case] yaml: &str,
        #[case] expected: Option<(Option<i64>, Option<i64>)>,
    ) {
        let readings = yaml11_octal_readings(&first_value(yaml));

        assert_eq!(readings.map(|r| (r.yaml11, r.yaml12)), expected);
    }

    #[test]
    fn yaml11_octal_readings_of_a_number_too_large_have_no_value() {
        let yaml = format!("a: 0{}", "7".repeat(40));

        assert_eq!(
            yaml11_octal_readings(&first_value(&yaml)),
            Some(OctalReadings {
                yaml11: None,
                yaml12: None
            })
        );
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

    #[rstest]
    #[case::octal_looking("0755", Some("0o755"))]
    #[case::many_zeros("000755", Some("0o00755"))]
    #[case::no_leading_zero("755", None)]
    #[case::signed("-0755", None)]
    fn yaml12_octal_spelling_cases(#[case] value: &str, #[case] expected: Option<&str>) {
        assert_eq!(yaml12_octal_spelling(value).as_deref(), expected);
    }

    // ── is_yaml11_bool ────────────────────────────────────────────────────────

    #[rstest]
    #[case::yes_lowercase("yes")]
    #[case::yes_titlecase("Yes")]
    #[case::yes_uppercase("YES")]
    #[case::no_lowercase("no")]
    #[case::no_titlecase("No")]
    #[case::no_uppercase("NO")]
    #[case::on_lowercase("on")]
    #[case::on_titlecase("On")]
    #[case::on_uppercase("ON")]
    #[case::off_lowercase("off")]
    #[case::off_titlecase("Off")]
    #[case::off_uppercase("OFF")]
    #[case::y_lowercase("y")]
    #[case::y_uppercase("Y")]
    #[case::n_lowercase("n")]
    #[case::n_uppercase("N")]
    fn is_yaml11_bool_returns_true(#[case] input: &str) {
        assert!(is_yaml11_bool(input));
    }

    #[rstest]
    #[case::yaml12_true_lowercase("true")]
    #[case::yaml12_true_titlecase("True")]
    #[case::yaml12_true_uppercase("TRUE")]
    #[case::yaml12_false_lowercase("false")]
    #[case::yaml12_false_titlecase("False")]
    #[case::yaml12_false_uppercase("FALSE")]
    #[case::empty("")]
    #[case::mixed_case_yes("yEs")]
    #[case::mixed_case_no("nO")]
    #[case::prefix_yes("yess")]
    #[case::suffix_no("noo")]
    #[case::space_padded(" yes")]
    #[case::number_zero("0")]
    #[case::number_one("1")]
    fn is_yaml11_bool_returns_false(#[case] input: &str) {
        assert!(!is_yaml11_bool(input));
    }

    // ── is_yaml11_octal ───────────────────────────────────────────────────────

    #[rstest]
    #[case::two_digits_leading_zero("01")]
    #[case::three_digits("007")]
    #[case::max_octal_digit("077")]
    #[case::longer_value("0755")]
    #[case::larger_value("01234567")]
    fn is_yaml11_octal_returns_true(#[case] input: &str) {
        assert!(is_yaml11_octal(input));
    }

    #[rstest]
    #[case::zero_alone("0")]
    #[case::yaml12_octal("0o17")]
    #[case::decimal_no_leading_zero("42")]
    #[case::has_digit_eight("08")]
    #[case::has_digit_nine("09")]
    #[case::leading_zero_with_alpha("0x10")]
    #[case::signed_octal("-07")]
    #[case::empty("")]
    #[case::just_letters("abc")]
    #[case::embedded_space("0 7")]
    #[case::leading_whitespace(" 07")]
    fn is_yaml11_octal_returns_false(#[case] input: &str) {
        assert!(!is_yaml11_octal(input));
    }

    // ── yaml11_bool_canonical ─────────────────────────────────────────────────

    #[rstest]
    #[case::yes_lowercase("yes")]
    #[case::yes_titlecase("Yes")]
    #[case::yes_uppercase("YES")]
    #[case::on_lowercase("on")]
    #[case::on_titlecase("On")]
    #[case::on_uppercase("ON")]
    #[case::y_lowercase("y")]
    #[case::y_uppercase("Y")]
    fn yaml11_bool_canonical_returns_true(#[case] input: &str) {
        assert_eq!(yaml11_bool_canonical(input), "true");
    }

    #[rstest]
    #[case::no_lowercase("no")]
    #[case::no_titlecase("No")]
    #[case::no_uppercase("NO")]
    #[case::off_lowercase("off")]
    #[case::off_titlecase("Off")]
    #[case::off_uppercase("OFF")]
    #[case::n_lowercase("n")]
    #[case::n_uppercase("N")]
    fn yaml11_bool_canonical_returns_false(#[case] input: &str) {
        assert_eq!(yaml11_bool_canonical(input), "false");
    }
}
