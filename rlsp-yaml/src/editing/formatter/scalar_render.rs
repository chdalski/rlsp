// SPDX-License-Identifier: MIT

use std::fmt::Write as _;

use rlsp_fmt::{Doc, concat, hard_line, indent, line_suffix, text};
use rlsp_yaml_parser::schema::resolve_scalar;
use rlsp_yaml_parser::{Chomp, ResolvedTag, ScalarStyle, Schema};

use crate::server::YamlVersion;

use super::options::YamlFormatOptions;

/// The URI prefix of the YAML Core Schema tags (`!!str` is `tag:yaml.org,2002:str`).
pub(super) const CORE_TAG_PREFIX: &str = "tag:yaml.org,2002:";

/// Returns `true` if the tag string is a YAML Core Schema tag.
pub(super) fn is_core_schema_tag(tag: &str) -> bool {
    tag.starts_with(CORE_TAG_PREFIX)
}

/// A kind of quotes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Quote {
    Single,
    Double,
}

impl Quote {
    const fn of(style: ScalarStyle) -> Option<Self> {
        match style {
            ScalarStyle::SingleQuoted => Some(Self::Single),
            ScalarStyle::DoubleQuoted => Some(Self::Double),
            ScalarStyle::Plain | ScalarStyle::Literal(_) | ScalarStyle::Folded(_) => None,
        }
    }

    const fn mark(self) -> char {
        match self {
            Self::Single => '\'',
            Self::Double => '"',
        }
    }

    /// `text` between the quotes; the caller has made it valid for the kind.
    fn around(self, text: &str) -> String {
        let mark = self.mark();
        format!("{mark}{text}{mark}")
    }

    /// `value` in quotes of this kind, with the escapes the kind needs.  Single
    /// quotes cannot write a value that `needs_escape`.
    fn write(self, value: &str) -> String {
        match self {
            Self::Single => self.around(&value.replace('\'', "''")),
            Self::Double => self.around(&escape_double_quoted(value)),
        }
    }
}

/// A scalar that is no block scalar, as the formatter prints it.
pub(super) struct ScalarText {
    /// The text, with its quotes.
    pub(super) text: String,
    /// Whether the text is a plain scalar, which takes its type from the schema;
    /// in quotes it is a string.
    pub(super) plain: bool,
}

impl ScalarText {
    fn plain(value: &str) -> Self {
        Self {
            text: value.to_owned(),
            plain: true,
        }
    }

    const fn quoted(text: String) -> Self {
        Self { text, plain: false }
    }
}

/// A scalar that is no block scalar, and where it prints.
#[derive(Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each bool is one fact of the place the scalar prints at, read by its own check of the quote decision"
)]
pub(super) struct FlowScalar<'a> {
    pub(super) value: &'a str,
    pub(super) style: ScalarStyle,
    /// The text of the document at the node's span.  It is the scalar as it was
    /// written only for a node that is as loaded (see `Print`).
    pub(super) span_text: Option<&'a str>,
    /// In a flow collection.
    pub(super) in_flow: bool,
    /// An item of a flow sequence, where an empty plain scalar prints `""`.
    pub(super) flow_seq_item: bool,
    /// A key that a `:` follows directly.  A `:` at the end of a plain scalar
    /// is part of it only where a character that may continue a plain scalar
    /// follows it (YAML 1.2.2 [130] `ns-plain-char`), as the `:` after a key
    /// does: `a::` is the key `a:`.  An indicator alone starts a plain scalar
    /// before that `:` too: `-: 1` is the key `-` (see
    /// `reads_as_another_node_on_its_own_line`).  Set it only where the printer
    /// writes the `:` directly after the scalar: elsewhere both print plain and
    /// read back as other nodes.
    pub(super) colon_follows: bool,
    /// The scalar can print at the start of a line, column 0, with no
    /// properties before it: the root or a key of a root mapping (see
    /// `Tree::may_start_a_line`).  Only there does a plain scalar that starts
    /// with `---` or `...` read as a document marker.
    pub(super) at_margin: bool,
}

/// Decide how `scalar` prints: plain, in single quotes or in double quotes, and
/// with which text.  Every quote kind of the output is decided here.
///
/// A scalar written plain stays plain, except where it would not read back as
/// the same scalar.  For a scalar written in quotes, in this order:
///
/// 1. A value only double quotes can write prints in double quotes.
/// 2. With `format_remove_unneeded_quotes` it prints plain where the plain
///    scalar reads as the same string.
/// 3. With `preserve_quotes` it keeps its kind of quotes.
/// 4. Otherwise the kind follows the text between the written quotes, by the
///    rule of Prettier's YAML printer: a `\` in single quotes, or an escape
///    other than `\"` in double quotes, keeps kind and text; else text that
///    holds `"` prints in single quotes and text that holds `'` in double
///    quotes; else `single_quote` chooses.
///
/// `version` is the YAML version a reader of the output may apply: under 1.1
/// quotes stay where a YAML 1.1 reader would read the plain scalar as another
/// type.
///
/// The text between the quotes is the written one, escapes included, where the
/// scalar was written on one line (`written_text`).  Any other scalar prints
/// from its value, with the kind the same order gives for the value.
pub(super) fn scalar_text(
    scalar: FlowScalar<'_>,
    options: &YamlFormatOptions,
    version: YamlVersion,
) -> ScalarText {
    let FlowScalar {
        value,
        style,
        span_text,
        in_flow,
        flow_seq_item,
        colon_follows,
        at_margin,
    } = scalar;
    let preferred = if options.single_quote {
        Quote::Single
    } else {
        Quote::Double
    };
    let flow_indicator = in_flow && needs_flow_quoting(value);
    let Some(written) = Quote::of(style) else {
        // Quotes where the plain scalar would not read back as this scalar: no
        // text between two commas, a character only an escape writes, a block
        // entry or document marker at the start of a line (`- a`, `... x`), a
        // flow indicator, and `v:` without a `:` after it, which reads as a
        // key.
        let reads_differently = (flow_seq_item && value.is_empty())
            || reads_as_another_node_on_its_own_line(value, colon_follows, at_margin)
            || flow_indicator
            || (value.ends_with(':') && !colon_follows);
        return if needs_escape(value) {
            ScalarText::quoted(Quote::Double.write(value))
        } else if reads_differently {
            ScalarText::quoted(quote_for_value(value, Quote::Double, preferred).write(value))
        } else {
            ScalarText::plain(value)
        };
    };
    let raw = written_text(span_text, written, value);
    if needs_escape(value) {
        return ScalarText::quoted(match raw {
            Some(raw) if written == Quote::Double => written.around(raw),
            _ => Quote::Double.write(value),
        });
    }
    if options.format_remove_unneeded_quotes
        && !flow_indicator
        && reads_as_the_same_string_when_plain(value, version, colon_follows, at_margin)
    {
        return ScalarText::plain(value);
    }
    ScalarText::quoted(match raw {
        Some(raw) if options.preserve_quotes => written.around(raw),
        Some(raw) => quoted_as_prettier(raw, written, preferred),
        None if options.preserve_quotes => written.write(value),
        None => quote_for_value(value, written, preferred).write(value),
    })
}

/// The text between the quotes of a scalar written in `quote` quotes on one
/// line, from the text at its span; `None` where that text is not the written
/// form of `value`.
///
/// A node that a code action or the formatter changed keeps the span of its
/// old text (see `Print`).  Each of them gives the node a style its old text
/// does not have, so the quotes at both ends tell the two apart; none keeps a
/// quoted style and changes the value.  Where the text holds no escape, it is
/// also compared with the value.  A scalar that spans lines prints from its
/// value: a line break, also a lone carriage return, is folded.
fn written_text<'a>(span_text: Option<&'a str>, quote: Quote, value: &str) -> Option<&'a str> {
    let mark = quote.mark();
    let raw = span_text?
        .strip_prefix(mark)
        .and_then(|rest| rest.strip_suffix(mark))?;
    let is_the_value = match quote {
        Quote::Single => raw.replace("''", "'") == value,
        Quote::Double => raw.contains('\\') || raw == value,
    };
    (is_the_value && !raw.contains(['\n', '\r'])).then_some(raw)
}

/// The scalar with the written text `raw` between `written` quotes, in the
/// quotes Prettier's YAML printer gives it (`scalar_text`, step 4).
fn quoted_as_prettier(raw: &str, written: Quote, preferred: Quote) -> String {
    let keeps_its_text = match written {
        Quote::Single => raw.contains('\\'),
        // An escape other than `\"`: some `\` that no `"` follows.
        Quote::Double => raw.split('\\').skip(1).any(|rest| !rest.starts_with('"')),
    };
    if keeps_its_text {
        written.around(raw)
    } else if raw.contains('"') {
        match written {
            Quote::Single => Quote::Single.around(raw),
            Quote::Double => Quote::Single.around(&raw.replace("\\\"", "\"").replace('\'', "''")),
        }
    } else if raw.contains('\'') {
        match written {
            Quote::Single => Quote::Double.around(&raw.replace("''", "'")),
            Quote::Double => Quote::Double.around(raw),
        }
    } else {
        preferred.around(raw)
    }
}

/// The kind of quotes for a scalar that prints from `value`, which no
/// `needs_escape` holds for: the order of `quoted_as_prettier`, applied to the
/// value.  `written` is the kind a value with a `\` keeps.
fn quote_for_value(value: &str, written: Quote, preferred: Quote) -> Quote {
    if value.contains('\\') {
        written
    } else if value.contains('"') {
        Quote::Single
    } else if value.contains('\'') {
        Quote::Double
    } else {
        preferred
    }
}

/// Whether `value` holds a character only an escape can write, so that only
/// double quotes can hold it: a C0 control character other than a tab, or one
/// of the line breaks of YAML 1.1 (NEL, LS, PS).
fn needs_escape(value: &str) -> bool {
    value.chars().any(|c| {
        (c.is_ascii_control() && c != '\t' && c != '\u{7F}')
            || matches!(c, '\u{85}' | '\u{2028}' | '\u{2029}')
    })
}

/// Whether the quoted string `value` reads as the same string without its
/// quotes.  A plain scalar cannot hold a character outside `nb-char` (YAML
/// 1.2.2 [27], with `c-printable` [1]), and the formatter prints no plain
/// scalar with a `\` or a tab.  A `:` at its end reads as part of it only
/// where `colon_follows`, and a document marker at its start reads as one only
/// `at_margin` (see `FlowScalar`).
fn reads_as_the_same_string_when_plain(
    value: &str,
    version: YamlVersion,
    colon_follows: bool,
    at_margin: bool,
) -> bool {
    let not_printable = |c: char| matches!(c, '\u{7F}'..='\u{84}' | '\u{86}'..='\u{9F}' | '\u{FEFF}' | '\u{FFFE}' | '\u{FFFF}');
    !requires_double_quoting(value)
        && !needs_quoting(value, version, at_margin)
        && (colon_follows || !value.ends_with(':'))
        && !value.contains(not_printable)
}

/// Returns true if a plain scalar value would be ambiguous in a flow collection
/// context — specifically if it contains characters that serve as flow delimiters
/// (`,`, `[`, `]`, `{`, `}`).
pub(super) fn needs_flow_quoting(s: &str) -> bool {
    s.contains([',', '[', ']', '{', '}'])
}

/// Whether a YAML 1.1 reader may take the plain scalar `s` for a type other
/// than a string that the Core schema does not give it, so that its quotes or
/// its tag say something the plain text does not.
///
/// The parser answers for the YAML 1.1 schema: its boolean words (`yes`), its
/// numbers that the Core schema reads as text (`1_000`, `0b101`, `22:22`) and
/// its timestamps.  Where both schemas give the same tag the answer is no:
/// `true` is a boolean for every reader.  [`looks_like_a_yaml_1_1_number`]
/// adds the formatter's own safety net.
pub(super) fn yaml_1_1_reads_as_another_type(s: &str) -> bool {
    let tag = |schema| resolve_scalar(schema, ScalarStyle::Plain, s, None);
    // A reading that is not known counts as another type: the quotes stay.
    let yaml_1_1_reads_another_type = match (tag(Schema::Yaml11), tag(Schema::Core)) {
        (Ok(Some(yaml_1_1)), Ok(Some(core))) => yaml_1_1 != ResolvedTag::Str && yaml_1_1 != core,
        _ => true,
    };
    yaml_1_1_reads_another_type || looks_like_a_yaml_1_1_number(s)
}

/// Returns true if a string value requires quoting to avoid YAML ambiguity.
///
/// The `version` parameter controls whether YAML 1.1-only boolean keywords
/// (`yes`, `no`, `on`, `off` and their capitalised variants) count as reserved.
/// In YAML 1.2 those words are plain strings and do not need quoting.
///
/// A `:` at the end of `s` is left to the caller: it is part of the scalar
/// only before another `:` (see `FlowScalar`).  A string that starts with a
/// document marker (`--- a`) needs quotes only `at_margin`, where it would read
/// as the marker; elsewhere its first `-` or `.` starts a plain scalar, since
/// a plain-safe character follows it.
pub(super) fn needs_quoting(s: &str, version: YamlVersion, at_margin: bool) -> bool {
    if s.is_empty() {
        return true;
    }

    // All-whitespace values would be trimmed to nothing by YAML's flow-scalar
    // trimming rules, so they must be quoted.
    if s.chars().all(char::is_whitespace) {
        return true;
    }

    // Values with leading or trailing whitespace lose those spaces when emitted as
    // a plain scalar and re-parsed — YAML trims leading and trailing whitespace from
    // plain scalars, so the formatter output would not be idempotent.
    if s.starts_with(char::is_whitespace) || s.ends_with(char::is_whitespace) {
        return true;
    }

    // Values that are reserved YAML keywords in all versions.
    let always_reserved = matches!(
        s,
        "null" | "~" | "true" | "false" | "Null" | "NULL" | "True" | "TRUE" | "False" | "FALSE"
    );

    // Values that are reserved only under YAML 1.1.
    let v1_1_reserved = version == YamlVersion::V1_1 && yaml_1_1_reads_as_another_type(s);

    // A string with an embedded newline cannot be emitted as a plain scalar.
    // In YAML, plain scalars that span multiple lines fold line breaks to spaces
    // (unless a blank line separates them, in which case a `\n` is preserved).
    // However the formatter emits scalars as single-line plain text, so a value
    // containing `\n` would be split across lines and misinterpreted (the second
    // line would be parsed as a new key or value at the wrong indentation level).
    if s.contains('\n') {
        return true;
    }

    always_reserved
        || v1_1_reserved
        || looks_like_number(s)
        || plain_core_tag(s) != Some(ResolvedTag::Str)
        || (!starts_with_document_marker(s)
            && s.starts_with(|c: char| {
                matches!(
                    c,
                    ':' | '#'
                        | ','
                        | '&'
                        | '*'
                        | '?'
                        | '|'
                        | '-'
                        | '<'
                        | '>'
                        | '='
                        | '!'
                        | '%'
                        | '@'
                        | '`'
                        | '{'
                        | '}'
                        | '['
                        | ']'
                        | '"'
                        | '\''
                )
            }))
        || s.contains(": ")
        || s.contains(" #")
        || s.starts_with("- ")
        || (at_margin && starts_with_document_marker(s))
}

/// Whether `s` begins with the indicator of a block entry, `-`, `?` or `:` alone
/// or followed by a space or tab (YAML 1.2.2 [126] `ns-plain-first`: such an
/// indicator starts a plain scalar only when a plain-safe character follows).
/// Printed on a line of its own, `- a` starts a sequence.
fn starts_with_entry_indicator(s: &str) -> bool {
    s.strip_prefix(['-', '?', ':'])
        .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
}

/// Whether `s` begins like a document marker line, `---` or `...` alone or
/// followed by a space or tab (YAML 1.2.2 [206] `c-forbidden`).  A scalar printed
/// at the start of a line, as a root scalar or a key of the top-level mapping,
/// would be read as the marker.
fn starts_with_document_marker(s: &str) -> bool {
    ["---", "..."].iter().any(|marker| {
        s.strip_prefix(marker)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
    })
}

/// Whether a plain scalar with the value `s`, printed on a line of its own, is
/// read as something else than a scalar: a block entry (`- a`), or, where it
/// can print at the start of a line (`at_margin`), a document marker
/// (`... x`).
///
/// An indicator alone (`-`, `?`, `:`, `---`, `...`) is a plain scalar where a
/// `:` follows it directly (`colon_follows`): that `:` is the plain-safe
/// character after it (YAML 1.2.2 [126] `ns-plain-first`), and a marker is
/// one only before a blank or a line break ([206] `c-forbidden`).  So `-: 1`
/// is the key `-`.
pub(super) fn reads_as_another_node_on_its_own_line(
    s: &str,
    colon_follows: bool,
    at_margin: bool,
) -> bool {
    let indicator_alone = matches!(s, "-" | "?" | ":" | "---" | "...");
    ((at_margin && starts_with_document_marker(s)) || starts_with_entry_indicator(s))
        && !(colon_follows && indicator_alone)
}

/// Whether the plain scalar `s` looks like a number or a date to a reader of
/// YAML 1.1 that is more lenient than the YAML 1.1 schema.
///
/// This is the formatter's safety net beside the parser's answer, and it is
/// wider than the types of <https://yaml.org/type/> on purpose: readers of
/// YAML 1.1 differ in what they take for a number (`1,000`, `1e3`, `.`), and
/// some take the head of a date for one.  A string it takes for one keeps
/// quotes it would not need, which keeps its value; a string it missed would
/// change type.  It knows four forms: a text in the alphabet of a number that
/// starts like one, a `0x` number with `_`, a text that starts with a date, and
/// a timestamp with blanks before its offset
/// ([`is_a_timestamp_but_for_blanks_before_its_offset`]).  Narrowing it changes
/// what the formatter writes, so it is a decision of its own.
fn looks_like_a_yaml_1_1_number(s: &str) -> bool {
    let body = s.strip_prefix(['-', '+']).unwrap_or(s);
    let starts_like_number = body.starts_with(|c: char| c.is_ascii_digit() || c == '.');
    let in_number_alphabet = |c: char| c.is_ascii_digit() || "_.:,eE+-".contains(c);
    let hex = body.strip_prefix("0x").is_some_and(|rest| {
        !rest.is_empty() && rest.chars().all(|c| c.is_ascii_hexdigit() || c == '_')
    });
    let date = body.as_bytes().get(..10).is_some_and(|head| {
        head.iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            _ => b.is_ascii_digit(),
        })
    });
    (starts_like_number && body.chars().all(in_number_alphabet))
        || hex
        || date
        || is_a_timestamp_but_for_blanks_before_its_offset(s)
}

/// Whether `s` is a timestamp of YAML 1.1 once the blanks before its time zone
/// offset are gone: `2001-12-1 21:59:43.10 -5`.
///
/// The pattern of <https://yaml.org/type/timestamp.html> takes no blank before
/// an offset, so the YAML 1.1 schema reads a string; the page's own example
/// writes one, and `PyYAML` and the JavaScript libraries read a timestamp.  The
/// parser answers for both parts, so no pattern stands here: the text before
/// the blanks is a timestamp, and so is that text with the offset right after
/// it.
pub(super) fn is_a_timestamp_but_for_blanks_before_its_offset(s: &str) -> bool {
    let is_timestamp = |text: &str| {
        matches!(
            resolve_scalar(Schema::Yaml11, ScalarStyle::Plain, text, None),
            Ok(Some(ResolvedTag::Timestamp))
        )
    };
    let Some((head, offset)) = s.rfind(['-', '+']).and_then(|at| s.split_at_checked(at)) else {
        return false;
    };
    let time = head.trim_end_matches([' ', '\t']);
    time.len() < head.len() && is_timestamp(time) && is_timestamp(&format!("{time}{offset}"))
}

/// Returns true if the string looks like a YAML number (integer or float).
pub(super) fn looks_like_number(s: &str) -> bool {
    s.parse::<i64>().is_ok()
        || s.parse::<f64>().is_ok()
        || matches!(
            s,
            ".inf" | ".Inf" | ".INF" | "+.inf" | "-.inf" | ".nan" | ".NaN" | ".NAN"
        )
}

/// The tag the Core schema gives `value` when it is printed as a plain scalar.
pub(super) fn plain_core_tag(value: &str) -> Option<ResolvedTag> {
    resolve_scalar(Schema::Core, ScalarStyle::Plain, value, None)
        .ok()
        .flatten()
}

/// Returns `true` if the decoded string value contains characters that require
/// double-quoting to represent in YAML — control characters, backslash, or any
/// other C0 character (U+0000–U+001F).
///
/// A quoted scalar with such a value keeps its quotes
/// (`reads_as_the_same_string_when_plain`).
fn requires_double_quoting(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(c, '\\')
            || (c as u32) <= 0x1F
            || c == '\u{0085}' // NEL
            || c == '\u{2028}' // line separator
            || c == '\u{2029}' // paragraph separator
    })
}

/// Escape a string for use in a double-quoted YAML scalar.
///
/// Handles all YAML 1.2 §5.7 named escapes and falls back to `\xNN` hex
/// notation for remaining C0 control characters.
pub(super) fn escape_double_quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x00' => out.push_str("\\0"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\x0B' => out.push_str("\\v"),
            '\x0C' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            '\x1B' => out.push_str("\\e"),
            '\u{0085}' => out.push_str("\\N"),
            '\u{00A0}' => out.push_str("\\_"),
            '\u{2028}' => out.push_str("\\L"),
            '\u{2029}' => out.push_str("\\P"),
            c if (c as u32) <= 0x1F => {
                // Remaining C0 controls as \xNN
                let _ = write!(out, "\\x{:02X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

/// Whether the block scalar with the value `s` needs an indentation indicator in
/// its header (see `repr_block_to_doc`): its first non-empty line starts with a
/// space.  A line that starts with a tab is content and gives the indentation
/// itself.
pub(super) fn block_value_needs_indent_indicator(s: &str) -> bool {
    s.lines()
        .find(|l| !l.is_empty())
        .is_some_and(|l| l.starts_with(' '))
}

/// Convert a block scalar to Doc using hard lines.
///
/// The parser preserves the original chomping indicator, so we emit it
/// faithfully (`|`, `|-`, `|+`, `>`, `>-`, `>+`).
///
/// Content lines are wrapped in `indent()` so the Wadler-Lindig printer
/// indents them one level relative to the surrounding context.
///
/// When any content line begins with a space or tab, an explicit indentation
/// indicator digit equal to `tab_width` is appended to the header (e.g. `|2`
/// or `>2`).  Without it the YAML parser would auto-detect indentation from the
/// first content line and misparse any line whose content starts with a leading
/// space.
///
/// Both kinds emit the blank lines of their value themselves, so the value
/// survives without help from the blank-line restoration, which stays out of
/// block scalars.  For literal scalars every empty line of the value is a blank
/// line.  For folded scalars, blank lines must be emitted explicitly because
/// folding semantics require them to represent embedded newlines in the decoded
/// value.  N blank lines between two content lines produces N newlines in the
/// value; without them, adjacent content lines would fold into a single space on
/// re-parse, making the output non-idempotent.
///
/// `header_comment` is printed on the header line, one space after the
/// indicators.
pub(super) fn repr_block_to_doc(
    s: &str,
    style: ScalarStyle,
    tab_width: usize,
    header_comment: Option<&str>,
) -> Doc {
    let BlockScalar { header, body } = block_scalar(s, style, tab_width, header_comment);
    concat(vec![header, body])
}

/// A block scalar in two parts: its header line, and its content lines below
/// it.  The content lines are indented one level from where the scalar is
/// printed, not from its header, so the header can move to a line of its own
/// and the indentation of the content, which an indentation digit counts,
/// stays the same.
pub(super) struct BlockScalar {
    /// The indicators and the comment of the header line.
    pub(super) header: Doc,
    /// The content lines, each starting with its line break.
    pub(super) body: Doc,
}

/// The block scalar with the value `s` in `style` (see `repr_block_to_doc`).
pub(super) fn block_scalar(
    s: &str,
    style: ScalarStyle,
    tab_width: usize,
    header_comment: Option<&str>,
) -> BlockScalar {
    // The first non-empty line of the value gives the indentation of the
    // content unless the header has an indentation indicator.  When that line
    // starts with a space, a parser would take the space for indentation, or,
    // on a line of spaces alone, for an empty line; the indicator makes it
    // content.
    let needs_indent_indicator = block_value_needs_indent_indicator(s);

    // Keeping the final line breaks of a value that ends in none is stripping
    // them (`a: |+` at the end of the input, with no line break after `x`).  The
    // printed line of content ends in a line break, which `|+` would add to the
    // value.  An empty value has no line of content.
    let chomp = |chomp: Chomp| match chomp {
        Chomp::Keep if !s.is_empty() && !s.ends_with('\n') => Chomp::Strip,
        Chomp::Keep => Chomp::Keep,
        Chomp::Strip => Chomp::Strip,
        Chomp::Clip => Chomp::Clip,
    };
    let base_header = match style {
        ScalarStyle::Literal(c) => match chomp(c) {
            Chomp::Clip => "|",
            Chomp::Strip => "|-",
            Chomp::Keep => "|+",
        },
        ScalarStyle::Folded(c) => match chomp(c) {
            Chomp::Clip => ">",
            Chomp::Strip => ">-",
            Chomp::Keep => ">+",
        },
        ScalarStyle::Plain | ScalarStyle::SingleQuoted | ScalarStyle::DoubleQuoted => "",
    };

    let header = if needs_indent_indicator && !base_header.is_empty() {
        // Insert the digit between the block indicator character and any chomp
        // indicator: `|` → `|2`, `|-` → `|2-`, `>+` → `>2+`.
        let (block_char, chomp_char) = base_header.split_at(1);
        format!("{block_char}{tab_width}{chomp_char}")
    } else {
        base_header.to_string()
    };

    let header = concat(
        std::iter::once(text(header))
            .chain(header_comment.map(|comment| line_suffix(format!(" {comment}"))))
            .collect(),
    );
    let mut parts = Vec::new();

    if matches!(style, ScalarStyle::Folded(_)) {
        // For folded scalars, blank lines encode the newline structure of the
        // decoded value.  We split on `\n` (not `.lines()`) to count the empty
        // segments that represent extra newlines in the decoded value.
        //
        // The number of blank lines to emit between two consecutive content
        // segments depends on whether either segment is "more-indented" (starts
        // with a space or tab, meaning it was at a greater indentation level in
        // the original YAML):
        //
        //   - Both at base level (no leading whitespace): the line break between
        //     them would be folded to a space on re-parse, so we need one blank
        //     line per `\n` between them.  K empty segments → K+1 `\n`s → K+1
        //     blanks.
        //
        //   - Either side is more-indented: the more-indented line's own line
        //     break is "free" (the parser preserves it without needing a blank).
        //     One blank is therefore "absorbed" by the free line break, so we
        //     emit max(0, K) blanks for K empty segments (= K+1 `\n`s → K blanks).
        //
        // Trailing `\n` from Clip chomp is implicit — strip the trailing empty
        // segment so it is not counted as an extra blank.
        let mut segments: Vec<&str> = s.split('\n').collect();
        if segments.last() == Some(&"") {
            segments.pop();
        }

        let mut pending_empty: usize = 0;
        let mut prev_content: Option<&str> = None;

        for seg in &segments {
            if seg.is_empty() {
                pending_empty += 1;
            } else {
                match prev_content {
                    None => {
                        // Blank lines before the first content line are part of
                        // the value.
                        for _ in 0..pending_empty {
                            parts.push(hard_line());
                        }
                    }
                    Some(prev) => {
                        // Determine whether either the previous or the current
                        // content line is "more-indented" (has a leading space or
                        // tab beyond the block scalar's base indentation level).
                        // YAML treats lines starting with a tab as more-indented
                        // for folding purposes — their line break is preserved
                        // (not folded to a space) and no extra blank line is needed
                        // to represent the transition.
                        let prev_more = prev.starts_with([' ', '\t']);
                        let curr_more = seg.starts_with([' ', '\t']);
                        let either_more = prev_more || curr_more;

                        let blank_count = if either_more {
                            // Free line-break absorbed; only emit extra blanks.
                            pending_empty
                        } else {
                            // Both at base level: each `\n` needs a blank.
                            pending_empty + 1
                        };
                        for _ in 0..blank_count {
                            parts.push(hard_line());
                        }
                    }
                }
                pending_empty = 0;
                parts.push(indent(concat(vec![hard_line(), text(seg.to_string())])));
                prev_content = Some(seg);
            }
        }
        // Blank lines after the last content line (keep chomping) are part of
        // the value; a value of blank lines alone has no content line at all.
        for _ in 0..pending_empty {
            parts.push(hard_line());
        }
    } else {
        // Every empty line of the value is a blank line of the output.
        for line_str in s.lines() {
            if line_str.is_empty() {
                parts.push(hard_line());
            } else {
                parts.push(indent(concat(vec![
                    hard_line(),
                    text(line_str.to_string()),
                ])));
            }
        }
    }

    BlockScalar {
        header,
        body: concat(parts),
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    // ---- Group: escape_double_quoted unit tests ----

    // EDQ1: Newline, carriage return, and tab are escaped.
    // EDQ2: Double-quote and backslash are escaped.
    #[rstest]
    #[case::newline_escaped("a\nb", "a\\nb")]
    #[case::carriage_return_escaped("a\rb", "a\\rb")]
    #[case::tab_escaped("a\tb", "a\\tb")]
    #[case::double_quote_escaped("say \"hi\"", "say \\\"hi\\\"")]
    #[case::backslash_escaped("a\\b", "a\\\\b")]
    fn escape_double_quoted_escapes(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(escape_double_quoted(input), expected);
    }

    // ---- Group: needs_quoting — returns true ----

    // NQ1 (empty string), NQ2 (numeric), and version-aware cases.
    #[rstest]
    #[case::on_v1_1("on", YamlVersion::V1_1)]
    #[case::yes_v1_1("yes", YamlVersion::V1_1)]
    #[case::off_v1_1("off", YamlVersion::V1_1)]
    #[case::no_v1_1("no", YamlVersion::V1_1)]
    #[case::true_v1_1("true", YamlVersion::V1_1)]
    #[case::true_v1_2("true", YamlVersion::V1_2)]
    #[case::null_v1_1("null", YamlVersion::V1_1)]
    #[case::null_v1_2("null", YamlVersion::V1_2)]
    #[case::uppercase_yes_v1_1("YES", YamlVersion::V1_1)]
    #[case::empty_string_v1_1("", YamlVersion::V1_1)]
    #[case::empty_string_v1_2("", YamlVersion::V1_2)]
    #[case::numeric_123_v1_1("123", YamlVersion::V1_1)]
    #[case::numeric_123_v1_2("123", YamlVersion::V1_2)]
    #[case::numeric_3_14_v1_2("3.14", YamlVersion::V1_2)]
    fn needs_quoting_returns_true(#[case] word: &str, #[case] version: YamlVersion) {
        assert!(
            needs_quoting(word, version, true),
            "{word:?} should require quoting in {version:?}"
        );
    }

    // ---- Group: needs_quoting — returns false ----

    #[rstest]
    #[case::on_v1_2("on", YamlVersion::V1_2)]
    #[case::yes_v1_2("yes", YamlVersion::V1_2)]
    #[case::off_v1_2("off", YamlVersion::V1_2)]
    #[case::no_v1_2("no", YamlVersion::V1_2)]
    #[case::uppercase_yes_v1_2("YES", YamlVersion::V1_2)]
    #[case::inner_colon("a:b", YamlVersion::V1_2)]
    #[case::url("http://x.y", YamlVersion::V1_2)]
    fn needs_quoting_returns_false(#[case] word: &str, #[case] version: YamlVersion) {
        assert!(
            !needs_quoting(word, version, true),
            "{word:?} should not require quoting in {version:?}"
        );
    }

    // An indicator alone reads as a plain scalar only before a `:`; with
    // more text after it, it still reads as another node at the start of a
    // line, `:` or not.
    #[rstest]
    #[case::dash_before_a_colon("-", true, false)]
    #[case::question_mark_before_a_colon("?", true, false)]
    #[case::colon_before_a_colon(":", true, false)]
    #[case::document_start_before_a_colon("---", true, false)]
    #[case::document_end_before_a_colon("...", true, false)]
    #[case::dash_elsewhere("-", false, true)]
    #[case::question_mark_elsewhere("?", false, true)]
    #[case::colon_elsewhere(":", false, true)]
    #[case::document_start_elsewhere("---", false, true)]
    #[case::document_end_elsewhere("...", false, true)]
    #[case::block_entry_before_a_colon("- a", true, true)]
    #[case::explicit_key_before_a_colon("? a", true, true)]
    #[case::value_indicator_before_a_colon(": a", true, true)]
    #[case::dash_and_tab_before_a_colon("-\tb", true, true)]
    #[case::document_start_and_text_before_a_colon("--- a", true, true)]
    #[case::document_end_and_text_before_a_colon("... a", true, true)]
    #[case::four_dashes_before_a_colon("----", true, false)]
    #[case::four_dashes_elsewhere("----", false, false)]
    #[case::dash_and_text("-x", false, false)]
    fn indicator_alone_reads_as_a_scalar_only_before_a_colon(
        #[case] value: &str,
        #[case] colon_follows: bool,
        #[case] expected: bool,
    ) {
        assert_eq!(
            reads_as_another_node_on_its_own_line(value, colon_follows, true),
            expected
        );
    }

    // A document marker at the start of a plain scalar reads as the marker
    // only where the scalar can start a line; a block entry does everywhere.
    #[rstest]
    #[case::document_start_alone("---", true, false)]
    #[case::document_end_alone("...", true, false)]
    #[case::document_start_and_text("--- a", true, false)]
    #[case::document_end_and_text("... a", true, false)]
    #[case::document_start_and_tab("---\ta", true, false)]
    #[case::block_entry("- a", true, true)]
    #[case::dash_alone("-", true, true)]
    fn document_marker_reads_as_a_marker_only_at_the_margin(
        #[case] value: &str,
        #[case] at_margin: bool,
        #[case] elsewhere: bool,
    ) {
        assert_eq!(
            reads_as_another_node_on_its_own_line(value, false, true),
            at_margin
        );
        assert_eq!(
            reads_as_another_node_on_its_own_line(value, false, false),
            elsewhere
        );
    }

    // Removing quotes: a document marker at the start needs them only at the
    // margin; every other reason to quote holds everywhere.
    #[rstest]
    #[case::document_start_alone("---", true, false)]
    #[case::document_end_alone("...", true, false)]
    #[case::document_start_and_text("--- a", true, false)]
    #[case::document_end_and_text("... a", true, false)]
    #[case::three_dashes_and_text("---b", true, true)]
    #[case::two_dashes_and_text("--b", true, true)]
    #[case::two_dashes_and_blank("-- b", true, true)]
    #[case::block_entry("- a", true, true)]
    #[case::dash_alone("-", true, true)]
    #[case::marker_and_colon_blank("--- a: b", true, true)]
    #[case::marker_and_comment("--- a #c", true, true)]
    fn document_marker_needs_quotes_only_at_the_margin(
        #[case] value: &str,
        #[case] at_margin: bool,
        #[case] elsewhere: bool,
    ) {
        assert_eq!(needs_quoting(value, YamlVersion::V1_2, true), at_margin);
        assert_eq!(needs_quoting(value, YamlVersion::V1_2, false), elsewhere);
    }

    // A quoted string that ends in `:` reads the same without its quotes only
    // where a `:` follows it; the other checks still hold there.
    #[rstest]
    #[case::trailing_colon_before_a_colon("a:", true, true)]
    #[case::trailing_double_colon_before_a_colon("a::", true, true)]
    #[case::trailing_colon_elsewhere("a:", false, false)]
    #[case::trailing_double_colon_elsewhere("a::", false, false)]
    #[case::colon_and_space_before_a_colon("a: b:", true, false)]
    #[case::space_and_hash_before_a_colon("a #:", true, false)]
    #[case::block_entry_before_a_colon("- a:", true, false)]
    #[case::leading_space_before_a_colon(" a:", true, false)]
    #[case::leading_hash_before_a_colon("#a:", true, false)]
    fn string_that_ends_in_a_colon_reads_the_same_when_plain_only_before_a_colon(
        #[case] value: &str,
        #[case] colon_follows: bool,
        #[case] expected: bool,
    ) {
        assert_eq!(
            reads_as_the_same_string_when_plain(value, YamlVersion::V1_2, colon_follows, true),
            expected
        );
    }

    // ---- quotes that some reader of the text needs ----

    fn unquote_in(yaml_version: YamlVersion) -> YamlFormatOptions {
        YamlFormatOptions {
            format_remove_unneeded_quotes: true,
            yaml_version,
            ..YamlFormatOptions::default()
        }
    }

    // In a file of YAML 1.1 a quoted string keeps its quotes where a reader of
    // YAML 1.1 or one of YAML 1.2 reads the plain text as another type.
    #[rstest]
    #[case::boolean_of_yaml_1_1("a: \"yes\"\n")]
    #[case::base_60_of_yaml_1_1("a: \"22:22\"\n")]
    #[case::octal_of_yaml_1_1("a: \"0755\"\n")]
    #[case::exponent_of_yaml_1_2("a: \"1e3\"\n")]
    #[case::octal_of_yaml_1_2("a: \"0o17\"\n")]
    #[case::leading_zero_number("a: \"0899\"\n")]
    // A program that reads every file as YAML 1.1 still reads this document.
    #[case::yaml_1_2_document("%YAML 1.2\n---\na: \"yes\"\n")]
    fn a_file_of_yaml_1_1_keeps_the_quotes_a_reader_needs(#[case] input: &str) {
        assert_eq!(
            crate::editing::formatter::format_yaml(input, &unquote_in(YamlVersion::V1_1)),
            input
        );
    }

    #[test]
    fn a_yaml_1_1_document_in_a_file_of_yaml_1_2_keeps_the_quotes_of_a_yaml_1_1_boolean() {
        let input = "%YAML 1.1\n---\na: \"yes\"\n";
        assert_eq!(
            crate::editing::formatter::format_yaml(input, &unquote_in(YamlVersion::V1_2)),
            input
        );
    }

    // A document read as YAML 1.1 keeps its readings through the formatter:
    // the output loads to the same types.
    #[test]
    fn a_yaml_1_1_document_formats_to_the_same_readings() {
        let input = "a:   yes\nb:   0755\nc:   22:22\nd:   2001-12-14\n";
        let options = unquote_in(YamlVersion::V1_1);

        let output = crate::editing::formatter::format_yaml(input, &options);

        assert_eq!(output, "a: yes\nb: 0755\nc: 22:22\nd: 2001-12-14\n");
    }

    // ---- the strings the YAML 1.1 check keeps apart from plain text ----

    fn untag_in(yaml_version: YamlVersion) -> YamlFormatOptions {
        YamlFormatOptions {
            format_remove_redundant_tags: true,
            yaml_version,
            ..YamlFormatOptions::default()
        }
    }

    // One string of each form that the check of a file of YAML 1.1 keeps
    // from becoming a plain scalar without a tag: a reader of YAML 1.1 may
    // take the plain text for another type.  The check is wider than the
    // YAML 1.1 types (https://yaml.org/type/): it also keeps strings in the
    // alphabet of a number that YAML 1.1 reads as text.
    #[rstest]
    // The boolean words of the YAML 1.1 bool type.
    #[case::bool_y("y")]
    #[case::bool_y_upper("Y")]
    #[case::bool_n("n")]
    #[case::bool_n_upper("N")]
    #[case::bool_yes("yes")]
    #[case::bool_yes_title("Yes")]
    #[case::bool_yes_upper("YES")]
    #[case::bool_no("no")]
    #[case::bool_no_title("No")]
    #[case::bool_no_upper("NO")]
    #[case::bool_on("on")]
    #[case::bool_on_title("On")]
    #[case::bool_on_upper("ON")]
    #[case::bool_off("off")]
    #[case::bool_off_title("Off")]
    #[case::bool_off_upper("OFF")]
    // The int and float types of YAML 1.1.
    #[case::underscore_in_an_integer("1_000")]
    #[case::signed_underscore_integer("+1_000")]
    #[case::underscore_in_a_float("1_0.5")]
    #[case::binary("0b101")]
    #[case::negative_binary_with_underscore("-0b1_0")]
    #[case::hex_with_underscore("0x_1F")]
    #[case::octal("0755")]
    #[case::base_60_integer("22:22")]
    #[case::base_60_float("1:30.5")]
    #[case::comma_in_a_float("1,000.5")]
    // The timestamp type of YAML 1.1.
    #[case::date("2001-12-14")]
    #[case::date_and_time("2001-12-14T21:59:43Z")]
    #[case::date_and_time_with_blanks("2001-12-14 21:59:43.10 -5")]
    // In the alphabet of a number, and text for YAML 1.1.
    #[case::several_dots("1.2.3")]
    #[case::digits_and_a_minus("1-2")]
    #[case::date_with_a_one_digit_day("2001-12-1")]
    #[case::exponent_without_digits("1e")]
    #[case::exponent_without_sign("1e3")]
    #[case::base_60_digit_too_large("1:60")]
    #[case::underscore_before_no_octal_digit("0_8")]
    #[case::comma_in_an_integer("1,000")]
    #[case::a_dot_alone(".")]
    #[case::starts_with_a_dot("._")]
    #[case::capital_exponent_without_digits("1E")]
    // The head of a date, and no timestamp of YAML 1.1.
    #[case::date_head_with_letters("2001-12-14xyz")]
    #[case::date_head_with_an_empty_time("2001-12-14T")]
    fn a_file_of_yaml_1_1_keeps_the_quotes_and_the_tag_of_each_form_its_check_knows(
        #[case] value: &str,
    ) {
        let quoted = format!("a: \"{value}\"\n");
        assert_eq!(
            crate::editing::formatter::format_yaml(&quoted, &unquote_in(YamlVersion::V1_1)),
            quoted
        );
        let tagged = format!("a: !!str {value}\n");
        assert_eq!(
            crate::editing::formatter::format_yaml(&tagged, &untag_in(YamlVersion::V1_1)),
            tagged
        );
    }

    // What the check does not know loses its quotes and its tag, in a file of
    // YAML 1.1 too.
    #[rstest]
    #[case::word("push")]
    #[case::word_that_starts_like_a_boolean("yess")]
    #[case::mixed_case_boolean_word("yEs")]
    #[case::letters_after_digits("1abc")]
    #[case::hex_prefix_alone("0x")]
    #[case::letters_in_a_date("2001-12-xx")]
    fn a_file_of_yaml_1_1_drops_the_quotes_and_the_tag_of_other_strings(#[case] value: &str) {
        let plain = format!("a: {value}\n");
        assert_eq!(
            crate::editing::formatter::format_yaml(
                &format!("a: \"{value}\"\n"),
                &unquote_in(YamlVersion::V1_1)
            ),
            plain
        );
        assert_eq!(
            crate::editing::formatter::format_yaml(
                &format!("a: !!str {value}\n"),
                &untag_in(YamlVersion::V1_1)
            ),
            plain
        );
    }

    // The tag says what the plain text does not say to every reader of a
    // file of YAML 1.1: it stays.
    #[rstest]
    #[case::timestamp("a: !!timestamp 2001-12-14\n")]
    #[case::boolean_word("a: !!bool yes\n")]
    #[case::hex_integer("a: !!int 0x1F\n")]
    fn a_file_of_yaml_1_1_keeps_the_tag_of_a_typed_scalar(#[case] input: &str) {
        assert_eq!(
            crate::editing::formatter::format_yaml(input, &untag_in(YamlVersion::V1_1)),
            input
        );
    }

    // ---- the parser's answer in the YAML 1.1 check ----

    fn kept_in_yaml_1_1(value: &str) -> (bool, bool) {
        let quoted = format!("a: \"{value}\"\n");
        let tagged = format!("a: !!str {value}\n");
        (
            crate::editing::formatter::format_yaml(&quoted, &unquote_in(YamlVersion::V1_1))
                == quoted,
            crate::editing::formatter::format_yaml(&tagged, &untag_in(YamlVersion::V1_1)) == tagged,
        )
    }

    // The YAML 1.1 timestamp page (https://yaml.org/type/timestamp.html): a
    // date with a time may write its month and day with one digit, and its
    // own example writes a blank before the time zone.  The string keeps its
    // quotes and its tag, or a reader of YAML 1.1 loads a timestamp.
    #[rstest]
    #[case::blank_before_the_time("2001-1-1 1:00:00")]
    #[case::t_and_a_zone("2001-1-1T1:00:00Z")]
    #[case::lower_t("2001-1-1t1:00:00")]
    #[case::one_digit_day_fraction_and_offset("2001-12-1 21:59:43.10 -5")]
    #[case::one_digit_month_and_an_offset_with_minutes("2001-1-14 1:00:00 +05:30")]
    fn a_file_of_yaml_1_1_keeps_a_timestamp_with_a_short_month_or_day(#[case] value: &str) {
        assert_eq!(kept_in_yaml_1_1(value), (true, true));
    }

    // The YAML 1.1 schema reads a string where blanks stand before the offset
    // (the page's pattern takes none), while PyYAML and the JavaScript
    // libraries read a timestamp: the safety net keeps quotes and tag.
    #[rstest]
    #[case::several_blanks_before_the_offset("2001-1-14 1:00:00 \t +05:30")]
    #[case::tab_before_the_offset("2001-12-1 21:59:43\t-5")]
    #[case::t_separator("2001-1-1T1:00:00 -5")]
    fn a_file_of_yaml_1_1_keeps_a_timestamp_with_blanks_before_its_offset(#[case] value: &str) {
        assert!(is_a_timestamp_but_for_blanks_before_its_offset(value));
        assert_eq!(kept_in_yaml_1_1(value), (true, true));
    }

    // The net takes a timestamp with blanks before its offset and no text
    // next to that form.
    #[rstest]
    #[case::blank_inside_the_date("2001-12 -14")]
    #[case::blank_inside_the_date_before_a_time("2001-1 -14 1:00:00")]
    #[case::offset_after_z("2001-1-1 1:00:00Z -5")]
    #[case::offset_of_three_digits("2001-1-1 1:00:00 -123")]
    #[case::no_seconds("2001-1-1 1:00 -5")]
    #[case::no_break_space_before_the_offset("2001-1-1 1:00:00\u{a0}-5")]
    #[case::no_blank_before_the_offset("2001-1-1 1:00:00-5")]
    fn a_text_next_to_a_timestamp_with_blanks_is_not_in_the_net(#[case] value: &str) {
        assert!(!is_a_timestamp_but_for_blanks_before_its_offset(value));
    }

    // No timestamp of that page: minutes and seconds have two digits each,
    // and the seconds are required.
    #[rstest]
    #[case::one_digit_minute("2001-1-1 1:0:00")]
    #[case::no_seconds("2001-1-1 1:00")]
    fn a_file_of_yaml_1_1_drops_the_quotes_of_a_text_that_is_no_timestamp(#[case] value: &str) {
        assert_eq!(kept_in_yaml_1_1(value), (false, false));
    }

    #[test]
    fn a_timestamp_with_a_short_month_follows_the_version_of_its_document() {
        let in_a_yaml_1_1_document = "%YAML 1.1\n---\na: \"2001-1-1 1:00:00\"\n";
        assert_eq!(
            crate::editing::formatter::format_yaml(
                in_a_yaml_1_1_document,
                &unquote_in(YamlVersion::V1_2)
            ),
            in_a_yaml_1_1_document
        );
        // YAML 1.2 has no timestamp type: the text is a string without quotes.
        assert_eq!(
            crate::editing::formatter::format_yaml(
                "a: \"2001-1-1 1:00:00\"\n",
                &unquote_in(YamlVersion::V1_2)
            ),
            "a: 2001-1-1 1:00:00\n"
        );
    }

    // Both versions read these alike, so the tag says nothing new to any
    // reader.
    #[rstest]
    #[case::boolean("a: !!bool true\n", "a: true\n")]
    #[case::null("a: !!null ~\n", "a: ~\n")]
    fn a_file_of_yaml_1_1_drops_a_tag_both_versions_read_without_it(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(
            crate::editing::formatter::format_yaml(input, &untag_in(YamlVersion::V1_1)),
            expected
        );
    }

    #[test]
    fn a_long_scalar_keeps_its_quotes_in_a_file_of_yaml_1_1() {
        for value in [
            format!("2001-1-1 1:00:00.{}", "5".repeat(1_000_000)),
            "1_:".repeat(350_000),
        ] {
            let input = format!("a: \"{value}\"\n");
            let options = YamlFormatOptions {
                print_width: usize::MAX,
                ..unquote_in(YamlVersion::V1_1)
            };

            // No `assert_eq!`: a failure would print a megabyte twice.
            let kept = crate::editing::formatter::format_yaml(&input, &options) == input;
            assert!(kept, "the quotes stay");
        }
    }
}
