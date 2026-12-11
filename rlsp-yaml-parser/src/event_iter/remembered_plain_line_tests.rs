// SPDX-License-Identifier: MIT

//! The lexer remembers the value of a block mapping entry that it scanned as
//! one plain scalar line (`Lexer::scan_plain_line`).  These tests compare the
//! events and errors of the iterator with those of an iterator whose lexer
//! remembers nothing: they are the same for every input.

use std::cell::Cell;

use proptest::prelude::*;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};
use rstest::rstest;

use crate::EventIter;
use crate::chars::{is_c_indicator, is_ns_char};
use crate::error::Error;
use crate::event::Event;
use crate::lexer::plain::{PlainEnd, scan_plain_line_block_end};
use crate::pos::Span;
use crate::test_strings::short_strings;

type Events<'a> = Vec<Result<(Event<'a>, Span), Error>>;

fn events_with_remembered_lines(input: &str) -> Events<'_> {
    EventIter::new(input).collect()
}

fn events_without_remembered_lines(input: &str) -> Events<'_> {
    EventIter::new_without_remembered_lines(input).collect()
}

fn assert_same_events(input: &str) {
    assert_eq!(
        events_with_remembered_lines(input),
        events_without_remembered_lines(input),
        "{input:?}"
    );
}

/// Whether the lexer remembers `value`, the text after the `: ` of a key
/// line: the check of `Lexer::scan_plain_line`, written out here so that a
/// test can count the inputs that take the remembered path.
fn is_remembered(value: &str) -> bool {
    let value = value.trim_start_matches([' ', '\t']);
    value
        .chars()
        .next()
        .is_some_and(|first| is_ns_char(first) && !is_c_indicator(first))
        && scan_plain_line_block_end(value).1 == PlainEnd::EndOrComment
}

#[test]
fn value_of_every_short_string_yields_the_same_events() {
    let mut remembered = 0;
    for value in short_strings() {
        assert_same_events(&format!("k: {value}"));
        assert_same_events(&format!("k: {value}\nl: 1\n"));
        remembered += usize::from(is_remembered(&value));
    }
    assert!(
        remembered > 10_000,
        "only {remembered} values were remembered"
    );
}

// ---------------------------------------------------------------------------
// Generated block YAML
// ---------------------------------------------------------------------------

/// The parts of a value: plain text, white space, the characters that end a
/// plain scalar or start another node, and characters that are no `ns-char`.
fn value() -> impl Strategy<Value = String> {
    let part = proptest::sample::select(vec![
        "a",
        "b c",
        "\u{E9}",
        "\u{65E5}\u{672C}",
        "\u{1F600}",
        ".",
        "...",
        "1",
        " ",
        "\t",
        ":",
        ": ",
        "#",
        " #c",
        " # c d",
        "-",
        "- ",
        "?",
        "? ",
        "\"q\"",
        "'s'",
        "&x",
        "*x",
        "!t",
        "[",
        "]",
        "{",
        "}",
        ",",
        "|",
        ">",
        "%",
        "@",
        "`",
        "\u{FEFF}",
        "\u{1}",
        "\u{80}",
        "\u{85}",
        "\u{A0}",
    ]);
    proptest::collection::vec(part, 0..5).prop_map(|parts| parts.concat())
}

/// A line: its text, and its value when the line is a block mapping entry
/// with the value on the key's line.
fn line() -> impl Strategy<Value = (String, Option<String>)> {
    let indent = proptest::sample::select(vec!["", "", "  ", "    ", "\t"]);
    let shape = proptest::sample::select(vec![
        ("k: ", "", true),
        ("k:\t", "", true),
        ("\u{E9}: ", "", true),
        ("\"q\": ", "", true),
        ("&a k: ", "", true),
        ("- k: ", "", true),
        ("- ", "", false),
        ("? ", "", false),
        (": ", "", false),
        ("--- ", "", false),
        ("", "", false),
        ("# ", "", false),
        ("k:", "", false),
        ("...", "", false),
        ("[k: ", "]", false),
        ("{k: ", "}", false),
    ]);
    (indent, shape, value()).prop_map(|(indent, (before, after, is_entry), value)| {
        let text = format!("{indent}{before}{value}{after}");
        (text, is_entry.then_some(value))
    })
}

fn document() -> impl Strategy<Value = (String, usize)> {
    let line_break = proptest::sample::select(vec!["\n", "\n", "\n", "\r\n", "\r"]);
    proptest::collection::vec((line(), line_break), 1..8).prop_map(|lines| {
        let remembered = lines
            .iter()
            .filter_map(|((_, value), _)| value.as_deref())
            .filter(|value| is_remembered(value))
            .count();
        let text = lines
            .iter()
            .map(|((text, _), line_break)| format!("{text}{line_break}"))
            .collect::<Vec<_>>()
            .concat();
        (text, remembered)
    })
}

// A fixed seed: every run checks the same inputs.
#[test]
fn generated_block_yaml_yields_the_same_events() {
    let config = Config {
        cases: 4000,
        failure_persistence: None,
        ..Config::default()
    };
    let rng = TestRng::deterministic_rng(RngAlgorithm::ChaCha);
    let mut runner = TestRunner::new_with_rng(config, rng);
    let remembered = Cell::new(0);
    runner
        .run(&document(), |(text, values)| {
            prop_assert_eq!(
                events_with_remembered_lines(&text),
                events_without_remembered_lines(&text)
            );
            remembered.set(remembered.get() + values);
            Ok(())
        })
        .unwrap();
    assert!(
        remembered.get() > 1000,
        "only {} values were remembered",
        remembered.get()
    );
}

// ---------------------------------------------------------------------------
// Named inputs
// ---------------------------------------------------------------------------

#[rstest]
#[case::value_with_continuation_lines("k: a\n  b\n  c\nl: 1\n")]
#[case::value_with_a_continuation_line_that_holds_a_colon("k: a\n  b: c\n")]
#[case::value_with_a_comment_then_a_continuation_line("k: a # c\n  b\n")]
#[case::value_after_a_sequence_entry("- a\n- k: a\n")]
#[case::value_after_an_explicit_key("? a\n: b\n? k: a\n")]
#[case::value_after_a_value_indicator("? x\n: a\n: k: a\n")]
#[case::value_after_a_document_start("--- a\n--- k: a\n")]
#[case::comment_after_a_space("k: a #c\n")]
#[case::comment_after_a_tab("k: a\t#c\n")]
#[case::hash_without_white_space("k: a#c\n")]
#[case::value_that_holds_a_value_indicator("k: a: b\n")]
#[case::value_that_ends_with_a_colon("k: a:\n")]
#[case::value_that_holds_a_colon_before_a_letter("k: a:b\n")]
#[case::value_that_holds_a_bom("k: a\u{FEFF}b\n")]
#[case::value_that_holds_a_c1_control("k: a\u{80}b\n")]
#[case::value_that_holds_nel("k: a\u{85}b\n")]
#[case::value_that_starts_with_a_bom("k: \u{FEFF}a\n")]
#[case::key_line_in_a_flow_sequence("[k: a]\n")]
#[case::key_line_in_a_flow_mapping("{k: a, l: b}\n")]
#[case::key_line_in_a_flow_collection_over_lines("k: [\n  l: a\n]\n")]
#[case::value_at_the_end_of_the_input("k: a")]
#[case::value_before_a_carriage_return("k: a\rl: b\r")]
#[case::value_before_a_crlf("k: a\r\nl: b\r\n")]
#[case::same_value_in_two_documents("k: a\n---\nk: a\n")]
#[case::value_of_three_dots("k: ...\n")]
#[case::value_of_three_dots_in_a_sequence("- k: ...\n")]
#[case::value_with_a_closing_bracket("k: a]\n")]
#[case::value_with_a_closing_brace("k: a}\n")]
#[case::nested_entries("a:\n  b: c\n  d: e # f\ng: h\n")]
fn named_input_yields_the_same_events(#[case] input: &str) {
    assert_same_events(input);
}

#[test]
fn value_that_starts_with_any_indicator_yields_the_same_events() {
    for indicator in "-?:,[]{}#&*!|>'\"%@`".chars() {
        assert!(is_c_indicator(indicator));
        assert_same_events(&format!("k: {indicator}\n"));
        assert_same_events(&format!("k: {indicator}a\n"));
        assert_same_events(&format!("k: {indicator} a\n"));
    }
}

// The lexer's checks of a comment run on a remembered value too: the errors
// are the same, and they are errors.
#[rstest]
#[case::c0_control("k: a #\u{1}\n".to_owned())]
#[case::bom("k: a #\u{FEFF}\n".to_owned())]
#[case::nul("k: a #\0\n".to_owned())]
#[case::comment_longer_than_the_limit(format!("k: a #{}\n", "c".repeat(crate::limits::MAX_COMMENT_LEN + 1)))]
fn invalid_comment_after_a_remembered_value_is_the_same_error(#[case] input: String) {
    assert!(is_remembered(
        input.trim_start_matches("k: ").trim_end_matches('\n')
    ));
    let events = events_with_remembered_lines(&input);
    assert!(matches!(events.last(), Some(Err(_))), "{events:?}");
    assert_eq!(events, events_without_remembered_lines(&input));
}

#[test]
fn comment_with_nel_after_a_tab_yields_the_same_events() {
    assert_same_events("k: a\t#x\u{85}\n");
}

#[rstest]
#[case::remembered(format!("k: {}\n", "a".repeat(1 << 20)), true)]
#[case::ends_at_a_value_indicator(format!("k: {}: \n", "a".repeat(1 << 20)), false)]
fn long_value_yields_the_same_events(#[case] input: String, #[case] remembered: bool) {
    let value = input.trim_start_matches("k: ").trim_end_matches('\n');
    assert_eq!(is_remembered(value), remembered);
    assert_same_events(&input);
}
