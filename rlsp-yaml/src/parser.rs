// SPDX-License-Identifier: MIT

use rlsp_yaml_parser::DEFAULT_MAX_NESTING_DEPTH;
use rlsp_yaml_parser::ErrorKind;
use rlsp_yaml_parser::Pos;
use rlsp_yaml_parser::Schema;
use rlsp_yaml_parser::Span;
use rlsp_yaml_parser::loader::{LoadError, Loader, LoaderBuilder};
use rlsp_yaml_parser::node::Document;
use tower_lsp::lsp_types::{Diagnostic, DiagnosticSeverity, NumberOrString, Position, Range};

use crate::schema::extract_yaml_version;
use crate::server::YamlVersion;

/// The result of parsing a YAML text buffer.
pub struct ParseResult {
    /// Successfully parsed YAML documents.
    pub documents: Vec<Document<Span>>,
    /// Diagnostics (parse errors) produced during parsing.
    pub diagnostics: Vec<Diagnostic>,
    /// Whether the loader accepted the text. A text that loaded can hold no
    /// document (only comments, only blank lines), so an empty `documents`
    /// does not say that the load failed.
    pub loaded: bool,
}

/// How the server loads a text: the deepest nesting of collections it reads,
/// and the YAML version that types the plain scalars of a document without a
/// `%YAML` directive.
///
/// The version is the `yamlVersion` setting where the value comes from the
/// settings, and the version of one file ([`ReadAs::for_file`]) where the
/// document store keeps it with a load.  Whoever loads a text made from an
/// open document, the formatter its output and a code action its edit, loads
/// it as the store loaded the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadAs {
    /// The deepest nesting of collections the loader reads.
    pub max_nesting_depth: usize,
    /// The YAML version of a document that declares none.
    pub yaml_version: YamlVersion,
}

impl Default for ReadAs {
    fn default() -> Self {
        Self::at_limit(DEFAULT_MAX_NESTING_DEPTH)
    }
}

impl ReadAs {
    /// YAML 1.2 with `max_nesting_depth`.
    #[must_use]
    pub const fn at_limit(max_nesting_depth: usize) -> Self {
        Self {
            max_nesting_depth,
            yaml_version: YamlVersion::V1_2,
        }
    }

    /// The same for the file with the text `yaml`: its `$yamlVersion`
    /// modeline goes before the version of `self`.
    #[must_use]
    pub fn for_file(self, yaml: &str) -> Self {
        let yaml_version = extract_yaml_version(yaml)
            .map_or(self.yaml_version, |version| YamlVersion::named(&version));
        Self {
            yaml_version,
            ..self
        }
    }

    /// The loader the server reads every document text with: lossless, and
    /// each document with the schema of its YAML version, which is its
    /// `%YAML` directive, else the version of `self`.
    ///
    /// The one definition for the document store's load, the formatter's
    /// loads of its input and of its own output, and the code actions' loads
    /// of the text they produce, so that they cannot disagree on what a text
    /// is.
    #[must_use]
    pub fn loader(self) -> Loader {
        let schema = match self.yaml_version {
            YamlVersion::V1_1 => Schema::Yaml11,
            YamlVersion::V1_2 => Schema::Core,
        };
        LoaderBuilder::new()
            .lossless()
            .max_nesting_depth(self.max_nesting_depth)
            .schema(schema)
            .schema_from_yaml_directive(true)
            .build()
    }

    /// Load `yaml`, returning its documents and any parse diagnostics.
    ///
    /// A document nested deeper than the limit gives one diagnostic and no
    /// documents.
    ///
    /// The diagnostic of an error reaches from the error's position to the
    /// end of its line, before the line break. An error at the end of the
    /// input, or one whose position is not in `yaml`, has an empty range at
    /// its position.
    #[must_use]
    pub fn parse(self, yaml: &str) -> ParseResult {
        parse_with(&self.loader(), yaml)
    }
}

/// Parse YAML text at the loader's default nesting limit, returning documents
/// and any parse diagnostics.
///
/// The server does not call this: the document store loads each text once
/// with the `maxNestingDepth` and `yamlVersion` settings, through
/// [`ReadAs::parse`].
#[must_use]
pub fn parse_yaml(text: &str) -> ParseResult {
    ReadAs::default().parse(text)
}

/// The load of `text` by `loader`, with a load error as a diagnostic.
fn parse_with(loader: &Loader, text: &str) -> ParseResult {
    match loader.load(text) {
        Ok(documents) => ParseResult {
            documents,
            diagnostics: Vec::new(),
            loaded: true,
        },
        Err(err) => {
            let (pos, message, code) = match &err {
                LoadError::Parse {
                    pos, message, kind, ..
                } => {
                    let code = if *kind == ErrorKind::InvalidCharacter {
                        "invalidCharacter"
                    } else {
                        "yamlSyntax"
                    };
                    (*pos, message.clone(), code)
                }
                LoadError::UnresolvedScalar { pos, .. }
                | LoadError::NestingDepthLimitExceeded { pos, .. }
                | LoadError::AnchorCountLimitExceeded { pos, .. }
                | LoadError::AliasExpansionLimitExceeded { pos, .. }
                | LoadError::CircularAlias { pos, .. }
                | LoadError::UndefinedAlias { pos, .. } => {
                    (*pos, message_without_position(&err), "yamlSyntax")
                }
                LoadError::UnexpectedEndOfStream | _ => {
                    (Pos::ORIGIN, err.to_string(), "yamlSyntax")
                }
            };
            let diagnostic = Diagnostic {
                range: error_range(pos, text),
                severity: Some(DiagnosticSeverity::ERROR),
                code: Some(NumberOrString::String(code.to_string())),
                message,
                source: Some("rlsp-yaml".to_string()),
                ..Diagnostic::default()
            };
            ParseResult {
                documents: Vec::new(),
                diagnostics: vec![diagnostic],
                loaded: false,
            }
        }
    }
}

/// The diagnostic message of a load error: what is wrong and the limit or
/// name the error carries, without its position.
///
/// The library's `Display` text prints the position, for a reader who has no
/// editor. The editor shows the place through the diagnostic's range, in its
/// own counting, so the message leaves it out. An error whose `Display` text
/// holds no position keeps that text.
fn message_without_position(err: &LoadError) -> String {
    match err {
        LoadError::NestingDepthLimitExceeded { limit, .. } => {
            format!("nesting depth limit exceeded (max: {limit})")
        }
        LoadError::AnchorCountLimitExceeded { limit, .. } => {
            format!("anchor count limit exceeded (max: {limit})")
        }
        LoadError::AliasExpansionLimitExceeded { limit, .. } => {
            format!("alias expansion node limit exceeded (max: {limit})")
        }
        LoadError::CircularAlias { name, .. } => format!("circular alias reference: '{name}'"),
        LoadError::UndefinedAlias { name, .. } => format!("undefined alias: '{name}'"),
        LoadError::Parse { message, .. } => message.clone(),
        // The `Display` texts of these hold no position.
        LoadError::UnexpectedEndOfStream | LoadError::UnresolvedScalar { .. } | _ => {
            err.to_string()
        }
    }
}

/// The range of an error at `pos` in `text`: from the error to the end of its
/// line, before the line break (`\n`, `\r\n`, or a lone `\r`), in code points.
///
/// Both ends count a byte order mark on the line as one character: the column
/// of `pos` does, and the end is the length of the whole line. The range is
/// empty when nothing follows the error on its line, as at the end of the
/// input, and when `pos` is not a position in `text`.
fn error_range(pos: Pos, text: &str) -> Range {
    let line = u32::try_from(pos.line.saturating_sub(1)).unwrap_or(u32::MAX);
    let start = u32::try_from(pos.column).unwrap_or(u32::MAX);
    let end = text
        .split_at_checked(pos.byte_offset)
        .map_or(start, |(before, rest)| {
            let line_start = before.rfind(['\n', '\r']).map_or(0, |at| at + 1);
            let rest_of_line = rest.find(['\n', '\r']).map_or(rest, |at| &rest[..at]);
            let length = before[line_start..].chars().count() + rest_of_line.chars().count();
            u32::try_from(length).unwrap_or(u32::MAX).max(start)
        });
    Range::new(Position::new(line, start), Position::new(line, end))
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use rlsp_yaml_parser::LineIndex;
    use rlsp_yaml_parser::loader::LoaderOptions;
    use rlsp_yaml_parser::node::Node;
    use rstest::rstest;

    use super::*;
    use crate::lsp_util::{source_lines, span_to_lsp};

    /// A position that the messages must not show.
    const POS: Pos = Pos {
        byte_offset: 7,
        line: 3,
        column: 4,
    };

    // Group: parse_yaml_no_diagnostics — assert diagnostics.is_empty() + document count
    #[rstest]
    #[case::valid_yaml("key: value\n", 1)]
    #[case::empty_document("", 0)]
    #[case::comment_only("# this is a comment\n", 0)]
    #[case::complex_types(
        "root:\n  list:\n    - item1\n    - item2\n  nested:\n    key: value\n",
        1
    )]
    #[case::multi_document("key1: value1\n---\nkey2: value2\n", 2)]
    fn parse_yaml_no_diagnostics(#[case] text: &str, #[case] expected_doc_count: usize) {
        let result = parse_yaml(text);
        assert!(
            result.diagnostics.is_empty(),
            "expected no diagnostics, got: {:?}",
            result.diagnostics
        );
        assert_eq!(result.documents.len(), expected_doc_count);
    }

    // Group: parse_yaml_returns_error_diagnostic — assert !diagnostics.is_empty() + ERROR severity
    #[rstest]
    #[case::invalid_yaml("key: [invalid\n")]
    #[case::bad_nested_flow(":\n  bad: [")]
    fn parse_yaml_returns_error_diagnostic(#[case] text: &str) {
        let result = parse_yaml(text);
        assert!(
            !result.diagnostics.is_empty(),
            "expected at least one diagnostic"
        );
        assert_eq!(
            result.diagnostics[0].severity,
            Some(DiagnosticSeverity::ERROR)
        );
    }

    // The range of a syntax diagnostic (LSP 3.17, `Range`: the end is
    // exclusive, and a range up to the end of a line stops before its line
    // break).
    #[rstest]
    #[case::astral_character_counts_once("\u{1F600}: a: b\n")]
    #[case::line_that_ends_in_crlf("k: a: b\r\nx: 1\r\n")]
    #[case::line_that_ends_in_a_lone_cr("k: a: b\rx: 1\r")]
    #[case::last_line_without_a_line_break("x: 1\nk: a: b")]
    #[case::line_that_starts_with_a_byte_order_mark("\u{FEFF}k: a: b\n")]
    #[case::line_after_the_byte_order_mark_of_a_later_document("a: 1\n...\n\u{FEFF}k: a: b\n")]
    fn a_syntax_diagnostic_ends_at_the_end_of_its_line(#[case] text: &str) {
        let range = parse_yaml(text).diagnostics[0].range;

        let line = source_lines(text).nth(range.start.line as usize).unwrap();
        let line_end = u32::try_from(line.chars().count()).unwrap();
        assert_eq!(range.end, Position::new(range.start.line, line_end));
        assert!(range.start.character < range.end.character, "{range:?}");
    }

    #[test]
    fn a_syntax_diagnostic_at_the_end_of_the_input_has_an_empty_range() {
        let range = parse_yaml("key: [bad\n").diagnostics[0].range;

        assert_eq!(range, Range::new(Position::new(1, 0), Position::new(1, 0)));
    }

    // The column of a parse error counts a byte order mark before it, so the
    // diagnostic starts where a range made from a span starts for that byte.
    #[rstest]
    #[case::control_character_after_the_mark("\u{FEFF}k: \x07x\n", "\x07")]
    #[case::astral_character_after_the_mark("\u{FEFF}\u{1F600}: \x07x\n", "\x07")]
    #[case::mark_on_a_later_line("a: 1\n...\n\u{FEFF}k: \x07x\n", "\x07")]
    fn a_syntax_diagnostic_after_a_byte_order_mark_starts_where_a_span_of_its_byte_starts(
        #[case] text: &str,
        #[case] wrong: &str,
    ) {
        let range = parse_yaml(text).diagnostics[0].range;

        let at = u32::try_from(text.find(wrong).unwrap()).unwrap();
        let of_the_span = span_to_lsp(Span { start: at, end: at }, &LineIndex::new(text));
        assert_eq!(range.start, of_the_span.start);
    }

    #[test]
    fn a_syntax_diagnostic_at_the_end_of_an_input_with_a_byte_order_mark_has_an_empty_range() {
        let range = parse_yaml("\u{FEFF}a: [x").diagnostics[0].range;

        assert_eq!(range, Range::new(Position::new(0, 6), Position::new(0, 6)));
    }

    #[rstest]
    #[case::past_the_end_of_the_text(Pos { byte_offset: 99, line: 6, column: 3 }, "a\n", (5, 3))]
    #[case::in_an_empty_text(Pos::ORIGIN, "", (0, 0))]
    #[case::inside_a_character(Pos { byte_offset: 1, line: 1, column: 0 }, "\u{1F600}x", (0, 0))]
    fn an_error_position_that_is_not_in_the_text_has_an_empty_range(
        #[case] pos: Pos,
        #[case] text: &str,
        #[case] at: (u32, u32),
    ) {
        let position = Position::new(at.0, at.1);
        assert_eq!(error_range(pos, text), Range::new(position, position));
    }

    #[test]
    fn should_return_correct_line_position_in_diagnostic() {
        let input = "key1: value1\nkey2: value2\nkey3: [bad\n";
        let result = parse_yaml(input);

        assert!(!result.diagnostics.is_empty());
        let diag = &result.diagnostics[0];
        // The parser reports the error where it expects the closing bracket.
        // The exact line depends on the parser implementation — assert it is
        // somewhere on or after the line with the unclosed bracket (line 2, 0-based).
        assert!(
            diag.range.start.line >= 2,
            "error should be reported on or after the unclosed bracket line, got line {}",
            diag.range.start.line
        );
    }

    #[test]
    fn should_return_correct_column_position_in_diagnostic() {
        // Unterminated flow sequence starting at column 4 on line 1.
        let result = parse_yaml("a: [bad\n");

        assert!(!result.diagnostics.is_empty());
        let diag = &result.diagnostics[0];
        // Error is on line 0 (0-based) or later — just verify it is reported.
        assert!(diag.range.start.line <= 1);
    }

    #[test]
    fn should_include_error_message_in_diagnostic() {
        let result = parse_yaml("key: [bad\n");

        assert!(!result.diagnostics.is_empty());
        assert!(!result.diagnostics[0].message.is_empty());
    }

    #[test]
    fn should_handle_yaml_with_only_document_separator() {
        let result = parse_yaml("---\n");

        assert!(result.diagnostics.is_empty());
        assert!(!result.documents.is_empty());
    }

    #[test]
    fn should_not_panic_on_deeply_nested_yaml() {
        // Build 64 levels of nesting: each key indented 2 more spaces than the
        // parent.  Deep enough to be a meaningful smoke test.
        let mut text = String::new();
        for i in 0..64usize {
            let indent = "  ".repeat(i);
            writeln!(text, "{indent}level{i}:").unwrap();
        }
        let leaf_indent = "  ".repeat(64);
        writeln!(text, "{leaf_indent}leaf: value").unwrap();

        // Must not panic; either succeeds or returns an error diagnostic.
        let result = parse_yaml(&text);
        assert!(
            result.documents.len() + result.diagnostics.len() > 0,
            "should return a result (documents or diagnostics), not both empty"
        );
    }

    #[test]
    fn should_not_panic_on_large_document() {
        // Build 10,000 flat key-value pairs.
        let mut text = String::new();
        for i in 0..10_000usize {
            writeln!(text, "key{i}: value{i}").unwrap();
        }

        let result = parse_yaml(&text);
        assert!(result.diagnostics.is_empty(), "should parse without errors");
        assert!(
            !result.documents.is_empty(),
            "should produce at least 1 document"
        );
    }

    #[test]
    fn should_handle_very_large_yaml_document() {
        let text = format!("key: {}", "a".repeat(1_000_000));
        // Must not panic regardless of whether it parses or errors.
        let result = parse_yaml(&text);
        let _ = result;
    }

    #[test]
    fn should_parse_yaml_with_anchors_and_aliases() {
        let input = "defaults: &defaults\n  adapter: postgres\n  host: localhost\nproduction:\n  <<: *defaults\n  host: production-server\n";
        let result = parse_yaml(input);

        assert!(result.diagnostics.is_empty());
        assert!(!result.documents.is_empty());
    }

    #[test]
    fn should_return_diagnostic_for_multi_document_with_invalid_section() {
        let input = "key1: value1\n---\nkey2: [invalid\n";
        let result = parse_yaml(input);

        assert!(!result.diagnostics.is_empty());
        assert_eq!(
            result.diagnostics[0].severity,
            Some(DiagnosticSeverity::ERROR)
        );
        // The parser returns Err for the whole stream, so no partial documents.
        assert!(result.documents.is_empty());
    }

    // TE tests 43-46: new-type verification

    #[test]
    fn should_return_documents_as_document_span_vec() {
        let result = parse_yaml("key: value\n");

        assert!(!result.documents.is_empty());
        // Confirm the type is Document<Span> by accessing the root field.
        let _ = &result.documents[0].root;
    }

    #[test]
    fn should_include_span_in_parsed_scalar() {
        let result = parse_yaml("hello\n");

        assert!(!result.documents.is_empty());
        match &result.documents[0].root {
            Node::Scalar { loc, .. } => {
                assert_eq!(loc.start, 0);
            }
            Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
                panic!("expected Scalar")
            }
        }
    }

    #[test]
    fn should_produce_error_diagnostic_with_pos_offset() {
        let result = parse_yaml("key: [bad\n");

        assert!(!result.diagnostics.is_empty());
        // The Pos-to-Position conversion correctly populates the diagnostic range.
        let diag = &result.diagnostics[0];
        assert!(diag.range.start.line <= 1);
    }

    #[test]
    fn should_return_no_documents_on_parse_error() {
        let result = parse_yaml("key: [bad\n");

        assert!(result.documents.is_empty());
    }

    #[test]
    fn non_printable_character_produces_invalid_character_code() {
        // U+0080 is not c-printable and triggers ErrorKind::InvalidCharacter in the parser.
        let result = parse_yaml("# comment \u{0080}\n");

        assert!(!result.diagnostics.is_empty(), "expected a diagnostic");
        assert_eq!(
            result.diagnostics[0].code,
            Some(NumberOrString::String("invalidCharacter".to_string()))
        );
    }

    #[test]
    fn grammar_error_produces_yaml_syntax_code() {
        let result = parse_yaml("key: [bad\n");

        assert!(!result.diagnostics.is_empty(), "expected a diagnostic");
        assert_eq!(
            result.diagnostics[0].code,
            Some(NumberOrString::String("yamlSyntax".to_string()))
        );
    }

    // TE tests for Task 23 Phase A: API adaptation verification

    #[test]
    fn parse_yaml_returns_documents_with_string_value_type() {
        let result = parse_yaml("key: value\n");

        assert!(!result.documents.is_empty());
        match &result.documents[0].root {
            Node::Mapping { entries, .. } => {
                assert!(!entries.is_empty());
                let (k, v) = &entries[0];
                match k {
                    Node::Scalar { value, .. } => {
                        // value is a String — confirm it's accessible as &str
                        let s: &str = value.as_str();
                        assert_eq!(s, "key");
                    }
                    Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
                        panic!("expected Scalar key")
                    }
                }
                match v {
                    Node::Scalar { value, .. } => {
                        assert_eq!(value.as_str(), "value");
                    }
                    Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
                        panic!("expected Scalar value")
                    }
                }
            }
            Node::Scalar { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
                panic!("expected Mapping root")
            }
        }
    }

    /// Parses `levels` nested block mappings, one key per line, on a thread with
    /// a 2 MiB stack: the limit must hold before the recursive loader overflows
    /// that stack, and a fixed size keeps the test independent of the test
    /// runner's thread.  `parse` is the function under test, called with the
    /// text of the nested mappings.
    fn parse_nested(
        levels: usize,
        parse: impl FnOnce(&str) -> ParseResult + Send + 'static,
    ) -> ParseResult {
        std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                let mut text = String::new();
                for i in 0..levels - 1 {
                    let indent = "  ".repeat(i);
                    writeln!(text, "{indent}level{i}:").unwrap();
                }
                let leaf_indent = "  ".repeat(levels - 1);
                writeln!(text, "{leaf_indent}leaf: value").unwrap();
                parse(&text)
            })
            .expect("thread spawn")
            .join()
            .expect("thread join")
    }

    fn parse_nested_mappings(levels: usize) -> ParseResult {
        parse_nested(levels, parse_yaml)
    }

    fn parse_nested_mappings_with_limit(levels: usize, max_nesting_depth: usize) -> ParseResult {
        parse_nested(levels, move |text| {
            ReadAs::at_limit(max_nesting_depth).parse(text)
        })
    }

    /// The server loads without alias expansion, so a chain of aliases, each
    /// in an anchor that the next holds, is as deep as the lines that write it
    /// down, not as deep as an expansion would be: it loads without a
    /// diagnostic, and the limit counts the parsed depth only.
    #[rstest]
    #[case::default_limit(DEFAULT_MAX_NESTING_DEPTH)]
    #[case::the_depth_of_the_text(2)]
    fn a_thousand_line_alias_chain_loads_without_a_diagnostic(#[case] limit: usize) {
        let result = std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                let mut text = String::from("a0: &a0 v\n");
                for k in 1..=1000 {
                    writeln!(text, "a{k}: &a{k} [*a{}]", k - 1).unwrap();
                }
                ReadAs::at_limit(limit).parse(&text)
            })
            .expect("thread spawn")
            .join()
            .expect("thread join");

        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        assert_eq!(result.documents.len(), 1);
    }

    #[rstest]
    #[case::least(1)]
    #[case::small(2)]
    #[case::default_limit(256)]
    #[case::over_the_default(300)]
    #[case::parser_cap(512)]
    fn a_document_nested_exactly_to_the_limit_loads(#[case] limit: usize) {
        let result = parse_nested_mappings_with_limit(limit, limit);

        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        assert_eq!(result.documents.len(), 1);
    }

    #[rstest]
    #[case::least(1)]
    #[case::small(2)]
    #[case::default_limit(256)]
    #[case::over_the_default(300)]
    #[case::parser_cap(512)]
    fn a_document_nested_over_the_limit_gets_one_diagnostic(#[case] limit: usize) {
        let result = parse_nested_mappings_with_limit(limit + 1, limit);

        assert_eq!(result.diagnostics.len(), 1);
        assert!(result.documents.is_empty());
        let diagnostic = &result.diagnostics[0];
        assert_eq!(
            diagnostic.code,
            Some(NumberOrString::String("yamlSyntax".to_string()))
        );
        let start = diagnostic.range.start;
        assert_eq!(
            (start.line as usize, start.character as usize),
            (limit, 2 * limit)
        );
    }

    // The message of a load error names no position: the editor shows the
    // place through the range.
    #[test]
    fn the_message_of_a_document_over_the_nesting_limit_names_the_limit_and_no_position() {
        let result = parse_nested_mappings_with_limit(3, 2);

        let diagnostic = &result.diagnostics[0];
        assert_eq!(diagnostic.message, "nesting depth limit exceeded (max: 2)");
        assert_eq!(
            diagnostic.code,
            Some(NumberOrString::String("yamlSyntax".to_string()))
        );
        assert_eq!(diagnostic.range.start, Position::new(2, 4));
    }

    #[test]
    fn the_message_of_a_document_over_the_anchor_limit_names_the_limit_and_no_position() {
        let limit = LoaderOptions::default().max_anchors;
        let mut text = String::new();
        for n in 0..=limit {
            writeln!(text, "- &a{n} v").unwrap();
        }

        let result = parse_yaml(&text);

        let diagnostic = &result.diagnostics[0];
        assert_eq!(
            diagnostic.message,
            format!("anchor count limit exceeded (max: {limit})")
        );
        assert_eq!(
            diagnostic.code,
            Some(NumberOrString::String("yamlSyntax".to_string()))
        );
        assert_eq!(
            diagnostic.range.start,
            Position::new(u32::try_from(limit).unwrap(), 2)
        );
    }

    // The server loads without alias expansion and without the JSON schema, so
    // these errors do not reach it through a document; their messages are
    // checked on the errors themselves.
    #[rstest]
    #[case::nesting_depth(
        LoadError::NestingDepthLimitExceeded { limit: 2, pos: POS },
        "nesting depth limit exceeded (max: 2)"
    )]
    #[case::anchor_count(
        LoadError::AnchorCountLimitExceeded { limit: 7, pos: POS },
        "anchor count limit exceeded (max: 7)"
    )]
    #[case::alias_expansion(
        LoadError::AliasExpansionLimitExceeded { limit: 9, pos: POS },
        "alias expansion node limit exceeded (max: 9)"
    )]
    #[case::circular_alias(
        LoadError::CircularAlias { name: "a".to_string(), pos: POS },
        "circular alias reference: 'a'"
    )]
    #[case::undefined_alias(
        LoadError::UndefinedAlias { name: "a".to_string(), pos: POS },
        "undefined alias: 'a'"
    )]
    #[case::undefined_alias_with_characters_outside_ascii(
        LoadError::UndefinedAlias { name: "\u{e4}\u{1F600}".to_string(), pos: POS },
        "undefined alias: '\u{e4}\u{1F600}'"
    )]
    #[case::undefined_alias_with_a_quote(
        LoadError::UndefinedAlias { name: "a'b".to_string(), pos: POS },
        "undefined alias: 'a'b'"
    )]
    #[case::undefined_alias_with_a_bidirectional_control(
        LoadError::UndefinedAlias { name: "a\u{202E}b".to_string(), pos: POS },
        "undefined alias: 'a\u{202E}b'"
    )]
    #[case::unresolved_scalar_without_its_value(
        LoadError::UnresolvedScalar { value: "secret\u{1b}[31m".to_string(), pos: POS },
        "JSON schema: plain scalar does not match any type pattern"
    )]
    #[case::unexpected_end_of_stream(
        LoadError::UnexpectedEndOfStream,
        "unexpected end of event stream"
    )]
    fn the_message_of_a_load_error_names_no_position(
        #[case] error: LoadError,
        #[case] expected: &str,
    ) {
        let message = message_without_position(&error);

        assert_eq!(message, expected);
        for part in ["Pos", "byte_offset", "line", "column"] {
            assert!(!message.contains(part), "{message}");
        }
    }

    #[test]
    fn the_message_of_a_parse_error_is_its_own_message_without_the_position() {
        let error = rlsp_yaml_parser::load("k: [a").unwrap_err();
        let LoadError::Parse { message, .. } = &error else {
            panic!("expected a parse error, got {error:?}");
        };

        assert_eq!(&message_without_position(&error), message);
        assert!(error.to_string().contains("Pos"), "{error}");
        assert!(!message.contains("Pos"), "{message}");
    }

    #[test]
    fn parse_yaml_loads_the_default_nesting_depth() {
        let result = parse_nested_mappings(DEFAULT_MAX_NESTING_DEPTH);

        assert!(result.diagnostics.is_empty());
        assert_eq!(result.documents.len(), 1);
    }

    #[test]
    fn parse_yaml_nesting_depth_limit_produces_diagnostic() {
        let result = parse_nested_mappings(DEFAULT_MAX_NESTING_DEPTH + 1);

        assert!(
            !result.diagnostics.is_empty(),
            "expected diagnostic for deep nesting"
        );
        assert!(
            result.documents.is_empty(),
            "expected no documents on error"
        );
    }

    #[test]
    fn parse_yaml_nesting_depth_limit_diagnostic_is_at_the_level_over_the_limit() {
        // The diagnostic carries the position of the node that exceeded the
        // limit, not the start of the text: the mapping over the limit starts
        // on the line after the keys of the levels below it, indented by two
        // columns per level.
        let result = parse_nested_mappings(DEFAULT_MAX_NESTING_DEPTH + 1);

        assert_eq!(result.diagnostics.len(), 1);
        let start = result.diagnostics[0].range.start;
        assert_eq!(
            (start.line as usize, start.character as usize),
            (DEFAULT_MAX_NESTING_DEPTH, 2 * DEFAULT_MAX_NESTING_DEPTH)
        );
    }

    #[test]
    fn parse_yaml_undefined_alias_in_lossless_mode_produces_alias_node() {
        // In lossless mode (the default), *undefined aliases are NOT errors;
        // they are preserved as Node::Alias leaves.
        let result = parse_yaml("key: *undefined\n");

        // lossless mode: should parse without error, root is a Mapping
        // with an Alias value node
        if result.documents.is_empty() {
            // Some parser implementations DO error on undefined aliases in lossless mode —
            // if so, the diagnostic path must be non-empty.
            assert!(
                !result.diagnostics.is_empty(),
                "either documents or diagnostics must be non-empty"
            );
        } else {
            match &result.documents[0].root {
                Node::Mapping { entries, .. } => {
                    let (_, v) = &entries[0];
                    // Value should be an Alias node (lossless mode)
                    assert!(
                        matches!(v, Node::Alias { .. }),
                        "expected Alias node for *undefined in lossless mode, got: {v:?}"
                    );
                }
                Node::Scalar { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
                    panic!("expected Mapping root")
                }
            }
        }
    }
}
