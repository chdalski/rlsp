// SPDX-License-Identifier: MIT
//
// A `:` on a continuation line of a block plain scalar (YAML 1.2.2 §7.3.3).
// A `:` is scalar text only before an `ns-plain-safe(c)` character ([130]);
// a tab is `s-white` ([33]), no `ns-char` ([34]), so a `:` before a tab is a
// value indicator as one before a space is.  The line is then an implicit key
// inside a multi-line scalar, the error its form with a space is.
//
// The expected events are in the notation of `fy-tool --testsuite`
// (`libfyaml_events`); libfyaml 1.0.0-rc2 yields them for these inputs.

use rlsp_yaml_parser::{Error, Node, load, parse_events};
use rstest::rstest;

use super::libfyaml_events::render_events;

fn first_error(input: &str) -> Option<Error> {
    parse_events(input).find_map(Result::err)
}

/// The value of key `a` in the root mapping of the only document of `input`,
/// or `None` when the loader rejects `input`.  A document of another shape
/// fails the test.
fn value_of_a(input: &str) -> Option<String> {
    let documents = load(input).ok()?;
    let value = if let [document] = documents.as_slice()
        && let Node::Mapping { entries, .. } = &document.root
        && let [(Node::Scalar { value: key, .. }, Node::Scalar { value, .. })] = entries.as_slice()
        && key == "a"
    {
        Some(value.clone())
    } else {
        None
    };
    assert!(value.is_some(), "not one document {{a: scalar}}: {input:?}");
    value
}

// The form with a tab after the `:` is the error, with message and position,
// of the form with a space there; `load` rejects both.
#[rstest]
#[case::value_after_the_tab("a: b\n  c:\td\n")]
#[case::root_scalar("a\n  c:\td\n")]
#[case::sequence_item("- a\n  b:\tc\n")]
#[case::nothing_after_the_tab("a: b\n  c:\t\n")]
#[case::comment_after_the_tab("a: b\n  c:\t# x\n")]
#[case::value_and_comment_after_the_tab("a: b\n  c:\tx # y\n")]
#[case::a_line_after_the_key("a: b\n  c:\td\n  e\n")]
#[case::explicit_key("? a\n  c:\td\n")]
#[case::explicit_key_nothing_after_the_tab("? a\n  c:\t\n")]
#[case::tab_led_line("a: w\n\tc:\td\n")]
#[case::bom_in_the_value_after_the_tab("a: b\n  c:\t\"x\u{feff}\"\n")]
#[case::colon_at_the_end_of_the_input("a: b\n  c:")]
#[case::tab_at_the_end_of_the_input("a: b\n  c:\t")]
fn a_colon_before_a_tab_is_the_error_of_a_colon_before_a_space(#[case] input: &str) {
    // A `:` that ends the input has its space appended.
    let with_space = if input.ends_with(':') {
        format!("{input} ")
    } else {
        input.replace(":\t", ": ")
    };
    assert_ne!(with_space, input);
    let expected = first_error(&with_space);
    assert!(expected.is_some(), "no error for {with_space:?}");
    let expected = expected.unwrap();
    let actual = first_error(input);
    assert!(actual.is_some(), "no error for {input:?}");
    let actual = actual.unwrap();
    assert_eq!(
        (actual.message.as_str(), actual.pos),
        (expected.message.as_str(), expected.pos),
        "input: {input:?}"
    );
    assert!(load(input).is_err(), "the loader reads {input:?}");
}

// The BOM after the tab is no longer reported: the line is an implicit key
// before the scalar that holds the BOM is read.
#[test]
fn a_bom_after_a_colon_and_a_tab_is_not_the_reported_error() {
    let error = first_error("a: b\n  c:\t\"x\u{feff}\"\n");
    assert!(error.is_some());
    assert_ne!(
        error.unwrap().message,
        "invalid character U+FEFF in plain scalar"
    );
}

// A `:` before an `ns-plain-safe` character is text, and a flow collection
// reads its own continuation lines.  libfyaml yields these events.
#[rstest]
#[case::colon_before_text(
    "a: b\n  c:d\n",
    "+STR\n+DOC\n+MAP\n=VAL :a\n=VAL :b c:d\n-MAP\n-DOC\n-STR\n"
)]
#[case::colon_before_a_multibyte_char(
    "a: b\n  c:値\n",
    "+STR\n+DOC\n+MAP\n=VAL :a\n=VAL :b c:値\n-MAP\n-DOC\n-STR\n"
)]
#[case::flow_sequence(
    "k: [a\n  c:\td]\n",
    "+STR\n+DOC\n+MAP\n=VAL :k\n+SEQ []\n+MAP {}\n=VAL :a c\n=VAL :d\n-MAP\n-SEQ\n-MAP\n-DOC\n-STR\n"
)]
fn a_colon_that_is_no_indicator_keeps_its_result(#[case] input: &str, #[case] expected: &str) {
    assert_eq!(
        render_events(input).as_deref(),
        Ok(expected),
        "input: {input:?}"
    );
    assert!(load(input).is_ok(), "the loader rejects {input:?}");
}

// A continuation line whose scan stops before the end of the line is never
// dropped in part: it is an error, or the scalar holds the whole text of the
// line up to its comment.
#[rstest]
#[case::colon_then_tab("a: b\n  c:\td\n", None)]
#[case::colon_then_space("a: b\n  c: d\n", None)]
#[case::colon_then_tab_at_the_line_end("a: b\n  c:\t\n", None)]
#[case::colon_then_bom("a: b\n  c:\u{feff}\n", None)]
#[case::comment_after_the_text("a: b\n  c #x\n", Some("b c"))]
#[case::comment_after_a_tab("a: b\n  c\t#x\n", Some("b c"))]
#[case::colon_inside_the_text("a: b\n  c d:e\n", Some("b c d:e"))]
#[case::trailing_tab("a: b\n  c d\t\n", Some("b c d"))]
fn a_continuation_line_is_an_error_or_loads_whole(
    #[case] input: &str,
    #[case] expected: Option<&str>,
) {
    assert_eq!(value_of_a(input).as_deref(), expected, "input: {input:?}");
}
