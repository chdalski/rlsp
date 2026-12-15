// SPDX-License-Identifier: MIT
//
// Where the errors of block structure stand, by the rule on error positions
// (`docs/conformance/prose.md`): at the first character that must not be
// there, a key over its length limit at its first character.  And the rule
// on events: what is complete before an error stands in the events before it.
//
// Each input is given in two parts: the error stands where the second starts.

#![expect(missing_docs, reason = "test code")]

mod error_position_support;
mod position_support;

use rstest::rstest;

use rlsp_yaml_parser::loader::LoadError;
use rlsp_yaml_parser::{Event, MAX_COLLECTION_DEPTH, load, parse_events};

use error_position_support::assert_first_error_at;
use position_support::position_at;

const SEQUENCE_COLUMN: &str = "invalid content at block sequence indent level: expected '- '";
const MAPPING_COLUMN: &str = "invalid content at block mapping indent level: expected mapping key";
const AFTER_EXPLICIT_KEY: &str =
    "invalid content after explicit key: expected ':' or a mapping key";
const TAB_BEFORE_ENTRY: &str = "tabs are not allowed as indentation (YAML 1.2 §6.1)";
const TAB_AFTER_INDICATOR: &str = "tab character is not valid block indentation";
const AFTER_ROOT: &str = "unexpected content after document root node";
const ANCHOR_GLUED: &str = "anchor must be separated from node content by whitespace";
const TAG_GLUED: &str = "tag must be separated from node content by whitespace";
const MARKER_LINE: &str = "invalid content after document-start marker '---'";
const AFTER_ALIAS: &str = "unexpected content after alias";
const AFTER_FLOW: &str = "unexpected content after flow collection";
const KEY_TOO_LONG: &str = "implicit block key exceeds 1024 Unicode characters (YAML 1.2 §8.2.2)";
const INLINE_BLOCK: &str =
    "block node cannot appear as inline value; use a new line or a flow node";
const BELL_IN_COMMENT: &str = "non-printable character U+0007 is not allowed in comment";

/// Asserts that the first error of `before` followed by `from_the_error`
/// stands where the second part starts and has the message `message`,
/// through `parse_events` and through `load`.
fn assert_error(before: &str, from_the_error: &str, message: &str) {
    let input = format!("{before}{from_the_error}");
    let at = before.len();
    assert_first_error_at(&input, at);
    let text = parse_events(&input)
        .find_map(Result::err)
        .map(|error| error.message);
    assert_eq!(text.as_deref(), Some(message), "{input:?}");
    let loaded = load(&input).map(|_| ()).map_err(|error| {
        if let LoadError::Parse { pos, message, .. } = error {
            Some(((pos.byte_offset, pos.line, pos.column), message))
        } else {
            None
        }
    });
    assert_eq!(
        loaded,
        Err(Some((position_at(&input, at), message.to_owned()))),
        "load of {input:?}"
    );
}

fn first_error_line_and_column(input: &str) -> Option<(usize, usize)> {
    parse_events(input)
        .find_map(Result::err)
        .map(|error| (error.pos.line, error.pos.column))
}

fn loads(input: &str) -> bool {
    parse_events(input).all(|event| event.is_ok()) && load(input).is_ok()
}

fn is_an_error(input: &str) -> bool {
    parse_events(input).any(|event| event.is_err()) && load(input).is_err()
}

// ---------------------------------------------------------------------------
// The positions the plan names
// ---------------------------------------------------------------------------

#[rstest]
#[case::scalar_at_the_column_of_a_sequence_in_a_sequence("- - a\n  b\n", (2, 2))]
#[case::scalar_at_the_column_of_a_sequence_in_a_mapping("x:\n  - a\n  b\n", (3, 2))]
#[case::scalar_at_the_column_of_a_mapping("x:\n  a: 1\n  b\n", (3, 2))]
#[case::scalar_at_the_column_of_a_bare_explicit_key("x:\n  ?\n  b\n", (3, 2))]
#[case::tab_after_spaces_before_an_entry("a:\n  \t- b\n", (2, 2))]
#[case::tab_after_a_dash("-\t- a", (1, 1))]
#[case::tab_after_a_dash_and_spaces("- a\n-  \t- b", (2, 3))]
#[case::tab_after_a_value_indicator("? a\n:\t- b\n", (2, 1))]
#[case::tab_after_an_explicit_key_indicator("?\t- a", (1, 1))]
#[case::tab_after_an_indented_explicit_key_indicator("a:\n  ?  \tb: c", (2, 5))]
#[case::content_after_the_root_node("\"a\"\n  b\n", (2, 2))]
#[case::closing_bracket_outside_a_flow_collection("a:\n  ]\n", (2, 2))]
#[case::tag_glued_to_its_content("a: !t\"x\"", (1, 5))]
#[case::anchor_glued_to_its_content("a: &a[x]", (1, 5))]
#[case::anchor_before_a_byte_order_mark("- &a\u{FEFF}x", (1, 4))]
#[case::anchor_glued_to_its_content_on_the_marker_line("--- &a[x]: v", (1, 6))]
#[case::content_after_an_alias_on_the_marker_line("--- *a b", (1, 7))]
#[case::content_after_a_flow_sequence_on_the_marker_line("--- [x] [y]", (1, 8))]
fn a_block_structure_error_has_the_line_and_column_the_plan_names(
    #[case] input: &str,
    #[case] expected: (usize, usize),
) {
    assert_eq!(first_error_line_and_column(input), Some(expected));
}

// ---------------------------------------------------------------------------
// A wrong line at the column of an open block collection: at its first
// character that is not a blank, whatever it starts with
// ---------------------------------------------------------------------------

#[rstest]
#[case::plain_at_a_sequence_column("- - a\n  ", "b\n", SEQUENCE_COLUMN)]
#[case::plain_at_a_sequence_column_after_multibyte_text("- - ä\n  ", "ü\n", SEQUENCE_COLUMN)]
#[case::double_quoted_at_a_sequence_column("- - a\n  ", "\"b\"\n", SEQUENCE_COLUMN)]
#[case::literal_at_a_sequence_column("- - a\n  ", "|\n   b\n", SEQUENCE_COLUMN)]
#[case::flow_sequence_at_a_sequence_column("- - a\n  ", "[b]\n", SEQUENCE_COLUMN)]
#[case::alias_at_a_sequence_column("- - a\n  ", "*b\n", SEQUENCE_COLUMN)]
#[case::plain_at_the_column_of_a_sequence_in_a_mapping("x:\n  - a\n  ", "b\n", SEQUENCE_COLUMN)]
#[case::plain_after_a_tab_at_a_sequence_column("x:\n  - a\n  \t", "b\n", SEQUENCE_COLUMN)]
#[case::plain_at_a_sequence_column_after_crlf("- - a\r\n  ", "b\r\n", SEQUENCE_COLUMN)]
#[case::plain_at_a_sequence_column_without_a_final_break("- - a\n  ", "b", SEQUENCE_COLUMN)]
#[case::plain_at_a_mapping_column("x:\n  a: 1\n  ", "b\n", MAPPING_COLUMN)]
#[case::single_quoted_at_a_mapping_column("x:\n  a: 1\n  ", "'b'\n", MAPPING_COLUMN)]
#[case::flow_sequence_at_a_mapping_column("x:\n  a: 1\n  ", "[b]\n", MAPPING_COLUMN)]
#[case::anchored_scalar_at_a_mapping_column("x:\n  a: 1\n  ", "&x b\n", MAPPING_COLUMN)]
#[case::plain_at_the_column_of_a_root_mapping("a: 1\n", "b\n", MAPPING_COLUMN)]
#[case::plain_at_the_column_of_a_bare_explicit_key("x:\n  ?\n  ", "b\n", MAPPING_COLUMN)]
#[case::double_quoted_at_the_column_of_a_bare_explicit_key(
    "x:\n  ?\n  ",
    "\"b\"\n",
    MAPPING_COLUMN
)]
#[case::after_a_byte_order_mark("\u{FEFF}- - a\n  ", "b\n", SEQUENCE_COLUMN)]
fn a_wrong_line_at_the_column_of_an_open_collection_is_an_error_at_its_first_character(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] message: &str,
) {
    assert_error(before, from_the_error, message);
}

#[rstest]
#[case::plain("? a\n", "b\n")]
#[case::double_quoted("? a\n", "\"b\"\n")]
#[case::flow_sequence("? a\n", "[b]\n")]
#[case::alias("? a\n", "*b\n")]
#[case::anchored_scalar("? a\n", "&x b\n")]
#[case::tagged_scalar("? a\n", "!t b\n")]
#[case::plain_in_a_nested_mapping("x:\n  ? a\n  ", "b\n")]
#[case::flow_sequence_in_a_nested_mapping("x:\n  ? a\n  ", "[b]\n")]
#[case::alias_after_a_multibyte_key("x:\n  ? ä\n  ", "*b\n")]
fn a_wrong_line_after_a_complete_explicit_key_names_the_explicit_key(
    #[case] before: &str,
    #[case] from_the_error: &str,
) {
    assert_error(before, from_the_error, AFTER_EXPLICIT_KEY);
}

// ---------------------------------------------------------------------------
// A tab in indentation: at the tab
// ---------------------------------------------------------------------------

#[rstest]
#[case::after_spaces_before_a_sequence_entry("a:\n  ", "\t- b\n", TAB_BEFORE_ENTRY)]
#[case::after_spaces_before_a_key("a:\n  ", "\tb: c\n", TAB_BEFORE_ENTRY)]
#[case::after_spaces_before_an_explicit_key("a:\n  ", "\t? b\n", TAB_BEFORE_ENTRY)]
#[case::after_spaces_and_multibyte_text("ä:\n  ", "\t- b\n", TAB_BEFORE_ENTRY)]
#[case::first_of_two_tabs("a:\n  ", "\t\t- b\n", TAB_BEFORE_ENTRY)]
#[case::at_the_start_of_a_line("a:\n", "\tb\n", TAB_BEFORE_ENTRY)]
#[case::after_a_dash("-", "\t- a", TAB_AFTER_INDICATOR)]
#[case::after_a_dash_and_spaces("- a\n-  ", "\t- b", TAB_AFTER_INDICATOR)]
#[case::after_a_dash_on_a_line_after_multibyte_text("- ä\n-  ", "\t- b", TAB_AFTER_INDICATOR)]
#[case::after_a_dash_before_an_explicit_key("- a\n- ", "\t? b", TAB_AFTER_INDICATOR)]
#[case::after_a_dash_before_a_key("-", "\tb: c\n", TAB_AFTER_INDICATOR)]
#[case::after_an_indented_dash("a:\n  -", "\t- b\n", TAB_AFTER_INDICATOR)]
#[case::after_a_value_indicator("? a\n:", "\t- b\n", TAB_AFTER_INDICATOR)]
#[case::after_a_value_indicator_after_a_multibyte_key("? ä\n:", "\t- b", TAB_AFTER_INDICATOR)]
#[case::after_a_value_indicator_and_a_space("? a\n: ", "\tb: c\n", TAB_AFTER_INDICATOR)]
#[case::after_an_explicit_key_indicator("?", "\t- a", TAB_AFTER_INDICATOR)]
#[case::after_an_indented_explicit_key_indicator("a:\n  ?  ", "\tb: c", TAB_AFTER_INDICATOR)]
#[case::after_a_byte_order_mark("\u{FEFF}-", "\t- a", TAB_AFTER_INDICATOR)]
fn a_tab_in_indentation_is_an_error_at_the_tab(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] message: &str,
) {
    assert_error(before, from_the_error, message);
}

// ---------------------------------------------------------------------------
// Content after the root node and a closing bracket outside a flow
// collection: at their first character
// ---------------------------------------------------------------------------

#[rstest]
#[case::indented_content_after_a_quoted_root("\"a\"\n  ", "b\n", AFTER_ROOT)]
#[case::content_after_a_quoted_root("\"a\"\n", "b\n", AFTER_ROOT)]
#[case::content_after_a_comment_line("\"a\"\n  # c\n  ", "b\n", AFTER_ROOT)]
#[case::content_after_a_multibyte_root("\"ä\"\n  ", "ü\n", AFTER_ROOT)]
#[case::content_after_a_flow_root("[a]\n \t", "b\n", AFTER_ROOT)]
#[case::closing_bracket_as_a_value("a:\n  ", "]\n", "unexpected ']' outside flow collection")]
#[case::closing_brace_as_a_value("a:\n  ", "}\n", "unexpected '}' outside flow collection")]
#[case::closing_bracket_at_the_root("", "]\n", "unexpected ']' outside flow collection")]
#[case::closing_bracket_after_a_multibyte_key(
    "ä:\n    ",
    "]\n",
    "unexpected ']' outside flow collection"
)]
fn stray_content_is_an_error_at_its_first_character(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] message: &str,
) {
    assert_error(before, from_the_error, message);
}

// ---------------------------------------------------------------------------
// A property glued to its content: at the first character after the property
// ---------------------------------------------------------------------------

#[rstest]
#[case::tag_before_a_quoted_scalar("a: !t", "\"x\"\n", TAG_GLUED)]
#[case::tag_after_a_multibyte_key("ä: !t", "\"x\"\n", TAG_GLUED)]
#[case::tag_at_the_root("!t", "\"x\"\n", TAG_GLUED)]
#[case::secondary_tag("!!str", "\"x\"\n", TAG_GLUED)]
#[case::verbatim_tag("!<x>", "a\n", TAG_GLUED)]
#[case::bare_tag_before_a_multibyte_character("!", "é b\n", TAG_GLUED)]
#[case::tag_in_a_sequence_entry("- !t", ",\n", TAG_GLUED)]
#[case::tag_on_the_marker_line("--- !t", "\"x\": v\n", TAG_GLUED)]
#[case::second_tag("!a !b", "\"x\"\n", TAG_GLUED)]
#[case::anchor_before_a_flow_sequence("a: &a", "[x]\n", ANCHOR_GLUED)]
#[case::multibyte_anchor("a: &ä", "[x]\n", ANCHOR_GLUED)]
#[case::anchor_at_the_root("&a", "{a: 1}\n", ANCHOR_GLUED)]
#[case::anchor_before_a_byte_order_mark("- &a", "\u{FEFF}x\n", ANCHOR_GLUED)]
#[case::anchor_before_a_control_character("&a", "\x01 x\n", ANCHOR_GLUED)]
#[case::anchor_in_an_explicit_key("? &a", "[x]\n", ANCHOR_GLUED)]
#[case::anchor_after_a_tag("!t &a", "[x]\n", ANCHOR_GLUED)]
#[case::anchor_after_a_byte_order_mark("\u{FEFF}a: &a", "[x]\n", ANCHOR_GLUED)]
#[case::anchor_on_the_marker_line("--- &a", "[x]: v\n", MARKER_LINE)]
#[case::multibyte_anchor_on_the_marker_line("--- &ä", "[x]: v\n", MARKER_LINE)]
#[case::tag_after_an_anchor_on_the_marker_line("--- &a !t", "\"x\"\n", MARKER_LINE)]
fn a_property_glued_to_its_content_is_an_error_at_the_first_character_after_it(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] message: &str,
) {
    assert_error(before, from_the_error, message);
}

// ---------------------------------------------------------------------------
// The line of a `---`
// ---------------------------------------------------------------------------

/// The first error of `before` followed by `from_the_error`, checked through
/// `parse_events`; `load` must fail too.  An alias without its anchor fails
/// in `load` before the parse error is reached, so `load` gets no position
/// check here.
fn assert_event_error(before: &str, from_the_error: &str, message: &str) {
    let input = format!("{before}{from_the_error}");
    assert_first_error_at(&input, before.len());
    let text = parse_events(&input)
        .find_map(Result::err)
        .map(|error| error.message);
    assert_eq!(text.as_deref(), Some(message), "{input:?}");
    assert!(load(&input).is_err(), "load of {input:?}");
}

#[rstest]
#[case::text_after_an_alias("--- *a ", "b\n", AFTER_ALIAS)]
#[case::text_after_a_multibyte_alias("--- *ä ", "b\n", AFTER_ALIAS)]
#[case::text_after_an_alias_and_a_tab("--- *a\t", "b\n", AFTER_ALIAS)]
#[case::key_after_an_alias("--- *a ", "b: c\n", AFTER_ALIAS)]
#[case::text_after_an_alias_that_ends_in_a_colon("--- *a: ", "b\n", AFTER_ALIAS)]
#[case::flow_sequence_after_a_flow_sequence("--- [x] ", "[y]\n", AFTER_FLOW)]
#[case::flow_sequence_after_a_multibyte_entry("--- [\"ä\"] ", "[y]\n", AFTER_FLOW)]
#[case::key_after_a_flow_sequence("--- [x] ", "[y]: z\n", AFTER_FLOW)]
#[case::text_after_a_flow_mapping("--- {a: b} ", "c\n", AFTER_FLOW)]
#[case::text_glued_to_a_flow_sequence("--- [x]", "y\n", AFTER_FLOW)]
#[case::glued_colon_after_a_flow_sequence("--- [x]", ":2\n", AFTER_FLOW)]
#[case::text_after_a_flow_sequence_with_a_line_after_it("--- [x] ", "y\n z\n", AFTER_FLOW)]
#[case::flow_sequence_after_an_anchored_flow_sequence("--- &a [x] ", "[y]\n", AFTER_FLOW)]
fn content_after_a_complete_node_on_the_marker_line_is_an_error_at_that_content(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] message: &str,
) {
    assert_event_error(before, from_the_error, message);
}

// On any other line the same content is the same error at the same place.
#[rstest]
#[case::text_after_an_alias("*a ", "b\n", AFTER_ALIAS)]
#[case::flow_sequence_after_a_flow_sequence("[x] ", "[y]\n", AFTER_FLOW)]
#[case::text_after_an_alias_in_a_sequence_entry("- *a ", "b\n", AFTER_ALIAS)]
fn content_after_a_complete_node_is_the_same_error_on_any_other_line(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] message: &str,
) {
    assert_event_error(before, from_the_error, message);
}

#[rstest]
#[case::flow_sequence_key("--- ", "[x]: v\n")]
#[case::flow_sequence_key_and_a_space("--- ", "[x] : v\n")]
#[case::flow_sequence_key_and_a_tab("--- ", "[x]\t: v\n")]
#[case::alias_key("--- ", "*a : b\n")]
#[case::plain_key("--- ", "x: 1\n")]
#[case::anchored_plain_key("--- ", "&a x: 1\n")]
#[case::anchored_flow_sequence_key("--- ", "&a [x]: v\n")]
#[case::block_sequence_entry("--- ", "- a\n")]
#[case::closing_bracket("--- ", "]\n")]
fn a_block_collection_on_the_marker_line_stays_an_error_at_the_start_of_the_content(
    #[case] before: &str,
    #[case] from_the_error: &str,
) {
    assert_error(before, from_the_error, MARKER_LINE);
}

#[rstest]
#[case::anchor_on_an_alias("--- &a *b c\n")]
#[case::flow_sequence_and_text_on_the_next_line("--- [x] y\n z\n")]
fn other_wrong_content_on_the_marker_line_stays_an_error(#[case] input: &str) {
    assert!(is_an_error(input), "{input:?}");
}

#[rstest]
#[case::flow_sequence("--- [x]\n")]
#[case::alias("- &a x\n--- *a\n")]
#[case::alias_before_a_comment("- &a x\n--- *a #c\n")]
#[case::flow_sequence_before_a_comment("--- [x] # c\n")]
#[case::anchored_flow_sequence("--- &a [x]\n")]
#[case::flow_sequence_closed_on_the_next_line("--- [x\n]\n")]
fn a_node_on_the_marker_line_loads(#[case] input: &str) {
    assert!(parse_events(input).all(|event| event.is_ok()), "{input:?}");
}

#[test]
fn deep_nesting_before_content_on_the_marker_line_is_the_depth_error() {
    let depth = MAX_COLLECTION_DEPTH + 88;
    let input = format!("--- {}{} x\n", "[".repeat(depth), "]".repeat(depth));
    // The loader has a depth limit of its own, so `load` gets no position
    // check here.
    assert_event_error(
        &format!("--- {}", "[".repeat(MAX_COLLECTION_DEPTH)),
        &format!(
            "{}{} x\n",
            "[".repeat(depth - MAX_COLLECTION_DEPTH),
            "]".repeat(depth)
        ),
        "collection nesting depth exceeds limit",
    );
    assert!(is_an_error(&input));
}

#[test]
fn a_long_marker_line_with_content_after_its_node_is_an_error_at_that_content() {
    assert_error("--- [x] ", &"[y] ".repeat(250_000), AFTER_FLOW);
}

// ---------------------------------------------------------------------------
// An implicit block key over 1024 characters: at its first character
// ---------------------------------------------------------------------------

#[rstest]
#[case::at_the_root("", "é")]
#[case::in_a_nested_mapping("x:\n  ", "é")]
#[case::in_a_sequence_entry("- ", "a")]
#[case::after_a_byte_order_mark("\u{FEFF}", "a")]
fn an_implicit_block_key_over_its_length_limit_is_an_error_at_its_first_character(
    #[case] before: &str,
    #[case] character: &str,
) {
    for length in [1023, 1024] {
        let input = format!("{before}{}: v\n", character.repeat(length));
        assert!(loads(&input), "a key of {length} characters");
    }
    assert_error(
        before,
        &format!("{}: v\n", character.repeat(1025)),
        KEY_TOO_LONG,
    );
}

// ---------------------------------------------------------------------------
// What is complete before an error stands in the events before it
// ---------------------------------------------------------------------------

/// A scalar as its value, its anchor and its tag.
type ScalarParts = (String, Option<String>, Option<String>);

/// The scalars before the first error and whether the stream ends after that
/// error.
fn scalars_before_the_error(input: &str) -> (Vec<ScalarParts>, bool) {
    let mut events = parse_events(input);
    let mut scalars = Vec::new();
    for item in events.by_ref() {
        match item {
            Ok((Event::Scalar { value, meta, .. }, _)) => {
                let anchor = meta
                    .as_ref()
                    .and_then(|meta| meta.anchor.map(str::to_owned));
                let tag = meta.and_then(|meta| meta.tag.map(std::borrow::Cow::into_owned));
                scalars.push((value.into_owned(), anchor, tag));
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    (scalars, events.next().is_none())
}

fn plain_key(value: &str) -> ScalarParts {
    (value.to_owned(), None, None)
}

#[rstest]
#[case::comment_in_error_after_a_spaced_colon("k : # ", "\x07", BELL_IN_COMMENT, vec![plain_key("k")])]
#[case::comment_in_error_after_a_colon("k: # ", "\x07", BELL_IN_COMMENT, vec![plain_key("k")])]
#[case::comment_in_error_after_a_quoted_key("\"q\" : # ", "\x07", BELL_IN_COMMENT, vec![plain_key("q")])]
#[case::comment_in_error_after_a_multibyte_key("é : # ", "\x07", BELL_IN_COMMENT, vec![plain_key("é")])]
#[case::comment_in_error_after_a_tab("k:\t# ", "\x07", BELL_IN_COMMENT, vec![plain_key("k")])]
#[case::mapping_as_an_inline_value("a: ", "b: c", INLINE_BLOCK, vec![plain_key("a")])]
#[case::mapping_as_an_inline_value_after_a_multibyte_key("ä: ", "b: c", INLINE_BLOCK, vec![plain_key("ä")])]
#[case::quoted_key_as_an_inline_value("k: ", "'b': c", INLINE_BLOCK, vec![plain_key("k")])]
#[case::sequence_entry_as_an_inline_value("k: ", "- b", INLINE_BLOCK, vec![plain_key("k")])]
#[case::explicit_key_as_an_inline_value("k: ", "? b", INLINE_BLOCK, vec![plain_key("k")])]
#[case::flow_key_as_an_inline_value("k: ", "[x]: 2", INLINE_BLOCK, vec![plain_key("k")])]
#[case::mapping_as_an_inline_value_in_a_sequence_entry("- k: ", "b: c", INLINE_BLOCK, vec![plain_key("k")])]
#[case::second_key_of_a_mapping("a: 1\nk: ", "b: c", INLINE_BLOCK, vec![plain_key("a"), plain_key("1"), plain_key("k")])]
#[case::anchored_key(
    "&a k: # ",
    "\x07",
    BELL_IN_COMMENT,
    vec![("k".to_owned(), Some("a".to_owned()), None)]
)]
#[case::tagged_key(
    "!t k: ",
    "b: c",
    INLINE_BLOCK,
    vec![("k".to_owned(), None, Some("!t".to_owned()))]
)]
fn a_key_that_is_complete_stands_in_the_events_before_an_error_in_its_line(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] message: &str,
    #[case] scalars: Vec<ScalarParts>,
) {
    assert_error(before, from_the_error, message);
    let input = format!("{before}{from_the_error}");
    assert_eq!(
        scalars_before_the_error(&input),
        (scalars, true),
        "{input:?}"
    );
}

// A key that is not complete has no event: content after its closing quote,
// a key over the length limit, and a comment after a bare `?`.
#[rstest]
#[case::content_after_a_quoted_key("'q' x: v\n".to_owned())]
#[case::key_over_the_length_limit(format!("{}: v\n", "a".repeat(1025)))]
#[case::comment_in_error_after_a_bare_explicit_key("? # \x07".to_owned())]
fn a_key_that_is_not_complete_has_no_event_before_its_error(#[case] input: String) {
    assert!(is_an_error(&input));
    assert_eq!(
        scalars_before_the_error(&input),
        (Vec::new(), true),
        "{input:?}"
    );
}

// ---------------------------------------------------------------------------
// Positions that stay
// ---------------------------------------------------------------------------

#[rstest]
#[case::alias_with_an_anchor("a: &x ", "*b\n", "alias node cannot have an anchor property")]
#[case::second_tag("a: !t ", "!u x\n", "a node may not have more than one tag")]
#[case::second_anchor("a: &x ", "&y z\n", "a node may not have more than one anchor")]
#[case::block_mapping_on_the_line_of_a_colon("a: ", "b: c\n", INLINE_BLOCK)]
#[case::tab_at_the_start_of_a_line("- a\n", "\t- b\n", TAB_BEFORE_ENTRY)]
fn an_error_the_rule_fits_keeps_its_position(
    #[case] before: &str,
    #[case] from_the_error: &str,
    #[case] message: &str,
) {
    assert_event_error(before, from_the_error, message);
}

#[test]
fn the_nesting_depth_stays_an_error_at_the_entry_over_the_limit() {
    let before = "- ".repeat(MAX_COLLECTION_DEPTH);
    // The loader has a depth limit of its own, so `load` gets no position
    // check here.
    assert_event_error(&before, "- a\n", "collection nesting depth exceeds limit");
}
