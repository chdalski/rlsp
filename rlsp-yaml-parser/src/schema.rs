// SPDX-License-Identifier: MIT

//! YAML 1.2.2 §10 schema tag resolution.
//!
//! Three schemas are provided, in increasing generality:
//!
//! - [`Schema::Failsafe`] — all scalars resolve to `!!str`, all sequences to
//!   `!!seq`, all mappings to `!!map`.
//! - [`Schema::Json`] — narrow pattern set; unmatched plain scalars are an
//!   error ([`UnresolvedScalar`]).
//! - [`Schema::Core`] — superset of JSON; unmatched plain scalars fall back to
//!   `!!str`.
//!
//! Use [`resolve_scalar`] and [`resolve_collection`] to apply a schema to a
//! node.  When the node already carries an explicit source tag, both functions
//! return `None` / `Ok(None)` — the caller's tag takes precedence.

use crate::event::ScalarStyle;

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// The schema that resolves the tags of untagged nodes: one of the
/// recommended schemas of YAML 1.2.2 §10, or the types of YAML 1.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Schema {
    /// Failsafe schema (§10.1): scalars → `str`, sequences → `seq`,
    /// mappings → `map`.
    Failsafe,
    /// JSON schema (§10.2): narrow pattern set; unmatched plain scalars
    /// produce [`UnresolvedScalar`].
    Json,
    /// Core schema (§10.3): superset of JSON; unmatched plain scalars fall
    /// back to `str`.
    Core,
    /// The types of YAML 1.1, as the type pages of yaml.org define them
    /// (`int`, `float`, `bool`, `null`, `timestamp`); unmatched plain scalars
    /// fall back to `str`.  It types plain scalars only: the syntax of the
    /// document is YAML 1.2.2 under every schema.
    Yaml11,
}

/// The resolved YAML tag for a node.
///
/// Each variant carries the URI constant for that tag family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ResolvedTag {
    /// `tag:yaml.org,2002:str`
    Str,
    /// `tag:yaml.org,2002:int`
    Int,
    /// `tag:yaml.org,2002:float`
    Float,
    /// `tag:yaml.org,2002:bool`
    Bool,
    /// `tag:yaml.org,2002:null`
    Null,
    /// `tag:yaml.org,2002:seq`
    Seq,
    /// `tag:yaml.org,2002:map`
    Map,
    /// `tag:yaml.org,2002:timestamp`, which [`Schema::Yaml11`] alone resolves.
    Timestamp,
}

impl ResolvedTag {
    /// Returns the `tag:yaml.org,2002:*` URI for this tag.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Str => "tag:yaml.org,2002:str",
            Self::Int => "tag:yaml.org,2002:int",
            Self::Float => "tag:yaml.org,2002:float",
            Self::Bool => "tag:yaml.org,2002:bool",
            Self::Null => "tag:yaml.org,2002:null",
            Self::Seq => "tag:yaml.org,2002:seq",
            Self::Map => "tag:yaml.org,2002:map",
            Self::Timestamp => "tag:yaml.org,2002:timestamp",
        }
    }
}

/// Error returned by [`resolve_scalar`] when the JSON schema cannot match a
/// plain scalar value.
///
/// The JSON schema has no fallback — every untagged plain scalar must match one
/// of its patterns (null, bool, int, float).  If none match, the scalar is
/// unresolvable under JSON schema rules.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unresolved scalar: no JSON schema pattern matched the plain scalar value")]
pub struct UnresolvedScalar;

/// Collection kind, used as a parameter to [`resolve_collection`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionKind {
    /// A YAML sequence (`!!seq`).
    Sequence,
    /// A YAML mapping (`!!map`).
    Mapping,
}

// ---------------------------------------------------------------------------
// Resolution functions
// ---------------------------------------------------------------------------

/// Resolve the tag for a scalar node under the given schema.
///
/// # Return value
///
/// - `Ok(None)` — `source_tag` is `Some`; the existing explicit tag wins, no
///   schema resolution applied.
/// - `Ok(Some(tag))` — resolution succeeded; `tag` is the resolved YAML tag.
///
/// # Errors
///
/// Returns [`Err(UnresolvedScalar)`](UnresolvedScalar) only with
/// [`Schema::Json`] when the scalar style is [`ScalarStyle::Plain`] and no
/// JSON pattern matched.
///
/// # Style semantics
///
/// Only [`ScalarStyle::Plain`] scalars participate in pattern matching.  All
/// other styles (single-quoted, double-quoted, literal block, folded block)
/// resolve unconditionally to `!!str` — the content of a quoted or block scalar
/// is always a string regardless of what the characters spell.
#[inline]
pub fn resolve_scalar(
    schema: Schema,
    style: ScalarStyle,
    value: &str,
    source_tag: Option<&str>,
) -> Result<Option<ResolvedTag>, UnresolvedScalar> {
    // Explicit source tag takes priority over schema resolution.
    if source_tag.is_some() {
        return Ok(None);
    }

    match schema {
        Schema::Failsafe => Ok(Some(ResolvedTag::Str)),

        Schema::Core => {
            let tag = match style {
                ScalarStyle::Plain => resolve_core_plain(value),
                // All non-plain styles are unconditionally !!str.
                ScalarStyle::SingleQuoted
                | ScalarStyle::DoubleQuoted
                | ScalarStyle::Literal(_)
                | ScalarStyle::Folded(_) => ResolvedTag::Str,
            };
            Ok(Some(tag))
        }

        Schema::Json => {
            let tag = match style {
                ScalarStyle::Plain => resolve_json_plain(value)?,
                // Non-plain styles are !!str in JSON schema too.
                ScalarStyle::SingleQuoted
                | ScalarStyle::DoubleQuoted
                | ScalarStyle::Literal(_)
                | ScalarStyle::Folded(_) => ResolvedTag::Str,
            };
            Ok(Some(tag))
        }

        Schema::Yaml11 => {
            let tag = match style {
                ScalarStyle::Plain => resolve_yaml11_plain(value),
                ScalarStyle::SingleQuoted
                | ScalarStyle::DoubleQuoted
                | ScalarStyle::Literal(_)
                | ScalarStyle::Folded(_) => ResolvedTag::Str,
            };
            Ok(Some(tag))
        }
    }
}

/// Resolve the tag for a collection node under the given schema.
///
/// # Return value
///
/// - `None` — `source_tag` is `Some`; the existing explicit tag wins.
/// - `Some(tag)` — resolved tag (`Seq` or `Map`) according to `kind`.
///
/// Every schema resolves sequences to `!!seq` and mappings to `!!map`.
#[must_use]
pub const fn resolve_collection(
    schema: Schema,
    kind: CollectionKind,
    source_tag: Option<&str>,
) -> Option<ResolvedTag> {
    // Explicit source tag wins.
    if source_tag.is_some() {
        return None;
    }
    // All three schemas map sequences → !!seq and mappings → !!map.
    let _ = schema;
    Some(match kind {
        CollectionKind::Sequence => ResolvedTag::Seq,
        CollectionKind::Mapping => ResolvedTag::Map,
    })
}

// ---------------------------------------------------------------------------
// Scalar values
// ---------------------------------------------------------------------------

/// The value of a scalar under a schema.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScalarValue {
    /// The null value.
    Null,
    /// A boolean.
    Bool(bool),
    /// An integer.  `None` when the text is an integer of the schema whose
    /// value does not fit an `i64`.
    Int(Option<i64>),
    /// A float; an infinity or not-a-number where the text spells one, and an
    /// infinity where a decimal is too large for an `f64`.
    Float(f64),
    /// A string: the text of the scalar itself.
    Str,
}

/// The value of a scalar with the resolved tag `tag` and the text `text`
/// under `schema`.
///
/// `tag` is the tag of the loaded node: the one the author wrote, else the one
/// the schema resolved.  A tag the schema does not know gives
/// [`ScalarValue::Str`], whatever the text; so does every tag under
/// [`Schema::Failsafe`], which knows strings alone.
///
/// Returns `None` when the schema knows the tag and does not read the text as
/// a value of its type (`!!int abc`, `!!bool yes` under [`Schema::Core`],
/// `!!int 0o17` and `!!timestamp abc` under [`Schema::Yaml11`]): the tag still
/// names the type, and the value is unknown.
///
/// A timestamp of [`Schema::Yaml11`] has its text for a value
/// ([`ScalarValue::Str`]): no date is computed.
#[must_use]
pub fn scalar_value(schema: Schema, tag: &str, text: &str) -> Option<ScalarValue> {
    let typed = [
        ResolvedTag::Null,
        ResolvedTag::Bool,
        ResolvedTag::Int,
        ResolvedTag::Float,
    ]
    .into_iter()
    .find(|known| known.as_str() == tag);
    match (schema, typed) {
        (Schema::Yaml11, None) if tag == ResolvedTag::Timestamp.as_str() => {
            is_yaml11_timestamp(text).then_some(ScalarValue::Str)
        }
        (Schema::Failsafe, _) | (_, None) => Some(ScalarValue::Str),
        (Schema::Core, Some(typed)) => core_value(typed, text),
        (Schema::Json, Some(typed)) => json_value(typed, text),
        (Schema::Yaml11, Some(typed)) => yaml11_value(typed, text),
    }
}

/// The value of `text` as the Core type `typed` (§10.3.2).
fn core_value(typed: ResolvedTag, text: &str) -> Option<ScalarValue> {
    match typed {
        ResolvedTag::Null => is_core_null(text).then_some(ScalarValue::Null),
        ResolvedTag::Bool => is_core_bool(text)
            .then_some(ScalarValue::Bool(matches!(text, "true" | "True" | "TRUE"))),
        ResolvedTag::Int => CoreInt::of(text).map(|row| ScalarValue::Int(row.value())),
        ResolvedTag::Float => CoreFloat::of(text)
            .and_then(|row| row.value())
            .map(ScalarValue::Float),
        ResolvedTag::Str | ResolvedTag::Seq | ResolvedTag::Map | ResolvedTag::Timestamp => {
            Some(ScalarValue::Str)
        }
    }
}

/// The value of `text` as the JSON type `typed` (§10.2.2).
///
/// The conversions see only text that the row's matcher has accepted.
fn json_value(typed: ResolvedTag, text: &str) -> Option<ScalarValue> {
    match typed {
        ResolvedTag::Null => is_json_null(text).then_some(ScalarValue::Null),
        ResolvedTag::Bool => is_json_bool(text).then(|| ScalarValue::Bool(text == "true")),
        ResolvedTag::Int => is_json_int(text).then(|| ScalarValue::Int(text.parse().ok())),
        ResolvedTag::Float => is_json_float(text)
            .then(|| text.parse().ok())
            .flatten()
            .map(ScalarValue::Float),
        ResolvedTag::Str | ResolvedTag::Seq | ResolvedTag::Map | ResolvedTag::Timestamp => {
            Some(ScalarValue::Str)
        }
    }
}

// ---------------------------------------------------------------------------
// YAML 1.1 schema (the type pages of yaml.org)
// ---------------------------------------------------------------------------

/// The value of `text` as the YAML 1.1 type `typed`.
fn yaml11_value(typed: ResolvedTag, text: &str) -> Option<ScalarValue> {
    match typed {
        ResolvedTag::Null => is_yaml11_null(text).then_some(ScalarValue::Null),
        ResolvedTag::Bool => yaml11_bool(text).map(ScalarValue::Bool),
        ResolvedTag::Int => Yaml11Int::of(text).map(|int| ScalarValue::Int(int.value())),
        ResolvedTag::Float => Yaml11Float::of(text)
            .and_then(|float| float.value())
            .map(ScalarValue::Float),
        ResolvedTag::Str | ResolvedTag::Seq | ResolvedTag::Map | ResolvedTag::Timestamp => {
            Some(ScalarValue::Str)
        }
    }
}

/// Resolve a plain scalar under the YAML 1.1 schema.
///
/// The first byte prunes the common `Str` outcome, as in
/// [`resolve_core_plain`]: each branch names the first bytes of the patterns
/// it tries.
#[inline]
fn resolve_yaml11_plain(value: &str) -> ResolvedTag {
    let Some(&first) = value.as_bytes().first() else {
        return ResolvedTag::Null;
    };
    match first {
        b'0'..=b'9' | b'-' | b'+' | b'.' => {
            if Yaml11Int::of(value).is_some() {
                ResolvedTag::Int
            } else if Yaml11Float::of(value).is_some() {
                ResolvedTag::Float
            } else if is_yaml11_timestamp(value) {
                ResolvedTag::Timestamp
            } else {
                ResolvedTag::Str
            }
        }
        b'~' | b'n' | b'N' if is_yaml11_null(value) => ResolvedTag::Null,
        b'y' | b'Y' | b'n' | b'N' | b't' | b'T' | b'f' | b'F' | b'o' | b'O'
            if yaml11_bool(value).is_some() =>
        {
            ResolvedTag::Bool
        }
        _ => ResolvedTag::Str,
    }
}

/// Whether `value` is a null of the YAML 1.1 null page: `~`, `null`, `Null`,
/// `NULL` or the empty text.
fn is_yaml11_null(value: &str) -> bool {
    matches!(value, "" | "~" | "null" | "Null" | "NULL")
}

/// The boolean that the YAML 1.1 bool page reads in `value`, if it is one of
/// its words.
fn yaml11_bool(value: &str) -> Option<bool> {
    match value {
        "y" | "Y" | "yes" | "Yes" | "YES" | "true" | "True" | "TRUE" | "on" | "On" | "ON" => {
            Some(true)
        }
        "n" | "N" | "no" | "No" | "NO" | "false" | "False" | "FALSE" | "off" | "Off" | "OFF" => {
            Some(false)
        }
        _ => None,
    }
}

/// `text` without its sign, and whether the sign is `-`.
fn split_sign(text: &str) -> (bool, &str) {
    text.strip_prefix('-').map_or_else(
        || (false, text.strip_prefix('+').unwrap_or(text)),
        |body| (true, body),
    )
}

/// The largest magnitude an `i64` holds: that of `i64::MIN`.
const MAX_I64_MAGNITUDE: i128 = 1 << 63;

/// `magnitude * radix + digit`, or `None` past the range of an `i64`.
///
/// The bound keeps the sum far inside an `i128`, whatever the text.
fn push_digit(magnitude: i128, radix: u32, digit: u32) -> Option<i128> {
    let next = magnitude
        .checked_mul(i128::from(radix))?
        .checked_add(i128::from(digit))?;
    (next <= MAX_I64_MAGNITUDE).then_some(next)
}

/// The magnitude of the digits of `text` in `radix`, with every `_` skipped.
///
/// `None` when `text` holds no digit, a character that is no digit of the
/// radix, or a number past the range of an `i64`.
fn magnitude_of(text: &str, radix: u32) -> Option<i128> {
    let mut digits = text.chars().filter(|&c| c != '_').peekable();
    digits.peek()?;
    digits.try_fold(0_i128, |magnitude, c| {
        push_digit(magnitude, radix, c.to_digit(radix)?)
    })
}

/// `magnitude` with its sign as an `i64`, or `None` when it does not fit.
fn signed(negative: bool, magnitude: i128) -> Option<i64> {
    let value = if negative {
        magnitude.checked_neg()?
    } else {
        magnitude
    };
    i64::try_from(value).ok()
}

/// Whether every group of `groups`, split at `:`, is a base-60 digit
/// (`[0-5]?[0-9]`).  `groups` is the text after the first `:`.
fn are_base60_groups(groups: &str) -> bool {
    groups
        .split(':')
        .all(|group| matches!(group.as_bytes(), [b'0'..=b'9'] | [b'0'..=b'5', b'0'..=b'9']))
}

/// A row of the YAML 1.1 int page.
#[derive(Clone, Copy)]
enum Yaml11IntRow {
    /// `0b[0-1_]+`
    Binary,
    /// `0[0-7_]+`
    Octal,
    /// `0|[1-9][0-9_]*`
    Decimal,
    /// `0x[0-9a-fA-F_]+`
    Hex,
    /// `[1-9][0-9_]*(:[0-5]?[0-9])+`
    Base60,
}

/// A text that the YAML 1.1 int page matches: the one definition of its rows,
/// for [`resolve_scalar`] and for the value.
struct Yaml11Int<'a> {
    negative: bool,
    row: Yaml11IntRow,
    /// The digits of the row: the text without its sign and without the
    /// prefix `0b` or `0x`.
    digits: &'a str,
}

impl<'a> Yaml11Int<'a> {
    /// The row of <https://yaml.org/type/int.html> that matches `text`.
    ///
    /// Every row takes a sign.  `0b_` and `0x_` match their rows without a
    /// digit, as the patterns say.
    fn of(text: &'a str) -> Option<Self> {
        let (negative, body) = split_sign(text);
        let (row, digits) = Self::row_of(body)?;
        Some(Self {
            negative,
            row,
            digits,
        })
    }

    /// The row that matches the unsigned `body`, and the digits of the row.
    fn row_of(body: &'a str) -> Option<(Yaml11IntRow, &'a str)> {
        let all = |digits: &str, allowed: fn(u8) -> bool| {
            !digits.is_empty() && digits.bytes().all(|b| b == b'_' || allowed(b))
        };
        if let Some(digits) = body.strip_prefix("0b") {
            return all(digits, |b| matches!(b, b'0' | b'1'))
                .then_some((Yaml11IntRow::Binary, digits));
        }
        if let Some(digits) = body.strip_prefix("0x") {
            return all(digits, |b| b.is_ascii_hexdigit()).then_some((Yaml11IntRow::Hex, digits));
        }
        if body == "0" {
            return Some((Yaml11IntRow::Decimal, body));
        }
        if let Some(rest) = body.strip_prefix('0') {
            // The leading `0` is a digit of the number too: `0_` is zero.
            return all(rest, |b| matches!(b, b'0'..=b'7')).then_some((Yaml11IntRow::Octal, body));
        }
        let (head, row) = match body.split_once(':') {
            Some((head, groups)) if are_base60_groups(groups) => (head, Yaml11IntRow::Base60),
            Some(_) => return None,
            None => (body, Yaml11IntRow::Decimal),
        };
        (matches!(head.as_bytes().first(), Some(b'1'..=b'9')) && all(head, |b| b.is_ascii_digit()))
            .then_some((row, body))
    }

    /// The integer, or `None` when it does not fit an `i64` or its row matched
    /// without a digit.
    fn value(&self) -> Option<i64> {
        let magnitude = match self.row {
            Yaml11IntRow::Binary => magnitude_of(self.digits, 2),
            Yaml11IntRow::Octal => magnitude_of(self.digits, 8),
            Yaml11IntRow::Decimal => magnitude_of(self.digits, 10),
            Yaml11IntRow::Hex => magnitude_of(self.digits, 16),
            Yaml11IntRow::Base60 => {
                let mut groups = self.digits.split(':');
                let head = magnitude_of(groups.next()?, 10)?;
                groups.try_fold(head, |magnitude, group| {
                    let digit = u32::try_from(magnitude_of(group, 10)?).ok()?;
                    push_digit(magnitude, 60, digit)
                })
            }
        }?;
        signed(self.negative, magnitude)
    }
}

/// A text that the YAML 1.1 float page matches: the one definition of its
/// rows, for [`resolve_scalar`] and for the value.
enum Yaml11Float<'a> {
    /// `[-+]?([0-9][0-9_]*)?\.[0-9.]*([eE][-+][0-9]+)?`, with the
    /// departures of [`Yaml11Float::of`]; holds the whole text.
    Decimal(&'a str),
    /// `[-+]?[0-9][0-9_]*(:[0-5]?[0-9])+\.[0-9_]*`
    Base60 {
        negative: bool,
        /// The integer part: a decimal head and its base-60 groups.
        whole: &'a str,
        /// The digits after the `.`.
        fraction: &'a str,
    },
    /// `[-+]?\.(inf|Inf|INF)`
    Infinity { negative: bool },
    /// `\.(nan|NaN|NAN)`
    NotANumber,
}

impl<'a> Yaml11Float<'a> {
    /// The row of <https://yaml.org/type/float.html> that matches `text`.
    ///
    /// The decimal row departs from the pattern of the page in three places
    /// (see "YAML 1.1 schema" in `docs/conformance/design-decisions.md`).
    /// Where the pattern matches text that is no number, the text matches no
    /// row: more than one `.` (`1.2.3`), and no digit before the exponent
    /// (`.`, `-.`).  And the fraction takes `_` (`685.230_15e+03`), which the
    /// pattern does not take and every compared program reads as a float.
    fn of(text: &'a str) -> Option<Self> {
        if matches!(text, ".nan" | ".NaN" | ".NAN") {
            return Some(Self::NotANumber);
        }
        let (negative, body) = split_sign(text);
        if matches!(body, ".inf" | ".Inf" | ".INF") {
            return Some(Self::Infinity { negative });
        }
        let (whole, rest) = body.split_once('.')?;
        if let Some((head, groups)) = whole.split_once(':') {
            let matched = is_digits_with_underscores(head)
                && are_base60_groups(groups)
                && rest.bytes().all(|b| b == b'_' || b.is_ascii_digit());
            return matched.then_some(Self::Base60 {
                negative,
                whole,
                fraction: rest,
            });
        }
        let (fraction, exponent) = match rest.find(['e', 'E']) {
            Some(at) => {
                let (fraction, exponent) = rest.split_at_checked(at)?;
                (fraction, Some(exponent))
            }
            None => (rest, None),
        };
        let has_digit = |part: &str| part.bytes().any(|b| b.is_ascii_digit());
        let matched = (whole.is_empty() || is_digits_with_underscores(whole))
            && fraction.bytes().all(|b| b == b'_' || b.is_ascii_digit())
            && (has_digit(whole) || has_digit(fraction))
            && exponent.is_none_or(is_yaml11_exponent);
        matched.then_some(Self::Decimal(text))
    }

    /// The float.  `None` only if the standard conversion refuses a text the
    /// row matched, which no known text does.
    fn value(&self) -> Option<f64> {
        match *self {
            Self::Decimal(text) => without_underscores(text).parse().ok(),
            Self::Base60 {
                negative,
                whole,
                fraction,
            } => {
                let whole = whole.split(':').try_fold(0.0_f64, |sum, group| {
                    let digit: f64 = without_underscores(group).parse().ok()?;
                    Some(sum.mul_add(60.0, digit))
                })?;
                let fraction: f64 = format!("0.{}0", without_underscores(fraction))
                    .parse()
                    .ok()?;
                let magnitude = whole + fraction;
                Some(if negative { -magnitude } else { magnitude })
            }
            Self::Infinity { negative: false } => Some(f64::INFINITY),
            Self::Infinity { negative: true } => Some(f64::NEG_INFINITY),
            Self::NotANumber => Some(f64::NAN),
        }
    }
}

/// Whether `text` is `[0-9][0-9_]*`.
fn is_digits_with_underscores(text: &str) -> bool {
    matches!(text.as_bytes().first(), Some(b'0'..=b'9'))
        && text.bytes().all(|b| b == b'_' || b.is_ascii_digit())
}

/// Whether `text` is the exponent `[eE][-+][0-9]+` of the YAML 1.1 float page:
/// its sign is required.
fn is_yaml11_exponent(text: &str) -> bool {
    matches!(
        text.as_bytes(),
        [b'e' | b'E', b'-' | b'+', digits @ ..]
            if !digits.is_empty() && digits.iter().all(u8::is_ascii_digit)
    )
}

/// `text` without its `_` characters.
fn without_underscores(text: &str) -> String {
    text.chars().filter(|&c| c != '_').collect()
}

/// Whether `text` is a timestamp of <https://yaml.org/type/timestamp.html>: a
/// date `YYYY-MM-DD`, or a date and a time with an optional fraction and time
/// zone.  No calendar is consulted: `2001-13-45` matches.
fn is_yaml11_timestamp(text: &str) -> bool {
    /// The rest of `bytes` after `min` to `max` digits, if it starts with them.
    fn digits(bytes: &[u8], min: usize, max: usize) -> Option<&[u8]> {
        let count = bytes
            .iter()
            .take(max)
            .take_while(|b| b.is_ascii_digit())
            .count();
        (count >= min).then(|| bytes.get(count..)).flatten()
    }
    /// The rest of `bytes` after the byte `byte`.
    fn byte(bytes: &[u8], byte: u8) -> Option<&[u8]> {
        bytes.strip_prefix(&[byte])
    }
    /// `bytes` without its leading spaces and tabs.
    fn blanks(bytes: &[u8]) -> &[u8] {
        let count = bytes
            .iter()
            .take_while(|b| matches!(b, b' ' | b'\t'))
            .count();
        bytes.get(count..).unwrap_or_default()
    }
    /// Whether `bytes` is the time of day, fraction and time zone that follow
    /// the separator after the date.
    fn is_time(bytes: &[u8]) -> Option<bool> {
        let rest = digits(bytes, 1, 2)?;
        let rest = digits(byte(rest, b':')?, 2, 2)?;
        let rest = digits(byte(rest, b':')?, 2, 2)?;
        let rest = match byte(rest, b'.') {
            Some(fraction) => digits(fraction, 0, usize::MAX)?,
            None => rest,
        };
        // The time zone: `Z` after blanks, or an offset `[-+]hh(:mm)?` right
        // after the time.  The pattern takes blanks before `Z` alone, so the
        // page's own example `2001-12-14 21:59:43.10 -5`, which writes one
        // before an offset, is no timestamp.
        if rest.is_empty() || blanks(rest) == b"Z" {
            return Some(true);
        }
        let offset = byte(rest, b'-').or_else(|| byte(rest, b'+'))?;
        let rest = digits(offset, 1, 2)?;
        Some(rest.is_empty() || digits(byte(rest, b':')?, 2, 2)?.is_empty())
    }
    /// What follows the date `YYYY-M-D` at the start of `bytes`, whose month
    /// and day have `min` to two digits.
    fn after_date(bytes: &[u8], min: usize) -> Option<&[u8]> {
        let rest = digits(bytes, 4, 4)?;
        let rest = digits(byte(rest, b'-')?, min, 2)?;
        digits(byte(rest, b'-')?, min, 2)
    }

    let bytes = text.as_bytes();
    let is_ymd = after_date(bytes, 2).is_some_and(<[u8]>::is_empty);
    let is_date_and_time = || match after_date(bytes, 1)?.split_first()? {
        (b'T' | b't', time) => is_time(time),
        (b' ' | b'\t', time) => is_time(blanks(time)),
        _ => None,
    };
    is_ymd || is_date_and_time().unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Core schema plain-scalar dispatch (§10.3)
// ---------------------------------------------------------------------------

/// Resolve a plain scalar under the Core schema.
///
/// Dispatches on the first byte to prune the common-case `Str` outcome before
/// any pattern matcher runs. Each branch covers exactly the prefix set of the
/// matcher(s) it invokes — bytes outside the enumerated set can only be `Str`.
#[inline]
fn resolve_core_plain(value: &str) -> ResolvedTag {
    match value.as_bytes().first().copied() {
        // Empty string or "~" → null (the only two direct-return null forms).
        None => ResolvedTag::Null,
        Some(b'~') => {
            if value == "~" {
                ResolvedTag::Null
            } else {
                ResolvedTag::Str
            }
        }
        // "null" | "Null" | "NULL" start with 'n'/'N'; only null uses these.
        Some(b'n' | b'N') => {
            if is_core_null(value) {
                ResolvedTag::Null
            } else {
                ResolvedTag::Str
            }
        }
        // "true"/"True"/"TRUE"/"false"/"False"/"FALSE".
        Some(b't' | b'T' | b'f' | b'F') => {
            if is_core_bool(value) {
                ResolvedTag::Bool
            } else {
                ResolvedTag::Str
            }
        }
        // Decimal/octal/hex integers and decimal floats with a leading digit or sign.
        Some(b'-' | b'+' | b'0'..=b'9') => {
            if is_core_int(value) {
                ResolvedTag::Int
            } else if is_core_float(value) {
                ResolvedTag::Float
            } else {
                ResolvedTag::Str
            }
        }
        // ".inf"/".Inf"/".INF"/".nan"/".NaN"/".NAN" and leading-dot decimal floats.
        Some(b'.') => {
            if is_core_float(value) {
                ResolvedTag::Float
            } else {
                ResolvedTag::Str
            }
        }
        // Any other first byte cannot match null/bool/int/float — return Str directly.
        Some(_) => ResolvedTag::Str,
    }
}

// ---------------------------------------------------------------------------
// JSON schema plain-scalar dispatch (§10.2)
// ---------------------------------------------------------------------------

/// Resolve a plain scalar under the JSON schema.
///
/// Dispatch order: null → bool → int → float.  No fallback — unmatched
/// scalars return `Err(UnresolvedScalar)`.
///
/// The first matching row of the §10.2.2 table decides: `-0` matches the int
/// row `-?(0|[1-9][0-9]*)` and the float row, so it resolves to `Int`.
fn resolve_json_plain(value: &str) -> Result<ResolvedTag, UnresolvedScalar> {
    if is_json_null(value) {
        Ok(ResolvedTag::Null)
    } else if is_json_bool(value) {
        Ok(ResolvedTag::Bool)
    } else if is_json_int(value) {
        Ok(ResolvedTag::Int)
    } else if is_json_float(value) {
        Ok(ResolvedTag::Float)
    } else {
        Err(UnresolvedScalar)
    }
}

// ---------------------------------------------------------------------------
// Core schema matchers (§10.3.2 tag resolution table)
// ---------------------------------------------------------------------------

/// `null | Null | NULL | ~ | ""` (YAML 1.2.2 §10.3.2 null row).
#[must_use]
pub fn is_core_null(value: &str) -> bool {
    matches!(value, "null" | "Null" | "NULL" | "~" | "")
}

/// `true | True | TRUE | false | False | FALSE` (§10.3.2 bool row).
#[must_use]
pub fn is_core_bool(value: &str) -> bool {
    matches!(
        value,
        "true" | "True" | "TRUE" | "false" | "False" | "FALSE"
    )
}

/// One int row of the §10.3.2 table, with the part of the text that holds its
/// digits.  The one definition of each spelling: [`is_core_int`] asks whether a
/// row matches, [`scalar_value`] computes the value of the row that matched.
enum CoreInt<'a> {
    /// `[-+]?[0-9]+`: the whole text, sign included.
    Decimal(&'a str),
    /// `0o[0-7]+`: the digits after the prefix.
    Octal(&'a str),
    /// `0x[0-9a-fA-F]+`: the digits after the prefix.
    Hex(&'a str),
}

impl<'a> CoreInt<'a> {
    /// The int row that `text` matches.
    ///
    /// The `[-+]?` prefix appears **only** on the decimal row of the §10.3.2
    /// table.  Octal and hex rows are unsigned — a leading sign (`-0o10`,
    /// `+0xFF`) matches no int row.
    ///
    /// The decimal row takes leading zeros: `007` is the integer 7 and `0644`
    /// the integer 644, not an octal number.
    fn of(text: &'a str) -> Option<Self> {
        if let Some(digits) = text.strip_prefix("0o") {
            let matched = !digits.is_empty() && digits.bytes().all(|b| matches!(b, b'0'..=b'7'));
            return matched.then_some(Self::Octal(digits));
        }
        if let Some(digits) = text.strip_prefix("0x") {
            let matched = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit());
            return matched.then_some(Self::Hex(digits));
        }
        let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
        let matched = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
        matched.then_some(Self::Decimal(text))
    }

    /// The value of the row, or `None` when it does not fit an `i64`.
    ///
    /// The conversions see only text that the row has matched: ASCII digits of
    /// the row's base, and a sign on the decimal row alone.
    fn value(&self) -> Option<i64> {
        match self {
            Self::Decimal(text) => text.parse().ok(),
            Self::Octal(digits) => i64::from_str_radix(digits, 8).ok(),
            Self::Hex(digits) => i64::from_str_radix(digits, 16).ok(),
        }
    }
}

/// Decimal `[-+]?[0-9]+`, octal `0o[0-7]+`, hex `0x[0-9a-fA-F]+` (§10.3.2
/// int rows).  A decimal may have leading zeros (`007`).
#[must_use]
pub fn is_core_int(value: &str) -> bool {
    CoreInt::of(value).is_some()
}

/// One float row of the §10.3.2 table.  The one definition of each spelling:
/// [`is_core_float`] asks whether a row matches, [`scalar_value`] computes the
/// value of the row that matched.
enum CoreFloat<'a> {
    /// `[-+]?(\.[0-9]+|[0-9]+(\.[0-9]*)?)([eE][-+]?[0-9]+)?`: the whole text.
    Decimal(&'a str),
    /// `[-+]?(\.inf|\.Inf|\.INF)`.
    Infinity { negative: bool },
    /// `\.nan|\.NaN|\.NAN`.
    NotANumber,
}

impl<'a> CoreFloat<'a> {
    /// The float row that `text` matches.
    fn of(text: &'a str) -> Option<Self> {
        if matches!(text, ".nan" | ".NaN" | ".NAN") {
            return Some(Self::NotANumber);
        }
        let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
        if matches!(unsigned, ".inf" | ".Inf" | ".INF") {
            return Some(Self::Infinity {
                negative: text.starts_with('-'),
            });
        }
        is_core_decimal_float(unsigned).then_some(Self::Decimal(text))
    }

    /// The value of the row.  A decimal too large for an `f64` is an infinity.
    ///
    /// The conversion sees only text that the decimal row has matched, so it
    /// reads none of the words (`inf`, `nan`) that `f64` parsing knows.
    fn value(&self) -> Option<f64> {
        match self {
            Self::Decimal(text) => text.parse().ok(),
            Self::Infinity { negative: false } => Some(f64::INFINITY),
            Self::Infinity { negative: true } => Some(f64::NEG_INFINITY),
            Self::NotANumber => Some(f64::NAN),
        }
    }
}

/// Core float: decimal (`[-+]?(\.[0-9]+|[0-9]+(\.[0-9]*)?)([eE][-+]?[0-9]+)?`),
/// infinity (`[-+]?\.inf|\.Inf|\.INF`), not-a-number (`.nan|.NaN|.NAN`)
/// (§10.3.2 float rows).
///
/// A text of digits alone (`5`, `-12`) matches the decimal float row too, but
/// the table gives it to the int rows, which come first: this function says no
/// to it, so that it answers what an untagged plain scalar resolves to.
/// [`scalar_value`] reads `!!float 5` by the row itself.
#[must_use]
pub fn is_core_float(value: &str) -> bool {
    match CoreFloat::of(value) {
        Some(CoreFloat::Decimal(text)) => text.contains(['.', 'e', 'E']),
        Some(CoreFloat::Infinity { .. } | CoreFloat::NotANumber) => true,
        None => false,
    }
}

/// Check whether `s` (already sign-stripped) matches the Core decimal float
/// pattern: `(\.[0-9]+|[0-9]+(\.[0-9]*)?)([eE][-+]?[0-9]+)?`.
fn is_core_decimal_float(s: &str) -> bool {
    // Split off optional exponent first.
    let (mantissa, exp_part) = split_exponent(s);

    // Validate exponent if present.
    if exp_part.is_some_and(|exp| !is_valid_exponent_digits(exp)) {
        return false;
    }

    // Mantissa must be either:
    //   a) \.[0-9]+  — leading-dot form
    //   b) [0-9]+(\.[0-9]*)?  — digit(s) with optional fractional part
    mantissa.strip_prefix('.').map_or_else(
        || {
            // Digit-first form; the fractional part may be empty (e.g. `1.`).
            let (int_part, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
            !int_part.is_empty()
                && int_part.bytes().all(|b| b.is_ascii_digit())
                && frac.bytes().all(|b| b.is_ascii_digit())
        },
        // Leading-dot form: must have at least one digit after the dot.
        |after_dot| !after_dot.is_empty() && after_dot.bytes().all(|b| b.is_ascii_digit()),
    )
}

/// Split `s` at the first `e` or `E`, returning `(mantissa, Some(exponent_digits))`.
/// The exponent sign (`+`/`-`) is included in the returned exponent slice.
fn split_exponent(s: &str) -> (&str, Option<&str>) {
    s.find(['e', 'E'])
        .map_or((s, None), |pos| (&s[..pos], Some(&s[pos + 1..])))
}

/// Validate exponent digits: optional `+`/`-` followed by at least one ASCII digit.
fn is_valid_exponent_digits(exp: &str) -> bool {
    let digits = exp.strip_prefix(['-', '+']).unwrap_or(exp);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

// ---------------------------------------------------------------------------
// JSON schema matchers (§10.2.2 tag resolution table)
// ---------------------------------------------------------------------------

/// JSON null: exactly `"null"` (§10.2.2).
#[must_use]
pub fn is_json_null(value: &str) -> bool {
    value == "null"
}

/// JSON bool: `"true"` or `"false"` only (§10.2.2).
#[must_use]
pub fn is_json_bool(value: &str) -> bool {
    matches!(value, "true" | "false")
}

/// JSON int: `-?(0|[1-9][0-9]*)` (§10.2.2).
///
/// No `+` sign, no octal, no hex, no leading zeros.
#[must_use]
pub fn is_json_int(value: &str) -> bool {
    let unsigned = value.strip_prefix('-').unwrap_or(value);
    let mut bytes = unsigned.bytes();
    match bytes.next() {
        Some(b'0') => bytes.next().is_none(),
        Some(b'1'..=b'9') => bytes.all(|b| b.is_ascii_digit()),
        _ => false,
    }
}

/// JSON float: `-?(0|[1-9][0-9]*)(\.[0-9]*)?([eE][-+]?[0-9]+)?` (§10.2.2).
///
/// No `+` sign, no leading-dot form, no `.inf`, no `.nan`.
#[must_use]
pub fn is_json_float(value: &str) -> bool {
    // Strip optional leading minus (no + allowed).
    let unsigned = value.strip_prefix('-').unwrap_or(value);

    // Integer part: `0` or `[1-9][0-9]*`.
    let after_int = if let Some(rest) = unsigned.strip_prefix('0') {
        rest
    } else {
        let mut bytes = unsigned.bytes();
        match bytes.next() {
            Some(b'1'..=b'9') => {}
            _ => return false,
        }
        let consumed = 1 + bytes.take_while(u8::is_ascii_digit).count();
        &unsigned[consumed..]
    };

    // Optional fractional part: `\.[0-9]*`
    let after_frac = after_int.strip_prefix('.').map_or(after_int, |rest| {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        &rest[digits..]
    });

    // Optional exponent: `[eE][-+]?[0-9]+`
    let after_exp = if let Some(exp_rest) = after_frac
        .strip_prefix('e')
        .or_else(|| after_frac.strip_prefix('E'))
    {
        let digits_start = exp_rest.strip_prefix(['-', '+']).unwrap_or(exp_rest);
        if digits_start.is_empty() || !digits_start.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        ""
    } else {
        after_frac
    };

    // Must have consumed the entire string.
    after_exp.is_empty()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::Chomp;
    use rstest::rstest;

    // ── 1. ResolvedTag::as_str() ───────────────────────────────────────────

    #[rstest]
    #[case::str_tag(ResolvedTag::Str, "tag:yaml.org,2002:str")]
    #[case::int_tag(ResolvedTag::Int, "tag:yaml.org,2002:int")]
    #[case::float_tag(ResolvedTag::Float, "tag:yaml.org,2002:float")]
    #[case::bool_tag(ResolvedTag::Bool, "tag:yaml.org,2002:bool")]
    #[case::null_tag(ResolvedTag::Null, "tag:yaml.org,2002:null")]
    #[case::seq_tag(ResolvedTag::Seq, "tag:yaml.org,2002:seq")]
    #[case::map_tag(ResolvedTag::Map, "tag:yaml.org,2002:map")]
    fn resolved_tag_as_str_returns_uri(#[case] tag: ResolvedTag, #[case] expected: &str) {
        assert_eq!(tag.as_str(), expected);
    }

    // ── 2. Core regex matchers ─────────────────────────────────────────────

    // is_core_null — true

    #[rstest]
    #[case::null_lowercase("null")]
    #[case::null_titlecase("Null")]
    #[case::null_uppercase("NULL")]
    #[case::tilde("~")]
    #[case::empty("")]
    fn is_core_null_returns_true(#[case] input: &str) {
        assert!(is_core_null(input));
    }

    // is_core_null — false

    #[rstest]
    #[case::none_string("none")]
    #[case::nil_string("nil")]
    #[case::mixed_case_null("nUll")]
    #[case::single_space(" ")]
    #[case::json_null_inside_word("nullX")]
    fn is_core_null_returns_false(#[case] input: &str) {
        assert!(!is_core_null(input));
    }

    // is_core_bool — true

    #[rstest]
    #[case::true_lowercase("true")]
    #[case::true_titlecase("True")]
    #[case::true_uppercase("TRUE")]
    #[case::false_lowercase("false")]
    #[case::false_titlecase("False")]
    #[case::false_uppercase("FALSE")]
    fn is_core_bool_returns_true(#[case] input: &str) {
        assert!(is_core_bool(input));
    }

    // is_core_bool — false

    #[rstest]
    #[case::yaml11_yes("yes")]
    #[case::yaml11_no("no")]
    #[case::yaml11_on("on")]
    #[case::yaml11_off("off")]
    #[case::mixed_case_true("tRue")]
    #[case::integer_one("1")]
    #[case::integer_zero("0")]
    fn is_core_bool_returns_false(#[case] input: &str) {
        assert!(!is_core_bool(input));
    }

    // is_core_int — true

    #[rstest]
    #[case::decimal_zero("0")]
    #[case::decimal_positive("42")]
    #[case::decimal_negative("-1")]
    #[case::decimal_plus_prefix("+100")]
    #[case::decimal_signed_negative("-42")]
    #[case::decimal_signed_positive("+42")]
    #[case::octal("0o17")]
    #[case::octal_unsigned("0o10")]
    #[case::hex_lower("0xff")]
    #[case::hex_upper("0xFF")]
    // §10.3.2: the decimal row `[-+]? [0-9]+` takes leading zeros.
    #[case::leading_zeros("007")]
    #[case::double_zero("00")]
    #[case::minus_leading_zero("-0644")]
    #[case::plus_leading_zero("+007")]
    fn is_core_int_returns_true(#[case] input: &str) {
        assert!(is_core_int(input));
    }

    // is_core_int — false

    #[rstest]
    #[case::empty("")]
    #[case::sign_only_plus("+")]
    #[case::sign_only_minus("-")]
    #[case::float_with_dot("3.14")]
    #[case::float_exp("1e5")]
    #[case::octal_prefix_only("0o")]
    #[case::hex_prefix_only("0x")]
    #[case::alpha_string("abc")]
    // §10.3.2: sign is decimal-only; signed octal/hex must fall through to !!str
    #[case::signed_octal_negative("-0o10")]
    #[case::signed_octal_positive("+0o10")]
    #[case::signed_hex_negative("-0xFF")]
    #[case::signed_hex_positive("+0xFF")]
    fn is_core_int_returns_false(#[case] input: &str) {
        assert!(!is_core_int(input));
    }

    // is_core_float — true

    #[rstest]
    #[case::decimal_dot("3.14")]
    #[case::decimal_no_integer_part(".5")]
    #[case::exponent_only("1e10")]
    #[case::exponent_negative("1.5E-3")]
    #[case::positive_signed_float("+1.0")]
    #[case::negative_float("-0.5")]
    #[case::inf_lowercase(".inf")]
    #[case::inf_titlecase(".Inf")]
    #[case::inf_uppercase(".INF")]
    #[case::neg_inf_lowercase("-.inf")]
    #[case::neg_inf_titlecase("-.Inf")]
    #[case::neg_inf_uppercase("-.INF")]
    #[case::pos_inf("+.inf")]
    #[case::nan_lowercase(".nan")]
    #[case::nan_titlecase(".NaN")]
    #[case::nan_uppercase(".NAN")]
    fn is_core_float_returns_true(#[case] input: &str) {
        assert!(is_core_float(input));
    }

    // is_core_float — false

    #[rstest]
    #[case::bare_integer("42")]
    #[case::empty("")]
    #[case::bare_inf_no_dot("inf")]
    #[case::bare_nan_no_dot("nan")]
    #[case::sign_only("+")]
    #[case::dot_only(".")]
    fn is_core_float_returns_false(#[case] input: &str) {
        assert!(!is_core_float(input));
    }

    // ── 3. JSON regex matchers ─────────────────────────────────────────────

    // is_json_null

    #[test]
    fn is_json_null_returns_true() {
        assert!(is_json_null("null"));
    }

    #[rstest]
    #[case::null_titlecase("Null")]
    #[case::null_uppercase("NULL")]
    #[case::tilde("~")]
    #[case::empty("")]
    fn is_json_null_returns_false(#[case] input: &str) {
        assert!(!is_json_null(input));
    }

    // is_json_bool

    #[rstest]
    #[case::true_lowercase("true")]
    #[case::false_lowercase("false")]
    fn is_json_bool_returns_true(#[case] input: &str) {
        assert!(is_json_bool(input));
    }

    #[rstest]
    #[case::true_titlecase("True")]
    #[case::true_uppercase("TRUE")]
    #[case::false_titlecase("False")]
    #[case::false_uppercase("FALSE")]
    fn is_json_bool_returns_false(#[case] input: &str) {
        assert!(!is_json_bool(input));
    }

    // is_json_int

    #[rstest]
    #[case::zero("0")]
    #[case::positive_decimal("42")]
    #[case::negative_decimal("-1")]
    #[case::negative_multi("-100")]
    #[case::large_negative("-9999")]
    // §10.2.2 int row `-?(0|[1-9][0-9]*)`; Example 10.8 lists `-0` as an integer.
    #[case::minus_zero("-0")]
    fn is_json_int_returns_true(#[case] input: &str) {
        assert!(is_json_int(input));
    }

    #[rstest]
    #[case::plus_prefix("+42")]
    #[case::plus_zero("+0")]
    #[case::minus_double_zero("-00")]
    #[case::double_zero("00")]
    #[case::minus_leading_zero("-01")]
    #[case::two_minus_signs("--0")]
    #[case::minus_zero_with_fraction("-0.0")]
    #[case::minus_zero_with_exponent("-0e0")]
    #[case::minus_after_zero("0-")]
    #[case::space_after_minus("- 0")]
    #[case::minus_and_non_ascii_digit("-\u{660}")]
    #[case::minus_and_multibyte_letter("-\u{e9}")]
    #[case::leading_zeros("007")]
    #[case::octal("0o17")]
    #[case::hex("0xFF")]
    #[case::empty("")]
    #[case::sign_only_plus("+")]
    #[case::sign_only_minus("-")]
    fn is_json_int_returns_false(#[case] input: &str) {
        assert!(!is_json_int(input));
    }

    // is_json_float

    #[rstest]
    #[case::zero_float_simple("0.5")]
    #[case::negative_with_decimal("-1.5")]
    #[case::with_exponent("1e10")]
    #[case::with_negative_exponent("-1.5e-3")]
    // `-0` matches the float row too; the int row comes first in the table.
    #[case::minus_zero("-0")]
    // bare `0` matches the integer part with no fractional or exponent.
    #[case::zero_alone("0")]
    fn is_json_float_returns_true(#[case] input: &str) {
        assert!(is_json_float(input));
    }

    #[rstest]
    #[case::plus_prefix("+1.5")]
    #[case::inf_dot(".inf")]
    #[case::nan_dot(".nan")]
    #[case::leading_dot(".5")]
    #[case::empty("")]
    #[case::sign_only("-")]
    fn is_json_float_returns_false(#[case] input: &str) {
        assert!(!is_json_float(input));
    }

    // ── 4. resolve_scalar ─────────────────────────────────────────────────

    // 4a. Failsafe schema

    #[rstest]
    #[case::plain_null(ScalarStyle::Plain, "null", None)]
    #[case::single_quoted_true(ScalarStyle::SingleQuoted, "true", None)]
    #[case::double_quoted_int(ScalarStyle::DoubleQuoted, "42", None)]
    #[case::literal_block(ScalarStyle::Literal(Chomp::Clip), "hello", None)]
    #[case::folded_block(ScalarStyle::Folded(Chomp::Strip), "world", None)]
    fn resolve_scalar_failsafe_always_str(
        #[case] style: ScalarStyle,
        #[case] value: &str,
        #[case] source_tag: Option<&str>,
    ) {
        assert_eq!(
            resolve_scalar(Schema::Failsafe, style, value, source_tag),
            Ok(Some(ResolvedTag::Str))
        );
    }

    #[test]
    fn resolve_scalar_failsafe_explicit_tag_passthrough() {
        let result = resolve_scalar(
            Schema::Failsafe,
            ScalarStyle::Plain,
            "null",
            Some("tag:yaml.org,2002:str"),
        );
        assert_eq!(result, Ok(None));
    }

    // 4b. Core schema

    #[rstest]
    #[case::plain_null_lowercase(ScalarStyle::Plain, "null", None, ResolvedTag::Null)]
    #[case::plain_null_tilde(ScalarStyle::Plain, "~", None, ResolvedTag::Null)]
    #[case::plain_null_empty(ScalarStyle::Plain, "", None, ResolvedTag::Null)]
    // §10.3.2: only `~` alone is null; a path or other text that starts with it is a string
    #[case::plain_tilde_path_is_str(ScalarStyle::Plain, "~/bin", None, ResolvedTag::Str)]
    #[case::plain_tilde_letter_is_str(ScalarStyle::Plain, "~x", None, ResolvedTag::Str)]
    #[case::plain_bool_true_lower(ScalarStyle::Plain, "true", None, ResolvedTag::Bool)]
    #[case::plain_bool_false_upper(ScalarStyle::Plain, "FALSE", None, ResolvedTag::Bool)]
    #[case::plain_int_decimal(ScalarStyle::Plain, "42", None, ResolvedTag::Int)]
    #[case::plain_int_octal(ScalarStyle::Plain, "0o17", None, ResolvedTag::Int)]
    #[case::plain_int_hex(ScalarStyle::Plain, "0xFF", None, ResolvedTag::Int)]
    #[case::plain_float_decimal(ScalarStyle::Plain, "3.14", None, ResolvedTag::Float)]
    #[case::plain_float_inf(ScalarStyle::Plain, ".inf", None, ResolvedTag::Float)]
    #[case::plain_float_nan(ScalarStyle::Plain, ".nan", None, ResolvedTag::Float)]
    #[case::plain_unmatched_str(ScalarStyle::Plain, "hello", None, ResolvedTag::Str)]
    // §10.3.2: the decimal int row takes leading zeros.
    #[case::plain_leading_zeros(ScalarStyle::Plain, "007", None, ResolvedTag::Int)]
    #[case::plain_leading_zero_not_octal(ScalarStyle::Plain, "0899", None, ResolvedTag::Int)]
    #[case::plain_signed_leading_zero(ScalarStyle::Plain, "-0644", None, ResolvedTag::Int)]
    #[case::plain_leading_zero_underscore(ScalarStyle::Plain, "0_644", None, ResolvedTag::Str)]
    // §10.3.2: signed octal/hex fall through to !!str (sign is decimal-only)
    #[case::signed_octal_is_str(ScalarStyle::Plain, "-0o10", None, ResolvedTag::Str)]
    #[case::signed_hex_is_str(ScalarStyle::Plain, "+0xFF", None, ResolvedTag::Str)]
    #[case::single_quoted_null(ScalarStyle::SingleQuoted, "null", None, ResolvedTag::Str)]
    #[case::double_quoted_true(ScalarStyle::DoubleQuoted, "true", None, ResolvedTag::Str)]
    #[case::literal_any(ScalarStyle::Literal(Chomp::Clip), "42", None, ResolvedTag::Str)]
    #[case::folded_any(ScalarStyle::Folded(Chomp::Keep), "null", None, ResolvedTag::Str)]
    fn resolve_scalar_core(
        #[case] style: ScalarStyle,
        #[case] value: &str,
        #[case] source_tag: Option<&str>,
        #[case] expected: ResolvedTag,
    ) {
        assert_eq!(
            resolve_scalar(Schema::Core, style, value, source_tag),
            Ok(Some(expected))
        );
    }

    #[test]
    fn resolve_scalar_core_explicit_tag_passthrough() {
        let result = resolve_scalar(
            Schema::Core,
            ScalarStyle::Plain,
            "null",
            Some("tag:yaml.org,2002:int"),
        );
        assert_eq!(result, Ok(None));
    }

    // 4c. JSON schema

    #[rstest]
    // null
    #[case::plain_null_lowercase(ScalarStyle::Plain, "null", None, Ok(Some(ResolvedTag::Null)))]
    // JSON rejects Core-only null forms
    #[case::plain_null_tilde_rejected(ScalarStyle::Plain, "~", None, Err(UnresolvedScalar))]
    #[case::plain_empty_rejected(ScalarStyle::Plain, "", None, Err(UnresolvedScalar))]
    // bool
    #[case::plain_bool_true_lower(ScalarStyle::Plain, "true", None, Ok(Some(ResolvedTag::Bool)))]
    #[case::plain_bool_true_upper_rejected(ScalarStyle::Plain, "TRUE", None, Err(UnresolvedScalar))]
    // int
    #[case::plain_int_decimal(ScalarStyle::Plain, "42", None, Ok(Some(ResolvedTag::Int)))]
    #[case::plain_int_zero(ScalarStyle::Plain, "0", None, Ok(Some(ResolvedTag::Int)))]
    #[case::plain_int_negative(ScalarStyle::Plain, "-1", None, Ok(Some(ResolvedTag::Int)))]
    #[case::plain_int_plus_rejected(ScalarStyle::Plain, "+42", None, Err(UnresolvedScalar))]
    // §10.2.2: the int row `-?(0|[1-9][0-9]*)` matches `-0` before the float row.
    #[case::plain_minus_zero_is_int(ScalarStyle::Plain, "-0", None, Ok(Some(ResolvedTag::Int)))]
    #[case::plain_minus_zero_with_fraction_is_float(
        ScalarStyle::Plain,
        "-0.0",
        None,
        Ok(Some(ResolvedTag::Float))
    )]
    #[case::plain_minus_zero_with_exponent_is_float(
        ScalarStyle::Plain,
        "-0e0",
        None,
        Ok(Some(ResolvedTag::Float))
    )]
    #[case::plain_plus_zero_rejected(ScalarStyle::Plain, "+0", None, Err(UnresolvedScalar))]
    #[case::plain_minus_double_zero_rejected(
        ScalarStyle::Plain,
        "-00",
        None,
        Err(UnresolvedScalar)
    )]
    #[case::plain_minus_alone_rejected(ScalarStyle::Plain, "-", None, Err(UnresolvedScalar))]
    #[case::plain_octal_rejected(ScalarStyle::Plain, "0o17", None, Err(UnresolvedScalar))]
    #[case::plain_hex_rejected(ScalarStyle::Plain, "0xFF", None, Err(UnresolvedScalar))]
    // float
    #[case::plain_float_decimal(ScalarStyle::Plain, "1.5", None, Ok(Some(ResolvedTag::Float)))]
    #[case::plain_float_inf_rejected(ScalarStyle::Plain, ".inf", None, Err(UnresolvedScalar))]
    #[case::plain_float_nan_rejected(ScalarStyle::Plain, ".nan", None, Err(UnresolvedScalar))]
    #[case::plain_float_plus_rejected(ScalarStyle::Plain, "+1.5", None, Err(UnresolvedScalar))]
    // unmatched
    #[case::plain_unmatched_rejected(ScalarStyle::Plain, "hello", None, Err(UnresolvedScalar))]
    // non-plain styles → Str (no pattern matching)
    #[case::single_quoted_becomes_str(
        ScalarStyle::SingleQuoted,
        "null",
        None,
        Ok(Some(ResolvedTag::Str))
    )]
    #[case::double_quoted_becomes_str(
        ScalarStyle::DoubleQuoted,
        "true",
        None,
        Ok(Some(ResolvedTag::Str))
    )]
    #[case::literal_becomes_str(
        ScalarStyle::Literal(Chomp::Clip),
        "42",
        None,
        Ok(Some(ResolvedTag::Str))
    )]
    #[case::folded_becomes_str(
        ScalarStyle::Folded(Chomp::Strip),
        "null",
        None,
        Ok(Some(ResolvedTag::Str))
    )]
    fn resolve_scalar_json(
        #[case] style: ScalarStyle,
        #[case] value: &str,
        #[case] source_tag: Option<&str>,
        #[case] expected: Result<Option<ResolvedTag>, UnresolvedScalar>,
    ) {
        assert_eq!(
            resolve_scalar(Schema::Json, style, value, source_tag),
            expected
        );
    }

    #[test]
    fn resolve_scalar_json_explicit_tag_passthrough() {
        let result = resolve_scalar(Schema::Json, ScalarStyle::Plain, "null", Some("!custom"));
        assert_eq!(result, Ok(None));
    }

    // 4d. source_tag passthrough — cross-schema

    #[test]
    fn resolve_scalar_explicit_tag_returns_none_failsafe() {
        assert_eq!(
            resolve_scalar(
                Schema::Failsafe,
                ScalarStyle::Plain,
                "null",
                Some("anything")
            ),
            Ok(None)
        );
    }

    #[test]
    fn resolve_scalar_explicit_tag_returns_none_json() {
        assert_eq!(
            resolve_scalar(Schema::Json, ScalarStyle::Plain, "null", Some("anything")),
            Ok(None)
        );
    }

    #[test]
    fn resolve_scalar_explicit_tag_returns_none_core() {
        assert_eq!(
            resolve_scalar(Schema::Core, ScalarStyle::Plain, "null", Some("anything")),
            Ok(None)
        );
    }

    // ── 5. resolve_collection ─────────────────────────────────────────────

    #[rstest]
    #[case::failsafe_sequence_no_tag(
        Schema::Failsafe,
        CollectionKind::Sequence,
        None,
        Some(ResolvedTag::Seq)
    )]
    #[case::failsafe_mapping_no_tag(
        Schema::Failsafe,
        CollectionKind::Mapping,
        None,
        Some(ResolvedTag::Map)
    )]
    #[case::json_sequence_no_tag(
        Schema::Json,
        CollectionKind::Sequence,
        None,
        Some(ResolvedTag::Seq)
    )]
    #[case::json_mapping_no_tag(
        Schema::Json,
        CollectionKind::Mapping,
        None,
        Some(ResolvedTag::Map)
    )]
    #[case::core_sequence_no_tag(
        Schema::Core,
        CollectionKind::Sequence,
        None,
        Some(ResolvedTag::Seq)
    )]
    #[case::core_mapping_no_tag(
        Schema::Core,
        CollectionKind::Mapping,
        None,
        Some(ResolvedTag::Map)
    )]
    #[case::failsafe_sequence_explicit_tag(
        Schema::Failsafe,
        CollectionKind::Sequence,
        Some("!custom"),
        None
    )]
    #[case::failsafe_mapping_explicit_tag(
        Schema::Failsafe,
        CollectionKind::Mapping,
        Some("tag:yaml.org,2002:map"),
        None
    )]
    #[case::core_sequence_explicit_tag(Schema::Core, CollectionKind::Sequence, Some("!seq"), None)]
    #[case::json_mapping_explicit_tag(Schema::Json, CollectionKind::Mapping, Some("!map"), None)]
    fn resolve_collection_dispatch(
        #[case] schema: Schema,
        #[case] kind: CollectionKind,
        #[case] source_tag: Option<&str>,
        #[case] expected: Option<ResolvedTag>,
    ) {
        assert_eq!(resolve_collection(schema, kind, source_tag), expected);
    }

    // ── scalar_value ───────────────────────────────────────────────────────

    const INT: &str = "tag:yaml.org,2002:int";
    const FLOAT: &str = "tag:yaml.org,2002:float";

    // YAML 1.2.2 §10.3.2, int rows: `[-+]? [0-9]+`, `0o [0-7]+`,
    // `0x [0-9a-fA-F]+`.
    #[rstest]
    #[case::decimal("42", Some(42))]
    #[case::decimal_zero("0", Some(0))]
    #[case::decimal_minus("-17", Some(-17))]
    #[case::decimal_plus("+17", Some(17))]
    #[case::octal("0o17", Some(15))]
    #[case::hex_lower("0x1f", Some(31))]
    #[case::hex_upper("0x1F", Some(31))]
    // The decimal row reads leading zeros as part of a decimal number.
    #[case::leading_zeros("007", Some(7))]
    #[case::leading_zero_is_decimal("0644", Some(644))]
    #[case::leading_zero_not_octal("0899", Some(899))]
    #[case::minus_leading_zero("-0644", Some(-644))]
    #[case::plus_leading_zeros("+007", Some(7))]
    #[case::double_zero("00", Some(0))]
    #[case::minus_zero("-0", Some(0))]
    #[case::minus_double_zero("-00", Some(0))]
    #[case::largest_behind_zeros("0009223372036854775807", Some(i64::MAX))]
    #[case::smallest_behind_zeros("-0009223372036854775808", Some(i64::MIN))]
    #[case::above_largest_behind_zeros("0009223372036854775808", None)]
    #[case::below_smallest_behind_zeros("-0009223372036854775809", None)]
    #[case::largest("9223372036854775807", Some(i64::MAX))]
    #[case::above_largest("9223372036854775808", None)]
    #[case::smallest("-9223372036854775808", Some(i64::MIN))]
    #[case::below_smallest("-9223372036854775809", None)]
    #[case::hex_largest("0x7FFFFFFFFFFFFFFF", Some(i64::MAX))]
    #[case::hex_above_largest("0x8000000000000000", None)]
    #[case::hex_all_bits("0xFFFFFFFFFFFFFFFF", None)]
    #[case::octal_largest("0o777777777777777777777", Some(i64::MAX))]
    #[case::octal_above_largest("0o7777777777777777777777", None)]
    fn core_int_value(#[case] text: &str, #[case] value: Option<i64>) {
        assert_eq!(
            scalar_value(Schema::Core, INT, text),
            Some(ScalarValue::Int(value))
        );
    }

    #[rstest]
    #[case::decimal(&"9".repeat(10_000))]
    #[case::hex(&format!("0x{}", "f".repeat(10_000)))]
    #[case::octal(&format!("0o{}", "7".repeat(10_000)))]
    fn core_int_of_many_digits_is_an_integer_without_value(#[case] text: &str) {
        assert_eq!(
            scalar_value(Schema::Core, INT, text),
            Some(ScalarValue::Int(None))
        );
    }

    #[test]
    fn core_int_behind_many_zeros_has_its_value() {
        let text = format!("{}1", "0".repeat(10_000));
        assert_eq!(
            scalar_value(Schema::Core, INT, &text),
            Some(ScalarValue::Int(Some(1)))
        );
    }

    // Text that no int row of §10.3.2 matches has no value as an integer.
    #[rstest]
    #[case::empty("")]
    #[case::word("abc")]
    #[case::sign_alone("-")]
    #[case::signed_octal("-0o10")]
    #[case::plus_signed_octal("+0o7")]
    #[case::signed_hex("+0x1F")]
    #[case::sign_after_octal_prefix("0o+7")]
    #[case::sign_after_hex_prefix("0x-1")]
    #[case::octal_prefix_alone("0o")]
    #[case::hex_prefix_alone("0x")]
    #[case::octal_digit_out_of_base("0o8")]
    #[case::leading_space(" 5")]
    #[case::fullwidth_digit("\u{FF15}")]
    #[case::arabic_indic_digit("\u{0661}")]
    #[case::underscore("1_0")]
    #[case::underscore_after_leading_zero("0_644")]
    #[case::trailing_space("0644 ")]
    #[case::float_spelling("1.5")]
    fn core_int_tag_on_other_text_has_no_value(#[case] text: &str) {
        assert_eq!(scalar_value(Schema::Core, INT, text), None);
    }

    // YAML 1.2.2 §10.3.2, float rows:
    // `[-+]? ( \. [0-9]+ | [0-9]+ ( \. [0-9]* )? ) ( [eE] [-+]? [0-9]+ )?`,
    // `[-+]? ( \.inf | \.Inf | \.INF )`.
    #[rstest]
    #[case::fraction("3.25", 3.25)]
    #[case::trailing_dot("1.", 1.0)]
    #[case::plus_trailing_dot("+1.", 1.0)]
    #[case::leading_dot(".5", 0.5)]
    #[case::minus_leading_dot("-.5", -0.5)]
    #[case::dot_then_exponent("1.e5", 100_000.0)]
    #[case::upper_exponent_with_sign("1.E+5", 100_000.0)]
    #[case::signed_with_negative_exponent("+1e-3", 0.001)]
    #[case::exponent_without_dot("1e3", 1000.0)]
    #[case::digits_alone("5", 5.0)]
    #[case::too_large_is_infinity("1e400", f64::INFINITY)]
    #[case::infinity(".inf", f64::INFINITY)]
    #[case::plus_infinity("+.Inf", f64::INFINITY)]
    #[case::minus_infinity("-.INF", f64::NEG_INFINITY)]
    fn core_float_value(#[case] text: &str, #[case] value: f64) {
        assert_eq!(
            scalar_value(Schema::Core, FLOAT, text),
            Some(ScalarValue::Float(value))
        );
    }

    #[test]
    fn core_float_negative_zero_keeps_its_sign() {
        let Some(ScalarValue::Float(value)) = scalar_value(Schema::Core, FLOAT, "-0.0") else {
            panic!("-0.0 matches the decimal float row");
        };
        assert!(value == 0.0 && value.is_sign_negative());
    }

    // §10.3.2: `\.nan | \.NaN | \.NAN`.
    #[rstest]
    #[case::lower(".nan")]
    #[case::mixed(".NaN")]
    #[case::upper(".NAN")]
    fn core_float_not_a_number(#[case] text: &str) {
        let Some(ScalarValue::Float(value)) = scalar_value(Schema::Core, FLOAT, text) else {
            panic!("{text} matches the not-a-number row");
        };
        assert!(value.is_nan());
    }

    // Text that no float row of §10.3.2 matches has no value as a float; the
    // words that `f64` parsing knows are among it.
    #[rstest]
    #[case::empty("")]
    #[case::inf_word("inf")]
    #[case::infinity_word("infinity")]
    #[case::nan_word("nan")]
    #[case::nan_word_mixed("NaN")]
    #[case::signed_nan("-.nan")]
    #[case::underscore("1_0.5")]
    #[case::dot_alone(".")]
    #[case::exponent_without_digits("1e")]
    #[case::two_dots("1.2.3")]
    #[case::octal_spelling("0o17")]
    fn core_float_tag_on_other_text_has_no_value(#[case] text: &str) {
        assert_eq!(scalar_value(Schema::Core, FLOAT, text), None);
    }

    #[rstest]
    #[case::null_empty("tag:yaml.org,2002:null", "", Some(ScalarValue::Null))]
    #[case::null_tilde("tag:yaml.org,2002:null", "~", Some(ScalarValue::Null))]
    #[case::null_tag_on_other_text("tag:yaml.org,2002:null", "x", None)]
    #[case::bool_true("tag:yaml.org,2002:bool", "True", Some(ScalarValue::Bool(true)))]
    #[case::bool_false("tag:yaml.org,2002:bool", "FALSE", Some(ScalarValue::Bool(false)))]
    #[case::bool_tag_on_yaml11_word("tag:yaml.org,2002:bool", "yes", None)]
    #[case::string("tag:yaml.org,2002:str", "5", Some(ScalarValue::Str))]
    #[case::tag_the_schema_does_not_know("!custom", "5", Some(ScalarValue::Str))]
    #[case::timestamp_tag("tag:yaml.org,2002:timestamp", "2001-12-14", Some(ScalarValue::Str))]
    fn core_value_of_other_tags(
        #[case] tag: &str,
        #[case] text: &str,
        #[case] value: Option<ScalarValue>,
    ) {
        assert_eq!(scalar_value(Schema::Core, tag, text), value);
    }

    // YAML 1.2.2 §10.2.2: `-? ( 0 | [1-9] [0-9]* )` and
    // `-? ( 0 | [1-9] [0-9]* ) ( \. [0-9]* )? ( [eE] [-+]? [0-9]+ )?`.
    #[rstest]
    #[case::int(INT, "-12", Some(ScalarValue::Int(Some(-12))))]
    #[case::int_out_of_range(INT, "9223372036854775808", Some(ScalarValue::Int(None)))]
    #[case::int_with_plus(INT, "+12", None)]
    // §10.2.2: `-? ( 0 | [1-9] [0-9]* )` takes no leading zero.
    #[case::int_with_leading_zeros(INT, "007", None)]
    #[case::int_hex(INT, "0x1F", None)]
    #[case::float(FLOAT, "-1.5e2", Some(ScalarValue::Float(-150.0)))]
    #[case::float_leading_dot(FLOAT, ".5", None)]
    #[case::float_infinity(FLOAT, ".inf", None)]
    #[case::bool_true("tag:yaml.org,2002:bool", "true", Some(ScalarValue::Bool(true)))]
    #[case::bool_capitalised("tag:yaml.org,2002:bool", "True", None)]
    #[case::null("tag:yaml.org,2002:null", "null", Some(ScalarValue::Null))]
    #[case::null_tilde("tag:yaml.org,2002:null", "~", None)]
    #[case::string("tag:yaml.org,2002:str", "5", Some(ScalarValue::Str))]
    fn json_value_follows_the_json_rows(
        #[case] tag: &str,
        #[case] text: &str,
        #[case] value: Option<ScalarValue>,
    ) {
        assert_eq!(scalar_value(Schema::Json, tag, text), value);
    }

    #[rstest]
    #[case::int(INT, "5")]
    #[case::bool("tag:yaml.org,2002:bool", "true")]
    #[case::string("tag:yaml.org,2002:str", "x")]
    fn failsafe_value_is_always_a_string(#[case] tag: &str, #[case] text: &str) {
        assert_eq!(
            scalar_value(Schema::Failsafe, tag, text),
            Some(ScalarValue::Str)
        );
    }
}
