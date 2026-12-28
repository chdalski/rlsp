// SPDX-License-Identifier: MIT

use rlsp_yaml_parser::node::{Document, Node};
use rlsp_yaml_parser::{LineIndex, ScalarValue, Span};
use tower_lsp::lsp_types::{Diagnostic, DiagnosticSeverity, NumberOrString, Position, Range};

use crate::schema::path::{
    LookupBudget, SchemaPathSegment, names_key_within, resolve_schema_path_within,
};
use crate::schema::pattern::WORK_PER_STEP;
use crate::schema::{JsonSchema, ParsedSchema};
use crate::server::YamlVersion;
use crate::version_readings::{
    Difference, decimal_spelling, diverging, number_text, without_leading_zeros,
    yaml12_octal_spelling,
};

use super::truncate_name;

/// Steps the lookups of one run of [`validate_yaml11_compat`] may spend, for
/// all documents of a file together.
///
/// The document and its schema both come from outside, and the validator
/// looks up once for each mapping that has a key with a hint, on every change
/// of the document. The size is the work worth about 180 ms, at the step of
/// `KEY_FALLBACK_STEP_ALLOWANCE` in `src/schema/path.rs`; a mapping of an
/// ordinary file costs a few steps.
const LOOKUP_STEPS: usize = 1_000_000;

/// Validate YAML 1.1 compatibility for plain scalars.
///
/// Returns a hint for each plain scalar without a written tag that YAML 1.1
/// reads differently from YAML 1.2 ([`diverging`]), in a document read as
/// YAML 1.2:
/// - a boolean in YAML 1.1 only (`yes`, `off`, `n`) → `yaml11Boolean` WARNING
/// - a number in both versions with different values (`0755`: 493 in YAML
///   1.1, 755 in YAML 1.2) → `yaml11Octal` INFORMATION
/// - a number in exactly one version (`1_000`, `22:22`, `0o17`, `1e3`) →
///   `yaml11Number` INFORMATION, where a spelling exists that both versions
///   read as YAML 1.2 reads this one
///
/// A quoted scalar is a string in both versions, and a written tag fixes the
/// type in both: neither gets a hint. Nor does a key that `named`, the schema
/// of the file, names at its place ([`names_key_within`]): the schema says
/// what was meant. The lookups work within [`LOOKUP_STEPS`]; a key whose
/// lookup they do not cover keeps its hint.
///
/// Walks the whole tree, so its stack use follows the nesting depth, which the
/// loader bounds. Pass documents from a nesting-limited, non-`Resolved` load.
/// Each scalar is read once more under each version, in time linear in its
/// length.
#[must_use]
pub fn validate_yaml11_compat(
    docs: &[Document<Span>],
    named: Option<&ParsedSchema>,
) -> Vec<Diagnostic> {
    hints(docs, named, &LookupBudget::new(LOOKUP_STEPS))
}

/// [`validate_yaml11_compat`] with the lookups paid from `budget`.
fn hints(
    docs: &[Document<Span>],
    named: Option<&ParsedSchema>,
    budget: &LookupBudget,
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    // A hint about the other version is for a document read as YAML 1.2.
    for doc in docs
        .iter()
        .filter(|doc| YamlVersion::of(doc) == YamlVersion::V1_2)
    {
        let mut walk = Walk {
            named: named.map(|schema| (schema, budget)),
            idx: doc.line_index(),
            diagnostics: &mut diagnostics,
        };
        walk.collect(&doc.root, Place::Value, At::Root);
    }
    diagnostics
}

/// Where a scalar stands: the hint names only the ways out that its quick
/// fixes offer there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// A key of a mapping.
    Key,
    /// Anywhere else.
    Value,
}

/// Where a node stands in its document, for the path that leads to its
/// schema. It refers to the place above it, so the walk copies no key text
/// on its way down.
#[derive(Clone, Copy)]
enum At<'a> {
    /// The root of a document.
    Root,
    /// The value of the key `name`, or the item `index`, of the node at `parent`.
    Below {
        parent: &'a Self,
        segment: Segment<'a>,
    },
    /// Inside a key, or in the value of a key that has no name: a
    /// collection or an alias. No path leads there, so no schema names a key.
    NoPath,
}

#[derive(Clone, Copy)]
enum Segment<'a> {
    Key(&'a str),
    Item(usize),
}

impl At<'_> {
    /// The path from the root of the document to this place, paid for from
    /// `budget` before it is built. `None` where no path leads, and when the
    /// payment is refused.
    fn path(&self, budget: &LookupBudget) -> Option<Vec<SchemaPathSegment>> {
        let mut segments = 0_usize;
        let mut key_bytes = 0_usize;
        let mut at = self;
        loop {
            match at {
                At::Root => break,
                At::NoPath => return None,
                At::Below { parent, segment } => {
                    segments += 1;
                    if let Segment::Key(name) = segment {
                        key_bytes = key_bytes.saturating_add(name.len());
                    }
                    at = parent;
                }
            }
        }
        if !budget.spend(segments.saturating_add(key_bytes / WORK_PER_STEP)) {
            return None;
        }
        let mut path = Vec::with_capacity(segments);
        let mut at = self;
        while let At::Below { parent, segment } = at {
            path.push(match segment {
                Segment::Key(name) => SchemaPathSegment::Key((*name).to_string()),
                Segment::Item(index) => SchemaPathSegment::Item(*index),
            });
            at = parent;
        }
        path.reverse();
        Some(path)
    }
}

/// The schema of a mapping, looked up when its first key with a hint asks.
enum MappingSchema<'s> {
    NotAsked,
    /// `None`: no schema applies to the mapping, or the lookup did not end.
    Asked(Option<&'s JsonSchema>),
}

/// One walk of a document's tree.
struct Walk<'d, 's> {
    /// The schema of the file and the budget of its lookups, when keys
    /// follow a schema.
    named: Option<(&'s ParsedSchema, &'s LookupBudget)>,
    idx: &'d LineIndex,
    diagnostics: &'d mut Vec<Diagnostic>,
}

impl<'s> Walk<'_, 's> {
    /// Recursively walk a YAML node and emit diagnostics for YAML 1.1 compatibility issues.
    fn collect(&mut self, node: &Node<Span>, place: Place, at: At<'_>) {
        match node {
            Node::Scalar { .. } => {
                if let Some(diagnostic) = self.hint_on(node, place) {
                    self.diagnostics.push(diagnostic);
                }
            }
            Node::Mapping { entries, .. } => {
                let mut schema = MappingSchema::NotAsked;
                for (key, value) in entries {
                    let below = match key {
                        Node::Scalar { value: name, .. } => {
                            if let Some(diagnostic) = self.hint_on(key, Place::Key)
                                && !self.names(&mut schema, at, name)
                            {
                                self.diagnostics.push(diagnostic);
                            }
                            At::Below {
                                parent: &at,
                                segment: Segment::Key(name),
                            }
                        }
                        Node::Mapping { .. } | Node::Sequence { .. } => {
                            self.collect(key, Place::Key, At::NoPath);
                            At::NoPath
                        }
                        Node::Alias { .. } => At::NoPath,
                    };
                    self.collect(value, Place::Value, below);
                }
            }
            Node::Sequence { items, .. } => {
                for (index, item) in items.iter().enumerate() {
                    let below = match at {
                        At::NoPath => At::NoPath,
                        At::Root | At::Below { .. } => At::Below {
                            parent: &at,
                            segment: Segment::Item(index),
                        },
                    };
                    self.collect(item, Place::Value, below);
                }
            }
            Node::Alias { .. } => {}
        }
    }

    /// Whether the schema of the mapping at `at` names its key `name`.
    /// `false` when that is not known: the lookups ended at their budget.
    fn names(&self, schema: &mut MappingSchema<'s>, at: At<'_>, name: &str) -> bool {
        let Some((parsed, budget)) = self.named else {
            return false;
        };
        if budget.is_spent() {
            return false;
        }
        if matches!(schema, MappingSchema::NotAsked) {
            *schema =
                MappingSchema::Asked(at.path(budget).and_then(|path| {
                    resolve_schema_path_within(parsed, &parsed.root, &path, budget)
                }));
        }
        let MappingSchema::Asked(Some(mapping_schema)) = schema else {
            return false;
        };
        names_key_within(parsed, mapping_schema, name, Some(budget)) == Some(true)
    }

    /// The hint for the scalar `node` at `place`, if it gets one.
    fn hint_on(&self, node: &Node<Span>, place: Place) -> Option<Diagnostic> {
        let Node::Scalar { value, loc, .. } = node else {
            return None;
        };
        let (severity, code, message) =
            diverging(node).and_then(|difference| hint(value, difference, place))?;
        let (start_line_1based, start_col) = self.idx.line_column(loc.start);
        let (_, end_col) = self.idx.line_column(loc.end);
        let start_line = start_line_1based.saturating_sub(1);
        Some(Diagnostic {
            range: Range::new(
                Position::new(start_line, start_col),
                Position::new(start_line, end_col),
            ),
            severity: Some(severity),
            code: Some(NumberOrString::String(code.to_string())),
            message,
            source: Some("rlsp-yaml".to_string()),
            ..Diagnostic::default()
        })
    }
}

/// The hint for the scalar text `value` at `place`, whose readings differ by
/// `difference`: its severity, code and message.  `None` where a number of
/// YAML 1.2 has no spelling that both versions read as that number: the hint
/// would name no way out.
fn hint(
    value: &str,
    difference: Difference,
    place: Place,
) -> Option<(DiagnosticSeverity, &'static str, String)> {
    let shown = truncate_name(value);
    match difference {
        Difference::BooleanInYaml11(boolean) => {
            // The boolean in place of a key is another key, not this one.
            let way_out = match place {
                Place::Key => format!("Quote it (\"{shown}\") to keep the text."),
                Place::Value => format!("Quote it (\"{shown}\") or use {boolean}."),
            };
            Some((
                DiagnosticSeverity::WARNING,
                "yaml11Boolean",
                format!(
                    "\"{shown}\" is a boolean in YAML 1.1 but a string in YAML 1.2. \
                     Most tools use 1.1 parsers and will interpret this as {boolean}. \
                     {way_out}"
                ),
            ))
        }
        Difference::NumberInBoth { yaml12, yaml11 } => Some((
            DiagnosticSeverity::INFORMATION,
            "yaml11Octal",
            octal_message(value, yaml12, yaml11, place),
        )),
        Difference::NumberInOne {
            version: YamlVersion::V1_1,
            value: number,
        } => Some((
            DiagnosticSeverity::INFORMATION,
            "yaml11Number",
            format!(
                "\"{shown}\" is the number{} in YAML 1.1 and text in YAML 1.2. \
                 Quote it to keep the text in both versions.",
                spaced(number),
            ),
        )),
        Difference::NumberInOne {
            version: YamlVersion::V1_2,
            value: number,
        } => decimal_spelling(number).map(|decimal| {
            (
                DiagnosticSeverity::INFORMATION,
                "yaml11Number",
                format!(
                    "\"{shown}\" is the number{} in YAML 1.2 and text in YAML 1.1. \
                     Write {decimal} for the number in both versions.",
                    spaced(number),
                ),
            )
        }),
    }
}

/// The number `value` with a blank before it, or nothing when its value is
/// not known.
fn spaced(value: ScalarValue) -> String {
    number_text(value).map_or_else(String::new, |number| format!(" {number}"))
}

/// The message of the `yaml11Octal` hint: what each version reads in the
/// scalar text `value`, and the spelling for each thing the author may have
/// meant.  It names a spelling only where the quick fix writes it: for a key
/// not the octal spelling of YAML 1.2, which YAML 1.1 reads as text.
fn octal_message(value: &str, yaml12: ScalarValue, yaml11: ScalarValue, place: Place) -> String {
    let octal = yaml12_octal_spelling(value, yaml11)
        .filter(|_| place == Place::Value)
        .map(|octal| format!("{} for the octal number in YAML 1.2", truncate_name(&octal)));
    let decimal = number_text(yaml12).map(|_| {
        format!(
            "{} for the decimal number",
            truncate_name(&without_leading_zeros(value))
        )
    });
    let ways = match (octal, decimal) {
        (Some(octal), Some(decimal)) => {
            format!("Write {octal}, {decimal}, or quote it for the text.")
        }
        (Some(way), None) | (None, Some(way)) => format!("Write {way}, or quote it for the text."),
        (None, None) => "Quote it for the text.".to_string(),
    };
    format!(
        "\"{}\" is the octal number{} in YAML 1.1 and the decimal number{} in YAML 1.2. {ways}",
        truncate_name(value),
        spaced(yaml11),
        spaced(yaml12),
    )
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use tower_lsp::lsp_types::{DiagnosticSeverity, NumberOrString};

    use super::*;
    use crate::schema::parse_schema;
    use crate::test_utils::{
        assert_loads, nested_flow, parse_docs, parse_docs_as, staircase, text_of,
    };
    use crate::validation::ValidationSettings;
    use serde_json::json;

    fn parse_yaml11(text: &str) -> Vec<Diagnostic> {
        let docs = parse_docs(text);
        validate_yaml11_compat(&docs, None)
    }

    #[test]
    fn yaml11_bool_plain_yes_emits_warning() {
        let result = parse_yaml11("value: yes\n");

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String("yaml11Boolean".to_string()))
        );
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::WARNING));
        let msg = &result[0].message;
        assert!(msg.contains("yes"), "message should contain the value");
        assert!(
            msg.contains("true"),
            "message should mention canonical form (yes → true)"
        );
    }

    #[rstest]
    #[case::yes_lowercase("yes")]
    #[case::yes_titlecase("Yes")]
    #[case::yes_uppercase("YES")]
    #[case::on_lowercase("on")]
    #[case::on_titlecase("On")]
    #[case::on_uppercase("ON")]
    #[case::y_lowercase("y")]
    #[case::y_uppercase("Y")]
    fn yaml11_bool_all_true_forms_emit_warning(#[case] value: &str) {
        let text = format!("k: {value}\n");
        let result = parse_yaml11(&text);

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String("yaml11Boolean".to_string()))
        );
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::WARNING));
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
    fn yaml11_bool_all_false_forms_emit_warning(#[case] value: &str) {
        let text = format!("k: {value}\n");
        let result = parse_yaml11(&text);

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String("yaml11Boolean".to_string()))
        );
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::WARNING));
    }

    #[test]
    fn yaml11_bool_quoted_double_no_diagnostic() {
        let result = parse_yaml11("value: \"yes\"\n");

        assert!(result.is_empty());
    }

    #[test]
    fn yaml11_bool_quoted_single_no_diagnostic() {
        let result = parse_yaml11("value: 'yes'\n");

        assert!(result.is_empty());
    }

    #[test]
    fn yaml11_bool_as_mapping_key_emits_diagnostic() {
        // Keys are Node::Scalar too — all plain scalars are walked.
        let result = parse_yaml11("yes: value\n");

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String("yaml11Boolean".to_string()))
        );
    }

    #[test]
    fn yaml11_bool_yaml12_true_no_diagnostic() {
        let result = parse_yaml11("value: true\n");

        assert!(result.is_empty());
    }

    #[test]
    fn yaml11_bool_multiple_in_one_document() {
        let result = parse_yaml11("a: yes\nb: no\nc: on\n");

        assert_eq!(result.len(), 3);
        assert!(
            result
                .iter()
                .all(|d| d.code == Some(NumberOrString::String("yaml11Boolean".to_string())))
        );
        assert!(
            result
                .iter()
                .all(|d| d.severity == Some(DiagnosticSeverity::WARNING))
        );
    }

    #[test]
    fn yaml11_bool_diagnostic_message_canonical_true() {
        let result = parse_yaml11("value: yes\n");

        assert_eq!(result.len(), 1);
        let msg = &result[0].message;
        assert!(msg.contains("yes"), "message should include the value");
        assert!(
            msg.contains("true"),
            "message should include canonical YAML 1.2 form"
        );
        assert!(
            msg.contains("\"yes\""),
            "message should suggest quoting as \"yes\""
        );
    }

    #[test]
    fn yaml11_bool_diagnostic_message_canonical_false() {
        let result = parse_yaml11("value: no\n");

        assert_eq!(result.len(), 1);
        let msg = &result[0].message;
        assert!(msg.contains("no"), "message should include the value");
        assert!(
            msg.contains("false"),
            "message should include canonical YAML 1.2 form"
        );
        assert!(
            msg.contains("\"no\""),
            "message should suggest quoting as \"no\""
        );
    }

    #[test]
    fn yaml11_octal_plain_emits_information() {
        let result = parse_yaml11("mode: 0755\n");

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String("yaml11Octal".to_string()))
        );
        assert_eq!(result[0].severity, Some(DiagnosticSeverity::INFORMATION));
    }

    #[test]
    fn yaml11_octal_single_zero_no_diagnostic() {
        let result = parse_yaml11("count: 0\n");

        assert!(result.is_empty());
    }

    #[test]
    fn yaml11_octal_quoted_double_no_diagnostic() {
        let result = parse_yaml11("mode: \"0755\"\n");

        assert!(result.is_empty());
    }

    // "Diagnostics" in `rlsp-yaml/AGENTS.md`: the hint says what each version
    // reads.
    #[test]
    fn yaml11_octal_message_says_what_each_version_reads() {
        let result = parse_yaml11("mode: 0755\n");

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].message,
            "\"0755\" is the octal number 493 in YAML 1.1 and the decimal number 755 in \
             YAML 1.2. Write 0o755 for the octal number in YAML 1.2, 755 for the decimal \
             number, or quote it for the text."
        );
    }

    // Rule 5 of "The Type of a Scalar": a hint about the other version needs
    // the versions to disagree.
    #[rstest]
    #[case::seven("file: 007\n")]
    #[case::zero("file: 00\n")]
    fn a_leading_zero_number_both_versions_read_alike_gets_no_hint(#[case] text: &str) {
        assert_eq!(parse_yaml11(text), []);
    }

    /// The severity, code and message of each hint for `yaml`.
    fn hints(yaml: &str) -> Vec<(Option<DiagnosticSeverity>, String, String)> {
        parse_yaml11(yaml)
            .into_iter()
            .map(|d| {
                let Some(NumberOrString::String(code)) = d.code else {
                    panic!("a code expected");
                };
                (d.severity, code, d.message)
            })
            .collect()
    }

    // The YAML 1.1 type pages for int and float: digits may hold `_`, `0b`
    // starts a binary number, and `:` separates base 60 digits.  YAML 1.2
    // reads text in each.
    #[rstest]
    #[case::underscores("1_000", "1000")]
    #[case::binary("0b101", "5")]
    #[case::base_60("22:22", "1342")]
    #[case::base_60_float("1:30.5", "90.5")]
    #[case::negative("-1_000", "-1000")]
    fn a_number_of_yaml_1_1_alone_gets_the_number_hint(#[case] value: &str, #[case] read: &str) {
        assert_eq!(
            hints(&format!("a: {value}\n")),
            [(
                Some(DiagnosticSeverity::INFORMATION),
                "yaml11Number".to_string(),
                format!(
                    "\"{value}\" is the number {read} in YAML 1.1 and text in YAML 1.2. \
                     Quote it to keep the text in both versions."
                ),
            )]
        );
    }

    // YAML 1.2.2 section 10.3.2: `0o` starts an octal number, and a float
    // needs no dot before its exponent.  `0899` has no octal digits, so YAML
    // 1.1 reads text in it.
    #[rstest]
    #[case::octal_of_yaml_1_2("0o17", "15", "15")]
    #[case::exponent_without_dot("1e3", "1000.0", "1000.0")]
    #[case::no_octal_digits("0899", "899", "899")]
    fn a_number_of_yaml_1_2_alone_gets_the_number_hint(
        #[case] value: &str,
        #[case] read: &str,
        #[case] decimal: &str,
    ) {
        assert_eq!(
            hints(&format!("a: {value}\n")),
            [(
                Some(DiagnosticSeverity::INFORMATION),
                "yaml11Number".to_string(),
                format!(
                    "\"{value}\" is the number {read} in YAML 1.2 and text in YAML 1.1. \
                     Write {decimal} for the number in both versions."
                ),
            )]
        );
    }

    // "Diagnostics" in `rlsp-yaml/AGENTS.md`: a hint brings a quick fix.  These
    // numbers of YAML 1.2 have no spelling that YAML 1.1 reads as the number.
    #[rstest]
    #[case::float_that_needs_an_exponent("a: 1e20\n")]
    #[case::float_too_large("a: 1e400\n")]
    fn a_number_of_yaml_1_2_without_a_spelling_for_both_versions_gets_no_hint(#[case] yaml: &str) {
        assert_eq!(parse_yaml11(yaml), []);
    }

    #[test]
    fn a_number_of_yaml_1_1_without_a_value_is_named_without_one() {
        assert_eq!(
            hints("a: 0b_\n"),
            [(
                Some(DiagnosticSeverity::INFORMATION),
                "yaml11Number".to_string(),
                "\"0b_\" is the number in YAML 1.1 and text in YAML 1.2. \
                 Quote it to keep the text in both versions."
                    .to_string(),
            )]
        );
    }

    #[test]
    fn a_signed_octal_gets_the_octal_hint_without_an_octal_spelling() {
        assert_eq!(
            hints("a: -0755\n"),
            [(
                Some(DiagnosticSeverity::INFORMATION),
                "yaml11Octal".to_string(),
                "\"-0755\" is the octal number -493 in YAML 1.1 and the decimal number -755 in \
                 YAML 1.2. Write -755 for the decimal number, or quote it for the text."
                    .to_string(),
            )]
        );
    }

    // Both versions read these alike; a date is a string for both here.
    #[rstest]
    #[case::integer("a: 8080\n")]
    #[case::hex("a: 0x1F\n")]
    #[case::float("a: 1.5\n")]
    #[case::infinity("a: .inf\n")]
    #[case::boolean("a: true\n")]
    #[case::null("a: ~\n")]
    #[case::date("a: 2001-12-14\n")]
    #[case::word("a: push\n")]
    fn a_scalar_both_versions_read_alike_gets_no_hint(#[case] yaml: &str) {
        assert_eq!(parse_yaml11(yaml), []);
    }

    #[test]
    fn the_number_hint_of_a_long_scalar_ends_with_a_short_message() {
        // A character of more than one byte stands before the scalar.
        for value in [
            format!("1_{}", "0".repeat(1_000_000)),
            format!("0b{}", "1".repeat(1_000_000)),
            format!("0o{}", "7".repeat(1_000_000)),
            format!("1{}", ":22".repeat(300_000)),
            format!("1_0.{}", "5".repeat(1_000_000)),
        ] {
            let result = parse_yaml11(&format!("名: {value}\n"));

            assert!(result.len() <= 1, "{}", result.len());
            assert!(
                result.iter().all(|d| d.message.len() < 600),
                "{:?}",
                result.iter().map(|d| d.message.len()).collect::<Vec<_>>()
            );
        }
    }

    // Rule 1 of "The Type of a Scalar": a written tag fixes the type, and no
    // hint about the other version applies to it.
    #[rstest]
    #[case::int_tag("mode: !!int 0755\n")]
    #[case::string_tag("mode: !!str 0755\n")]
    #[case::local_tag("mode: !mode 0755\n")]
    #[case::string_tag_on_a_boolean("flag: !!str yes\n")]
    #[case::local_tag_on_a_boolean("flag: !mytag yes\n")]
    #[case::tag_and_anchor_on_a_boolean("flag: &a !mytag yes\n")]
    #[case::string_tag_on_a_number("size: !!str 1_000\n")]
    #[case::int_tag_on_a_number("size: !!int 0o17\n")]
    #[case::local_tag_on_a_number("at: !time 22:22\n")]
    #[case::tag_on_a_key("!!str yes: 1\n")]
    fn a_scalar_with_a_written_tag_gets_no_hint(#[case] text: &str) {
        assert_eq!(parse_yaml11(text), []);
    }

    #[test]
    fn an_octal_too_long_for_a_value_is_named_without_one() {
        let digits = "7".repeat(40);
        let result = parse_yaml11(&format!("mode: 0{digits}\n"));

        assert_eq!(result.len(), 1);
        assert!(
            result[0].message.ends_with(
                "is the octal number in YAML 1.1 and the decimal number in YAML 1.2. \
                     Quote it for the text."
            ),
            "{}",
            result[0].message
        );
    }

    #[test]
    fn the_octal_message_shortens_a_long_text() {
        let result = parse_yaml11(&format!("mode: 0{}\n", "7".repeat(5000)));

        assert_eq!(result.len(), 1);
        assert!(result[0].message.len() < 600, "{}", result[0].message.len());
    }

    #[test]
    fn yaml11_bool_and_octal_in_same_document() {
        let result = parse_yaml11("flag: yes\nmode: 0755\n");

        assert_eq!(result.len(), 2);
        let codes: Vec<_> = result.iter().map(|d| d.code.as_ref().unwrap()).collect();
        assert!(
            codes
                .iter()
                .any(|c| *c == &NumberOrString::String("yaml11Boolean".to_string()))
        );
        assert!(
            codes
                .iter()
                .any(|c| *c == &NumberOrString::String("yaml11Octal".to_string()))
        );
    }

    #[test]
    fn yaml11_empty_document_no_diagnostics() {
        let result = parse_yaml11("");

        assert!(result.is_empty());
    }

    #[test]
    fn yaml11_in_nested_mapping() {
        let result = parse_yaml11("outer:\n  inner: yes\n");

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String("yaml11Boolean".to_string()))
        );
    }

    #[test]
    fn yaml11_in_sequence() {
        let result = parse_yaml11("items:\n  - yes\n  - no\n");

        assert_eq!(result.len(), 2);
        assert!(
            result
                .iter()
                .all(|d| d.code == Some(NumberOrString::String("yaml11Boolean".to_string())))
        );
    }

    // ---- A document read as YAML 1.1 gets no hint about YAML 1.1 ----

    #[test]
    fn a_document_read_as_yaml_1_1_gets_no_hint() {
        let text = "%YAML 1.1\n---\na: yes\nb: 0755\n...\n%YAML 1.2\n---\na: yes\nb: 0755\n";
        let docs = parse_docs_as(text, YamlVersion::V1_2);

        let lines: Vec<u32> = validate_yaml11_compat(&docs, None)
            .iter()
            .map(|d| d.range.start.line)
            .collect();

        // The hints are for the second document alone.
        assert_eq!(lines, [7, 8]);
    }

    #[test]
    fn a_yaml_1_2_document_in_a_file_of_yaml_1_1_gets_its_hints() {
        let text = "a: yes\n...\n%YAML 1.2\n---\na: yes\n";
        let docs = parse_docs_as(text, YamlVersion::V1_1);

        let lines: Vec<u32> = validate_yaml11_compat(&docs, None)
            .iter()
            .map(|d| d.range.start.line)
            .collect();

        assert_eq!(lines, [4]);
    }

    // ---- Validators that read no scalar type ----
    //
    // The flow-style validator looks at styles: what the YAML version of a
    // document reads in a scalar does not change its diagnostics.

    #[test]
    fn validators_that_read_no_type_ignore_yaml_1_1_words() {
        let text_with_v1_1_keywords = "on: push\nyes: true\n";
        let text_plain = "push_trigger: push\nenabled: true\n";
        let default_settings = ValidationSettings::default();

        // validate_flow_style: no flow collections in either text.
        assert_eq!(
            crate::validation::validators::validate_flow_style(
                &rlsp_yaml_parser::load(text_with_v1_1_keywords).unwrap_or_default(),
                &default_settings,
            )
            .len(),
            crate::validation::validators::validate_flow_style(
                &rlsp_yaml_parser::load(text_plain).unwrap_or_default(),
                &default_settings,
            )
            .len(),
            "flow-style diagnostics must not differ based on v1.1 keyword presence"
        );
    }

    // ---- YAML 1.1 Compatibility Validator: Nesting Depth ----
    //
    // The validator reads whole documents: a scalar is checked wherever it
    // sits.  `d` is the number of collections around the node.

    fn yaml11_diagnostics(yaml: &str) -> Vec<Diagnostic> {
        assert_loads(yaml);
        validate_yaml11_compat(&parse_docs(yaml), None)
    }

    #[rstest]
    #[case::boolean("yes", "yaml11Boolean")]
    #[case::octal("0755", "yaml11Octal")]
    fn a_yaml11_scalar_at_any_depth_is_reported(
        #[case] value: &str,
        #[case] code: &str,
        #[values(0, 99, 100, 101, 255)] d: usize,
    ) {
        let yaml = format!("a: {}\n", nested_flow(d, value));
        let result = yaml11_diagnostics(&yaml);

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String(code.to_string()))
        );
        assert_eq!(result[0].range.start.line, 0);
        assert_eq!(
            result[0].range.start.character,
            u32::try_from(3 + d).unwrap()
        );
        assert_eq!(text_of(&yaml, result[0].range), value);
    }

    fn yes_in_flow(d: usize) -> String {
        format!("a: {}\n", nested_flow(d, "yes"))
    }

    fn yes_as_block_mapping_value(d: usize) -> String {
        format!("{}{}k: yes\n", staircase(d, "k:"), "  ".repeat(d))
    }

    fn yes_as_block_mapping_key(d: usize) -> String {
        format!("{}{}yes: 1\n", staircase(d, "k:"), "  ".repeat(d))
    }

    fn yes_in_block_sequence(d: usize) -> String {
        format!("{}{}- yes\n", staircase(d, "-"), "  ".repeat(d))
    }

    #[rstest]
    #[case::flow_sequences(yes_in_flow)]
    #[case::block_mapping_value(yes_as_block_mapping_value)]
    #[case::block_mapping_key(yes_as_block_mapping_key)]
    #[case::block_sequences(yes_in_block_sequence)]
    fn a_yaml11_scalar_is_reported_in_each_nesting_form(
        #[case] build: fn(usize) -> String,
        #[values(101, 200)] d: usize,
    ) {
        let result = yaml11_diagnostics(&build(d));

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].code,
            Some(NumberOrString::String("yaml11Boolean".to_string()))
        );
    }

    // ---- keys a schema names, within the budget of the lookups ----

    /// The lines of the hints of `text` under `schema`, with `steps` for the
    /// lookups.
    fn hint_lines(schema: &serde_json::Value, text: &str, steps: usize) -> Vec<u32> {
        let parsed = parse_schema(schema).expect("test schema");
        super::hints(&parse_docs(text), Some(&parsed), &LookupBudget::new(steps))
            .iter()
            .map(|d| d.range.start.line)
            .collect()
    }

    // Each key costs one step here: the root's schema is visited once for it.
    #[rstest]
    #[case::one_above(2, vec![2, 3])]
    #[case::one_below_the_last_key(3, vec![3])]
    #[case::at_the_budget(4, vec![])]
    fn a_key_the_budget_does_not_cover_keeps_its_hint_and_so_does_every_later_one(
        #[case] steps: usize,
        #[case] expected: Vec<u32>,
    ) {
        let schema = json!({"properties": {"on": {}, "off": {}, "yes": {}, "no": {}}});

        let lines = hint_lines(&schema, "on: 1\noff: 2\nyes: 3\nno: 4\n", steps);

        assert_eq!(lines, expected);
    }

    #[rstest]
    #[case::covers_one_document(1, vec![2])]
    #[case::covers_both(2, vec![])]
    fn the_documents_of_a_file_share_the_budget(#[case] steps: usize, #[case] expected: Vec<u32>) {
        let schema = json!({"properties": {"on": {}}});

        assert_eq!(hint_lines(&schema, "on: 1\n---\non: 2\n", steps), expected);
    }

    // The mapping under `a` costs its path (one segment), the step into `a`,
    // and one visit; so does the mapping under `b`.
    #[rstest]
    #[case::covers_one_mapping(3, vec![3])]
    #[case::one_below_both(5, vec![3])]
    #[case::covers_both(6, vec![])]
    fn the_mappings_of_a_document_share_the_budget(
        #[case] steps: usize,
        #[case] expected: Vec<u32>,
    ) {
        let named = json!({"properties": {"on": {}}});
        let schema = json!({"properties": {"a": named, "b": named}});

        let lines = hint_lines(&schema, "a:\n  on: 1\nb:\n  on: 2\n", steps);

        assert_eq!(lines, expected);
    }

    // The branch that names the key comes after the cut: a walk that did not
    // end names nothing.
    #[rstest]
    #[case::one_below(6, vec![0])]
    #[case::at_the_cost(7, vec![])]
    fn a_lookup_that_ends_before_the_branch_that_names_the_key_keeps_the_hint(
        #[case] steps: usize,
        #[case] expected: Vec<u32>,
    ) {
        let schema = json!({"allOf": [{}, {}, {"properties": {"on": {}}}]});

        assert_eq!(hint_lines(&schema, "on: 1\n", steps), expected);
    }

    // The path to a mapping is paid for before it is built: a segment each,
    // and the text of the keys.
    #[rstest]
    #[case::one_below(12, vec![1])]
    #[case::at_the_cost(13, vec![])]
    fn the_path_to_a_mapping_costs_the_text_of_its_keys(
        #[case] steps: usize,
        #[case] expected: Vec<u32>,
    ) {
        // Path: 1 segment and 5 steps of text; resolving: 5 steps of text
        // and the step into the key; naming: one visit.
        let long = "k".repeat(WORK_PER_STEP * 5);
        let schema = json!({"properties": {long.clone(): {"properties": {"on": {}}}}});

        assert_eq!(
            hint_lines(&schema, &format!("{long}:\n  on: 1\n"), steps),
            expected
        );
    }

    #[test]
    fn a_wide_schema_that_refers_to_itself_ends_at_the_budget_on_a_deep_path() {
        let mut branches = vec![json!({"properties": {"a": {"$ref": "#"}}})];
        branches.extend(vec![json!({}); 1_000]);
        branches.push(json!({"properties": {"on": {}}}));
        let schema = json!({ "anyOf": branches });
        let text = format!("{}{}on: 1\n", staircase(50, "a:"), "  ".repeat(50));

        assert_eq!(hint_lines(&schema, &text, usize::MAX), Vec::<u32>::new());
        assert_eq!(hint_lines(&schema, &text, LOOKUP_STEPS / 100), [50]);
    }

    // A mapping without a key that would get a hint asks no schema.
    #[test]
    fn a_mapping_without_a_key_that_gets_a_hint_costs_no_step() {
        let schema = json!({"properties": {"a": {"properties": {"b": {}}}}});
        let parsed = parse_schema(&schema).expect("test schema");
        let budget = LookupBudget::new(100);

        let found = super::hints(
            &parse_docs("a:\n  b: yes\n  c: [1, {d: 0755}]\n"),
            Some(&parsed),
            &budget,
        );

        assert_eq!(found.len(), 2);
        assert_eq!(budget.left(), 100);
    }

    // One lookup serves every key of a mapping: the path is built and
    // resolved once.
    #[test]
    fn the_schema_of_a_mapping_is_resolved_once_for_all_its_keys() {
        let schema = json!({"properties": {"a": {"properties": {"on": {}, "off": {}, "yes": {}}}}});
        let parsed = parse_schema(&schema).expect("test schema");
        let one = LookupBudget::new(100);
        let three = LookupBudget::new(100);

        super::hints(&parse_docs("a:\n  on: 1\n"), Some(&parsed), &one);
        super::hints(
            &parse_docs("a:\n  on: 1\n  off: 2\n  yes: 3\n"),
            Some(&parsed),
            &three,
        );

        // Each further key costs its one visit.
        assert_eq!(one.left() - three.left(), 2);
    }

    #[test]
    fn a_quoted_yaml11_scalar_at_depth_gives_no_diagnostic() {
        let yaml = format!("a: {}\n", nested_flow(255, "\"yes\""));

        assert!(yaml11_diagnostics(&yaml).is_empty());
    }
}
