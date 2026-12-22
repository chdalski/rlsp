// SPDX-License-Identifier: MIT
//! `duplicateKey` compares two keys by what the parser reads in them, in the
//! YAML version of their document: the same key is the same type and value
//! (YAML 1.2.2 and YAML 1.1, section 3.2.1.3).
//! Its quick fixes remove one of the two entries.
use futures::StreamExt;
use rstest::rstest;
use serde_json::json;
use tower_lsp::LspService;
use tower_lsp::lsp_types::NumberOrString;

use rlsp_yaml::server::Backend;

use super::code_actions::code_action_request;
use super::helpers::*;

const DOC_URI: &str = "file:///test/duplicate-keys.yaml";

/// The line and message of each `duplicateKey` diagnostic the server
/// publishes for `text`.
async fn duplicate_keys(text: &str) -> Vec<(u32, String)> {
    let (mut service, _log) = start_server(json!({})).await;
    send(&mut service, did_open_notification(DOC_URI, text)).await;
    service
        .inner()
        .get_diagnostics(DOC_URI)
        .expect("diagnostics should exist")
        .into_iter()
        .filter(|d| matches!(&d.code, Some(NumberOrString::String(code)) if code == "duplicateKey"))
        .map(|d| (d.range.start.line, d.message))
        .collect()
}

/// A mapping of the two keys, each on its own line.
fn two_keys(first: &str, second: &str) -> String {
    format!("{first}: 1\n{second}: 2\n")
}

/// The lines of the second key of `two_keys` that are reported, in a file of
/// YAML 1.2 without a directive.
async fn reported_in_yaml_1_2(first: &str, second: &str) -> Vec<u32> {
    duplicate_keys(&two_keys(first, second))
        .await
        .into_iter()
        .map(|(line, _)| line)
        .collect()
}

// ---- YAML 1.2 ----

#[rstest]
#[case::booleans_in_two_cases("true", "True")]
#[case::nulls("~", "null")]
#[case::null_and_an_empty_key("null", "")]
#[case::hexadecimal_and_decimal("0x1F", "31")]
#[case::leading_zero("012", "12")]
#[case::floats_with_trailing_zeros("1.0", "1.00")]
#[case::infinity_with_a_sign(".inf", "+.inf")]
#[case::zeros_of_both_signs("0.0", "-0.0")]
#[case::not_a_number_in_two_cases(".nan", ".NaN")]
#[case::texts_that_round_to_one_float("0.1", "0.10000000000000000001")]
#[case::plain_and_quoted_string("a", "\"a\"")]
#[case::string_of_yaml_1_2_and_its_quoted_form("yes", "\"yes\"")]
#[case::merge_key_twice("<<", "<<")]
#[case::merge_key_with_its_tag("!!merge <<", "<<")]
#[case::non_specific_tag_on_a_string("! a", "a")]
// A decimal too small for a float is the float zero (the same reading as for
// two texts that round to one float).
#[case::underflow_and_zero("1e-400", "0.0")]
#[case::two_underflows("1e-400", "1e-500")]
#[tokio::test]
async fn yaml_1_2_reports_two_keys_of_one_type_and_value(
    #[case] first: &str,
    #[case] second: &str,
) {
    assert_eq!(reported_in_yaml_1_2(first, second).await, [1]);
}

#[rstest]
#[case::integer_and_its_text("1", "\"1\"")]
#[case::integer_and_float("1", "1.0")]
#[case::empty_key_and_empty_string("", "\"\"")]
#[case::string_tag_on_an_integer("!!str 1", "1")]
#[case::non_specific_tag_on_an_integer("! 1", "1")]
#[case::string_and_boolean("yes", "true")]
#[case::infinities_of_both_signs("-.inf", ".inf")]
#[tokio::test]
async fn yaml_1_2_reports_no_keys_of_two_types_or_values(
    #[case] first: &str,
    #[case] second: &str,
) {
    assert_eq!(reported_in_yaml_1_2(first, second).await, [] as [u32; 0]);
}

// ---- YAML 1.1, by a modeline and by a `%YAML` directive ----

/// Whether the second key is reported in a file with the YAML 1.1 modeline,
/// and in a `%YAML 1.1` document.
async fn reported_in_yaml_1_1(first: &str, second: &str) -> [bool; 2] {
    let keys = two_keys(first, second);
    let by_modeline =
        duplicate_keys(&format!("# yaml-language-server: $yamlVersion=1.1\n{keys}")).await;
    let by_directive = duplicate_keys(&format!("%YAML 1.1\n---\n{keys}")).await;
    [
        by_modeline.iter().map(|(line, _)| *line).eq([2]),
        by_directive.iter().map(|(line, _)| *line).eq([3]),
    ]
}

#[rstest]
#[case::two_booleans_of_yaml_1_1("yes", "true")]
#[case::two_words_for_true("yes", "on")]
#[case::octal_and_decimal("010", "8")]
#[case::booleans_in_two_cases("true", "True")]
#[tokio::test]
async fn yaml_1_1_reports_two_keys_of_one_type_and_value(
    #[case] first: &str,
    #[case] second: &str,
) {
    assert_eq!(reported_in_yaml_1_1(first, second).await, [true, true]);
}

#[rstest]
#[case::boolean_and_its_quoted_text("yes", "\"yes\"")]
#[case::timestamp_and_its_quoted_text("2001-12-14", "\"2001-12-14\"")]
#[case::string_tag_on_a_boolean("!!str yes", "yes")]
#[tokio::test]
async fn yaml_1_1_reports_no_keys_of_two_types(#[case] first: &str, #[case] second: &str) {
    let keys = two_keys(first, second);
    for text in [
        format!("# yaml-language-server: $yamlVersion=1.1\n{keys}"),
        format!("%YAML 1.1\n---\n{keys}"),
    ] {
        assert_eq!(duplicate_keys(&text).await, []);
    }
}

// Each document is compared in its own YAML version.
#[tokio::test]
async fn each_document_compares_its_keys_in_its_own_yaml_version() {
    let text = "%YAML 1.1\n---\nyes: 1\ntrue: 2\n...\n%YAML 1.2\n---\nyes: 1\ntrue: 2\n";

    let lines: Vec<u32> = duplicate_keys(text)
        .await
        .into_iter()
        .map(|(line, _)| line)
        .collect();

    assert_eq!(lines, [3]);
}

// ---- keys the parser gives no value ----
//
// Decisions entry "Departures from section 3.2.1.3 that Task 14 keeps" of the
// plan `2026-12-20-scalar-types-follow-yaml-version`: where the parser gives
// no value, or an infinity the text does not spell, two keys are the same key
// only when tag and text are equal, and a YAML 1.1 timestamp is compared by
// its text.

#[rstest]
#[case::integers_outside_64_bits("99999999999999999999", "99999999999999999998")]
#[case::one_integer_outside_64_bits_with_a_sign("99999999999999999999", "+99999999999999999999")]
#[case::integer_outside_64_bits_and_its_text("99999999999999999999", "\"99999999999999999999\"")]
#[case::largest_integer_and_the_next("9223372036854775807", "9223372036854775808")]
#[case::overflowing_decimal_and_infinity("1e400", ".inf")]
#[case::negative_overflowing_decimal_and_infinity("-1e400", "-.inf")]
#[case::float_tag_on_an_overflowing_decimal("!!float 1e400", ".inf")]
#[case::two_overflowing_decimals("1e400", "1e401")]
#[case::int_tag_on_two_words("!!int abc", "!!int abd")]
#[case::unknown_tag_and_none("!foo a", "a")]
#[case::two_unknown_tags("!foo a", "!bar a")]
#[tokio::test]
async fn keys_without_a_known_value_are_the_same_only_with_equal_tag_and_text(
    #[case] first: &str,
    #[case] second: &str,
) {
    assert_eq!(reported_in_yaml_1_2(first, second).await, [] as [u32; 0]);
}

#[rstest]
#[case::integer_outside_64_bits("99999999999999999999", "99999999999999999999")]
#[case::overflowing_decimal("1e400", "1e400")]
#[case::int_tag_on_a_word("!!int abc", "!!int abc")]
#[case::unknown_tag("!foo a", "!foo a")]
#[tokio::test]
async fn the_same_text_with_the_same_tag_twice_is_reported(
    #[case] first: &str,
    #[case] second: &str,
) {
    assert_eq!(reported_in_yaml_1_2(first, second).await, [1]);
}

#[rstest]
#[case::two_spellings_of_one_instant("2001-12-14", "2001-12-14 00:00:00 Z", false)]
#[case::one_timestamp_twice("2001-12-14", "2001-12-14", true)]
#[case::prefixes_without_a_digit("0b_", "0x_", false)]
#[case::one_prefix_without_a_digit_twice("0b_", "0b_", true)]
#[tokio::test]
async fn yaml_1_1_compares_a_timestamp_and_an_integer_without_a_value_by_text(
    #[case] first: &str,
    #[case] second: &str,
    #[case] reported: bool,
) {
    assert_eq!(
        reported_in_yaml_1_1(first, second).await,
        [reported, reported]
    );
}

// ---- alias keys ----

#[rstest]
#[case::same_alias_twice("x: &a 1\n? *a\n: 1\n? *a\n: 2\n", &[3])]
#[case::undefined_alias_twice("? *a\n: 1\n? *a\n: 2\n", &[2])]
#[case::alias_and_its_text_in_quotes("x: &a 1\n? *a\n: 1\n\"*a\": 2\n", &[])]
#[case::anchor_defined_anew_in_the_value_of_the_earlier_entry(
    "x: &a 1\n? *a\n: &a 2\n? *a\n: 3\n",
    &[]
)]
#[case::anchor_defined_anew_deep_in_an_entry_between(
    "x: &a 1\n? *a\n: 1\ny: [[{ k: &a 2 }]]\n? *a\n: 3\n",
    &[]
)]
#[case::anchor_defined_anew_in_a_collection_key_between(
    "x: &a 1\n? *a\n: 1\n? [&a 2]\n: 2\n? *a\n: 3\n",
    &[]
)]
#[case::anchor_defined_anew_on_the_value_of_the_later_entry(
    "x: &a 1\n? *a\n: 1\n? *a\n: &a 3\n",
    &[3]
)]
#[case::anchor_defined_anew_between_the_first_two_of_three(
    "x: &a 1\n? *a\n: &a 2\n? *a\n: 3\n? *a\n: 4\n",
    &[5]
)]
#[case::two_names_in_turn(
    "x: &a 1\ny: &b 2\n? *a\n: 1\n? *b\n: 2\n? *a\n: 3\n? *b\n: 4\n",
    &[6, 8]
)]
#[case::one_name_in_two_documents("x: &a 1\n? *a\n: 1\n---\nx: &a 1\n? *a\n: 1\n", &[])]
#[case::collection_keys("? [a]\n: 1\n? [a]\n: 2\n", &[])]
#[tokio::test]
async fn an_alias_key_is_compared_by_its_name_and_the_anchor_it_refers_to(
    #[case] text: &str,
    #[case] lines: &[u32],
) {
    let reported: Vec<u32> = duplicate_keys(text)
        .await
        .into_iter()
        .map(|(line, _)| line)
        .collect();

    assert_eq!(reported, lines);
}

// ---- the message ----

#[tokio::test]
async fn the_message_names_the_nearest_earlier_key_written_differently() {
    assert_eq!(
        duplicate_keys("true: 1\nTrue: 2\nTRUE: 3\n").await,
        [
            (
                1,
                "Duplicate key: 'True' is the same key as 'true' on line 1".to_string()
            ),
            (
                2,
                "Duplicate key: 'TRUE' is the same key as 'True' on line 2".to_string()
            ),
        ]
    );
    assert_eq!(
        duplicate_keys("a: 1\n\"a\": 2\n").await,
        [(
            1,
            "Duplicate key: '\"a\"' is the same key as 'a' on line 1".to_string()
        )]
    );
}

#[tokio::test]
async fn the_message_of_two_keys_written_alike_names_the_key_alone() {
    assert_eq!(
        duplicate_keys("a: 1\nb: 2\na: 3\n").await,
        [(2, "Duplicate key: 'a'".to_string())]
    );
}

// ---- the quick fixes ----

/// The code actions the server answers for the whole of `text`, to a client
/// that announced `capabilities`.
async fn actions_for(text: &str, capabilities: &serde_json::Value) -> Vec<serde_json::Value> {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));
    send(
        &mut service,
        initialize_request_with_capabilities(1, capabilities),
    )
    .await;
    send(&mut service, initialized_notification()).await;
    send(&mut service, did_open_notification(DOC_URI, text)).await;

    let response = send(&mut service, code_action_request(2, DOC_URI, 0, 10_000))
        .await
        .expect("codeAction should return a response");
    response
        .result()
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn disabled_support() -> serde_json::Value {
    json!({ "textDocument": { "codeAction": { "disabledSupport": true } } })
}

/// The action of `actions` whose title starts with `title`.
fn titled<'a>(actions: &'a [serde_json::Value], title: &str) -> &'a serde_json::Value {
    actions
        .iter()
        .find(|action| {
            action["title"]
                .as_str()
                .is_some_and(|t| t.starts_with(title))
        })
        .expect("an action with that title")
}

#[rstest]
#[case::block_mapping("a: 1\nb: 2\na: 3\n", "a: 1\nb: 2\n", "b: 2\na: 3\n")]
#[case::first_entry_after_a_dash("- a: 1\n  a: 2\n", "- a: 1\n", "- a: 2\n")]
#[case::explicit_entries("? a\n: 1\n? a\n: 2\n", "? a\n: 1\n", "? a\n: 2\n")]
#[case::flow_mapping("{a: 1, b: 2, a: 3}\n", "{a: 1, b: 2}\n", "{b: 2, a: 3}\n")]
#[case::last_entry_without_a_final_line_break("a: 1\na: 2", "a: 1\n", "a: 2")]
#[case::crlf("a: 1\r\nb: 2\r\na: 3\r\n", "a: 1\r\nb: 2\r\n", "b: 2\r\na: 3\r\n")]
#[case::byte_order_mark("\u{feff}a: 1\na: 2\n", "\u{feff}a: 1\n", "\u{feff}a: 2\n")]
#[case::characters_of_two_utf16_units_before_the_entry(
    "\u{1F600}: {a: 1, a: 2}\n",
    "\u{1F600}: {a: 1}\n",
    "\u{1F600}: {a: 2}\n"
)]
#[tokio::test]
async fn each_fix_removes_one_entry_of_a_duplicate_key(
    #[case] text: &str,
    #[case] without_this: &str,
    #[case] without_earlier: &str,
) {
    let actions = actions_for(text, &json!({})).await;

    for (title, expected) in [
        ("Remove this entry", without_this),
        ("Remove the earlier entry on line ", without_earlier),
    ] {
        let action = titled(&actions, title);
        assert_eq!(action["kind"], "quickfix", "{action}");
        assert_eq!(action["diagnostics"][0]["code"], "duplicateKey", "{action}");
        let result = apply_action(text, DOC_URI, action);
        assert_eq!(result, expected, "{title}");
        assert_eq!(duplicate_keys(&result).await, [], "{title}");
        assert!(rlsp_yaml_parser::load(&result).is_ok(), "{result:?}");
    }
}

#[tokio::test]
async fn the_fix_names_the_line_of_the_nearest_earlier_entry() {
    let actions = actions_for("a: 1\nb: 0\na: 2\na: 3\n", &json!({})).await;

    let titles: Vec<&str> = actions
        .iter()
        .filter_map(|action| action["title"].as_str())
        .filter(|title| title.starts_with("Remove "))
        .collect();

    assert_eq!(
        titles,
        [
            "Remove this entry",
            "Remove the earlier entry on line 1",
            "Remove this entry",
            "Remove the earlier entry on line 3",
        ]
    );
}

#[rstest]
#[case::comment_of_the_entry(
    "a: 1\nb: 2\na: 3 # c\n",
    "Remove this entry",
    "A comment stands in or next to the entry and would be lost or belong to another entry."
)]
#[case::alias_key(
    "x: &k a\n? *k\n: 1\n? *k\n: 2\n",
    "Remove this entry",
    "The key is an alias or a merge key: what its entry means depends on other entries."
)]
#[case::merge_key(
    "x: &m {p: 1}\n<<: *m\n<<: *m\n",
    "Remove the earlier entry on line 2",
    "The key is an alias or a merge key: what its entry means depends on other entries."
)]
#[case::anchor_an_alias_outside_uses(
    "a: &q 1\na: 2\nb: *q\n",
    "Remove the earlier entry on line 1",
    "The entry defines an anchor that an alias outside the entry uses."
)]
#[tokio::test]
async fn a_fix_that_cannot_be_applied_is_offered_disabled_with_its_reason(
    #[case] text: &str,
    #[case] title: &str,
    #[case] reason: &str,
) {
    let actions = actions_for(text, &disabled_support()).await;

    let action = titled(&actions, title);
    assert_eq!(action["disabled"], json!({ "reason": reason }));
    assert!(action.get("edit").is_none(), "{action}");

    // A client that did not announce the support gets no disabled action.
    let plain = actions_for(text, &json!({})).await;
    assert!(
        plain.iter().all(|action| action["title"] != title),
        "{plain:?}"
    );
}

#[tokio::test]
async fn a_text_that_does_not_load_gets_no_fix() {
    let actions = actions_for("a: 1\na: [2\n", &disabled_support()).await;

    assert!(
        actions.iter().all(|action| !action["title"]
            .as_str()
            .is_some_and(|title| title.starts_with("Remove "))),
        "{actions:?}"
    );
}

// ---- a pair that YAML 1.2 alone takes for one key ----

const FOR_YAML_1_2_ALONE: &str = " in YAML 1.2; YAML 1.1 reads two different keys";
const MODELINE: &str = "# yaml-language-server: $yamlVersion=1.1";
const TREAT_AS_YAML_1_1: &str = "Treat this file as YAML 1.1";

#[rstest]
#[case::boolean_word_and_its_text("yes", "\"yes\"")]
#[case::octal_of_yaml_1_2_and_its_number("0o17", "15")]
#[case::leading_zero("012", "12")]
#[case::exponent_without_a_dot("1e3", "1000.0")]
#[case::underscores_and_their_text("1_000", "\"1_000\"")]
#[case::tagged_integer_with_a_leading_zero("!!int 012", "12")]
#[tokio::test]
async fn the_message_says_where_yaml_1_1_reads_two_keys(#[case] first: &str, #[case] second: &str) {
    let reported = duplicate_keys(&two_keys(first, second)).await;

    let [(1, message)] = reported.as_slice() else {
        panic!("one diagnostic on the second key: {reported:?}");
    };
    assert!(message.ends_with(FOR_YAML_1_2_ALONE), "{message}");
}

// Where YAML 1.1 reads no value from one of the keys, nobody knows whether
// it reads two keys: the message does not say so.
#[rstest]
#[case::text_and_its_quoted_text("a", "\"a\"")]
#[case::two_spellings_of_a_boolean("true", "True")]
#[case::float_tag_on_an_integer("!!float 1", "1.0")]
#[case::float_tag_on_an_exponent_without_a_dot("!!float 1e3", "1000.0")]
#[case::integer_tag_on_an_octal_of_yaml_1_2("!!int 0o17", "15")]
#[tokio::test]
async fn the_message_names_no_version_where_yaml_1_1_reads_one_key_or_no_value(
    #[case] first: &str,
    #[case] second: &str,
) {
    let text = two_keys(first, second);
    let reported = duplicate_keys(&text).await;

    let [(1, message)] = reported.as_slice() else {
        panic!("one diagnostic on the second key: {reported:?}");
    };
    assert!(!message.contains("YAML 1."), "{message}");
    let actions = actions_for(&text, &disabled_support()).await;
    assert!(
        actions
            .iter()
            .all(|action| !is_titled(action, TREAT_AS_YAML_1_1)),
        "{actions:?}"
    );
}

#[tokio::test]
async fn only_the_first_repeat_of_three_keys_is_explained() {
    let text = "yes: 1\n\"yes\": 2\nyes: 3\n";

    let reported = duplicate_keys(text).await;

    let [(1, second), (2, third)] = reported.as_slice() else {
        panic!("two diagnostics: {reported:?}");
    };
    assert!(second.ends_with(FOR_YAML_1_2_ALONE), "{second}");
    assert!(!third.contains("YAML 1."), "{third}");
    // Read as YAML 1.1, the first and the third are one key.
    let actions = actions_for(text, &disabled_support()).await;
    let fixes: Vec<_> = actions
        .iter()
        .filter(|action| is_titled(action, TREAT_AS_YAML_1_1))
        .collect();
    let [fix] = fixes.as_slice() else {
        panic!("one fix, on the second key: {fixes:?}");
    };
    assert_eq!(
        fix["disabled"]["reason"],
        "Read as YAML 1.1, the file still holds a duplicate key. Remove one of its entries."
    );
}

#[rstest]
#[case::by_the_setting(json!({ "yamlVersion": "1.1" }), "yes: 1\ntrue: 2\n")]
#[case::by_a_modeline(
    json!({}),
    "# yaml-language-server: $yamlVersion=1.1\nyes: 1\ntrue: 2\n"
)]
#[case::by_a_directive(json!({}), "%YAML 1.1\n---\nyes: 1\ntrue: 2\n")]
#[tokio::test]
async fn no_message_of_a_yaml_1_1_file_names_yaml_1_2(
    #[case] options: serde_json::Value,
    #[case] text: &str,
) {
    let (mut service, _log) = start_server(options).await;
    send(&mut service, did_open_notification(DOC_URI, text)).await;

    let diagnostics = service
        .inner()
        .get_diagnostics(DOC_URI)
        .expect("diagnostics should exist");

    let messages: Vec<&str> = diagnostics
        .iter()
        .filter(|d| matches!(&d.code, Some(NumberOrString::String(code)) if code == "duplicateKey"))
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(messages.len(), 1, "{diagnostics:?}");
    assert!(
        messages.iter().all(|m| !m.contains("YAML 1.")),
        "{messages:?}"
    );
}

fn is_titled(action: &serde_json::Value, title: &str) -> bool {
    action["title"]
        .as_str()
        .is_some_and(|t| t.starts_with(title))
}

/// `text` with the fix "Treat this file as YAML 1.1" applied, and the title
/// of the fix.
async fn treated_as_yaml_1_1(text: &str) -> (String, String) {
    let actions = actions_for(text, &json!({})).await;
    let action = titled(&actions, TREAT_AS_YAML_1_1);
    assert_eq!(action["kind"], "quickfix", "{action}");
    (
        apply_action(text, DOC_URI, action),
        action["title"].as_str().expect("a title").to_string(),
    )
}

// `<1.1>` stands for the modeline of YAML 1.1 and `M=` for a version
// modeline up to its `=`.
#[rstest]
#[case::new_first_line("yes: 1\n\"yes\": 2\n", "<1.1>\nyes: 1\n\"yes\": 2\n")]
#[case::crlf("yes: 1\r\n\"yes\": 2\r\n", "<1.1>\r\nyes: 1\r\n\"yes\": 2\r\n")]
#[case::lone_cr("yes: 1\r\"yes\": 2\r", "<1.1>\ryes: 1\r\"yes\": 2\r")]
#[case::after_a_byte_order_mark(
    "\u{feff}yes: 1\n\"yes\": 2\n",
    "\u{feff}<1.1>\nyes: 1\n\"yes\": 2\n"
)]
#[case::flow_mapping_without_a_line_break("{yes: 1, \"yes\": 2}", "")]
#[case::before_a_tag_directive(
    "%TAG ! tag:example.com,2000:\n---\nyes: 1\n\"yes\": 2\n",
    "<1.1>\n%TAG ! tag:example.com,2000:\n---\nyes: 1\n\"yes\": 2\n"
)]
#[case::modeline_of_yaml_1_2("M=1.2\nyes: 1\n\"yes\": 2\n", "<1.1>\nyes: 1\n\"yes\": 2\n")]
#[case::modeline_without_a_value("M=\nyes: 1\n\"yes\": 2\n", "<1.1>\nyes: 1\n\"yes\": 2\n")]
#[case::modeline_with_no_version("M=2\nyes: 1\n\"yes\": 2\n", "<1.1>\nyes: 1\n\"yes\": 2\n")]
#[case::modeline_with_no_version_before_one(
    "M=2\nM=1.2\nyes: 1\n\"yes\": 2\n",
    "<1.1>\nM=1.2\nyes: 1\n\"yes\": 2\n"
)]
#[case::modeline_value_of_two_utf16_units(
    "M=\u{1F600}\u{1F600}\nyes: 1\n\"yes\": 2\n",
    "<1.1>\nyes: 1\n\"yes\": 2\n"
)]
#[case::indented_modeline(
    "m:\n  M=1.2\n  yes: 1\n  \"yes\": 2\n",
    "m:\n  <1.1>\n  yes: 1\n  \"yes\": 2\n"
)]
#[case::modeline_after_crlf_and_a_byte_order_mark(
    "\u{feff}M=1.2\r\nyes: 1\r\n\"yes\": 2\r\n",
    "\u{feff}<1.1>\r\nyes: 1\r\n\"yes\": 2\r\n"
)]
#[case::modeline_text_in_a_block_scalar(
    "s: |\n  M=1.2\nyes: 1\n\"yes\": 2\n",
    "<1.1>\ns: |\n  M=1.2\nyes: 1\n\"yes\": 2\n"
)]
#[case::modeline_text_in_a_block_scalar_before_a_modeline(
    "s: |\n  M=1.2\nM=1.2\nyes: 1\n\"yes\": 2\n",
    "<1.1>\ns: |\n  M=1.2\nM=1.2\nyes: 1\n\"yes\": 2\n"
)]
#[case::modeline_text_in_a_quoted_scalar(
    "s: \"x\n  M=1.2\n  y\"\nyes: 1\n\"yes\": 2\n",
    "<1.1>\ns: \"x\n  M=1.2\n  y\"\nyes: 1\n\"yes\": 2\n"
)]
#[case::modeline_text_after_a_no_break_space(
    "\u{a0}M=1.2\nyes: 1\n\"yes\": 2\n",
    "<1.1>\n\u{a0}M=1.2\nyes: 1\n\"yes\": 2\n"
)]
#[case::modeline_with_a_note(
    "M=1.2 keep, ticket 12\nyes: 1\n\"yes\": 2\n",
    "<1.1>\nM=1.2 keep, ticket 12\nyes: 1\n\"yes\": 2\n"
)]
#[case::directive_of_yaml_1_2_in_another_document(
    "yes: 1\n\"yes\": 2\n...\n%YAML 1.2\n---\na: 1\n",
    "<1.1>\nyes: 1\n\"yes\": 2\n...\n%YAML 1.2\n---\na: 1\n"
)]
#[tokio::test]
async fn the_fix_marks_the_file_as_yaml_1_1(#[case] text: &str, #[case] expected: &str) {
    let prefix = "# yaml-language-server: $yamlVersion=";
    let text = text.replace("M=", prefix);
    let expected = if expected.is_empty() {
        format!("<1.1>\n{text}")
    } else {
        expected.to_string()
    };

    let (result, title) = treated_as_yaml_1_1(&text).await;

    assert_eq!(
        result.replace(MODELINE, "<1.1>").replace(prefix, "M="),
        expected
    );
    assert_eq!(
        title,
        "Treat this file as YAML 1.1 (yes, no, on, off are booleans)"
    );
    // The server reads the result as YAML 1.1: two keys.
    assert_eq!(duplicate_keys(&result).await, []);
}

#[tokio::test]
async fn the_title_names_the_boolean_words_only_for_a_boolean_key() {
    let (result, title) = treated_as_yaml_1_1("0o17: 1\n15: 2\n").await;

    assert_eq!(title, TREAT_AS_YAML_1_1);
    assert_eq!(result, format!("{MODELINE}\n0o17: 1\n15: 2\n"));
    assert_eq!(duplicate_keys(&result).await, []);
}

#[tokio::test]
async fn a_document_with_a_yaml_directive_gets_the_explanation_and_no_fix() {
    let text = "%YAML 1.2\n---\nyes: 1\n\"yes\": 2\n";

    let reported = duplicate_keys(text).await;
    let actions = actions_for(text, &disabled_support()).await;

    let [(3, message)] = reported.as_slice() else {
        panic!("one diagnostic: {reported:?}");
    };
    assert!(message.ends_with(FOR_YAML_1_2_ALONE), "{message}");
    assert!(
        actions
            .iter()
            .all(|action| !is_titled(action, TREAT_AS_YAML_1_1)),
        "{actions:?}"
    );
    assert!(actions.iter().any(|action| is_titled(action, "Remove ")));
}

#[rstest]
#[case::duplicate_in_another_mapping(
    "yes: 1\n\"yes\": 2\nm: {yes: a, true: b}\n",
    "Read as YAML 1.1, the file still holds a duplicate key. Remove one of its entries."
)]
#[case::duplicate_in_another_document(
    "yes: 1\n\"yes\": 2\n---\nyes: a\ntrue: b\n",
    "Read as YAML 1.1, the file still holds a duplicate key. Remove one of its entries."
)]
#[case::duplicate_in_a_mapping_that_is_a_key(
    "yes: 1\n\"yes\": 2\n? {yes: a, true: b}\n: 3\n",
    "Read as YAML 1.1, the file still holds a duplicate key. Remove one of its entries."
)]
#[case::tags_modeline_on_the_last_line_that_is_read(
    "yes: 1\n\"yes\": 2\n\n\n\n\n\n\n\n# yaml-language-server: $tags=!include\n",
    "The new line would push another modeline of the file out of the lines the server reads modelines from. Move that modeline further up first."
)]
#[tokio::test]
async fn the_fix_is_offered_disabled_where_it_would_not_help_or_would_do_more(
    #[case] text: &str,
    #[case] reason: &str,
) {
    let actions = actions_for(text, &disabled_support()).await;

    let action = titled(&actions, TREAT_AS_YAML_1_1);
    assert_eq!(action["disabled"], json!({ "reason": reason }));
    assert!(action.get("edit").is_none(), "{action}");

    // A client that did not announce the support gets no disabled action.
    let plain = actions_for(text, &json!({})).await;
    assert!(
        plain
            .iter()
            .all(|action| !is_titled(action, TREAT_AS_YAML_1_1)),
        "{plain:?}"
    );
}

#[tokio::test]
async fn a_tags_modeline_that_stays_in_the_lines_that_are_read_does_not_disable_the_fix() {
    let text = "yes: 1\n\"yes\": 2\n\n\n\n\n\n\n# yaml-language-server: $tags=!include\n";

    let (result, _) = treated_as_yaml_1_1(text).await;

    assert_eq!(result, format!("{MODELINE}\n{text}"));
}
