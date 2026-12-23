// SPDX-License-Identifier: MIT
//! A hint about the other YAML version, and an explained error of the schema,
//! offer their quick fixes on a mapping key too (`textDocument/codeAction`).
//! A fix that rewrites a key is offered disabled, with the reason, where the
//! new key could become the same key as another one of its mapping: a program
//! that loads the file would lose an entry without a message.
use futures::StreamExt;
use rstest::rstest;
use serde_json::{Value, json};
use tower_lsp::LspService;
use tower_lsp::lsp_types::NumberOrString;

use rlsp_yaml::server::Backend;
use rlsp_yaml_parser::node::Node;

use super::code_actions::code_action_request;
use super::helpers::*;

const DOC_URI: &str = "file:///test/key-hint-fixes.yaml";
const SCHEMA_URL: &str = "https://example.com/key-hint-fixes.json";

const TOO_MANY: &str = "Too many keys of this kind in the requested lines. Fix some of the others first, or request fewer lines.";
const INSIDE_A_KEY: &str = "This lies inside a key that is a collection. That key could then be the same key as another one of its mapping. Change it by hand and check the keys of that mapping.";
const WRITTEN_TWICE: &str =
    "The mapping holds this key more than once. Remove the duplicate first.";
const SAME_AS_ANOTHER: &str = "The mapping holds the new key already, or an alias key or a merge key that may bring it in. The two could become one key.";
const ANCHOR_IN_USE: &str = "An alias uses the anchor of this key and would then stand for the new key too. Change the key by hand and check the alias.";
const MERGED: &str = "A merge key brings this mapping into another one, where the key could then stand twice. Change the key by hand and check that mapping.";
const IN_A_KEY_BY_ALIAS: &str = "An alias may bring this mapping into a key that is a collection. That key could then be the same key as another one of its mapping. Change the key by hand and check the keys that are aliases.";
const CHANGES_MORE: &str = "With this change the file would not load to the same data but for this key. Change the key by hand.";

/// The codes whose quick fixes rewrite the scalar of their diagnostic.
const CODES: [&str; 7] = [
    "yaml11Boolean",
    "yaml11Octal",
    "yaml11Number",
    "schemaYaml11Boolean",
    "schemaUnquotedString",
    "schemaYaml11BooleanType",
    "schemaYaml11NumberType",
];

/// A quick fix: the code of its diagnostic, the text the diagnostic covers,
/// its title, and the text it leaves or the reason it is disabled with.
type Fix = (String, String, String, Result<String, String>);

fn fix(code: &str, covered: &str, title: &str, outcome: Result<&str, &str>) -> Fix {
    (
        code.to_string(),
        covered.to_string(),
        title.to_string(),
        outcome.map(str::to_string).map_err(str::to_string),
    )
}

fn disabled_support() -> Value {
    json!({ "textDocument": { "codeAction": { "disabledSupport": true } } })
}

/// A server for a client that announced `capabilities`, with `text` open;
/// under `schema` when the text names [`SCHEMA_URL`].
async fn open(text: &str, schema: Option<&Value>, capabilities: &Value) -> LspService<Backend> {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));
    send(
        &mut service,
        initialize_request_with_capabilities(1, capabilities),
    )
    .await;
    send(&mut service, initialized_notification()).await;
    if let Some(schema) = schema {
        service.inner().seed_schema_cache(
            SCHEMA_URL,
            rlsp_yaml::schema::parse_schema(schema).expect("test schema"),
        );
    }
    send(&mut service, did_open_notification(DOC_URI, text)).await;
    service
}

/// The quick fixes the server answers for the whole of `text` to diagnostics
/// of [`CODES`].  The edit of an enabled fix covers what its diagnostic
/// covers; a disabled fix has no edit.
async fn fixes_as(text: &str, schema: Option<&Value>, capabilities: &Value) -> Vec<Fix> {
    let mut service = open(text, schema, capabilities).await;
    let response = send(&mut service, code_action_request(2, DOC_URI, 0, 10_000))
        .await
        .expect("codeAction should return a response");
    response
        .result()
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|action| {
            let diagnostic = action.pointer("/diagnostics/0")?;
            let code = diagnostic["code"].as_str()?;
            if !CODES.contains(&code) {
                return None;
            }
            assert_eq!(action["kind"], "quickfix", "{action}");
            let range = &diagnostic["range"];
            let covered = &text[offset_of(text, &range["start"])..offset_of(text, &range["end"])];
            let outcome = action.pointer("/disabled/reason").map_or_else(
                || {
                    let edit = format!("/edit/changes/{}/0/range", DOC_URI.replace('/', "~1"));
                    assert_eq!(action.pointer(&edit), Some(range), "{action}");
                    Ok(apply_action(text, DOC_URI, action))
                },
                |reason| {
                    assert!(action.get("edit").is_none(), "{action}");
                    Err(reason.as_str().expect("a reason").to_string())
                },
            );
            Some((
                code.to_string(),
                covered.to_string(),
                action["title"].as_str().expect("a title").to_string(),
                outcome,
            ))
        })
        .collect()
}

/// The quick fixes for `text` without a schema, disabled ones included.
async fn fixes(text: &str) -> Vec<Fix> {
    fixes_as(text, None, &disabled_support()).await
}

/// The quick fixes for `body` under `schema`, each outcome without the line
/// that names the schema.
async fn fixes_under(schema: &Value, body: &str) -> Vec<Fix> {
    let modeline = format!("# yaml-language-server: $schema={SCHEMA_URL}\n");
    fixes_as(
        &format!("{modeline}{body}"),
        Some(schema),
        &disabled_support(),
    )
    .await
    .into_iter()
    .map(|(code, covered, title, outcome)| {
        let outcome = outcome.map(|fixed| {
            fixed
                .strip_prefix(&modeline)
                .expect("the line that names the schema stays")
                .to_string()
        });
        (code, covered, title, outcome)
    })
    .collect()
}

/// What the fixes of `found` come to, without their diagnostics and titles.
fn outcomes(found: Vec<Fix>) -> Vec<Result<String, String>> {
    found.into_iter().map(|(.., outcome)| outcome).collect()
}

/// The codes the server publishes for `text`, of [`CODES`] only.
async fn version_codes(text: &str) -> Vec<String> {
    let service = open(text, None, &json!({})).await;
    service
        .inner()
        .get_diagnostics(DOC_URI)
        .expect("diagnostics should exist")
        .into_iter()
        .filter_map(|diagnostic| match diagnostic.code {
            Some(NumberOrString::String(code)) if CODES.contains(&code.as_str()) => Some(code),
            _ => None,
        })
        .collect()
}

/// The scalar keys of the first document of `text` as YAML 1.2 loads it:
/// text and tag.  None for a document that is no mapping.
fn keys(text: &str) -> Vec<(String, String)> {
    let documents = rlsp_yaml_parser::load(text).expect("the fixed text loads");
    let entries = match documents.first().map(|document| &document.root) {
        Some(Node::Mapping { entries, .. }) => entries.as_slice(),
        _ => &[],
    };
    entries
        .iter()
        .filter_map(|(key, _)| match key {
            Node::Scalar { value, tag, .. } => Some((
                value.clone(),
                tag.as_deref()
                    .unwrap_or_default()
                    .replace("tag:yaml.org,2002:", "!!"),
            )),
            Node::Mapping { .. } | Node::Sequence { .. } | Node::Alias { .. } => None,
        })
        .collect()
}

// ---- the fix of the boolean hint on a key ----

// The YAML 1.1 type page for bool reads `on` as true; YAML 1.2.2, section
// 10.3.2, reads it as a string.  `K` stands for the key and `"K"` for the key
// in quotes.  Every other byte stays.
#[rstest]
#[case::block_key("a: 1\nK: 2\nb: 3\n", "a: 1\n\"K\": 2\nb: 3\n")]
#[case::flow_key("m: {a: 1, K: 2}\n", "m: {a: 1, \"K\": 2}\n")]
#[case::explicit_key("? K\n: 1\n", "? \"K\"\n: 1\n")]
#[case::key_with_an_anchor("&x K: 1\n", "&x \"K\": 1\n")]
#[case::key_without_a_value("K:\n", "\"K\":\n")]
#[case::comment_after_the_entry("K: 1 # c\n", "\"K\": 1 # c\n")]
#[case::crlf("a: 1\r\nK: 2\r\n", "a: 1\r\n\"K\": 2\r\n")]
#[case::byte_order_mark("\u{feff}K: 1\n", "\u{feff}\"K\": 1\n")]
#[case::second_document_after_a_byte_order_mark(
    "\u{feff}a: 1\n---\nK: 2\n",
    "\u{feff}a: 1\n---\n\"K\": 2\n"
)]
#[case::characters_of_two_utf16_units_before_the_key("{😀😀: 1, K: 2}\n", "{😀😀: 1, \"K\": 2}\n")]
#[tokio::test]
async fn the_boolean_hint_on_a_key_offers_the_one_fix_that_keeps_it_text(
    #[case] text: &str,
    #[case] expected: &str,
    #[values("on", "No", "y")] key: &str,
) {
    let text = text.replace('K', key);
    let quoted = format!("\"{key}\"");

    assert_eq!(
        fixes(&text).await,
        [fix(
            "yaml11Boolean",
            key,
            &format!("Make the key text: {quoted}"),
            Ok(&expected.replace('K', key))
        )]
    );
}

#[tokio::test]
async fn the_boolean_hint_on_a_key_advises_only_what_its_fix_does() {
    let service = open("on: yes\n", None, &json!({})).await;

    let messages: Vec<_> = service
        .inner()
        .get_diagnostics(DOC_URI)
        .expect("diagnostics should exist")
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect();

    assert_eq!(
        messages,
        [
            "\"on\" is a boolean in YAML 1.1 but a string in YAML 1.2. Most tools use 1.1 parsers and will interpret this as true. Quote it (\"on\") to keep the text.",
            "\"yes\" is a boolean in YAML 1.1 but a string in YAML 1.2. Most tools use 1.1 parsers and will interpret this as true. Quote it (\"yes\") or use true.",
        ]
    );
}

// ---- the fixes of the number hints on a key ----

// The YAML 1.1 type page for int reads `0755` as the octal 493; YAML 1.2.2,
// section 10.3.2, reads the decimal 755 and writes the octal as `0o755`,
// which YAML 1.1 reads as text.
#[rstest]
#[case::block_key("0755: 1\n", "755: 1\n", "\"0755\": 1\n")]
#[case::flow_key("{a: 1, 0755: 2}\n", "{a: 1, 755: 2}\n", "{a: 1, \"0755\": 2}\n")]
#[case::explicit_key("? 0755\n: 1\n", "? 755\n: 1\n", "? \"0755\"\n: 1\n")]
#[case::key_with_an_anchor("&x 0755: 1\n", "&x 755: 1\n", "&x \"0755\": 1\n")]
#[case::crlf("a: 1\r\n0755: 2\r\n", "a: 1\r\n755: 2\r\n", "a: 1\r\n\"0755\": 2\r\n")]
#[case::byte_order_mark("\u{feff}0755: 1\n", "\u{feff}755: 1\n", "\u{feff}\"0755\": 1\n")]
#[tokio::test]
async fn the_octal_hint_on_a_key_offers_the_decimal_and_the_text_but_no_octal_spelling(
    #[case] text: &str,
    #[case] decimal: &str,
    #[case] quoted: &str,
) {
    assert_eq!(
        fixes(text).await,
        [
            fix("yaml11Octal", "0755", "Decimal number: 755", Ok(decimal)),
            fix("yaml11Octal", "0755", "Text: \"0755\"", Ok(quoted)),
        ]
    );
}

#[tokio::test]
async fn the_octal_hint_on_a_key_names_no_octal_spelling() {
    let service = open("0755: 0755\n", None, &json!({})).await;

    let messages: Vec<_> = service
        .inner()
        .get_diagnostics(DOC_URI)
        .expect("diagnostics should exist")
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect();

    assert_eq!(
        messages,
        [
            "\"0755\" is the octal number 493 in YAML 1.1 and the decimal number 755 in YAML 1.2. Write 755 for the decimal number, or quote it for the text.",
            "\"0755\" is the octal number 493 in YAML 1.1 and the decimal number 755 in YAML 1.2. Write 0o755 for the octal number in YAML 1.2, 755 for the decimal number, or quote it for the text.",
        ]
    );
}

// The YAML 1.1 type page for int reads `1_000` as 1000 and `22:22` as 1342;
// YAML 1.2.2, section 10.3.2, reads `0o17` as 15.  A key gets the fix a value
// gets.
#[rstest]
#[case::number_of_yaml_1_1("1_000: 1\n", "1_000", "Text: \"1_000\"", "\"1_000\": 1\n")]
#[case::base_60(
    "{a: 1, 22:22: 2}\n",
    "22:22",
    "Text: \"22:22\"",
    "{a: 1, \"22:22\": 2}\n"
)]
#[case::number_of_yaml_1_2("? 0o17\n: 1\n", "0o17", "Decimal number: 15", "? 15\n: 1\n")]
#[case::key_with_an_anchor("&x 0o17: 1\r\n", "0o17", "Decimal number: 15", "&x 15: 1\r\n")]
#[case::byte_order_mark(
    "\u{feff}1_000: 1\n",
    "1_000",
    "Text: \"1_000\"",
    "\u{feff}\"1_000\": 1\n"
)]
#[tokio::test]
async fn the_number_hint_on_a_key_offers_the_fix_it_offers_on_a_value(
    #[case] text: &str,
    #[case] key: &str,
    #[case] title: &str,
    #[case] expected: &str,
) {
    assert_eq!(
        fixes(text).await,
        [fix("yaml11Number", key, title, Ok(expected))]
    );
}

// ---- what a fixed key loads as ----

#[rstest]
#[case::boolean("on: 1\n", &[("on", "!!str")])]
#[case::octal("0755: 1\n", &[("755", "!!int"), ("0755", "!!str")])]
#[case::number_of_yaml_1_1("1_000: 1\n", &[("1_000", "!!str")])]
#[case::number_of_yaml_1_2("0o17: 1\n", &[("15", "!!int")])]
#[tokio::test]
async fn the_fixed_text_loads_with_the_key_meant_and_without_the_hint(
    #[case] text: &str,
    #[case] expected: &[(&str, &str)],
) {
    let fixed: Vec<String> = outcomes(fixes(text).await)
        .into_iter()
        .map(|outcome| outcome.expect("an enabled fix"))
        .collect();

    let loaded: Vec<_> = fixed.iter().flat_map(|text| keys(text)).collect();
    let expected: Vec<_> = expected
        .iter()
        .map(|(key, tag)| ((*key).to_string(), (*tag).to_string()))
        .collect();
    assert_eq!(loaded, expected);
    for text in &fixed {
        assert_eq!(version_codes(text).await, Vec::<String>::new(), "{text}");
    }
}

// ---- where the fix is offered disabled ----

#[rstest]
#[case::the_key_twice("on: 1\non: 2\n", &[WRITTEN_TWICE, WRITTEN_TWICE])]
#[case::the_key_in_quotes_beside_it("on: 1\n\"on\": 2\n", &[WRITTEN_TWICE])]
#[case::the_key_with_the_string_tag_beside_it("!!str on: 1\non: 2\n", &[WRITTEN_TWICE])]
#[case::an_alias_key_in_the_mapping("&k x: 1\n*k : 2\non: 3\n", &[SAME_AS_ANOTHER])]
#[case::a_merge_key_in_the_mapping("b: &b {p: 1}\nm:\n  <<: *b\n  on: 2\n", &[SAME_AS_ANOTHER])]
#[case::inside_a_mapping_that_is_a_key("? {on: 1}\n: 2\n", &[INSIDE_A_KEY])]
#[case::inside_a_mapping_in_a_sequence_that_is_a_key("? [{on: 1}]\n: 2\n", &[INSIDE_A_KEY])]
#[case::an_alias_uses_its_anchor("&x on: 1\nb: *x\n", &[ANCHOR_IN_USE])]
#[case::a_merge_key_brings_its_mapping_into_another(
    "a: &a {p: 1}\nb: &b {on: 1}\nx:\n  <<: [*a, *b]\n",
    &[MERGED]
)]
#[case::its_mapping_is_written_under_a_merge_key("x:\n  <<: {on: 1}\n  p: 2\n", &[MERGED])]
#[case::an_alias_key_stands_for_its_mapping(
    "b: &b {on: 1}\nm:\n  ? *b\n  : 1\n  ? {\"on\": 1}\n  : 2\n",
    &[IN_A_KEY_BY_ALIAS]
)]
#[case::a_sequence_key_holds_an_alias_to_its_mapping(
    "b: &b {on: 1}\nm:\n  ? [*b]\n  : 1\n",
    &[IN_A_KEY_BY_ALIAS]
)]
#[tokio::test]
async fn the_fix_of_a_key_is_offered_disabled_where_the_key_could_become_another(
    #[case] text: &str,
    #[case] reasons: &[&str],
) {
    let expected: Vec<Result<String, String>> = reasons
        .iter()
        .map(|reason| Err((*reason).to_string()))
        .collect();

    assert_eq!(outcomes(fixes(text).await), expected);
}

// Two spellings of YAML 1.1 for the same boolean are two keys while both are
// text, and stay two with one of them in quotes.
#[tokio::test]
async fn two_keys_that_yaml_1_1_reads_as_one_boolean_each_get_their_fix() {
    assert_eq!(
        outcomes(fixes("on: 1\nyes: 2\n").await),
        [
            Ok("\"on\": 1\nyes: 2\n".to_string()),
            Ok("on: 1\n\"yes\": 2\n".to_string())
        ]
    );
}

// Each fix is judged by the key it writes.  `01363` is 755 for YAML 1.1,
// `"0755"` is the text for both versions, and `1_000.0` is 1000.0 for YAML
// 1.1.
#[rstest]
#[case::the_decimal_is_another_key_for_yaml_1_1(
    "0755: 1\n\"01363\": 2\n01363: 3\n",
    "0755",
    &[Err(SAME_AS_ANOTHER), Ok("\"0755\": 1\n\"01363\": 2\n01363: 3\n")]
)]
#[case::the_text_is_another_key(
    "0755: 1\n\"0755\": 2\n",
    "0755",
    &[Ok("755: 1\n\"0755\": 2\n"), Err(SAME_AS_ANOTHER)]
)]
#[case::the_decimal_float_is_another_key_for_yaml_1_1(
    "1e3: 1\n1_000.0: 2\n",
    "1e3",
    &[Err(SAME_AS_ANOTHER)]
)]
#[case::the_same_number_in_another_spelling("0755: 1\n755: 2\n", "0755", &[Err(WRITTEN_TWICE), Err(WRITTEN_TWICE)])]
#[case::the_same_number_of_yaml_1_2_in_another_spelling("0o17: 1\n15: 2\n", "0o17", &[Err(WRITTEN_TWICE)])]
#[tokio::test]
async fn each_fix_of_a_key_is_judged_by_the_key_it_writes(
    #[case] text: &str,
    #[case] key: &str,
    #[case] expected: &[Result<&str, &str>],
) {
    let of_the_key: Vec<_> = fixes(text)
        .await
        .into_iter()
        .filter(|(_, covered, ..)| covered == key)
        .map(|(.., outcome)| outcome)
        .collect();
    let expected: Vec<Result<String, String>> = expected
        .iter()
        .map(|outcome| outcome.map(str::to_string).map_err(str::to_string))
        .collect();

    assert_eq!(of_the_key, expected);
}

// A scalar inside a key that is a collection is part of that key, whether it
// is itself a key or a value there.
#[rstest]
#[case::item_of_a_sequence_key("? [yes]\n: 1\n", &["Quote value", "Convert to boolean"])]
#[case::value_in_a_mapping_key("? {a: yes}\n: 1\n", &["Quote value", "Convert to boolean"])]
#[case::key_in_a_mapping_key("? {on: 1}\n: 2\n", &["Make the key text: \"on\""])]
#[case::octal_item_of_a_sequence_key(
    "? [0755]\n: 1\n",
    &["Octal number for YAML 1.2: 0o755", "Decimal number: 755", "Text: \"0755\""]
)]
#[tokio::test]
async fn a_scalar_inside_a_collection_key_gets_its_fixes_disabled(
    #[case] text: &str,
    #[case] titles: &[&str],
) {
    let found: Vec<_> = fixes(text)
        .await
        .into_iter()
        .map(|(_, _, title, outcome)| (title, outcome))
        .collect();
    let expected: Vec<_> = titles
        .iter()
        .map(|title| ((*title).to_string(), Err(INSIDE_A_KEY.to_string())))
        .collect();

    assert_eq!(found, expected);
}

// An implicit key may be 1024 characters long; quotes make this one longer.
#[rstest]
#[case::one_too_long_with_quotes(1023, Err(CHANGES_MORE.to_string()))]
#[case::fits_with_quotes(1022, Ok(()))]
#[tokio::test]
async fn a_key_too_long_for_quotes_gets_the_fix_disabled(
    #[case] length: usize,
    #[case] expected: Result<(), String>,
) {
    let key = format!("1_{}", "0".repeat(length - 2));
    let text = format!("{key}: 1\n");

    let found = outcomes(fixes(&text).await);

    let expected = expected.map(|()| format!("\"{key}\": 1\n"));
    assert_eq!(found, [expected]);
}

#[tokio::test]
async fn a_client_without_disabled_support_gets_no_disabled_fix() {
    let text = "on: 1\non: 2\n";

    assert_eq!(fixes_as(text, None, &json!({})).await, []);
    assert_eq!(fixes(text).await.len(), 2);
}

// ---- the limit of a request ----

/// Spellings that YAML 1.1 alone reads as booleans, each another key.
const BOOLEANS: [&str; 9] = ["on", "On", "ON", "off", "Off", "OFF", "yes", "Yes", "YES"];
/// Numbers that the two versions read differently, each another key in both
/// versions before and after its fixes.
const OCTALS: [&str; 9] = [
    "0100", "0200", "0300", "0400", "0500", "0600", "0700", "01100", "01200",
];

fn flow_mapping(keys: &[&str], value: &str) -> String {
    let entries: Vec<String> = keys.iter().map(|key| format!("{key}: {value}")).collect();
    format!("{{{}}}\n", entries.join(", "))
}

fn enabled_and_disabled(found: &[Fix], reason: &str) -> (usize, usize) {
    let enabled = found.iter().filter(|(.., outcome)| outcome.is_ok()).count();
    let disabled = found
        .iter()
        .filter(|(.., outcome)| matches!(outcome, Err(given) if given == reason))
        .count();
    assert_eq!(enabled + disabled, found.len(), "{found:?}");
    (enabled, disabled)
}

// One line can hold any number of such keys; each checked fix walks the
// document and loads the text again.
#[rstest]
#[case::one_below_the_limit(7, (7, 0))]
#[case::at_the_limit(8, (8, 0))]
#[case::one_above_the_limit(9, (8, 1))]
#[tokio::test]
async fn the_fixes_of_keys_are_checked_up_to_a_limit_of_diagnostics(
    #[case] keys: usize,
    #[case] expected: (usize, usize),
) {
    let found = fixes(&flow_mapping(&BOOLEANS[..keys], "0")).await;

    assert_eq!(enabled_and_disabled(&found, TOO_MANY), expected);
}

// The limit counts diagnostics, not fixes: both fixes of a key are checked,
// or neither.
#[rstest]
#[case::at_the_limit(8, (16, 0))]
#[case::one_above_the_limit(9, (16, 2))]
#[tokio::test]
async fn both_fixes_of_a_key_fall_on_the_same_side_of_the_limit(
    #[case] keys: usize,
    #[case] expected: (usize, usize),
) {
    let found = fixes(&flow_mapping(&OCTALS[..keys], "0")).await;

    assert_eq!(enabled_and_disabled(&found, TOO_MANY), expected);
    // The fixes beyond the limit are those of the last key.
    let disabled_keys: Vec<_> = found
        .iter()
        .filter(|(.., outcome)| outcome.is_err())
        .map(|(_, covered, ..)| covered.as_str())
        .collect();
    assert_eq!(disabled_keys, OCTALS[8..keys].repeat(2));
}

#[tokio::test]
async fn each_code_has_its_own_limit() {
    let keys: Vec<&str> = BOOLEANS[..8].iter().chain(&OCTALS[..8]).copied().collect();

    let found = fixes(&flow_mapping(&keys, "0")).await;

    assert_eq!(enabled_and_disabled(&found, TOO_MANY), (8 + 16, 0));
}

// A fix on a value loads nothing again, so no limit holds for it.
#[tokio::test]
async fn values_are_never_disabled_by_the_limit() {
    let text = format!("a: [{}]\n", ["yes"; 20].join(", "));

    let found = fixes(&text).await;

    assert_eq!(enabled_and_disabled(&found, TOO_MANY), (40, 0));
}

#[tokio::test]
async fn values_beside_keys_neither_count_for_the_limit_nor_fall_under_it() {
    let found = fixes(&flow_mapping(&BOOLEANS, "yes")).await;

    let on_a_value: Vec<_> = found
        .iter()
        .filter(|(_, covered, ..)| covered == "yes")
        .cloned()
        .collect();
    let on_a_key: Vec<_> = found
        .iter()
        .filter(|(_, _, title, _)| title.starts_with("Make the key text"))
        .cloned()
        .collect();
    assert_eq!(enabled_and_disabled(&on_a_key, TOO_MANY), (8, 1));
    // The key `yes` has one fix; every value has two.
    assert_eq!(on_a_value.len() - 1, 18);
    assert_eq!(
        on_a_value
            .iter()
            .filter(|(.., outcome)| outcome.is_err())
            .count(),
        0
    );
}

// ---- diagnostics of the schema on a key ----

// `propertyNames` checks each key; where it wants a type that YAML 1.1 reads
// in the key, the explained error offers that reading.  `true` in place of
// `on` is the key `yes` for YAML 1.1 and the key `True` for both versions.
#[rstest]
#[case::alone("on: 1\n", Ok("true: 1\n"))]
#[case::beside_the_same_boolean_of_yaml_1_1("on: 1\nyes: 2\n", Err(SAME_AS_ANOTHER))]
#[case::beside_the_same_boolean("on: 1\nTrue: 2\n", Err(SAME_AS_ANOTHER))]
#[tokio::test]
async fn a_key_the_schema_wants_as_a_boolean_gets_the_boolean_where_no_other_key_is_it(
    #[case] body: &str,
    #[case] expected: Result<&str, &str>,
) {
    let schema = json!({ "propertyNames": { "type": "boolean" } });

    let of_the_error: Vec<_> = fixes_under(&schema, body)
        .await
        .into_iter()
        .filter(|(code, covered, ..)| code == "schemaYaml11BooleanType" && covered == "on")
        .collect();

    assert_eq!(
        of_the_error,
        [fix(
            "schemaYaml11BooleanType",
            "on",
            "Convert to boolean",
            expected
        )]
    );
}

#[rstest]
#[case::alone("1_000: 1\n", Ok("1000: 1\n"))]
#[case::beside_the_same_number("1_000: 1\n1000: 2\n", Err(SAME_AS_ANOTHER))]
#[tokio::test]
async fn a_key_the_schema_wants_as_a_number_gets_the_number_where_no_other_key_is_it(
    #[case] body: &str,
    #[case] expected: Result<&str, &str>,
) {
    let schema = json!({ "propertyNames": { "type": "integer" } });

    let of_the_error: Vec<_> = fixes_under(&schema, body)
        .await
        .into_iter()
        .filter(|(code, ..)| code == "schemaYaml11NumberType")
        .collect();

    assert_eq!(
        of_the_error,
        [fix(
            "schemaYaml11NumberType",
            "1_000",
            "Write as 1000",
            expected
        )]
    );
}

// Until one version diagnostic per scalar is reported, the hint stands beside
// the warning of the schema; on a key each offers the one fix.
#[tokio::test]
async fn a_key_the_schema_wants_as_text_gets_the_one_fix_that_keeps_it_text() {
    let schema = json!({ "propertyNames": { "type": "string" } });

    assert_eq!(
        fixes_under(&schema, "on: 1\n").await,
        [
            fix(
                "yaml11Boolean",
                "on",
                "Make the key text: \"on\"",
                Ok("\"on\": 1\n")
            ),
            fix(
                "schemaYaml11Boolean",
                "on",
                "Make the key text: \"on\"",
                Ok("\"on\": 1\n")
            ),
        ]
    );
}
