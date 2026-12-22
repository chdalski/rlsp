// SPDX-License-Identifier: MIT
//! `largeIntegerKey` warns on a mapping key that is an integer outside the
//! range the parser gives a value for (YAML 1.2.2, section 10.3.2, leaves the
//! range of integers to the program): programs do not read such a key alike,
//! and some round it.  Its quick fix puts the key in quotes
//! (`textDocument/codeAction`).
use futures::StreamExt;
use rstest::rstest;
use serde_json::json;
use tower_lsp::LspService;
use tower_lsp::lsp_types::{Diagnostic, DiagnosticSeverity, NumberOrString};

use rlsp_yaml::server::Backend;
use rlsp_yaml_parser::node::Node;

use super::code_actions::code_action_request;
use super::helpers::*;

const DOC_URI: &str = "file:///test/large-integer-keys.yaml";
const CODE: &str = "largeIntegerKey";
const N: &str = "99999999999999999999";
const YAML_1_1_MODELINE: &str = "# yaml-language-server: $yamlVersion=1.1\n";
const YAML_1_1_DIRECTIVE: &str = "%YAML 1.1\n---\n";
const MAKE_THE_KEY_TEXT: &str = "Make the key text";
/// No line is warned on.
const NONE: Vec<u32> = Vec::new();

/// The `largeIntegerKey` diagnostics the server publishes for `text`.
async fn warnings(text: &str) -> Vec<Diagnostic> {
    let (mut service, _log) = start_server(json!({})).await;
    send(&mut service, did_open_notification(DOC_URI, text)).await;
    service
        .inner()
        .get_diagnostics(DOC_URI)
        .expect("diagnostics should exist")
        .into_iter()
        .filter(|d| matches!(&d.code, Some(NumberOrString::String(code)) if code == CODE))
        .collect()
}

/// The lines `body` is warned on: as a file of YAML 1.2, as a file with the
/// modeline of YAML 1.1, and as a document with the directive of YAML 1.1.
/// Lines count from the start of `body`.
async fn warned_lines(body: &str) -> [Vec<u32>; 3] {
    let lines = |warnings: Vec<Diagnostic>, above: u32| -> Vec<u32> {
        warnings
            .into_iter()
            .map(|warning| warning.range.start.line - above)
            .collect()
    };
    [
        lines(warnings(body).await, 0),
        lines(warnings(&format!("{YAML_1_1_MODELINE}{body}")).await, 1),
        lines(warnings(&format!("{YAML_1_1_DIRECTIVE}{body}")).await, 2),
    ]
}

#[rstest]
#[case::twenty_digits("99999999999999999999")]
#[case::negative("-99999999999999999999")]
#[case::one_above_the_largest_value("9223372036854775808")]
#[case::one_below_the_smallest_value("-9223372036854775809")]
#[case::leading_zero_and_octal_digits("07777777777777777777777")]
#[tokio::test]
async fn a_large_integer_key_is_warned_on_in_both_yaml_versions(#[case] key: &str) {
    let warned = warned_lines(&format!("a: 1\n{key}: 2\n")).await;

    assert_eq!(warned, [vec![1], vec![1], vec![1]]);
}

// YAML 1.1 reads a leading zero before the digit 9 as text.
#[tokio::test]
async fn a_leading_zero_decimal_is_warned_on_in_yaml_1_2_only() {
    let warned = warned_lines("0099999999999999999999: 1\n").await;

    assert_eq!(warned, [vec![0], NONE, NONE]);
}

#[rstest]
#[case::largest_value("9223372036854775807: 1\n")]
#[case::smallest_value("-9223372036854775808: 1\n")]
#[case::hexadecimal("0x1FFFFFFFFFFFFFFFFF: 1\n")]
#[case::octal_of_yaml_1_2("0o7777777777777777777777: 1\n")]
#[case::binary_prefix_without_a_digit("0b_: 1\n")]
#[case::hexadecimal_prefix_without_a_digit("0x_: 1\n")]
#[case::digits_with_underscores("99_999_999_999_999_999_999: 1\n")]
#[case::as_a_value("a: 99999999999999999999\n")]
#[case::as_a_sequence_item("- 99999999999999999999\n")]
#[case::in_double_quotes("\"99999999999999999999\": 1\n")]
#[case::in_single_quotes("'99999999999999999999': 1\n")]
#[case::with_a_written_integer_tag("!!int 99999999999999999999: 1\n")]
#[case::with_a_written_string_tag("!!str 99999999999999999999: 1\n")]
#[case::a_float("1e400: 1\n")]
#[tokio::test]
async fn other_keys_and_other_places_get_no_warning(#[case] body: &str) {
    let warned = warned_lines(body).await;

    assert_eq!(warned, [NONE, NONE, NONE]);
}

#[tokio::test]
async fn a_key_inside_a_key_and_in_a_flow_mapping_is_warned_on() {
    let text = format!("? {{{N}: 1}}\n: 2\nm: {{a: 1, {N}: 2}}\n");

    let ranges: Vec<_> = warnings(&text)
        .await
        .into_iter()
        .map(|w| (w.range.start.line, w.range.start.character))
        .collect();

    assert_eq!(ranges, [(0, 3), (2, 10)]);
}

#[tokio::test]
async fn the_warning_says_that_programs_round_the_number() {
    let found = warnings(&format!("{N}: 1\n")).await;

    let [warning] = found.as_slice() else {
        panic!("one warning: {found:?}");
    };
    assert_eq!(warning.severity, Some(DiagnosticSeverity::WARNING));
    assert_eq!(
        warning.message,
        format!(
            "Programs read the key {N} differently: some read the whole number, others round \
             it, so that two different keys become one and an entry is lost. Quote the key to \
             make it text for every program."
        )
    );
    assert!(!warning.message.contains("bit"), "{}", warning.message);
}

#[tokio::test]
async fn the_warning_shortens_a_long_key() {
    let found = warnings(&format!("{}: 1\n", "9".repeat(400))).await;

    let [warning] = found.as_slice() else {
        panic!("one warning: {found:?}");
    };
    assert!(
        warning
            .message
            .contains(&format!(" {}... ", "9".repeat(100))),
        "{}",
        warning.message
    );
}

#[rstest]
#[case::next_line(format!("# rlsp-yaml-disable-next-line {CODE}\n{N}: 1\n"))]
#[case::next_line_all_codes(format!("# rlsp-yaml-disable-next-line\n{N}: 1\n"))]
#[case::file(format!("# rlsp-yaml-disable-file {CODE}\na: 1\n{N}: 1\n"))]
#[tokio::test]
async fn the_suppression_comments_switch_the_warning_off(#[case] text: String) {
    assert_eq!(warnings(&text).await, []);
}

#[tokio::test]
async fn a_suppression_comment_of_another_code_leaves_the_warning() {
    let text = format!("# rlsp-yaml-disable-next-line duplicateKey\n{N}: 1\n");

    assert_eq!(warnings(&text).await.len(), 1);
}

// ---- the quick fix ----

/// The quick fixes of the warning that the server answers for the whole of
/// `text`, to a client that announced `capabilities`.
async fn fixes_for(text: &str, capabilities: &serde_json::Value) -> Vec<serde_json::Value> {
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
        .into_iter()
        .filter(|action| {
            action["title"]
                .as_str()
                .is_some_and(|title| title.starts_with(MAKE_THE_KEY_TEXT))
        })
        .collect()
}

fn disabled_support() -> serde_json::Value {
    json!({ "textDocument": { "codeAction": { "disabledSupport": true } } })
}

/// `text` after each of its fixes, applied alone: the text the fix leaves,
/// or the reason it is disabled with.
async fn fixed(text: &str) -> Vec<Result<String, String>> {
    fixes_for(text, &disabled_support())
        .await
        .iter()
        .map(|action| {
            assert_eq!(action["kind"], "quickfix", "{action}");
            if let Some(reason) = action.pointer("/disabled/reason") {
                assert!(action.get("edit").is_none(), "{action}");
                return Err(reason.as_str().expect("a reason").to_string());
            }
            Ok(apply_action(text, DOC_URI, action))
        })
        .collect()
}

// `N` stands for the key and `"N"` for the key in quotes.  Every other byte
// stays.
#[rstest]
#[case::block_mapping("a: 1\nN: 2\nb: 3\n", &["a: 1\n\"N\": 2\nb: 3\n"])]
#[case::flow_mapping("m: {a: 1, N: 2}\n", &["m: {a: 1, \"N\": 2}\n"])]
#[case::single_pair_in_a_flow_sequence("[N: 1]\n", &["[\"N\": 1]\n"])]
#[case::explicit_entry("? N\n: 1\n", &["? \"N\"\n: 1\n"])]
#[case::key_with_an_anchor("&x N: 1\n", &["&x \"N\": 1\n"])]
#[case::key_without_a_value("N:\n", &["\"N\":\n"])]
#[case::comment_after_the_entry("N: 1 # c\n", &["\"N\": 1 # c\n"])]
#[case::crlf("a: 1\r\nN: 2\r\n", &["a: 1\r\n\"N\": 2\r\n"])]
#[case::lone_cr("a: 1\rN: 2\r", &["a: 1\r\"N\": 2\r"])]
#[case::without_a_final_line_break("N: 1", &["\"N\": 1"])]
#[case::byte_order_mark("\u{feff}N: 1\n", &["\u{feff}\"N\": 1\n"])]
#[case::second_document_after_a_byte_order_mark(
    "w: 1\n...\n\u{feff}N: 1\n",
    &["w: 1\n...\n\u{feff}\"N\": 1\n"]
)]
#[case::characters_of_two_utf16_units_before_the_key(
    "{\"\u{1F600}\u{1F600}\": 1, N: 2}\n",
    &["{\"\u{1F600}\u{1F600}\": 1, \"N\": 2}\n"]
)]
#[case::file_with_the_modeline_of_yaml_1_1(
    "# yaml-language-server: $yamlVersion=1.1\nN: 1\n",
    &["# yaml-language-server: $yamlVersion=1.1\n\"N\": 1\n"]
)]
#[case::document_of_yaml_1_1_and_one_without_a_directive(
    "%YAML 1.1\n---\nN: 1\n...\n---\nN: 2\n",
    &["%YAML 1.1\n---\n\"N\": 1\n...\n---\nN: 2\n", "%YAML 1.1\n---\nN: 1\n...\n---\n\"N\": 2\n"]
)]
#[case::another_large_key_beside_it(
    "N: 1\nN0: 2\n",
    &["\"N\": 1\nN0: 2\n", "N: 1\n\"N0\": 2\n"]
)]
#[case::the_key_with_another_tag_beside_it("!x N: 1\nN: 2\n", &["!x N: 1\n\"N\": 2\n"])]
#[case::its_sequence_under_an_alias_that_is_no_merge(
    "l: &l [{N: 1}]\nx: *l\n",
    &["l: &l [{\"N\": 1}]\nx: *l\n"]
)]
#[case::its_mapping_under_an_alias_that_is_no_merge(
    "b: &b {N: 1}\nx: *b\n",
    &["b: &b {\"N\": 1}\nx: *b\n"]
)]
#[tokio::test]
async fn the_fix_puts_the_key_in_quotes_and_leaves_every_other_byte(
    #[case] text: &str,
    #[case] expected: &[&str],
) {
    let text = text.replace('N', N);
    let expected: Vec<Result<String, String>> =
        expected.iter().map(|e| Ok(e.replace('N', N))).collect();

    assert_eq!(fixed(&text).await, expected);
}

#[tokio::test]
async fn the_fixed_text_loads_with_a_text_key_and_without_the_warning() {
    let text = format!("a: 1\n{N}: 2\n");
    let results = fixed(&text).await;
    let [Ok(with_quotes)] = results.as_slice() else {
        panic!("one fix with an edit: {results:?}");
    };

    let documents = rlsp_yaml_parser::load(with_quotes).expect("the fixed text loads");
    let Some(Node::Mapping { entries, .. }) = documents.first().map(|document| &document.root)
    else {
        panic!("a mapping: {documents:?}");
    };
    let keys: Vec<_> = entries
        .iter()
        .map(|(key, _)| match key {
            Node::Scalar { value, tag, .. } => (value.as_str(), tag.as_deref()),
            Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => {
                panic!("a scalar key: {key:?}")
            }
        })
        .collect();
    let text_tag = Some("tag:yaml.org,2002:str");
    assert_eq!(keys, [("a", text_tag), (N, text_tag)]);
    assert_eq!(warnings(with_quotes).await, []);
}

#[tokio::test]
async fn the_title_names_the_quoted_key_when_it_is_short() {
    let short = fixes_for(&format!("{N}: 1\n"), &json!({})).await;
    let long = fixes_for(&format!("{}: 1\n", "9".repeat(400)), &json!({})).await;

    let titles = |actions: &[serde_json::Value]| -> Vec<String> {
        actions
            .iter()
            .map(|action| action["title"].as_str().expect("a title").to_string())
            .collect()
    };
    assert_eq!(titles(&short), [format!("{MAKE_THE_KEY_TEXT}: \"{N}\"")]);
    assert_eq!(titles(&long), [MAKE_THE_KEY_TEXT]);
}

const INSIDE_A_KEY: &str = "The key lies inside a key that is a collection. That key could then be the same key as another one of its mapping.";
const WRITTEN_TWICE: &str =
    "The mapping holds this key more than once. Remove the duplicate first.";
const SAME_AS_ANOTHER: &str = "The mapping holds this key as text already, or an alias key or a merge key that may bring it in. The two could become one key.";
const ANCHOR_IN_USE: &str = "An alias uses the anchor of this key and would then stand for text too. Quote the key by hand and check the alias.";
const MERGED: &str = "A merge key brings this mapping into another one, where the key could then stand twice. Quote the key by hand and check that mapping.";
const IN_A_KEY_BY_ALIAS: &str = "An alias may bring this mapping into a key that is a collection. That key could then be the same key as another one of its mapping. Quote the key by hand and check the keys that are aliases.";
const CHANGES_MORE: &str = "With the key in quotes the file would not load to the same data. A very long key needs the explicit form, a line that starts with a question mark.";

// `N` stands for the key.  Each reason is that of one warning, in the order
// of the warnings.
#[rstest]
#[case::the_key_in_double_quotes_beside_it("\"N\": 1\nN: 2\n", &[SAME_AS_ANOTHER])]
#[case::the_key_in_single_quotes_beside_it("N: 1\n'N': 2\n", &[SAME_AS_ANOTHER])]
#[case::the_key_with_the_string_tag_beside_it("!!str N: 1\nN: 2\n", &[SAME_AS_ANOTHER])]
#[case::the_key_with_the_non_specific_tag_beside_it("! N: 1\nN: 2\n", &[SAME_AS_ANOTHER])]
#[case::an_alias_key_in_the_mapping("&k x: 1\n*k : 2\nN: 3\n", &[SAME_AS_ANOTHER])]
#[case::a_merge_key_in_the_mapping("b: &b {p: 1}\nm:\n  <<: *b\n  N: 2\n", &[SAME_AS_ANOTHER])]
#[case::a_key_with_the_merge_tag_in_the_mapping(
    "b: &b {p: 1}\nm:\n  !!merge y: *b\n  N: 2\n",
    &[SAME_AS_ANOTHER]
)]
#[case::the_key_twice("N: 1\nN: 2\n", &[WRITTEN_TWICE, WRITTEN_TWICE])]
#[case::the_key_with_the_integer_tag_beside_it("!!int N: 1\nN: 2\n", &[WRITTEN_TWICE])]
#[case::a_leading_zero_decimal_twice("00N: 1\n00N: 2\n", &[WRITTEN_TWICE, WRITTEN_TWICE])]
#[case::inside_a_mapping_that_is_a_key("? {N: 1}\n: 2\n", &[INSIDE_A_KEY])]
#[case::inside_a_mapping_in_a_sequence_that_is_a_key("? [{N: 1}]\n: 2\n", &[INSIDE_A_KEY])]
#[case::an_alias_uses_its_anchor("&x N: 1\nb: *x\n", &[ANCHOR_IN_USE])]
#[case::an_alias_brings_its_mapping_into_another(
    "base: &b {N: base}\nx:\n  <<: *b\n  N: own\n",
    &[MERGED, SAME_AS_ANOTHER]
)]
#[case::a_list_of_aliases_brings_its_mapping_into_another(
    "a: &a {p: 1}\nb: &b {N: 1}\nx:\n  <<: [*a, *b]\n",
    &[MERGED]
)]
#[case::an_alias_to_its_sequence_brings_its_mapping_into_another(
    "l: &l [{N: base}]\nx:\n  <<: *l\n  N: own\n",
    &[MERGED, SAME_AS_ANOTHER]
)]
#[case::an_alias_to_a_sequence_of_an_alias_brings_its_mapping_into_another(
    "b: &b {N: base}\nl: &l [*b]\nx:\n  <<: *l\n  N: own\n",
    &[MERGED, SAME_AS_ANOTHER]
)]
#[case::an_alias_key_stands_for_its_mapping(
    "b: &b {N: 1}\nm:\n  ? *b\n  : 1\n  ? {\"N\": 1}\n  : 2\n",
    &[IN_A_KEY_BY_ALIAS]
)]
#[case::an_alias_key_stands_for_its_sequence(
    "l: &l [{N: 1}]\nm:\n  ? *l\n  : 1\n  ? [{\"N\": 1}]\n  : 2\n",
    &[IN_A_KEY_BY_ALIAS]
)]
#[case::a_sequence_key_holds_an_alias_to_its_mapping(
    "b: &b {N: 1}\nm:\n  ? [*b]\n  : 1\n",
    &[IN_A_KEY_BY_ALIAS]
)]
#[case::an_alias_key_stands_for_a_sequence_of_an_alias_to_its_mapping(
    "b: &b {N: 1}\nl: &l [*b]\nm:\n  ? *l\n  : 1\n",
    &[IN_A_KEY_BY_ALIAS]
)]
#[case::its_mapping_is_written_under_a_merge_key("x:\n  <<: {N: 1}\n  p: 2\n", &[MERGED])]
#[case::a_key_with_the_merge_tag_brings_its_mapping_into_another(
    "b: &b {N: 1}\nx:\n  !!merge y: *b\n",
    &[MERGED]
)]
#[tokio::test]
async fn the_fix_is_offered_disabled_where_the_key_could_become_another_or_means_more(
    #[case] text: &str,
    #[case] reasons: &[&str],
) {
    let text = text.replace('N', N);
    let expected: Vec<Result<String, String>> = reasons
        .iter()
        .map(|reason| Err((*reason).to_string()))
        .collect();

    assert_eq!(fixed(&text).await, expected);
}

// A block key and a single pair in a flow sequence are implicit keys, which
// may be 1024 characters long; quotes make this one longer.
#[rstest]
#[case::block_key(format!("{}: 1\n", "9".repeat(1024)), Err(CHANGES_MORE.to_string()))]
#[case::block_key_one_below_the_limit_with_quotes(
    format!("{}: 1\n", "9".repeat(1023)),
    Err(CHANGES_MORE.to_string())
)]
#[case::block_key_that_fits_with_quotes(
    format!("{}: 1\n", "9".repeat(1022)),
    Ok(format!("\"{}\": 1\n", "9".repeat(1022)))
)]
#[case::explicit_entry(
    format!("? {}\n: 1\n", "9".repeat(1024)),
    Ok(format!("? \"{}\"\n: 1\n", "9".repeat(1024)))
)]
#[tokio::test]
async fn a_key_too_long_for_quotes_gets_the_fix_disabled(
    #[case] text: String,
    #[case] expected: Result<String, String>,
) {
    assert_eq!(fixed(&text).await, [expected]);
}

#[tokio::test]
async fn a_client_without_disabled_support_gets_no_disabled_fix() {
    let text = format!("\"{N}\": 1\n{N}: 2\n");

    assert_eq!(
        fixes_for(&text, &json!({})).await,
        Vec::<serde_json::Value>::new()
    );
    assert_eq!(fixes_for(&text, &disabled_support()).await.len(), 1);
}

// One line can hold any number of such keys; each checked fix walks the
// document and loads the text again.
#[tokio::test]
async fn the_fixes_of_one_request_are_checked_up_to_a_limit() {
    let entries: Vec<String> = (0..9).map(|at| format!("{N}{at}: 0")).collect();
    let text = format!("{{{}}}\n", entries.join(", "));

    let results = fixed(&text).await;

    assert_eq!(results.iter().filter(|fix| fix.is_ok()).count(), 8);
    assert_eq!(
        results.last(),
        Some(&Err(String::from(
            "Too many keys of this kind in the requested lines. Quote some of the others first, or request fewer lines."
        )))
    );
}
