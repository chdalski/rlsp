// SPDX-License-Identifier: MIT

use rlsp_yaml_parser::{Document, Event, LineIndex, Node, ResolvedTag, ScalarStyle, Span};
use tower_lsp::lsp_types::{
    SemanticToken, SemanticTokenModifier, SemanticTokenType, SemanticTokensLegend,
};

// Token type indices — order must match legend().
const TOKEN_PROPERTY: u32 = 0;
const TOKEN_STRING: u32 = 1;
const TOKEN_NUMBER: u32 = 2;
const TOKEN_KEYWORD: u32 = 3;
const TOKEN_VARIABLE: u32 = 4;
const TOKEN_TYPE: u32 = 5;
const TOKEN_COMMENT: u32 = 6;
const TOKEN_OPERATOR: u32 = 7;

// Token modifier bitmasks — order must match legend().
const MOD_DECLARATION: u32 = 1; // bit 0

/// Returns the semantic tokens legend (token types and modifiers).
#[must_use]
pub fn legend() -> SemanticTokensLegend {
    SemanticTokensLegend {
        token_types: vec![
            SemanticTokenType::PROPERTY, // 0
            SemanticTokenType::STRING,   // 1
            SemanticTokenType::NUMBER,   // 2
            SemanticTokenType::KEYWORD,  // 3
            SemanticTokenType::VARIABLE, // 4
            SemanticTokenType::TYPE,     // 5
            SemanticTokenType::COMMENT,  // 6
            SemanticTokenType::OPERATOR, // 7
        ],
        token_modifiers: vec![
            SemanticTokenModifier::DECLARATION, // bit 0
        ],
    }
}

/// A token with its absolute position, before delta encoding.
///
/// `start` and `length` count code points, as the positions of all features
/// do; the handler converts them to the client's columns, then calls
/// [`encode_deltas`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbsoluteToken {
    /// The 0-based line of the token; a token never spans lines.
    pub line: u32,
    /// The 0-based column where the token starts.
    pub start: u32,
    /// The number of columns the token spans.
    pub length: u32,
    /// The index into the token types of [`legend`].
    pub token_type: u32,
    /// The bit set over the token modifiers of [`legend`].
    pub token_modifiers_bitset: u32,
}

/// Produces the semantic tokens for syntax highlighting from the YAML AST,
/// sorted by line and start.
///
/// All tokens come from `docs` when it holds a document: the comment tokens
/// stand at the documents' comment spans, and `text` is not read. Without a
/// document — the text did not load, or it holds only comments — `text` is
/// parsed for its comments, up to the first error.
#[must_use]
pub fn absolute_tokens(docs: &[Document<Span>], text: &str) -> Vec<AbsoluteToken> {
    let mut raw: Vec<AbsoluteToken> = Vec::new();

    for doc in docs {
        let idx = doc.line_index();
        collect_node_tokens(&doc.root, &mut raw, idx);
    }

    if docs.is_empty() {
        collect_comment_tokens(text, &mut raw);
    } else {
        raw.extend(docs.iter().flat_map(|doc| {
            let idx = doc.line_index();
            doc.comment_spans()
                .iter()
                .map(move |span| span_to_raw(*span, TOKEN_COMMENT, 0, idx))
        }));
    }

    // Sort by (line, start) so delta encoding is correct regardless of the
    // order in which tokens were collected.
    raw.sort_by_key(|t| (t.line, t.start));
    raw
}

/// Delta-encodes tokens that are sorted by line and start, in the columns they
/// carry: `delta_start` is relative to the start of the previous token on the
/// same line, and to column 0 on a new line.
#[must_use]
pub fn encode_deltas(tokens: Vec<AbsoluteToken>) -> Vec<SemanticToken> {
    let mut encoded = Vec::with_capacity(tokens.len());
    let mut prev_line = 0u32;
    let mut prev_start = 0u32;
    for rt in tokens {
        let delta_line = rt.line.saturating_sub(prev_line);
        let delta_start = if delta_line == 0 {
            rt.start.saturating_sub(prev_start)
        } else {
            rt.start
        };
        encoded.push(SemanticToken {
            delta_line,
            delta_start,
            length: rt.length,
            token_type: rt.token_type,
            token_modifiers_bitset: rt.token_modifiers_bitset,
        });
        prev_line = rt.line;
        prev_start = rt.start;
    }
    encoded
}

// ─────────────────────────────────────────────────────────────────────────────
// Internal helpers
// ─────────────────────────────────────────────────────────────────────────────

/// Recursively walk a node and collect tokens for all token kinds except comments.
fn collect_node_tokens(node: &Node<Span>, out: &mut Vec<AbsoluteToken>, idx: &LineIndex) {
    // Emit anchor token if present (all node kinds except Alias carry anchor_loc).
    if let Some(span) = node.anchor_loc() {
        out.push(span_to_raw(span, TOKEN_VARIABLE, MOD_DECLARATION, idx));
    }

    // Emit tag token if present (all node kinds except Alias carry tag_loc).
    if let Some(span) = node.tag_loc() {
        out.push(span_to_raw(span, TOKEN_TYPE, 0, idx));
    }

    match node {
        Node::Scalar {
            loc, style, tag, ..
        } => {
            if let Some(rt) = classify_scalar_node(tag.as_deref(), *style, *loc, idx) {
                out.push(rt);
            }
        }
        Node::Mapping { entries, .. } => {
            for (key, value) in entries {
                // For scalar keys: emit the key's own token (see `key_token`), plus
                // any anchor/tag on the key. Do NOT emit a scalar content token
                // (that would be double-classifying the key text as STRING).
                // For non-scalar keys (complex keys): recurse normally.
                if let Node::Scalar { loc, style, .. } = key {
                    out.extend(key_token(*loc, *style, idx));
                    if let Some(span) = key.anchor_loc() {
                        out.push(span_to_raw(span, TOKEN_VARIABLE, MOD_DECLARATION, idx));
                    }
                    if let Some(span) = key.tag_loc() {
                        out.push(span_to_raw(span, TOKEN_TYPE, 0, idx));
                    }
                } else {
                    collect_node_tokens(key, out, idx);
                }
                collect_node_tokens(value, out, idx);
            }
        }
        Node::Sequence { items, .. } => {
            for item in items {
                collect_node_tokens(item, out, idx);
            }
        }
        Node::Alias { loc, .. } => {
            out.push(span_to_raw(*loc, TOKEN_VARIABLE, 0, idx));
        }
    }
}

/// Collect the comment tokens of a text without documents from the
/// `Event::Comment` events of its event stream.
fn collect_comment_tokens(yaml: &str, out: &mut Vec<AbsoluteToken>) {
    let idx = LineIndex::new(yaml);
    for result in rlsp_yaml_parser::parse_events(yaml) {
        if let Ok((Event::Comment { .. }, span)) = result {
            out.push(span_to_raw(span, TOKEN_COMMENT, 0, &idx));
        }
    }
}

/// Convert an AST `Span` to an `AbsoluteToken`.
///
/// AST positions: line is 1-based, column is 0-based code points.
/// Token positions: line is 0-based, column is 0-based code points.
fn span_to_raw(
    span: Span,
    token_type: u32,
    token_modifiers_bitset: u32,
    idx: &LineIndex,
) -> AbsoluteToken {
    let (start_line, start_col) = idx.line_column(span.start);
    let (_, end_col) = idx.line_column(span.end);
    let length = end_col.saturating_sub(start_col);
    AbsoluteToken {
        line: start_line.saturating_sub(1),
        start: start_col,
        length,
        token_type,
        token_modifiers_bitset,
    }
}

/// The operator token of a block scalar's `|` or `>` at `line` and `column`.
const fn block_indicator_token(line: u32, column: u32) -> AbsoluteToken {
    AbsoluteToken {
        line,
        start: column,
        length: 1,
        token_type: TOKEN_OPERATOR,
        token_modifiers_bitset: 0,
    }
}

/// The token of a scalar key's own text: the operator token of a block
/// scalar's indicator, the property token of a key on one line, and none for a
/// multi-line key, since a token cannot span lines.
fn key_token(loc: Span, style: ScalarStyle, idx: &LineIndex) -> Option<AbsoluteToken> {
    let (start_line, start_col) = idx.line_column(loc.start);
    if matches!(style, ScalarStyle::Literal(_) | ScalarStyle::Folded(_)) {
        return Some(block_indicator_token(
            start_line.saturating_sub(1),
            start_col,
        ));
    }
    let (end_line, end_col) = idx.line_column(loc.end);
    (start_line == end_line).then(|| AbsoluteToken {
        line: start_line.saturating_sub(1),
        start: start_col,
        length: end_col.saturating_sub(start_col),
        token_type: TOKEN_PROPERTY,
        token_modifiers_bitset: 0,
    })
}

/// The token of a scalar node, or `None` if the scalar gets no token (it is
/// empty, or it spans lines).
///
/// A plain scalar has the token type of its reading, which is the parser's
/// answer in `tag`: the tag the author wrote, else the one the schema of the
/// document's YAML version resolved.  A boolean or null is a keyword, an
/// integer or float a number, and every other type a string.  A quoted scalar
/// is a string whatever its tag says: the token shows how it is written.
fn classify_scalar_node(
    tag: Option<&str>,
    style: rlsp_yaml_parser::ScalarStyle,
    loc: Span,
    idx: &LineIndex,
) -> Option<AbsoluteToken> {
    let (start_line, start_col) = idx.line_column(loc.start);
    let line = start_line.saturating_sub(1);

    // The span of a block scalar ends on a later line, so the indicator is
    // classified before any length is computed from the span.
    if matches!(style, ScalarStyle::Literal(_) | ScalarStyle::Folded(_)) {
        return Some(block_indicator_token(line, start_col));
    }

    let (end_line, end_col) = idx.line_column(loc.end);
    let length = end_col.saturating_sub(start_col);
    if length == 0 {
        return None;
    }

    // A token cannot span lines, and the span of a multi-line plain or quoted
    // scalar ends on its last line, so `length` above would be meaningless.
    if end_line != start_line {
        return None;
    }

    let is = |resolved: ResolvedTag| tag == Some(resolved.as_str());
    let token_type = match style {
        ScalarStyle::Plain if is(ResolvedTag::Bool) || is(ResolvedTag::Null) => TOKEN_KEYWORD,
        ScalarStyle::Plain if is(ResolvedTag::Int) || is(ResolvedTag::Float) => TOKEN_NUMBER,
        ScalarStyle::Plain
        | ScalarStyle::SingleQuoted
        | ScalarStyle::DoubleQuoted
        | ScalarStyle::Literal(_)
        | ScalarStyle::Folded(_) => TOKEN_STRING,
    };
    Some(AbsoluteToken {
        line,
        start: start_col,
        length,
        token_type,
        token_modifiers_bitset: 0,
    })
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::server::YamlVersion;
    use crate::test_utils::{parse_docs, parse_docs_as};

    /// The tokens as `(abs_line, abs_start, length, token_type, modifiers)`.
    fn absolute(tokens: Vec<AbsoluteToken>) -> Vec<(u32, u32, u32, u32, u32)> {
        tokens
            .into_iter()
            .map(|t| {
                (
                    t.line,
                    t.start,
                    t.length,
                    t.token_type,
                    t.token_modifiers_bitset,
                )
            })
            .collect()
    }

    #[test]
    fn legend_has_correct_token_type_count() {
        assert_eq!(legend().token_types.len(), 8);
    }

    #[test]
    fn legend_has_correct_modifier_count() {
        assert_eq!(legend().token_modifiers.len(), 1);
    }

    #[test]
    fn empty_document_produces_no_tokens() {
        assert!(absolute_tokens(&parse_docs(""), "").is_empty());
    }

    #[test]
    fn comment_line_produces_comment_token() {
        let text = "# comment";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        let comments: Vec<_> = abs.iter().filter(|t| t.3 == TOKEN_COMMENT).collect();
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].0, 0); // line 0
        assert_eq!(comments[0].1, 0); // col 0
    }

    // ---- Comment tokens in every state of the input ----
    //
    // One comment token stands at each comment the parser reads before its
    // first error, from the `#` to the end of the line's content (YAML 1.2.2
    // production [75]), whether the text loads or not. The documents are the
    // ones a server holds for the text: the loaded ones, or none when it does
    // not load. Rows are `(line, start, length, token type, modifiers)`.

    const P: u32 = TOKEN_PROPERTY;
    const N: u32 = TOKEN_NUMBER;
    const C: u32 = TOKEN_COMMENT;

    #[test]
    fn stream_of_documents_has_a_token_at_every_comment_in_order() {
        let text = concat!(
            "# c0\n",           // 0: before the first `---`
            "%YAML 1.2 # c1\n", // 1: on a directive line
            "--- # c2\n",       // 2: on the `---` line
            "a: 1\n",           // 3
            "---\n",            // 4
            "b: 2 # c3\n",      // 5: in the body of the second document
            "---\n",            // 6
            "c: 3\n",           // 7
            "# c4\n",           // 8: in the body of the third document
            "...\n",            // 9
            "# c5\n",           // 10: between `...` and the next `---`
            "---\n",            // 11
            "d: 4\n",           // 12
            "...\n",            // 13
            "# c6\n",           // 14: after the last `...`
        );
        assert_eq!(parse_docs(text).len(), 4, "the stream loads");
        assert_eq!(
            absolute(absolute_tokens(&parse_docs(text), text)),
            vec![
                (0, 0, 4, C, 0),
                (1, 10, 4, C, 0),
                (2, 4, 4, C, 0),
                (3, 0, 1, P, 0),
                (3, 3, 1, N, 0),
                (5, 0, 1, P, 0),
                (5, 3, 1, N, 0),
                (5, 5, 4, C, 0),
                (7, 0, 1, P, 0),
                (7, 3, 1, N, 0),
                (8, 0, 4, C, 0),
                (10, 0, 4, C, 0),
                (12, 0, 1, P, 0),
                (12, 3, 1, N, 0),
                (14, 0, 4, C, 0),
            ]
        );
    }

    #[test]
    fn comment_after_the_last_document_without_an_end_marker_has_a_token() {
        let text = "a: 1\n---\nb: 2\n# tail\n";
        assert_eq!(parse_docs(text).len(), 2, "the stream loads");
        assert_eq!(
            absolute(absolute_tokens(&parse_docs(text), text)),
            vec![
                (0, 0, 1, P, 0),
                (0, 3, 1, N, 0),
                (2, 0, 1, P, 0),
                (2, 3, 1, N, 0),
                (3, 0, 6, C, 0),
            ]
        );
    }

    #[test]
    fn stream_of_comments_only_has_a_token_at_every_comment() {
        let text = "# a\n  # b\n";
        assert_eq!(
            absolute(absolute_tokens(&parse_docs(text), text)),
            vec![(0, 0, 3, C, 0), (1, 2, 3, C, 0)]
        );
    }

    // The loader refuses the nesting, the parser reads the whole text without
    // an error: the comments on both sides of the collection have a token.
    #[test]
    fn text_beyond_the_nesting_limit_has_a_token_at_every_comment() {
        let depth = rlsp_yaml_parser::DEFAULT_MAX_NESTING_DEPTH + 1;
        let text = format!(
            "# before\n{}{}\n# after\n",
            "[".repeat(depth),
            "]".repeat(depth)
        );
        assert!(parse_docs(&text).is_empty(), "the text does not load");
        assert_eq!(
            absolute(absolute_tokens(&parse_docs(&text), &text)),
            vec![(0, 0, 8, C, 0), (2, 0, 7, C, 0)]
        );
    }

    // `a: b: c` is the first error; the parser reads nothing after it.
    #[test]
    fn comment_after_a_syntax_error_has_no_token_and_the_one_before_has() {
        let text = "# before\na: b: c\n# after\n";
        assert!(parse_docs(text).is_empty(), "the text does not load");
        assert_eq!(
            absolute(absolute_tokens(&parse_docs(text), text)),
            vec![(0, 0, 8, C, 0)]
        );
    }

    // Only the comment tokens: the empty key of this entry has a property
    // token without length today, which this test must not pin.
    #[test]
    fn comment_in_place_of_an_explicit_key_has_a_token() {
        let text = "? # c\n: v";
        let comments: Vec<_> = absolute(absolute_tokens(&parse_docs(text), text))
            .into_iter()
            .filter(|token| token.3 == C)
            .collect();
        assert_eq!(comments, vec![(0, 2, 3, C, 0)]);
    }

    #[test]
    fn comment_line_with_indent_starts_at_hash() {
        let text = "  # indented comment";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        let comments: Vec<_> = abs.iter().filter(|t| t.3 == TOKEN_COMMENT).collect();
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].1, 2); // col 2
    }

    #[test]
    fn mapping_key_produces_property_token() {
        let text = "name: value";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        let keys: Vec<_> = abs.iter().filter(|t| t.3 == TOKEN_PROPERTY).collect();
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].0, 0); // line 0
        assert_eq!(keys[0].1, 0); // col 0
        assert_eq!(keys[0].2, 4); // len("name")
    }

    #[test]
    fn string_value_produces_string_token() {
        let text = "key: hello";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        let strings: Vec<_> = abs.iter().filter(|t| t.3 == TOKEN_STRING).collect();
        assert!(!strings.is_empty());
        assert_eq!(strings[0].2, 5); // len("hello")
    }

    #[test]
    fn quoted_string_value_produces_string_token() {
        let text = r#"key: "quoted""#;
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        assert!(abs.iter().any(|t| t.3 == TOKEN_STRING));
    }

    #[test]
    fn integer_value_produces_number_token() {
        let text = "count: 42";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        let nums: Vec<_> = abs.iter().filter(|t| t.3 == TOKEN_NUMBER).collect();
        assert_eq!(nums.len(), 1);
        assert_eq!(nums[0].2, 2); // len("42")
    }

    #[test]
    fn float_value_produces_number_token() {
        let text = "pi: 3.14";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        let nums: Vec<_> = abs.iter().filter(|t| t.3 == TOKEN_NUMBER).collect();
        assert_eq!(nums.len(), 1);
        assert_eq!(nums[0].2, 4); // len("3.14")
    }

    /// The token type of the value of the one-pair mapping `yaml`, which the
    /// parser loads as YAML `version`.
    fn value_token_type(yaml: &str, version: YamlVersion) -> u32 {
        let tokens = absolute(absolute_tokens(&parse_docs_as(yaml, version), yaml));
        let values: Vec<u32> = tokens
            .iter()
            .map(|t| t.3)
            .filter(|kind| matches!(*kind, TOKEN_STRING | TOKEN_NUMBER | TOKEN_KEYWORD))
            .collect();
        assert_eq!(values.len(), 1, "one value token in {yaml:?}");
        values[0]
    }

    // YAML 1.2.2 section 10.3.2, the Core schema: the booleans are `true` and
    // `false` in three spellings, null is `null` in three spellings, `~` or
    // nothing; integers are decimal, `0o` octal or `0x` hexadecimal; floats
    // include `.inf` and `.nan`.  A leading-zero decimal is an integer by the
    // decision record of the parser.
    #[rstest]
    #[case::boolean_true("a: true", TOKEN_KEYWORD)]
    #[case::boolean_false("a: false", TOKEN_KEYWORD)]
    #[case::boolean_title_case("a: True", TOKEN_KEYWORD)]
    #[case::boolean_upper_case("a: FALSE", TOKEN_KEYWORD)]
    #[case::null("a: null", TOKEN_KEYWORD)]
    #[case::null_title_case("a: Null", TOKEN_KEYWORD)]
    #[case::null_tilde("a: ~", TOKEN_KEYWORD)]
    #[case::integer("a: 42", TOKEN_NUMBER)]
    #[case::signed_integer("a: +42", TOKEN_NUMBER)]
    #[case::hexadecimal("a: 0x1F", TOKEN_NUMBER)]
    #[case::octal("a: 0o17", TOKEN_NUMBER)]
    #[case::leading_zero_decimal("a: 0644", TOKEN_NUMBER)]
    #[case::float("a: 3.14", TOKEN_NUMBER)]
    #[case::float_without_integer_part("a: .5", TOKEN_NUMBER)]
    #[case::exponent("a: 1e3", TOKEN_NUMBER)]
    #[case::infinity("a: .inf", TOKEN_NUMBER)]
    #[case::negative_infinity("a: -.Inf", TOKEN_NUMBER)]
    #[case::not_a_number("a: .nan", TOKEN_NUMBER)]
    #[case::yaml_1_1_boolean_yes("a: yes", TOKEN_STRING)]
    #[case::yaml_1_1_boolean_no("a: no", TOKEN_STRING)]
    #[case::yaml_1_1_boolean_on("a: on", TOKEN_STRING)]
    #[case::yaml_1_1_boolean_off("a: Off", TOKEN_STRING)]
    #[case::yaml_1_1_boolean_y("a: y", TOKEN_STRING)]
    #[case::mixed_case_boolean("a: tRUE", TOKEN_STRING)]
    #[case::yaml_1_1_number_with_underscore("a: 1_000", TOKEN_STRING)]
    #[case::yaml_1_1_binary("a: 0b101", TOKEN_STRING)]
    #[case::yaml_1_1_base_60("a: 22:22", TOKEN_STRING)]
    #[case::date("a: 2001-12-14", TOKEN_STRING)]
    #[case::word("a: push", TOKEN_STRING)]
    #[case::version_with_two_dots("a: 1.2.3", TOKEN_STRING)]
    fn a_plain_scalar_of_yaml_1_2_has_the_token_type_of_its_reading(
        #[case] yaml: &str,
        #[case] expected: u32,
    ) {
        assert_eq!(value_token_type(yaml, YamlVersion::V1_2), expected);
    }

    // The YAML 1.1 type pages (https://yaml.org/type/): `yes`, `on` and `y`
    // are booleans; an integer may hold `_`, be binary (`0b`), octal with a
    // leading zero, or base 60; a float needs a sign in its exponent.  The
    // timestamp type is no number and no keyword: a date is a string token.
    #[rstest]
    #[case::boolean_true("a: true", TOKEN_KEYWORD)]
    #[case::boolean_yes("a: yes", TOKEN_KEYWORD)]
    #[case::boolean_no("a: No", TOKEN_KEYWORD)]
    #[case::boolean_on("a: ON", TOKEN_KEYWORD)]
    #[case::boolean_off("a: off", TOKEN_KEYWORD)]
    #[case::boolean_y("a: y", TOKEN_KEYWORD)]
    #[case::boolean_n("a: N", TOKEN_KEYWORD)]
    #[case::null("a: null", TOKEN_KEYWORD)]
    #[case::null_tilde("a: ~", TOKEN_KEYWORD)]
    #[case::integer("a: 42", TOKEN_NUMBER)]
    #[case::integer_with_underscore("a: 1_000", TOKEN_NUMBER)]
    #[case::binary("a: 0b101", TOKEN_NUMBER)]
    #[case::hexadecimal("a: 0x1F", TOKEN_NUMBER)]
    #[case::octal("a: 0644", TOKEN_NUMBER)]
    #[case::base_60("a: 22:22", TOKEN_NUMBER)]
    #[case::float("a: 3.14", TOKEN_NUMBER)]
    #[case::exponent_with_sign("a: 1.0e+3", TOKEN_NUMBER)]
    #[case::infinity("a: .inf", TOKEN_NUMBER)]
    #[case::exponent_without_sign("a: 1e3", TOKEN_STRING)]
    #[case::yaml_1_2_octal("a: 0o17", TOKEN_STRING)]
    #[case::date("a: 2001-12-14", TOKEN_STRING)]
    #[case::date_and_time("a: 2001-12-14T21:59:43Z", TOKEN_STRING)]
    #[case::word("a: push", TOKEN_STRING)]
    fn a_plain_scalar_of_yaml_1_1_has_the_token_type_of_its_reading(
        #[case] yaml: &str,
        #[case] expected: u32,
    ) {
        assert_eq!(value_token_type(yaml, YamlVersion::V1_1), expected);
    }

    // A quoted scalar is a string whatever it holds and whatever tag it has.
    #[rstest]
    #[case::double_quoted_boolean("a: \"true\"")]
    #[case::single_quoted_number("a: '42'")]
    #[case::double_quoted_null("a: \"~\"")]
    #[case::quoted_with_an_integer_tag("a: !!int \"42\"")]
    fn a_quoted_scalar_has_a_string_token_in_both_versions(#[case] yaml: &str) {
        assert_eq!(value_token_type(yaml, YamlVersion::V1_2), TOKEN_STRING);
        assert_eq!(value_token_type(yaml, YamlVersion::V1_1), TOKEN_STRING);
    }

    // The tag the author wrote fixes the type of a plain scalar, in both
    // versions.
    #[rstest]
    #[case::string_tag_on_a_boolean("a: !!str true", TOKEN_STRING)]
    #[case::string_tag_on_a_number("a: !!str 42", TOKEN_STRING)]
    #[case::boolean_tag_on_a_yaml_1_1_word("a: !!bool yes", TOKEN_KEYWORD)]
    #[case::integer_tag("a: !!int 0x1F", TOKEN_NUMBER)]
    #[case::float_tag_on_an_integer("a: !!float 1", TOKEN_NUMBER)]
    #[case::local_tag("a: !mine 42", TOKEN_STRING)]
    fn a_plain_scalar_with_a_written_tag_has_the_token_type_of_the_tag(
        #[case] yaml: &str,
        #[case] expected: u32,
    ) {
        assert_eq!(value_token_type(yaml, YamlVersion::V1_2), expected);
        assert_eq!(value_token_type(yaml, YamlVersion::V1_1), expected);
    }

    // `%YAML 1.1` chooses the version of its own document.
    #[test]
    fn each_document_of_a_stream_is_coloured_by_its_own_version() {
        let yaml = "%YAML 1.1\n---\na: yes\n...\n%YAML 1.2\n---\na: yes\n";
        let tokens = absolute(absolute_tokens(
            &parse_docs_as(yaml, YamlVersion::V1_2),
            yaml,
        ));
        let values: Vec<(u32, u32)> = tokens
            .iter()
            .filter(|t| matches!(t.3, TOKEN_STRING | TOKEN_KEYWORD))
            .map(|t| (t.0, t.3))
            .collect();
        assert_eq!(values, [(2, TOKEN_KEYWORD), (6, TOKEN_STRING)]);
    }

    #[test]
    fn anchor_produces_variable_with_declaration_modifier() {
        let text = "base: &anchor value";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        assert!(
            abs.iter()
                .any(|t| t.3 == TOKEN_VARIABLE && t.4 == MOD_DECLARATION)
        );
    }

    #[test]
    fn alias_produces_variable_without_modifier() {
        let text = "a: &x val\nb: *x\n";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        assert!(abs.iter().any(|t| t.3 == TOKEN_VARIABLE && t.4 == 0));
    }

    #[test]
    fn tag_produces_type_token() {
        let text = "value: !include file.yaml";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        assert!(abs.iter().any(|t| t.3 == TOKEN_TYPE));
    }

    // A block scalar's span ends on a later line, so the sigil's token cannot
    // come from the span's length: each case pins every token of its input.
    #[rstest]
    #[case::literal_at_document_root("|\n x\n", &[(0, 0, 1, TOKEN_OPERATOR, 0)])]
    #[case::literal_in_mapping(
        "k: |\n  text\n",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::folded_strip_in_mapping(
        "k: >-\n  some long text\n",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::literal_in_sequence_item("- |\n    abcdef\n", &[(0, 2, 1, TOKEN_OPERATOR, 0)])]
    #[case::nested_mapping_value(
        "a:\n  b: |\n    xyz\n",
        &[
            (0, 0, 1, TOKEN_PROPERTY, 0),
            (1, 2, 1, TOKEN_PROPERTY, 0),
            (1, 5, 1, TOKEN_OPERATOR, 0),
        ],
    )]
    #[case::sequence_item_in_mapping(
        "- k: |\n    x\n",
        &[(0, 2, 1, TOKEN_PROPERTY, 0), (0, 5, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::document_start_line("--- |\n x\n", &[(0, 4, 1, TOKEN_OPERATOR, 0)])]
    #[case::last_line_shorter_than_the_sigil_column_without_line_break(
        "k: |\n x",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::pipe_at_the_end_of_the_text(
        "text: |",
        &[(0, 0, 4, TOKEN_PROPERTY, 0), (0, 6, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::gt_at_the_end_of_the_text(
        "text: >",
        &[(0, 0, 4, TOKEN_PROPERTY, 0), (0, 6, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::pipe_minus_at_the_end_of_the_text(
        "text: |-",
        &[(0, 0, 4, TOKEN_PROPERTY, 0), (0, 6, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::gt_minus_at_the_end_of_the_text(
        "text: >-",
        &[(0, 0, 4, TOKEN_PROPERTY, 0), (0, 6, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::pipe_plus_at_the_end_of_the_text(
        "text: |+",
        &[(0, 0, 4, TOKEN_PROPERTY, 0), (0, 6, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::gt_plus_at_the_end_of_the_text(
        "text: >+",
        &[(0, 0, 4, TOKEN_PROPERTY, 0), (0, 6, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::content_at_the_end_of_the_text(
        "k: |\n  tttt",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::empty_followed_by_a_key(
        "k: |\nk2: v\n",
        &[
            (0, 0, 1, TOKEN_PROPERTY, 0),
            (0, 3, 1, TOKEN_OPERATOR, 0),
            (1, 0, 2, TOKEN_PROPERTY, 0),
            (1, 4, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::empty_at_the_end_of_the_text(
        "k: |\n",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::empty_keep_with_a_blank_line(
        "k: |+\n\n",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::trailing_blank_lines_give_one_token(
        "k: |\n  x\n\n\n",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::content_lines_that_look_like_indicators(
        "k: |\n  | no\n  > x\n",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::two_in_a_row(
        "a: |\n  x\nb: >\n  y\n",
        &[
            (0, 0, 1, TOKEN_PROPERTY, 0),
            (0, 3, 1, TOKEN_OPERATOR, 0),
            (2, 0, 1, TOKEN_PROPERTY, 0),
            (2, 3, 1, TOKEN_OPERATOR, 0),
        ],
    )]
    #[case::sequence_of_block_scalars(
        "- |\n a\n- >\n b\n",
        &[(0, 2, 1, TOKEN_OPERATOR, 0), (2, 2, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::literal_with_indentation_indicator(
        "k: |1\n  x\n",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::literal_strip_with_indentation_indicator(
        "k: |-2\n   x\n",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::folded_keep_with_indentation_indicator(
        "k: >+1\n  x\n",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::anchor_and_tag_before_the_sigil(
        "k: &a !t |2\n   x\n",
        &[
            (0, 0, 1, TOKEN_PROPERTY, 0),
            (0, 3, 2, TOKEN_VARIABLE, MOD_DECLARATION),
            (0, 6, 2, TOKEN_TYPE, 0),
            (0, 9, 1, TOKEN_OPERATOR, 0),
        ],
    )]
    #[case::tag_before_the_sigil(
        "k: !t |\n  x\n",
        &[
            (0, 0, 1, TOKEN_PROPERTY, 0),
            (0, 3, 2, TOKEN_TYPE, 0),
            (0, 6, 1, TOKEN_OPERATOR, 0),
        ],
    )]
    #[case::comment_after_the_header(
        "k: | # c\n  x\n",
        &[
            (0, 0, 1, TOKEN_PROPERTY, 0),
            (0, 3, 1, TOKEN_OPERATOR, 0),
            (0, 5, 3, TOKEN_COMMENT, 0),
        ],
    )]
    #[case::multi_document(
        "---\na: |\n x\n...\n---\nb: >\n y\n",
        &[
            (1, 0, 1, TOKEN_PROPERTY, 0),
            (1, 3, 1, TOKEN_OPERATOR, 0),
            (5, 0, 1, TOKEN_PROPERTY, 0),
            (5, 3, 1, TOKEN_OPERATOR, 0),
        ],
    )]
    #[case::crlf_line_endings(
        "k: |\r\n  x\r\n",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::lone_cr_line_endings(
        "k: |\r  x\r",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::two_byte_key_before_the_sigil(
        "\u{e9}: |\n  x\n",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::astral_key_before_the_sigil(
        "\u{1F600}: |\n x\n",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::explicit_key_literal(
        "? |\n  k\n: v\n",
        &[
            (0, 2, 1, TOKEN_OPERATOR, 0),
            (2, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_folded_strip(
        "? >-\n  k\n: v\n",
        &[
            (0, 2, 1, TOKEN_OPERATOR, 0),
            (2, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_without_value(
        "? |\n  k\n",
        &[(0, 2, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::explicit_key_at_the_end_of_the_text(
        "? |",
        &[(0, 2, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::explicit_key_header_only_with_newline(
        "? |\n",
        &[(0, 2, 1, TOKEN_OPERATOR, 0)],
    )]
    #[case::explicit_key_empty_content(
        "? |\n: v\n",
        &[
            (0, 2, 1, TOKEN_OPERATOR, 0),
            (1, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_comment_after_the_header(
        "? | # c\n  k\n: v\n",
        &[
            (0, 2, 1, TOKEN_OPERATOR, 0),
            (0, 4, 3, TOKEN_COMMENT, 0),
            (2, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_tag_before_the_sigil(
        "? !t |\n  k\n: v\n",
        &[
            (0, 2, 2, TOKEN_TYPE, 0),
            (0, 5, 1, TOKEN_OPERATOR, 0),
            (2, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_anchor_before_the_sigil(
        "? &a |\n  k\n: v\n",
        &[
            (0, 2, 2, TOKEN_VARIABLE, MOD_DECLARATION),
            (0, 5, 1, TOKEN_OPERATOR, 0),
            (2, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_anchor_and_tag_before_the_sigil(
        "? &a !t >\n  k\n: v\n",
        &[
            (0, 2, 2, TOKEN_VARIABLE, MOD_DECLARATION),
            (0, 5, 2, TOKEN_TYPE, 0),
            (0, 8, 1, TOKEN_OPERATOR, 0),
            (2, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_long_tag_before_the_sigil(
        "? !!str |\n  k\n: v\n",
        &[
            (0, 2, 5, TOKEN_TYPE, 0),
            (0, 8, 1, TOKEN_OPERATOR, 0),
            (2, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_nested_in_a_mapping(
        "a:\n  ? |\n    k\n  : v\n",
        &[
            (0, 0, 1, TOKEN_PROPERTY, 0),
            (1, 4, 1, TOKEN_OPERATOR, 0),
            (3, 4, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_in_a_sequence_item(
        "- ? |\n    k\n  : v\n",
        &[
            (0, 4, 1, TOKEN_OPERATOR, 0),
            (2, 4, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_and_block_value(
        "? |\n  k\n: |\n  v\n",
        &[
            (0, 2, 1, TOKEN_OPERATOR, 0),
            (2, 2, 1, TOKEN_OPERATOR, 0),
        ],
    )]
    #[case::explicit_key_and_empty_block_value(
        "? |\n  k\n: |\n",
        &[
            (0, 2, 1, TOKEN_OPERATOR, 0),
            (2, 2, 1, TOKEN_OPERATOR, 0),
        ],
    )]
    #[case::explicit_key_keep_indicator(
        "? |+\n  k\n\n: v\n",
        &[
            (0, 2, 1, TOKEN_OPERATOR, 0),
            (3, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_indentation_indicator(
        "? |2\n   k\n: v\n",
        &[
            (0, 2, 1, TOKEN_OPERATOR, 0),
            (2, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_folded_with_both_indicators(
        "? >1-\n  k\n: v\n",
        &[
            (0, 2, 1, TOKEN_OPERATOR, 0),
            (2, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_crlf_line_endings(
        "? |\r\n  k\r\n: v\r\n",
        &[
            (0, 2, 1, TOKEN_OPERATOR, 0),
            (2, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_lone_cr_line_endings(
        "? | # c\r  k\r: v\r",
        &[
            (0, 2, 1, TOKEN_OPERATOR, 0),
            (0, 4, 3, TOKEN_COMMENT, 0),
            (2, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_two_byte_anchor_before_the_sigil(
        "? &é |\n  k\n: v\n",
        &[
            (0, 2, 2, TOKEN_VARIABLE, MOD_DECLARATION),
            (0, 5, 1, TOKEN_OPERATOR, 0),
            (2, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_astral_anchor_before_the_sigil(
        "? &😀 |\n  k\n: v\n",
        &[
            (0, 2, 2, TOKEN_VARIABLE, MOD_DECLARATION),
            (0, 5, 1, TOKEN_OPERATOR, 0),
            (2, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::two_explicit_keys(
        "? |\n  k\n? |\n  j\n: v\n",
        &[
            (0, 2, 1, TOKEN_OPERATOR, 0),
            (2, 2, 1, TOKEN_OPERATOR, 0),
            (4, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_block_key_before_an_ordinary_key(
        "? |\n  k\n: >\n  v\n? x\n: y\n",
        &[
            (0, 2, 1, TOKEN_OPERATOR, 0),
            (2, 2, 1, TOKEN_OPERATOR, 0),
            (4, 2, 1, TOKEN_PROPERTY, 0),
            (5, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_content_that_looks_like_a_comment(
        "? |\n  # not a comment\n: v\n",
        &[
            (0, 2, 1, TOKEN_OPERATOR, 0),
            (2, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_with_multi_line_content(
        "? |\n  a\n  b\n: v\n",
        &[
            (0, 2, 1, TOKEN_OPERATOR, 0),
            (3, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_after_a_document_start(
        "---\n? |\n  k\n: v\n",
        &[
            (1, 2, 1, TOKEN_OPERATOR, 0),
            (3, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_in_a_tagged_mapping(
        "!t\n? |\n  k\n: v\n",
        &[
            (0, 0, 2, TOKEN_TYPE, 0),
            (1, 2, 1, TOKEN_OPERATOR, 0),
            (3, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::explicit_key_with_an_anchored_value(
        "? |\n  k\n: &x v\n",
        &[
            (0, 2, 1, TOKEN_OPERATOR, 0),
            (2, 2, 2, TOKEN_VARIABLE, MOD_DECLARATION),
            (2, 5, 1, TOKEN_STRING, 0),
        ],
    )]
    fn block_scalar_header_gets_exactly_one_operator_token_at_its_sigil(
        #[case] text: &str,
        #[case] expected: &[(u32, u32, u32, u32, u32)],
    ) {
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        assert_eq!(abs, expected, "input: {text:?}");
    }

    #[test]
    fn keys_of_a_multi_line_document_are_at_their_lines() {
        let text = "a: 1\nb: 2\n";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        let keys: Vec<_> = abs.iter().filter(|t| t.3 == TOKEN_PROPERTY).collect();
        assert!(keys.iter().any(|k| k.0 == 0 && k.1 == 0)); // "a" line 0 col 0
        assert!(keys.iter().any(|k| k.0 == 1 && k.1 == 0)); // "b" line 1 col 0
    }

    #[test]
    fn delta_line_is_zero_for_tokens_on_same_line() {
        let text = "key: value";
        let tokens = encode_deltas(absolute_tokens(&parse_docs(text), text));
        for t in tokens.iter().skip(1) {
            assert_eq!(t.delta_line, 0);
        }
    }

    #[test]
    fn tokens_of_one_line_are_at_their_start_columns() {
        // "key: value" — property at col 0 (len 3), string at col 5 (len 5).
        let text = "key: value";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        let prop = abs.iter().find(|t| t.3 == TOKEN_PROPERTY).unwrap();
        let str_tok = abs.iter().find(|t| t.3 == TOKEN_STRING).unwrap();
        assert_eq!(prop.1, 0);
        assert_eq!(str_tok.1, 5);
    }

    // ---- Additional coverage tests ----

    // strip_sequence_prefix: bare dash returns empty (no token)
    #[test]
    fn bare_dash_sequence_item_produces_no_token() {
        // A bare "-" with no value should produce no scalar token.
        // The parser emits an empty scalar for the bare "-" item.
        let text = "items:\n  -\n";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        // Only "items" key token expected; no STRING/NUMBER/KEYWORD for bare "-"
        let non_property: Vec<_> = abs.iter().filter(|t| t.3 != TOKEN_PROPERTY).collect();
        assert!(
            non_property.is_empty(),
            "bare '-' should produce no scalar token, got: {non_property:?}"
        );
    }

    // is_number: negative integer
    #[test]
    fn negative_integer_produces_number_token() {
        let text = "temp: -42";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        let nums: Vec<_> = abs.iter().filter(|t| t.3 == TOKEN_NUMBER).collect();
        assert_eq!(nums.len(), 1);
        assert_eq!(nums[0].2, 3); // len("-42")
    }

    // is_number: scientific notation
    #[test]
    fn scientific_notation_produces_number_token() {
        let text = "val: 1.5e10";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        assert_eq!(abs.iter().filter(|t| t.3 == TOKEN_NUMBER).count(), 1);
    }

    // is_number: negative scientific notation
    #[test]
    fn negative_float_produces_number_token() {
        let text = "val: -3.14";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        let nums: Vec<_> = abs.iter().filter(|t| t.3 == TOKEN_NUMBER).collect();
        assert_eq!(nums.len(), 1);
        assert_eq!(nums[0].2, 5); // len("-3.14")
    }

    // sequence item with string value (no mapping colon)
    #[test]
    fn sequence_item_string_value_produces_string_token() {
        let text = "- hello";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        let strings: Vec<_> = abs.iter().filter(|t| t.3 == TOKEN_STRING).collect();
        assert_eq!(strings.len(), 1);
        assert_eq!(strings[0].2, 5); // len("hello")
    }

    // sequence item with number value
    #[test]
    fn sequence_item_number_value_produces_number_token() {
        let text = "- 42";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        assert_eq!(abs.iter().filter(|t| t.3 == TOKEN_NUMBER).count(), 1);
    }

    // sequence item with keyword value
    #[test]
    fn sequence_item_keyword_value_produces_keyword_token() {
        let text = "- true";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        assert!(abs.iter().any(|t| t.3 == TOKEN_KEYWORD));
    }

    // inline tag on value side (key: !tag value)
    #[test]
    fn tag_on_value_side_of_mapping_produces_type_token() {
        let text = "key: !str hello";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        assert!(
            abs.iter().any(|t| t.3 == TOKEN_TYPE),
            "tag on value side should produce type token"
        );
    }

    // anchor on sequence item
    #[test]
    fn anchor_on_sequence_item_produces_variable_with_declaration() {
        let text = "- &myanchor value";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        assert!(
            abs.iter()
                .any(|t| t.3 == TOKEN_VARIABLE && t.4 == MOD_DECLARATION),
            "anchor on sequence item should produce variable with declaration modifier"
        );
    }

    // comment stops inline marker scan (# in middle of line)
    #[test]
    fn inline_comment_stops_marker_scan() {
        // "&anchor" after "#" should NOT be treated as an anchor token
        let text = "key: value # &notananchor";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        assert!(
            abs.iter().all(|t| t.3 != TOKEN_VARIABLE),
            "marker inside comment should not produce variable token"
        );
    }

    // a blank line between two tokens keeps their line numbers
    #[test]
    fn tokens_after_a_blank_line_are_at_their_lines() {
        let text = "a: 1\n\nb: 2\n";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        let keys: Vec<_> = abs.iter().filter(|t| t.3 == TOKEN_PROPERTY).collect();
        assert!(keys.iter().any(|k| k.0 == 0)); // "a" on line 0
        assert!(keys.iter().any(|k| k.0 == 2)); // "b" on line 2 (blank line skipped)
    }

    // ─────────────────────────────────────────────────────────────────────────
    // Mandatory regression cases (Task 3)
    // ─────────────────────────────────────────────────────────────────────────

    // (a) Mapping key token position matches AST key.loc
    #[rstest]
    #[case::simple_key("name: value\n", 0u32, 0u32, 4u32)]
    fn mapping_key_token_position_matches_ast_key_loc(
        #[case] text: &str,
        #[case] expected_line: u32,
        #[case] expected_col: u32,
        #[case] expected_len: u32,
    ) {
        let docs = parse_docs(text);
        let abs = absolute(absolute_tokens(&docs, text));
        let keys: Vec<_> = abs.iter().filter(|t| t.3 == TOKEN_PROPERTY).collect();
        assert!(!keys.is_empty(), "expected at least one property token");
        let key = keys[0];
        assert_eq!(key.0, expected_line, "key line mismatch");
        assert_eq!(key.1, expected_col, "key col mismatch");
        assert_eq!(key.2, expected_len, "key length mismatch");
    }

    // (b) Anchor token position matches anchor_loc, NOT scalar loc
    #[rstest]
    #[case::anchor_before_value("base: &anchor value\n")]
    fn anchor_token_position_matches_anchor_loc_not_scalar_loc(#[case] text: &str) {
        let docs = parse_docs(text);
        let abs = absolute(absolute_tokens(&docs, text));
        let idx = docs[0].line_index();

        let anchor_tokens: Vec<_> = abs
            .iter()
            .filter(|t| t.3 == TOKEN_VARIABLE && t.4 == MOD_DECLARATION)
            .collect();
        assert_eq!(anchor_tokens.len(), 1, "expected exactly one anchor token");
        let tok = anchor_tokens[0];

        let Node::Mapping { entries, .. } = &docs[0].root else {
            panic!("expected mapping root");
        };
        let (_, value) = &entries[0];
        let anchor_loc = value.anchor_loc().expect("expected anchor_loc on value");
        let scalar_loc = match value {
            Node::Scalar { loc, .. } => *loc,
            Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
                panic!("expected scalar value")
            }
        };

        let (anchor_start_line, anchor_start_col) = idx.line_column(anchor_loc.start);
        let (_, anchor_end_col) = idx.line_column(anchor_loc.end);
        let scalar_start_col = idx.line_column(scalar_loc.start).1;

        // Token must be at anchor_loc, not scalar_loc
        assert_eq!(
            tok.0,
            anchor_start_line.saturating_sub(1),
            "anchor token line must match anchor_loc"
        );
        assert_eq!(
            tok.1, anchor_start_col,
            "anchor token col must match anchor_loc, not scalar_loc col {scalar_start_col}"
        );
        assert_eq!(
            tok.2,
            anchor_end_col.saturating_sub(anchor_start_col),
            "anchor token length must span '&anchor'"
        );
    }

    // (c) Alias token position matches alias.loc
    #[rstest]
    #[case::alias_reference("a: &x val\nb: *x\n")]
    fn alias_token_position_matches_alias_loc(#[case] text: &str) {
        let docs = parse_docs(text);
        let abs = absolute(absolute_tokens(&docs, text));
        let idx = docs[0].line_index();

        let alias_tokens: Vec<_> = abs
            .iter()
            .filter(|t| t.3 == TOKEN_VARIABLE && t.4 == 0)
            .collect();
        assert!(
            !alias_tokens.is_empty(),
            "expected at least one alias token"
        );

        // The alias "*x" is on line 1 (0-based), col 3 (after "b: ")
        let tok = alias_tokens
            .iter()
            .find(|t| t.0 == 1)
            .expect("alias on line 1");

        let Node::Mapping { entries, .. } = &docs[0].root else {
            panic!("expected mapping root");
        };
        let (_, alias_node) = &entries[1];
        let Node::Alias { loc, .. } = alias_node else {
            panic!("expected alias node");
        };

        let (alias_start_col, alias_end_col) =
            (idx.line_column(loc.start).1, idx.line_column(loc.end).1);

        assert_eq!(
            tok.1, alias_start_col,
            "alias token col must match alias.loc"
        );
        assert_eq!(
            tok.2,
            alias_end_col.saturating_sub(alias_start_col),
            "alias token length must span '*x'"
        );
    }

    // (d) Comment token position matches Event::Comment span
    #[rstest]
    #[case::simple_comment("# hello\n", 0u32, 0u32, 7u32)]
    fn comment_token_position_matches_event_comment_span(
        #[case] text: &str,
        #[case] expected_line: u32,
        #[case] expected_col: u32,
        #[case] expected_len: u32,
    ) {
        let docs = parse_docs(text);
        let abs = absolute(absolute_tokens(&docs, text));
        let idx = LineIndex::new(text);

        let comment_tok = abs
            .iter()
            .find(|t| t.3 == TOKEN_COMMENT)
            .expect("expected a comment token");

        // Verify against event stream span directly
        let comment_span = rlsp_yaml_parser::parse_events(text)
            .find_map(|r| {
                if let Ok((Event::Comment { .. }, span)) = r {
                    Some(span)
                } else {
                    None
                }
            })
            .expect("expected Event::Comment");

        let (comment_start_line, comment_start_col) = idx.line_column(comment_span.start);

        assert_eq!(
            comment_tok.0,
            comment_start_line.saturating_sub(1),
            "comment token line must match event span"
        );
        assert_eq!(
            comment_tok.1, comment_start_col,
            "comment token col must match event span"
        );
        assert_eq!(comment_tok.0, expected_line, "comment line");
        assert_eq!(comment_tok.1, expected_col, "comment col");
        assert_eq!(comment_tok.2, expected_len, "comment length");
    }

    // (d2) One comment token, at the `#`, for a comment after every kind of
    // node or indicator (line and start are 0-based, length counts characters)
    #[rstest]
    #[case::double_quoted_value("a: \"q\" # c\n", 0, 7, 3)]
    #[case::single_quoted_value("a: 'q' # c\n", 0, 7, 3)]
    #[case::quoted_sequence_item("- \"q\" # c\n", 0, 6, 3)]
    #[case::key_without_value("k: # c\n", 0, 3, 3)]
    #[case::bare_dash("- # c\n  a: 1\n", 0, 2, 3)]
    #[case::bare_question_mark("? # c\n: v\n", 0, 2, 3)]
    #[case::bare_colon("? k\n: # c\n  v\n", 1, 2, 3)]
    #[case::anchor("a: &x # c\n  b: 1\n", 0, 6, 3)]
    #[case::tag("a: !t # c\n  b: 1\n", 0, 6, 3)]
    #[case::literal_header("a: | # c\n  t\n", 0, 5, 3)]
    #[case::folded_header("a: > # c\n  t\n", 0, 5, 3)]
    #[case::multi_line_plain("a:\n  v\n  w # c\n", 2, 4, 3)]
    #[case::document_start("--- v # c\n", 0, 6, 3)]
    #[case::yaml_directive("%YAML 1.2 # c\n---\na: 1\n", 0, 10, 3)]
    #[case::tag_directive("%TAG ! tag:x: # c\n---\na: 1\n", 0, 14, 3)]
    #[case::document_end("a: 1\n... # c\n", 1, 4, 3)]
    #[case::multi_line_double_quoted("a: \"x\n  y\" # c\n", 1, 5, 3)]
    #[case::multibyte_text_before_and_in_comment("a: \"é\" # ü日\n", 0, 7, 4)]
    fn comment_token_for_every_comment_position(
        #[case] text: &str,
        #[case] expected_line: u32,
        #[case] expected_start: u32,
        #[case] expected_len: u32,
    ) {
        let docs = parse_docs(text);
        let abs = absolute(absolute_tokens(&docs, text));
        let comments: Vec<_> = abs.iter().filter(|t| t.3 == TOKEN_COMMENT).collect();
        assert_eq!(
            comments.iter().map(|t| (t.0, t.1, t.2)).collect::<Vec<_>>(),
            [(expected_line, expected_start, expected_len)],
            "input: {text:?}"
        );
    }

    // A token cannot span lines: a multi-line quoted scalar gets no string
    // token, whatever columns its start and end have.  A single-line one
    // keeps its token.
    #[rstest]
    #[case::double_quoted("a: \"x\n    y\"\nb: 1\n", 0)]
    #[case::single_quoted("a: 'x\n    y'\nb: 1\n", 0)]
    #[case::double_quoted_in_sequence("- \"x\n    y\"\n- 1\n", 0)]
    #[case::double_quoted_with_comment("a: \"x\n    y\" # c\nb: 1\n", 0)]
    #[case::single_line_double_quoted("a: \"xy\"\nb: 1\n", 1)]
    #[case::single_line_single_quoted("a: 'xy'\nb: 1\n", 1)]
    fn multi_line_quoted_scalar_gets_no_string_token(
        #[case] text: &str,
        #[case] expected_string_tokens: usize,
    ) {
        let docs = parse_docs(text);
        let abs = absolute(absolute_tokens(&docs, text));
        let strings = abs.iter().filter(|t| t.3 == TOKEN_STRING).count();
        assert_eq!(strings, expected_string_tokens, "tokens: {abs:?}");
    }

    // The whole token list around a quoted scalar, as absolute
    // `(line, start, length, type, modifiers)`: a multi-line one contributes
    // no token and leaves the tokens after it on its last line where they are;
    // a single-line one keeps its string token.  Continuation lines are
    // indented deeper than the opening column so that the end column exceeds
    // the start column and only the multi-line guard can reject the scalar.
    #[rstest]
    #[case::block_mapping_double(
        "a: \"x\n    y\"\nb: 1\n",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (2, 0, 1, TOKEN_PROPERTY, 0), (2, 3, 1, TOKEN_NUMBER, 0)],
    )]
    #[case::block_mapping_single(
        "a: 'x\n    y'\nb: 1\n",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (2, 0, 1, TOKEN_PROPERTY, 0), (2, 3, 1, TOKEN_NUMBER, 0)],
    )]
    #[case::block_mapping_double_with_comment(
        "a: \"x\n    y\" # c\nb: 1\n",
        &[
            (0, 0, 1, TOKEN_PROPERTY, 0),
            (1, 7, 3, TOKEN_COMMENT, 0),
            (2, 0, 1, TOKEN_PROPERTY, 0),
            (2, 3, 1, TOKEN_NUMBER, 0),
        ],
    )]
    #[case::block_sequence_single_with_comment(
        "- 'x\n    y' # c\n- 1\n",
        &[(1, 7, 3, TOKEN_COMMENT, 0), (2, 2, 1, TOKEN_NUMBER, 0)],
    )]
    #[case::block_sequence_double(
        "- \"x\n    y\"\n- 1\n",
        &[(2, 2, 1, TOKEN_NUMBER, 0)],
    )]
    #[case::flow_mapping_double_next_key(
        "{a: \"x\n      y\", b: 1}",
        &[(0, 1, 1, TOKEN_PROPERTY, 0), (1, 10, 1, TOKEN_PROPERTY, 0), (1, 13, 1, TOKEN_NUMBER, 0)],
    )]
    #[case::flow_mapping_single_next_key(
        "{a: 'x\n      y', b: 1}",
        &[(0, 1, 1, TOKEN_PROPERTY, 0), (1, 10, 1, TOKEN_PROPERTY, 0), (1, 13, 1, TOKEN_NUMBER, 0)],
    )]
    #[case::flow_sequence_double_next_item(
        "[\"x\n      y\", 1]",
        &[(1, 10, 1, TOKEN_NUMBER, 0)],
    )]
    #[case::flow_sequence_single_next_keyword(
        "['x\n      y', true]",
        &[(1, 10, 4, TOKEN_KEYWORD, 0)],
    )]
    #[case::multi_line_quoted_flow_key(
        "{\"x\n      y\": 1}",
        &[(1, 10, 1, TOKEN_NUMBER, 0)],
    )]
    #[case::anchor_survives(
        "a: &x \"p\n    q\"\n",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 2, TOKEN_VARIABLE, MOD_DECLARATION)],
    )]
    #[case::tag_survives(
        "a: !!str \"p\n    q\"\n",
        &[(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 5, TOKEN_TYPE, 0)],
    )]
    #[case::single_line_double(
        "a: \"xy\"\nb: 1\n",
        &[
            (0, 0, 1, TOKEN_PROPERTY, 0),
            (0, 3, 4, TOKEN_STRING, 0),
            (1, 0, 1, TOKEN_PROPERTY, 0),
            (1, 3, 1, TOKEN_NUMBER, 0),
        ],
    )]
    #[case::single_line_single(
        "a: 'xy'\nb: 1\n",
        &[
            (0, 0, 1, TOKEN_PROPERTY, 0),
            (0, 3, 4, TOKEN_STRING, 0),
            (1, 0, 1, TOKEN_PROPERTY, 0),
            (1, 3, 1, TOKEN_NUMBER, 0),
        ],
    )]
    #[case::single_line_multibyte_counts_characters(
        "a: \"é日\"\nb: 1\n",
        &[
            (0, 0, 1, TOKEN_PROPERTY, 0),
            (0, 3, 4, TOKEN_STRING, 0),
            (1, 0, 1, TOKEN_PROPERTY, 0),
            (1, 3, 1, TOKEN_NUMBER, 0),
        ],
    )]
    #[case::single_line_sequence_item(
        "- \"xy\"\n- 1\n",
        &[(0, 2, 4, TOKEN_STRING, 0), (1, 2, 1, TOKEN_NUMBER, 0)],
    )]
    fn tokens_around_quoted_scalar_have_exact_positions(
        #[case] text: &str,
        #[case] expected: &[(u32, u32, u32, u32, u32)],
    ) {
        let docs = parse_docs(text);
        let abs = absolute(absolute_tokens(&docs, text));
        assert_eq!(abs, expected, "input: {text:?}");
    }

    // (d3) No other token lies inside the comment's interval on its line
    #[rstest]
    #[case::double_quoted_value("a: \"q\" # c\n")]
    #[case::quoted_sequence_item("- \"q\" # c\n")]
    #[case::key_without_value("k: # c\n")]
    #[case::anchor("a: &x # c\n  b: 1\n")]
    #[case::tag("a: !t # c\n  b: 1\n")]
    #[case::literal_header("a: | # c\n  t\n")]
    #[case::multi_line_plain("a:\n  v\n  w # c\n")]
    #[case::document_start("--- v # c\n")]
    #[case::multi_line_double_quoted("a: \"x\n  y\" # c\n")]
    fn no_token_overlaps_a_comment_token(#[case] text: &str) {
        let docs = parse_docs(text);
        let abs = absolute(absolute_tokens(&docs, text));
        let comment = abs
            .iter()
            .find(|t| t.3 == TOKEN_COMMENT)
            .expect("expected a comment token");
        for token in abs.iter().filter(|t| t.3 != TOKEN_COMMENT) {
            let overlaps = token.0 == comment.0
                && token.1 < comment.1 + comment.2
                && comment.1 < token.1 + token.2;
            assert!(!overlaps, "{token:?} overlaps {comment:?} in {text:?}");
        }
    }

    // (e) Tagged scalar: tag token at tag_loc, scalar token starts after
    #[rstest]
    #[case::int_tag("n: !!int 42\n")]
    fn tagged_scalar_tag_token_at_tag_loc_not_scalar_loc(#[case] text: &str) {
        let docs = parse_docs(text);
        let abs = absolute(absolute_tokens(&docs, text));
        let idx = docs[0].line_index();

        let Node::Mapping { entries, .. } = &docs[0].root else {
            panic!("expected mapping root");
        };
        let (_, value) = &entries[0];
        let tag_loc = value.tag_loc().expect("expected tag_loc");
        let scalar_loc = match value {
            Node::Scalar { loc, .. } => *loc,
            Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
                panic!("expected scalar value")
            }
        };

        let tag_tokens: Vec<_> = abs.iter().filter(|t| t.3 == TOKEN_TYPE).collect();
        assert_eq!(tag_tokens.len(), 1, "expected exactly one type token");
        let tag_tok = tag_tokens[0];

        let (tag_start_col, tag_end_col) = (
            idx.line_column(tag_loc.start).1,
            idx.line_column(tag_loc.end).1,
        );
        let scalar_start_col = idx.line_column(scalar_loc.start).1;

        assert_eq!(
            tag_tok.1, tag_start_col,
            "tag token col must match tag_loc (col {tag_start_col}), not scalar col {scalar_start_col}"
        );
        assert_eq!(
            tag_tok.2,
            tag_end_col.saturating_sub(tag_start_col),
            "tag length must span '!!int'"
        );

        // Scalar (42) must be at a different, later column than the tag
        let number_tok = abs.iter().find(|t| t.3 == TOKEN_NUMBER);
        if let Some(num) = number_tok {
            assert!(
                num.1 > tag_tok.1,
                "scalar token (col {}) must start after tag token (col {})",
                num.1,
                tag_tok.1
            );
        }
    }

    // ─────────────────────────────────────────────────────────────────────────
    // Edge cases (new standalone tests)
    // ─────────────────────────────────────────────────────────────────────────

    #[test]
    fn anchor_on_mapping_node_produces_anchor_token() {
        let text = "&m\na: 1\n";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        let anchor_tokens: Vec<_> = abs
            .iter()
            .filter(|t| t.3 == TOKEN_VARIABLE && t.4 == MOD_DECLARATION)
            .collect();
        assert!(
            !anchor_tokens.is_empty(),
            "expected anchor token for mapping node"
        );
        // "&m" is at line 0, col 0, length 2
        assert!(
            anchor_tokens
                .iter()
                .any(|t| t.0 == 0 && t.1 == 0 && t.2 == 2),
            "anchor '&m' must be at (0, 0) len 2, got: {anchor_tokens:?}"
        );
    }

    #[test]
    fn anchor_on_sequence_node_produces_anchor_token() {
        let text = "items: &seq\n  - one\n";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        assert!(
            abs.iter()
                .any(|t| t.3 == TOKEN_VARIABLE && t.4 == MOD_DECLARATION),
            "anchor on sequence node should produce variable with declaration modifier"
        );
    }

    #[test]
    fn tag_on_mapping_node_produces_tag_token() {
        let text = "!!map\na: 1\n";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        let type_tokens: Vec<_> = abs.iter().filter(|t| t.3 == TOKEN_TYPE).collect();
        assert!(
            !type_tokens.is_empty(),
            "expected tag token for mapping node"
        );
        // "!!map" is at line 0, col 0, length 5
        assert!(
            type_tokens.iter().any(|t| t.0 == 0 && t.1 == 0 && t.2 == 5),
            "tag '!!map' must be at (0, 0) len 5, got: {type_tokens:?}"
        );
    }

    #[test]
    fn nested_mapping_keys_all_produce_property_tokens() {
        let text = "outer:\n  inner: value\n";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        let keys: Vec<_> = abs.iter().filter(|t| t.3 == TOKEN_PROPERTY).collect();
        assert_eq!(keys.len(), 2, "expected 2 property tokens, got: {keys:?}");
        assert!(
            keys.iter().any(|k| k.0 == 0 && k.1 == 0),
            "'outer' at (0, 0) missing, got: {keys:?}"
        );
        assert!(
            keys.iter().any(|k| k.0 == 1 && k.1 == 2),
            "'inner' at (1, 2) missing, got: {keys:?}"
        );
    }

    #[test]
    fn indented_comment_position_from_event_span() {
        let text = "  # indented\n";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        let comment_tok = abs
            .iter()
            .find(|t| t.3 == TOKEN_COMMENT)
            .expect("expected comment token");
        assert_eq!(comment_tok.0, 0, "comment on line 0");
        assert_eq!(comment_tok.1, 2, "comment starts at col 2 (the '#')");
        assert_eq!(comment_tok.2, 10, "length of '# indented'");
    }

    #[test]
    fn multiple_tokens_on_same_document_sorted_by_position() {
        let text = "key: &anchor value\n";
        let docs = parse_docs(text);
        let abs = absolute(absolute_tokens(&docs, text));
        assert!(!abs.is_empty(), "expected tokens");
        for window in abs.windows(2) {
            let a = window[0];
            let b = window[1];
            assert!(
                (a.0, a.1) <= (b.0, b.1),
                "tokens not sorted: {:?} > {:?}",
                (a.0, a.1),
                (b.0, b.1)
            );
        }
    }

    // LSP-4: multibyte key — token length is codepoint count, not byte count
    #[test]
    fn semantic_tokens_multibyte_key_length_is_code_points() {
        let text = "日本語: val\n";
        let docs = parse_docs(text);
        let abs = absolute(absolute_tokens(&docs, text));
        // The key "日本語" must produce a property token on line 0, col 0.
        let key_tok = abs
            .iter()
            .find(|t| t.3 == TOKEN_PROPERTY && t.0 == 0 && t.1 == 0)
            .expect("expected a property token for '日本語' on line 0, col 0");
        assert_eq!(
            key_tok.2, 3,
            "token length for '日本語' must be 3 (codepoints), not 9 (bytes), got {}",
            key_tok.2
        );
    }

    #[rstest]
    #[case::trailing_newline("a:\n  v\n  w\n")]
    #[case::end_of_input_without_newline("a:\n  v\n  w")]
    #[case::longer_last_line("a:\n  v\n  wxyz\n")]
    #[case::continuation_of_inline_start("a: v\n    wxyz\n")]
    #[case::flow_sequence_item("[a\n  b\n]\n")]
    fn multiline_plain_value_produces_no_value_token(#[case] text: &str) {
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        assert!(
            !abs.iter()
                .any(|t| matches!(t.3, TOKEN_STRING | TOKEN_NUMBER | TOKEN_KEYWORD)),
            "unexpected value token: {abs:?}"
        );
    }

    #[rstest]
    #[case::multi_line_double_quoted_explicit_key(
        "? \"a\n  b\"\n: v\n",
        &[(2, 2, 1, TOKEN_STRING, 0)],
    )]
    #[case::multi_line_plain_explicit_key(
        "? a\n  b\n: v\n",
        &[(2, 2, 1, TOKEN_STRING, 0)],
    )]
    #[case::multi_line_double_quoted_flow_key(
        "{\"a\n b\": v}\n",
        &[(1, 5, 1, TOKEN_STRING, 0)],
    )]
    #[case::multi_line_plain_flow_key(
        "{a b\n  c: d}\n",
        &[(1, 5, 1, TOKEN_STRING, 0)],
    )]
    #[case::multi_line_double_quoted_flow_key_with_number_value(
        "{\"a\n  b\": 1}\n",
        &[(1, 6, 1, TOKEN_NUMBER, 0)],
    )]
    #[case::double_quoted_explicit_key(
        "? \"ab\"\n: v\n",
        &[
            (0, 2, 4, TOKEN_PROPERTY, 0),
            (1, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::plain_explicit_key(
        "? ab\n: v\n",
        &[
            (0, 2, 2, TOKEN_PROPERTY, 0),
            (1, 2, 1, TOKEN_STRING, 0),
        ],
    )]
    #[case::plain_explicit_key_ending_in_a_pipe(
        "? 😀 |\n",
        &[(0, 2, 3, TOKEN_PROPERTY, 0)],
    )]
    fn keys_that_are_not_block_scalars_keep_their_tokens(
        #[case] text: &str,
        #[case] expected: &[(u32, u32, u32, u32, u32)],
    ) {
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        assert_eq!(abs, expected, "input: {text:?}");
    }

    // ---- code-point columns ----

    #[test]
    fn a_token_after_an_astral_character_counts_code_points() {
        let text = "\u{1f600}: v\n";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        assert_eq!(
            abs,
            vec![(0, 0, 1, TOKEN_PROPERTY, 0), (0, 3, 1, TOKEN_STRING, 0)]
        );
    }

    #[test]
    fn a_comment_with_an_astral_character_counts_it_once() {
        let text = "# \u{1f600}\n";
        let abs = absolute(absolute_tokens(&parse_docs(text), text));
        assert_eq!(abs, vec![(0, 0, 3, TOKEN_COMMENT, 0)]);
    }

    // ---- delta encoding ----

    fn token(line: u32, start: u32, length: u32) -> AbsoluteToken {
        AbsoluteToken {
            line,
            start,
            length,
            token_type: TOKEN_STRING,
            token_modifiers_bitset: MOD_DECLARATION,
        }
    }

    #[rstest]
    #[case::none(vec![], vec![])]
    #[case::first_token_on_the_first_line(vec![token(0, 5, 2)], vec![(0, 5, 2)])]
    #[case::first_token_on_a_later_line(vec![token(3, 4, 2)], vec![(3, 4, 2)])]
    #[case::same_line_is_relative_to_the_previous_start(
        vec![token(0, 1, 2), token(0, 4, 1)],
        vec![(0, 1, 2), (0, 3, 1)]
    )]
    #[case::a_new_line_restarts_at_column_zero(
        vec![token(0, 6, 1), token(1, 2, 1)],
        vec![(0, 6, 1), (1, 2, 1)]
    )]
    #[case::skipped_lines(vec![token(0, 1, 1), token(3, 1, 1)], vec![(0, 1, 1), (3, 1, 1)])]
    #[case::same_start(vec![token(0, 2, 1), token(0, 2, 3)], vec![(0, 2, 1), (0, 0, 3)])]
    fn deltas_are_relative_to_the_previous_start(
        #[case] tokens: Vec<AbsoluteToken>,
        #[case] expected: Vec<(u32, u32, u32)>,
    ) {
        let encoded: Vec<_> = encode_deltas(tokens)
            .into_iter()
            .map(|t| {
                assert_eq!(t.token_type, TOKEN_STRING);
                assert_eq!(t.token_modifiers_bitset, MOD_DECLARATION);
                (t.delta_line, t.delta_start, t.length)
            })
            .collect();
        assert_eq!(encoded, expected);
    }

    #[test]
    fn tokens_out_of_order_do_not_panic_when_encoded() {
        let encoded = encode_deltas(vec![token(2, 5, 1), token(1, 3, 1), token(1, 1, 1)]);

        assert_eq!(encoded.len(), 3);
    }
}
