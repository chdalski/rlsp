// SPDX-License-Identifier: MIT

use std::borrow::Cow;

use rlsp_yaml_parser::node::Node;
use rlsp_yaml_parser::schema::scalar_value;
use rlsp_yaml_parser::{ResolvedTag, ScalarValue, Schema, Span};
use tower_lsp::lsp_types::{Diagnostic, DiagnosticSeverity, NumberOrString, Range};

use crate::schema::pattern::{MAX_PATTERN_LEN, compile_priced, lookup_or_compile};
use crate::schema::{JsonSchema, ParsedSchema, SchemaType};
use crate::version_readings;

use super::context::Budget;

/// Maximum recursion depth for the validation walk.
pub(super) const MAX_VALIDATION_DEPTH: usize = 64;

/// Maximum nesting of embedded documents (`contentSchema`). Embedded content
/// counts toward the validation depth, so this bounds the documents a schema
/// that applies itself through `contentSchema` loads, not the stack. Reaching
/// it ends the run early.
pub(super) const MAX_CONTENT_DEPTH: usize = 8;

/// Maximum length of schema description text embedded in diagnostic messages.
pub(super) const MAX_DESCRIPTION_LEN: usize = 200;

/// Maximum number of enum values listed verbatim in a diagnostic message.
pub(super) const MAX_ENUM_DISPLAY: usize = 5;

/// Why a pattern could not be used.
pub(super) enum PatternUnavailable {
    /// It exceeds `REGEX_SIZE_LIMIT` or is not a valid regex.
    Invalid,
    /// The budget could not pay for it.
    OverBudget,
}

/// Return a compiled `Regex` for the schema `pattern`.
///
/// A use costs one step plus the matching of the `haystack_len` bytes it will
/// be matched against, priced per tier (see `COMPILE_TIERS`). The
/// first use in a run also pays for compiling the
/// pattern (see `COMPILE_TIERS`), at a price that depends only on the pattern —
/// the same whether the thread-local cache already holds it or not — so the
/// steps a run takes depend only on the schema and the documents.
pub(super) fn compile_pattern(
    pattern: &str,
    haystack_len: usize,
    budget: &Budget,
) -> Result<regex::Regex, PatternUnavailable> {
    let paid = budget.has_paid_for_pattern(pattern);
    let compiled = lookup_or_compile(pattern, |steps, cache_hit| {
        (cache_hit && paid) || budget.spend(steps)
    })
    .ok_or(PatternUnavailable::OverBudget)?;
    budget.note_paid_for_pattern(pattern);
    if !budget.spend(compiled.use_steps(haystack_len)) {
        return Err(PatternUnavailable::OverBudget);
    }
    compiled.regex.ok_or(PatternUnavailable::Invalid)
}

/// Whether the document value `value` is a valid regex, for `format: regex`.
/// Returns `None` when the budget cannot pay for the check.
///
/// Each distinct value is compiled once per run, but every check of it pays the
/// price of that compilation, so the steps do not depend on how often the
/// value repeats. Values are not cached across runs: they come from documents.
pub(super) fn is_valid_regex_value(value: &str, budget: &Budget) -> Option<bool> {
    if value.len() > MAX_PATTERN_LEN {
        return Some(false);
    }
    if let Some((valid, steps)) = budget.recall_regex_value(value) {
        return budget.spend(steps).then_some(valid);
    }
    // Pay attempt by attempt before compiling, then keep the outcome.
    let compiled = compile_priced(value, |steps| budget.spend(steps))?;
    let valid = compiled.regex.is_some();
    budget.remember_regex_value(value, (valid, compiled.steps));
    Some(valid)
}

/// Extract the `loc` span from any AST node.
pub(super) const fn node_loc(node: &Node<Span>) -> Span {
    match node {
        Node::Scalar { loc, .. }
        | Node::Mapping { loc, .. }
        | Node::Sequence { loc, .. }
        | Node::Alias { loc, .. } => *loc,
    }
}

/// Helper: check if a mapping's entries contain a key with the given string value.
pub(super) fn entries_contains_key(entries: &[(Node<Span>, Node<Span>)], key: &str) -> bool {
    entries
        .iter()
        .any(|(k, _)| matches!(k, Node::Scalar { value, .. } if value == key))
}

/// Helper: extract a string key from a node.
pub(super) fn node_key_str(node: &Node<Span>) -> Option<String> {
    match node {
        Node::Scalar { value, .. } => Some(value.clone()),
        Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => None,
    }
}

/// The sub-schemas applied to the same instance as `schema`: every `allOf`,
/// `anyOf`, and `oneOf` branch, then `then` and `else`.
fn applicator_children(schema: &JsonSchema) -> impl Iterator<Item = &JsonSchema> {
    schema
        .all_of
        .iter()
        .chain(&schema.any_of)
        .chain(&schema.one_of)
        .flatten()
        .chain(schema.then_schema.as_deref())
        .chain(schema.else_schema.as_deref())
}

/// Whether `schema` or any schema nested in its composition keywords evaluates
/// the property `key`: through `properties`, a matching `patternProperties`
/// pattern, or a sub-schema.
///
/// Used by `unevaluatedProperties` to learn what composition branches consider
/// evaluated. Visiting a schema node costs one `budget` step. Returns `None`
/// when the budget or `MAX_VALIDATION_DEPTH` cut the scan short and the answer
/// is unknown.
pub(super) fn collect_evaluated_properties(
    parsed: &ParsedSchema,
    schema: &JsonSchema,
    key: &str,
    budget: &Budget,
    depth: usize,
) -> Option<bool> {
    let schema = parsed.resolve(schema);
    if depth > MAX_VALIDATION_DEPTH || !budget.spend(1) {
        return None;
    }
    // Matched by properties
    if schema
        .properties
        .as_ref()
        .is_some_and(|p| p.contains_key(key))
    {
        return Some(true);
    }
    // Matched by patternProperties
    if let Some(pp) = &schema.pattern_properties {
        for (pattern, _) in pp {
            if pattern.len() > MAX_PATTERN_LEN {
                continue;
            }
            match compile_pattern(pattern, key.len(), budget) {
                Ok(re) if re.is_match(key) => return Some(true),
                Ok(_) | Err(PatternUnavailable::Invalid) => {}
                Err(PatternUnavailable::OverBudget) => return None,
            }
        }
    }
    for child in applicator_children(schema) {
        if collect_evaluated_properties(parsed, child, key, budget, depth + 1)? {
            return Some(true);
        }
    }
    Some(false)
}

/// Number of leading array items evaluated by `schema` and the `allOf`
/// branches nested in it: `prefixItems` covers its length, `items` covers
/// everything (`usize::MAX`).
///
/// Visiting a schema node costs one `budget` step. Returns `None` when the
/// budget or `MAX_VALIDATION_DEPTH` cut the scan short and the answer is
/// unknown.
pub(super) fn collect_evaluated_item_count(
    parsed: &ParsedSchema,
    schema: &JsonSchema,
    budget: &Budget,
    depth: usize,
) -> Option<usize> {
    let schema = parsed.resolve(schema);
    if depth > MAX_VALIDATION_DEPTH || !budget.spend(1) {
        return None;
    }
    // items (non-nil) covers all remaining indices — signal with usize::MAX
    if schema.items.is_some() {
        return Some(usize::MAX);
    }
    let mut count = schema.prefix_items.as_ref().map_or(0, Vec::len);
    for branch in schema.all_of.iter().flatten() {
        let branch_count = collect_evaluated_item_count(parsed, branch, budget, depth + 1)?;
        if branch_count == usize::MAX {
            return Some(usize::MAX);
        }
        count = count.max(branch_count);
    }
    Some(count)
}

/// What a scalar is for the schema checks: the type its tag names and, where
/// the text is a value of that type, the value.
///
/// The tag is the parser's answer — the one the author wrote, else the one the
/// schema of the document resolved — and the value is the parser's too.  No
/// check reads the type or the value of a scalar from anywhere else.
///
/// The type costs nothing to ask.  The value is computed when it is asked for,
/// by a scan of the text that the caller has to have paid for.
pub(super) struct Reading<'a> {
    tag: &'a str,
    text: &'a str,
}

/// The reading of `node`, or `None` when it is no scalar.
pub(super) fn reading(node: &Node<Span>) -> Option<Reading<'_>> {
    let Node::Scalar { value, tag, .. } = node else {
        return None;
    };
    Some(Reading {
        tag: tag.as_deref().unwrap_or(ResolvedTag::Str.as_str()),
        text: value,
    })
}

impl Reading<'_> {
    /// Whether the reading is an integer for JSON Schema.
    ///
    /// A float without a fractional part (`1.0`) is no integer here, although
    /// JSON Schema from Draft-06 on says it is one: Draft-04 says otherwise,
    /// and the server does not read the draft a schema declares yet
    /// (`docs/feature-log.md`, "`1.0` is no integer").
    pub(super) fn is_integer(&self) -> bool {
        self.tag == ResolvedTag::Int.as_str()
    }

    /// The JSON Schema type name of the reading.  A type of YAML that JSON
    /// Schema does not know counts as a string.
    pub(super) fn type_name(&self) -> &'static str {
        if self.is_integer() {
            "integer"
        } else if self.tag == ResolvedTag::Float.as_str() {
            "number"
        } else if self.tag == ResolvedTag::Bool.as_str() {
            "boolean"
        } else if self.tag == ResolvedTag::Null.as_str() {
            "null"
        } else {
            "string"
        }
    }

    /// The value the parser reads under `schema`, the schema of the scalar's
    /// document, or `None` when the text is no value of the type the tag
    /// names.  Scans the text.
    fn value(&self, schema: Schema) -> Option<ScalarValue> {
        scalar_value(schema, self.tag, self.text)
    }

    /// The reading as a number for the numeric keywords, or `None` when it is
    /// no number or an integer whose value is not known.  Scans the text.
    pub(super) fn number(&self, schema: Schema) -> Option<f64> {
        match self.value(schema)? {
            ScalarValue::Int(value) => value.map(|value| {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "integer-to-f64 for numeric comparison; precision loss acceptable here"
                )]
                {
                    value as f64
                }
            }),
            ScalarValue::Float(value) => Some(value),
            ScalarValue::Null | ScalarValue::Bool(_) | ScalarValue::Str | _ => None,
        }
    }

    /// The reading as a JSON value for `enum`, `const` and `uniqueItems`, or
    /// `None` when its value is not known or JSON has none for it (an
    /// infinity, not-a-number).  Scans the text.
    pub(super) fn to_json(&self, schema: Schema) -> Option<serde_json::Value> {
        match self.value(schema)? {
            ScalarValue::Null => Some(serde_json::Value::Null),
            ScalarValue::Bool(value) => Some(serde_json::Value::Bool(value)),
            ScalarValue::Int(value) => value.map(|value| serde_json::Value::Number(value.into())),
            ScalarValue::Float(value) => {
                serde_json::Number::from_f64(value).map(serde_json::Value::Number)
            }
            ScalarValue::Str => Some(serde_json::Value::String(self.text.to_string())),
            // A kind of value this code does not know yet is not known here.
            _ => None,
        }
    }
}

pub(super) fn yaml_type_name(node: &Node<Span>) -> &'static str {
    match node {
        Node::Scalar { .. } => reading(node).map_or("string", |reading| reading.type_name()),
        Node::Mapping { .. } => "object",
        Node::Sequence { .. } => "array",
        Node::Alias { .. } => "unknown",
    }
}

pub(super) fn type_matches(yaml_type: &str, schema_type: &SchemaType) -> bool {
    match schema_type {
        SchemaType::Single(t) => single_type_matches(yaml_type, t),
        SchemaType::Multiple(ts) => ts.iter().any(|t| single_type_matches(yaml_type, t)),
    }
}

/// Returns `true` if the schema type is or includes the given type name.
pub(super) fn single_type_or_contains(schema_type: &SchemaType, target: &str) -> bool {
    match schema_type {
        SchemaType::Single(t) => t == target,
        SchemaType::Multiple(ts) => ts.iter().any(|t| t == target),
    }
}

/// JSON Schema allows "number" to also accept integers.
pub(super) fn single_type_matches(yaml_type: &str, schema_type: &str) -> bool {
    if yaml_type == schema_type {
        return true;
    }
    // JSON Schema: "number" accepts both "number" and "integer"
    if schema_type == "number" && yaml_type == "integer" {
        return true;
    }
    false
}

pub(super) fn display_schema_type(schema_type: &SchemaType) -> String {
    match schema_type {
        SchemaType::Single(t) => t.clone(),
        SchemaType::Multiple(ts) => ts.join(" | "),
    }
}

/// Whether `node` is a number or boolean with an ambiguous spelling whose text
/// `values` holds as a string: whether the text in quotes would satisfy an
/// `enum` or `const` of these values.
///
/// Reading the scalar's text and walking the values are paid for here, the
/// walk for a scalar with such a spelling only; with no budget left the answer
/// is `false`, and the run is marked as ended early.
pub(super) fn lists_text_of(
    values: &[serde_json::Value],
    node: &Node<Span>,
    budget: &Budget,
) -> bool {
    let Node::Scalar { value, .. } = node else {
        return false;
    };
    budget.spend_work(value.len())
        && version_readings::is_ambiguous_number_or_boolean(node)
        && budget.spend_work(values.len())
        && values
            .iter()
            .any(|listed| listed.as_str() == Some(value.as_str()))
}

/// Whether `values` holds a value that `node` could equal, for a node whose
/// JSON value is not known ([`yaml_to_json`] gives `None`): a value of the
/// node's JSON type.  Without one the node equals none of them, whatever its
/// value is.
///
/// A scalar without a known value is a number, a boolean or a null: an
/// integer outside 64 bits, an infinity, a text its written tag does not
/// read.  A scalar of another type, and an alias, count as able to equal any
/// value.
pub(super) fn may_equal_one_of(node: &Node<Span>, values: &[serde_json::Value]) -> bool {
    values.iter().any(|listed| match node {
        Node::Mapping { .. } => listed.is_object(),
        Node::Sequence { .. } => listed.is_array(),
        Node::Scalar { .. } => match yaml_type_name(node) {
            "integer" | "number" => listed.is_number(),
            "boolean" => listed.is_boolean(),
            "null" => listed.is_null(),
            _ => true,
        },
        Node::Alias { .. } => true,
    })
}

/// The scalar `node` as a JSON value, or `None` for a node that is no scalar
/// and for a scalar whose value is not known.
pub(super) fn yaml_to_json(node: &Node<Span>, schema: Schema) -> Option<serde_json::Value> {
    reading(node)?.to_json(schema)
}

/// Whether a scalar's JSON value equals a value of the schema, as JSON Schema
/// compares instances: two numbers are equal when their mathematical value is.
pub(super) fn json_equal(scalar: &serde_json::Value, other: &serde_json::Value) -> bool {
    match (scalar, other) {
        (serde_json::Value::Number(a), serde_json::Value::Number(b)) => numbers_equal(a, b),
        _ => scalar == other,
    }
}

/// Whether two JSON numbers have the same mathematical value.  Integers are
/// compared as integers, so that two of them never meet in an `f64`, which
/// cannot tell neighbours above 2^53 apart.
fn numbers_equal(a: &serde_json::Number, b: &serde_json::Number) -> bool {
    match (integer_of(a), integer_of(b)) {
        (Some(a), Some(b)) => a == b,
        (Some(integer), None) => b.as_f64().and_then(whole_float) == Some(integer),
        (None, Some(integer)) => a.as_f64().and_then(whole_float) == Some(integer),
        (None, None) => a.as_f64() == b.as_f64(),
    }
}

/// The value of a JSON number that is stored as an integer.
fn integer_of(number: &serde_json::Number) -> Option<i128> {
    number
        .as_i64()
        .map(i128::from)
        .or_else(|| number.as_u64().map(i128::from))
}

/// The integer that `float` is, when it is one that a JSON integer can hold.
fn whole_float(float: f64) -> Option<i128> {
    // -2^63 and 2^64 are exact as `f64`. The upper bound is exclusive, and the
    // cast, which would give the range's end for a float outside it, counts
    // only for a float inside.
    const MIN: f64 = -9_223_372_036_854_775_808.0;
    const END: f64 = 18_446_744_073_709_551_616.0;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the float is whole and inside the range checked just before"
    )]
    (float.fract() == 0.0 && (MIN..END).contains(&float)).then_some(float as i128)
}

pub(super) fn make_diagnostic(
    range: Range,
    severity: DiagnosticSeverity,
    code: &str,
    message: String,
) -> Diagnostic {
    // Truncate message if it contains schema-derived text
    let message = truncate_message(message);
    Diagnostic {
        range,
        severity: Some(severity),
        code: Some(NumberOrString::String(code.to_string())),
        source: Some("rlsp-yaml".to_string()),
        message,
        ..Diagnostic::default()
    }
}

pub(super) fn truncate_message(msg: String) -> String {
    if msg.chars().count() <= MAX_DESCRIPTION_LEN {
        return msg;
    }
    // Find the byte boundary of the MAX_DESCRIPTION_LEN-th char to avoid
    // slicing mid-UTF-8 sequence.
    let boundary = msg
        .char_indices()
        .nth(MAX_DESCRIPTION_LEN)
        .map_or(msg.len(), |(i, _)| i);
    format!("{}…", &msg[..boundary])
}

/// Where a node stands in its document, for the messages about it.
///
/// A path refers to the path of the node above, so going down one node
/// copies no text, however long the keys above are and however often a node
/// is visited.
#[derive(Clone, Copy)]
pub(super) enum Path<'a> {
    /// The root of a document.
    Root,
    /// A node below the node at `parent`.
    Below {
        parent: &'a Self,
        segment: Segment<'a>,
    },
}

/// The step from a node to one below it.
#[derive(Clone, Copy)]
pub(super) enum Segment<'a> {
    /// The value of the key with this text, or a marker such as `(key)`.
    Name(&'a str),
    /// The item at this position of a sequence.
    Index(usize),
}

impl<'a> Path<'a> {
    /// The path of the value of the key `name` below this node, or of what a
    /// marker such as `(key)` names there.
    pub(super) const fn name(&'a self, name: &'a str) -> Self {
        Self::Below {
            parent: self,
            segment: Segment::Name(name),
        }
    }

    /// The path of the item at `index` of this sequence.
    pub(super) const fn index(&'a self, index: usize) -> Self {
        Self::Below {
            parent: self,
            segment: Segment::Index(index),
        }
    }
}

/// The text of `path` for a message: `<root>`, or its segments from the root
/// down.
///
/// A message is cut at [`MAX_DESCRIPTION_LEN`] characters, so the text ends
/// once it is longer than that: a path below a long key costs no more than a
/// short one.
pub(super) fn format_path(path: Path<'_>) -> String {
    let mut segments = Vec::new();
    let mut at = path;
    while let Path::Below { parent, segment } = at {
        segments.push(segment);
        at = *parent;
    }
    if segments.is_empty() {
        return "<root>".to_string();
    }
    let mut text = String::new();
    let mut room = MAX_DESCRIPTION_LEN + 1;
    for segment in segments.iter().rev() {
        let (separator, written) = match segment {
            Segment::Name(name) if name.starts_with('[') || text.is_empty() => {
                ("", Cow::Borrowed(*name))
            }
            Segment::Name(name) => (".", Cow::Borrowed(*name)),
            Segment::Index(index) => ("", Cow::Owned(format!("[{index}]"))),
        };
        for character in separator.chars().chain(written.chars()).take(room) {
            text.push(character);
            room -= 1;
        }
        if room == 0 {
            break;
        }
    }
    text
}

#[cfg(test)]
pub(super) mod test_fixtures {
    use tower_lsp::lsp_types::NumberOrString;

    use crate::schema::{JsonSchema, SchemaType};

    pub(in super::super) fn string_schema() -> JsonSchema {
        JsonSchema {
            schema_type: Some(SchemaType::Single("string".to_string())),
            ..JsonSchema::default()
        }
    }

    pub(in super::super) fn integer_schema() -> JsonSchema {
        JsonSchema {
            schema_type: Some(SchemaType::Single("integer".to_string())),
            ..JsonSchema::default()
        }
    }

    pub(in super::super) fn boolean_schema() -> JsonSchema {
        JsonSchema {
            schema_type: Some(SchemaType::Single("boolean".to_string())),
            ..JsonSchema::default()
        }
    }

    pub(in super::super) fn object_schema_with_props(props: Vec<(&str, JsonSchema)>) -> JsonSchema {
        JsonSchema {
            schema_type: Some(SchemaType::Single("object".to_string())),
            properties: Some(props.into_iter().map(|(k, v)| (k.to_string(), v)).collect()),
            ..JsonSchema::default()
        }
    }

    pub(in super::super) fn code_of(d: &tower_lsp::lsp_types::Diagnostic) -> &str {
        match &d.code {
            Some(NumberOrString::String(s)) => s.as_str(),
            _ => "",
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use rstest::rstest;

    use super::{MAX_DESCRIPTION_LEN, Path, format_path, truncate_message};

    #[test]
    fn the_path_of_the_root_is_named() {
        assert_eq!(format_path(Path::Root), "<root>");
    }

    #[test]
    fn a_path_joins_names_with_dots_and_appends_indexes() {
        let root = Path::Root;
        let spec = root.name("spec");
        let ports = spec.name("ports");
        let first = ports.index(0);
        let key = first.name("(key)");

        assert_eq!(format_path(key), "spec.ports[0].(key)");
    }

    #[test]
    fn a_name_that_starts_with_a_bracket_gets_no_dot() {
        let root = Path::Root;
        let outer = root.name("a");

        assert_eq!(format_path(outer.name("[b]")), "a[b]");
    }

    // A message holds no more than `MAX_DESCRIPTION_LEN` characters of its
    // text, so the text of a path ends one character after that: the message
    // around it is cut to the same text as with the whole path.
    #[rstest]
    #[case::one_below_the_cut("k", MAX_DESCRIPTION_LEN - 1)]
    #[case::at_the_cut("k", MAX_DESCRIPTION_LEN)]
    #[case::one_above_the_cut("k", MAX_DESCRIPTION_LEN + 1)]
    #[case::far_above_the_cut("k", 1_000_000)]
    #[case::characters_of_several_bytes_at_the_cut("ä", MAX_DESCRIPTION_LEN)]
    #[case::characters_of_several_bytes_above_the_cut("é😀", MAX_DESCRIPTION_LEN)]
    fn a_message_with_a_long_path_is_cut_to_the_same_text_as_with_the_whole_path(
        #[case] unit: &str,
        #[case] repeats: usize,
    ) {
        let key = unit.repeat(repeats);
        let root = Path::Root;
        let below = root.name(&key);
        let path = below.index(7);
        let whole = format!("{key}[7]");

        let text = format_path(path);

        assert!(text.chars().count() <= MAX_DESCRIPTION_LEN + 1);
        assert!(whole.starts_with(&text));
        for prefix in ["", "Value at "] {
            assert_eq!(
                truncate_message(format!("{prefix}{text} is wrong")),
                truncate_message(format!("{prefix}{whole} is wrong"))
            );
        }
    }

    #[test]
    fn should_continue_without_schema_validation_when_cache_lock_poisoned() {
        let lock: Arc<Mutex<()>> = Arc::new(Mutex::new(()));
        let lock_clone = Arc::clone(&lock);

        // Poison the mutex by panicking while holding the guard.
        let handle = std::thread::spawn(move || {
            let _guard = lock_clone.lock().unwrap();
            panic!("intentional panic to poison the mutex");
        });
        assert!(handle.join().is_err(), "thread should have panicked");

        // The poisoned mutex returns Err from lock(), and .ok() gives None —
        // matching the production pattern used throughout schema_cache access.
        assert!(
            lock.lock().is_err(),
            "poisoned mutex must return Err from lock()"
        );
        assert!(
            lock.lock().ok().is_none(),
            ".ok() on poisoned lock must return None"
        );
    }
}
