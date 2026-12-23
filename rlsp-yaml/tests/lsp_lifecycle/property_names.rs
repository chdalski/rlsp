// SPDX-License-Identifier: MIT
//! `propertyNames` checks a mapping key as the YAML version of its document
//! reads it: a key that is no string for that version fails `type: string`,
//! and a key that is one passes, whatever the other version reads.  On the key
//! itself the hint about the other version stands, not a warning of the schema.
use futures::StreamExt;
use rstest::rstest;
use serde_json::{Value, json};
use tower_lsp::LspService;
use tower_lsp::lsp_types::{Diagnostic, NumberOrString};

use rlsp_yaml::server::Backend;

use super::code_actions::code_action_request;
use super::helpers::*;

const DOC_URI: &str = "file:///test/property-names.yaml";
const SCHEMA_URL: &str = "https://example.com/property-names.json";

/// Lines in front of the body: the one that names the schema, and the one
/// that names the YAML version.
const HEAD_LINES: u32 = 2;

/// A server with `body` open as a file of YAML `version` under `schema`, and
/// the text it holds.  Its client shows disabled quick fixes.
async fn open_as(version: &str, schema: &Value, body: &str) -> (LspService<Backend>, String) {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));
    let capabilities = json!({ "textDocument": { "codeAction": { "disabledSupport": true } } });
    send(
        &mut service,
        initialize_request_with_capabilities(1, &capabilities),
    )
    .await;
    send(&mut service, initialized_notification()).await;
    service.inner().seed_schema_cache(
        SCHEMA_URL,
        rlsp_yaml::schema::parse_schema(schema).expect("test schema"),
    );
    let text = format!(
        "# yaml-language-server: $schema={SCHEMA_URL}\n\
         # yaml-language-server: $yamlVersion={version}\n{body}"
    );
    send(&mut service, did_open_notification(DOC_URI, &text)).await;
    (service, text)
}

fn code(diagnostic: &Diagnostic) -> &str {
    match &diagnostic.code {
        Some(NumberOrString::String(code)) => code,
        _ => "",
    }
}

fn published(service: &LspService<Backend>) -> Vec<Diagnostic> {
    service
        .inner()
        .get_diagnostics(DOC_URI)
        .expect("diagnostics should exist")
}

/// Every published diagnostic of the body as `(line, character, code)`, lines
/// counted in the body, ordered by place and code; without the remarks on flow
/// style, which a key that is a collection in one line gets.
async fn found(version: &str, schema: &Value, body: &str) -> Vec<(u32, u32, String)> {
    let (service, _text) = open_as(version, schema, body).await;
    let mut found: Vec<_> = published(&service)
        .iter()
        .filter(|d| !matches!(code(d), "flowSeq" | "flowMap"))
        .map(|d| {
            (
                d.range.start.line - HEAD_LINES,
                d.range.start.character,
                code(d).to_string(),
            )
        })
        .collect();
    found.sort();
    found
}

/// The codes of every published diagnostic that starts at the first key of
/// the body.
async fn on_the_key(version: &str, schema: &Value, body: &str, key_column: u32) -> Vec<String> {
    let found = found(version, schema, body).await;
    assert!(
        found
            .iter()
            .all(|(line, character, _)| (*line, *character) == (0, key_column)),
        "a diagnostic stands elsewhere: {found:?}"
    );
    found.into_iter().map(|(.., code)| code).collect()
}

fn text_keys() -> Value {
    json!({ "type": "object", "propertyNames": { "type": "string" } })
}

// ---- the table of the feature log ----

#[rstest]
// A string for YAML 1.2: only the hint that YAML 1.1 reads a boolean.
#[case::boolean_of_yaml_1_1("1.2", "on: 1\n", 0, &["yaml11Boolean"])]
// A boolean for YAML 1.1 where the schema wants a string.
#[case::boolean_of_yaml_1_1_in_its_version("1.1", "on: 1\n", 0, &["schemaUnquotedString"])]
#[case::quoted("1.2", "\"off\": 1\n", 0, &[])]
#[case::quoted_in_yaml_1_1("1.1", "\"off\": 1\n", 0, &[])]
#[case::tagged_as_text("1.2", "!!str yes: 1\n", 0, &[])]
#[case::tagged_as_text_in_yaml_1_1("1.1", "!!str yes: 1\n", 0, &[])]
// A number for both versions, of two values.
#[case::leading_zero("1.2", "0755: 1\n", 0, &["schemaUnquotedString", "yaml11Octal"])]
#[case::leading_zero_in_yaml_1_1("1.1", "0755: 1\n", 0, &["schemaUnquotedString"])]
#[case::number_of_yaml_1_1("1.2", "1_000: 1\n", 0, &["yaml11Number"])]
#[case::number_of_yaml_1_1_in_its_version("1.1", "1_000: 1\n", 0, &["schemaUnquotedString"])]
#[case::boolean("1.2", "true: 1\n", 0, &["schemaType"])]
#[case::boolean_in_yaml_1_1("1.1", "true: 1\n", 0, &["schemaType"])]
#[case::integer("1.2", "12: 1\n", 0, &["schemaType"])]
#[case::integer_in_yaml_1_1("1.1", "12: 1\n", 0, &["schemaType"])]
#[case::sequence("1.2", "? [k]\n: 1\n", 2, &["schemaType"])]
#[case::sequence_in_yaml_1_1("1.1", "? [k]\n: 1\n", 2, &["schemaType"])]
#[tokio::test]
async fn should_check_a_key_under_type_string_as_its_version_reads_it(
    #[case] version: &str,
    #[case] body: &str,
    #[case] key_column: u32,
    #[case] expected: &[&str],
) {
    assert_eq!(
        on_the_key(version, &text_keys(), body, key_column).await,
        expected
    );
}

#[tokio::test]
async fn should_name_the_key_in_the_path_of_a_message_about_it() {
    let schema = json!({ "properties": { "ports": text_keys() } });

    let (service, _text) = open_as("1.2", &schema, "ports:\n  80: http\n").await;

    let messages: Vec<String> = published(&service).into_iter().map(|d| d.message).collect();
    assert_eq!(
        messages,
        ["Value at ports.(key) does not match type: expected string, got integer"]
    );
}

// ---- other keywords under `propertyNames` ----

#[rstest]
#[case::integer_keys_wanted(json!({ "type": "integer" }), "80: http\n", 0, &[])]
#[case::integer_keys_wanted_text_given(json!({ "type": "integer" }), "web: http\n", 0, &["schemaType"])]
#[case::boolean_keys_wanted(json!({ "type": "boolean" }), "true: 1\n", 0, &[])]
// The keywords for strings pass a key that is no string.
#[case::pattern_on_a_number(json!({ "pattern": "^[a-z]+$" }), "80: http\n", 0, &[])]
#[case::pattern_on_text(json!({ "pattern": "^[a-z]+$" }), "Web: http\n", 0, &["schemaPattern"])]
#[case::min_length_on_a_number(json!({ "minLength": 3 }), "80: http\n", 0, &[])]
#[case::max_length_on_a_number(json!({ "maxLength": 1 }), "80: http\n", 0, &[])]
#[case::format_on_a_number(json!({ "format": "ipv4" }), "80: http\n", 0, &[])]
#[case::listed_text(json!({ "enum": ["web", "db"] }), "web: 1\n", 0, &[])]
#[case::text_not_listed(json!({ "enum": ["web", "db"] }), "cache: 1\n", 0, &["schemaEnum"])]
#[case::listed_number(json!({ "enum": [80, 443] }), "80: 1\n", 0, &[])]
#[case::number_where_its_text_is_listed(json!({ "enum": ["80"] }), "80: 1\n", 0, &["schemaEnum"])]
#[case::the_named_number(json!({ "const": 80 }), "80: 1\n", 0, &[])]
#[case::text_of_the_named_number(json!({ "const": 80 }), "\"80\": 1\n", 0, &["schemaConst"])]
#[case::not_text_on_a_number(json!({ "not": { "type": "string" } }), "80: 1\n", 0, &[])]
#[case::not_text_on_text(json!({ "not": { "type": "string" } }), "web: 1\n", 0, &["schemaNot"])]
#[case::any_of_with_a_text_branch_on_a_sequence(
    json!({ "anyOf": [{ "type": "string" }, { "type": "integer" }] }), "? [k]\n: 1\n", 2,
    &["schemaType"])]
#[case::false_on_text(json!(false), "web: 1\n", 0, &["schemaNotAllowed"])]
#[case::false_on_a_sequence(json!(false), "? [k]\n: 1\n", 2, &["schemaNotAllowed"])]
#[tokio::test]
async fn should_check_a_key_against_every_keyword_as_yaml_1_2_reads_it(
    #[case] key_schema: Value,
    #[case] body: &str,
    #[case] key_column: u32,
    #[case] expected: &[&str],
) {
    let schema = json!({ "propertyNames": key_schema });

    assert_eq!(on_the_key("1.2", &schema, body, key_column).await, expected);
}

// A scalar inside a key that is a collection is no key itself: it keeps the
// warning of the schema beside the hint.
#[tokio::test]
async fn should_warn_about_a_scalar_inside_a_collection_key() {
    let schema = json!({ "propertyNames": { "items": { "type": "string" } } });

    assert_eq!(
        found("1.2", &schema, "? [on, 12]\n: 1\n").await,
        [
            (0, 3, "schemaYaml11Boolean".to_string()),
            (0, 3, "yaml11Boolean".to_string()),
            (0, 7, "schemaType".to_string()),
        ]
    );
}

// ---- an alias in a key ----

/// A schema that checks the keys of `map` against `key_schema`; the anchors
/// stand under `anchors`.
fn alias_keys(key_schema: &Value) -> Value {
    json!({ "properties": { "anchors": {}, "map": { "propertyNames": key_schema } } })
}

/// A body whose key `*a` in line 2 refers to an anchor in `anchors`.
fn alias_key_after(anchors: &str) -> String {
    format!("anchors: {anchors}\nmap:\n  *a : 1\n")
}

// The alias is the node it refers to, as the file's version reads that node.
// The hint on the anchored scalar stays where it was.
#[rstest]
#[case::text("1.2", "[&a x]", &[])]
#[case::number("1.2", "[&a 12]", &[(2, 2, "schemaType")])]
#[case::quoted_number("1.2", "[&a \"12\"]", &[])]
#[case::number_tagged_as_text("1.2", "[&a !!str 12]", &[])]
#[case::boolean_of_yaml_1_1("1.2", "[&a on]", &[(0, 13, "yaml11Boolean")])]
#[case::boolean_of_yaml_1_1_in_its_version("1.1", "[&a on]", &[(2, 2, "schemaType")])]
#[case::anchor_defined_anew_as_text("1.2", "[&a 12, &a x]", &[])]
#[case::anchor_defined_anew_as_a_number("1.2", "[&a x, &a 12]", &[(2, 2, "schemaType")])]
#[tokio::test]
async fn should_check_an_alias_key_as_the_node_it_refers_to(
    #[case] version: &str,
    #[case] anchors: &str,
    #[case] expected: &[(u32, u32, &str)],
) {
    let schema = alias_keys(&json!({ "type": "string" }));

    let found = found(version, &schema, &alias_key_after(anchors)).await;

    assert_eq!(found, places(expected));
}

fn places(expected: &[(u32, u32, &str)]) -> Vec<(u32, u32, String)> {
    expected
        .iter()
        .map(|(line, character, code)| (*line, *character, (*code).to_string()))
        .collect()
}

#[tokio::test]
async fn should_not_count_an_anchor_that_follows_the_alias() {
    let schema = alias_keys(&json!({ "type": "string" }));

    let found = found(
        "1.2",
        &schema,
        "anchors: [&a x]\nmap:\n  *a : 1\nlater: &a 12\n",
    )
    .await;

    assert_eq!(found, []);
}

#[tokio::test]
async fn should_report_the_target_of_an_alias_key_on_the_alias() {
    let schema = alias_keys(&json!({ "items": { "type": "integer" } }));
    let (service, _text) = open_as("1.2", &schema, &alias_key_after("[&a [1, x, 2, y]]")).await;

    let reported: Vec<_> = published(&service)
        .into_iter()
        .filter(|d| code(d).starts_with("schema"))
        .map(|d| {
            (
                d.range.start.line - HEAD_LINES,
                d.range.start.character,
                d.range.end.character,
                d.message,
            )
        })
        .collect();

    assert_eq!(
        reported,
        [
            (
                2,
                2,
                4,
                "Value at map.(key)[1] does not match type: expected integer, got string"
                    .to_string()
            ),
            (
                2,
                2,
                4,
                "Value at map.(key)[3] does not match type: expected integer, got string"
                    .to_string()
            ),
        ]
    );
}

// The key `0755` itself gets the explained error with its fix. Through an
// alias no fix can rewrite the anchored node, so the error is the ordinary one.
#[tokio::test]
async fn should_offer_no_fix_for_a_finding_on_an_alias_key() {
    let schema = alias_keys(&json!({ "type": "string" }));
    let (mut service, _text) = open_as("1.2", &schema, &alias_key_after("[&a 0755]")).await;
    let on_the_alias: Vec<String> = published(&service)
        .iter()
        .filter(|d| d.range.start.line == HEAD_LINES + 2)
        .map(|d| code(d).to_string())
        .collect();

    let response = send(
        &mut service,
        code_action_request(2, DOC_URI, HEAD_LINES + 2, HEAD_LINES + 2),
    )
    .await
    .expect("codeAction should return a response");

    assert_eq!(on_the_alias, ["schemaType"]);
    let for_the_finding: Vec<&Value> = response
        .result()
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|action| action.pointer("/diagnostics/0/code").is_some())
        .collect();
    assert_eq!(for_the_finding, [] as [&Value; 0]);
}

// No anchor of the name stands before the alias: nothing is known about the
// key, and no schema reports it, except the schema that no value satisfies.
#[rstest]
#[case::a_type(json!({ "type": "integer" }), &["unresolvedAlias"])]
#[case::a_tried_schema(
    json!({ "anyOf": [{ "type": "integer" }, { "type": "boolean" }] }), &["unresolvedAlias"])]
#[case::a_schema_not(json!({ "not": { "type": "integer" } }), &["unresolvedAlias"])]
#[case::the_schema_false(json!(false), &["schemaNotAllowed", "unresolvedAlias"])]
#[tokio::test]
async fn should_not_check_an_alias_key_without_an_anchor(
    #[case] key_schema: Value,
    #[case] expected: &[&str],
) {
    let found = found("1.2", &alias_keys(&key_schema), "map:\n  *a : 1\n").await;

    let codes: Vec<&str> = found.iter().map(|(.., code)| code.as_str()).collect();
    assert_eq!(codes, expected);
    assert!(
        found
            .iter()
            .all(|(line, character, _)| (*line, *character) == (1, 2))
    );
}

#[tokio::test]
async fn should_report_every_alias_key_where_no_key_is_allowed() {
    let found = found(
        "1.2",
        &alias_keys(&json!(false)),
        "anchors: [&a x, &s [1]]\nmap:\n  *a : 1\n  *s : 2\n",
    )
    .await;

    assert_eq!(
        found,
        places(&[(2, 2, "schemaNotAllowed"), (3, 2, "schemaNotAllowed")])
    );
}

#[rstest]
#[case::an_item_of_a_key(
    json!({ "items": { "type": "integer" } }), "[&a x]", "[*a, z, 1]",
    &[(2, 5, "schemaType"), (2, 9, "schemaType")])]
// The alias in the target is resolved too; the finding stands on the alias in
// the key.
#[case::an_alias_in_the_target(
    json!({ "items": { "type": "string" } }), "[&b 12, &a [*b, x]]", "*a",
    &[(2, 4, "schemaType")])]
#[case::the_same_node_twice(json!({ "uniqueItems": true }), "[&a x]", "[*a, *a]",
    &[(2, 4, "schemaUniqueItems")])]
// A lookup by name does not ask what an alias key stands for.
#[case::a_required_name_beside_an_alias_key(json!({ "required": ["x"] }), "[&a x]", "{*a : 1}", &[])]
#[tokio::test]
async fn should_resolve_an_alias_inside_a_key_and_inside_a_target(
    #[case] key_schema: Value,
    #[case] anchors: &str,
    #[case] key: &str,
    #[case] expected: &[(u32, u32, &str)],
) {
    let body = format!("anchors: {anchors}\nmap:\n  ? {key}\n  : 1\n");

    let found = found("1.2", &alias_keys(&key_schema), &body).await;

    assert_eq!(found, places(expected));
}

// Looked up in the schema an alias key has no name: `properties` and
// `additionalProperties` skip it, and `required` does not find it.
#[tokio::test]
async fn should_skip_an_alias_key_where_the_schema_looks_a_key_up_by_its_text() {
    let schema = json!({ "properties": { "anchors": {}, "map": {
        "properties": { "x": { "type": "integer" } },
        "required": ["x"],
        "additionalProperties": false
    } } });

    let found = found("1.2", &schema, "anchors: [&a x]\nmap:\n  *a : text\n").await;

    let codes: Vec<&str> = found.iter().map(|(.., code)| code.as_str()).collect();
    assert_eq!(codes, ["schemaRequired"]);
}

// Content has its own anchors: its `a` is a number, the file's `a` a text,
// which no alias of the file uses.
#[rstest]
#[case::a_number_in_the_content("anchors: [&a x]\nc: \"k: &a 12\\n*a : 1\\n\"\n", &[(0, 10, "unusedAnchor"), (1, 3, "schemaType")])]
#[case::a_text_in_the_content(
    "anchors: [&a 12]\nc: \"k: &a x\\n*a : 1\\n\"\n", &[(0, 10, "unusedAnchor")])]
#[case::no_anchor_in_the_content(
    "anchors: [&a 12]\nc: \"*a : 1\\n\"\n", &[(0, 10, "unusedAnchor")])]
#[tokio::test]
async fn should_resolve_an_alias_in_embedded_content_against_the_content(
    #[case] body: &str,
    #[case] expected: &[(u32, u32, &str)],
) {
    let schema = json!({ "properties": { "anchors": {}, "c": {
        "contentMediaType": "application/yaml",
        "contentSchema": { "propertyNames": { "type": "string" } }
    } } });

    assert_eq!(found("1.2", &schema, body).await, places(expected));
}

// ---- an alias key and the limits of a run ----

/// The published schema diagnostics of `body` under `schema`, and the
/// warnings the server logged for it.
async fn checked_with_log(schema: &Value, body: &str) -> (Vec<(u32, u32, String)>, Vec<String>) {
    let (mut service, mut log) = start_server(json!({})).await;
    service.inner().seed_schema_cache(
        SCHEMA_URL,
        rlsp_yaml::schema::parse_schema(schema).expect("test schema"),
    );
    let text = format!("# yaml-language-server: $schema={SCHEMA_URL}\n{body}");
    send(&mut service, did_open_notification(DOC_URI, &text)).await;

    let warnings = warnings_before_sentinel(&mut service, &mut log).await;
    let found = published(&service)
        .iter()
        .filter(|d| code(d).starts_with("schema"))
        .map(|d| {
            (
                d.range.start.line - 1,
                d.range.start.character,
                code(d).to_string(),
            )
        })
        .collect();
    (found, warnings)
}

/// The depth limit of schema validation (`MAX_VALIDATION_DEPTH`).
const VALIDATION_DEPTH: usize = 64;

/// Anchors `a1` to `a<hops>`, each a sequence of an alias to the one before
/// it, the first one `innermost`; and the key `*a<hops>`.
fn chain(hops: usize, innermost: &str) -> String {
    let anchors = (1..=hops).fold(String::new(), |text, hop| {
        let held = if hop == 1 {
            innermost.to_string()
        } else {
            format!("[*a{}]", hop - 1)
        };
        format!("{text}  - &a{hop} {held}\n")
    });
    format!("anchors:\n{anchors}map:\n  *a{hops} : 1\n")
}

// The key stands two levels below the root; each alias and the sequence it
// refers to are one level each. A text where the schema wants integers shows
// that the validator came that far, and beyond the limit it reports nothing.
#[rstest]
#[case::one_below_the_limit(VALIDATION_DEPTH / 2 - 2, "[[x]]", true)]
#[case::at_the_limit(VALIDATION_DEPTH / 2 - 1, "[x]", true)]
#[case::beyond_the_limit(VALIDATION_DEPTH / 2 - 1, "[[x]]", false)]
#[tokio::test]
async fn should_follow_alias_hops_in_a_key_down_to_the_depth_limit(
    #[case] hops: usize,
    #[case] innermost: &str,
    #[case] reached: bool,
) {
    let schema = json!({
        "$defs": { "node": {
            "type": ["array", "integer"],
            "items": { "$ref": "#/$defs/node" }
        } },
        "properties": { "anchors": {}, "map": { "propertyNames": { "$ref": "#/$defs/node" } } }
    });
    let alias_line = u32::try_from(hops + 2).expect("a small number");

    let (found, warnings) = checked_with_log(&schema, &chain(hops, innermost)).await;

    let expected: &[(u32, u32, &str)] = if reached {
        &[(alias_line, 2, "schemaType")]
    } else {
        &[]
    };
    assert_eq!(found, places(expected));
    assert_eq!(warnings, [] as [&str; 0]);
}

/// A schema that checks the keys of a mapping with itself.
fn keys_checked_as_their_mapping() -> Value {
    json!({ "propertyNames": { "$ref": "#" }, "pattern": "^good" })
}

// A key that refers to the mapping it stands in is checked as that mapping,
// whose key it is again: the walk ends at the depth limit, as every nesting
// beyond it does, and the client is told nothing.
#[tokio::test]
async fn should_end_a_key_that_refers_to_its_own_mapping_at_the_depth_limit() {
    let (found, warnings) =
        checked_with_log(&keys_checked_as_their_mapping(), "&a\n*a : 1\nbad: 2\n").await;

    assert_eq!(warnings, [] as [&str; 0]);
    let on_the_alias = found
        .iter()
        .filter(|place| **place == (1, 0, "schemaPattern".to_string()));
    let on_the_key = found
        .iter()
        .filter(|place| **place == (2, 0, "schemaPattern".to_string()));
    assert_eq!(on_the_key.count(), 1);
    // The keys of the root are one level deep, and the walk comes back to
    // the root two levels deeper each time.
    assert_eq!(on_the_alias.count(), (VALIDATION_DEPTH - 2) / 2);
}

// Two such keys double the work with every hop: the run ends at its step
// limit, and the client is told that validation is incomplete.
#[tokio::test]
async fn should_end_two_keys_that_refer_to_their_own_mapping_at_the_step_limit() {
    let (found, warnings) =
        checked_with_log(&keys_checked_as_their_mapping(), "&a\n*a : 1\n? *a\n: 2\n").await;

    assert_eq!(found, []);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("is incomplete"), "{warnings:?}");
}

// ---- embedded content ----

// Content is YAML 1.2 and gets no diagnostic that explains a version: its
// findings stand on the string that holds it.
#[rstest]
#[case::boolean_of_yaml_1_1("c: \"on: 1\"\n", &[])]
#[case::leading_zero("c: \"0755: 1\"\n", &["schemaType"])]
#[tokio::test]
async fn should_check_a_key_of_embedded_content_as_yaml_1_2_reads_it(
    #[case] body: &str,
    #[case] expected: &[&str],
) {
    let schema = json!({ "properties": { "c": {
        "contentMediaType": "application/yaml",
        "contentSchema": { "propertyNames": { "type": "string" } }
    } } });

    assert_eq!(on_the_key("1.2", &schema, body, 3).await, expected);
}

// ---- the quick fixes of an explained error on a key ----

/// The quick fixes for the first key of `body` as `(code, title, outcome)`:
/// the body the fix leaves, or the reason it is disabled with.
async fn fixes(
    version: &str,
    schema: &Value,
    body: &str,
) -> Vec<(String, String, Result<String, String>)> {
    let (mut service, text) = open_as(version, schema, body).await;
    let head_len = text.len() - body.len();
    let response = send(
        &mut service,
        code_action_request(2, DOC_URI, HEAD_LINES, HEAD_LINES),
    )
    .await
    .expect("codeAction should return a response");
    response
        .result()
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|action| {
            let code = action.pointer("/diagnostics/0/code")?.as_str()?;
            let outcome = action.pointer("/disabled/reason").map_or_else(
                || {
                    let fixed = apply_action(&text, DOC_URI, action);
                    Ok(fixed.get(head_len..).unwrap_or_default().to_string())
                },
                |reason| Err(reason.as_str().unwrap_or_default().to_string()),
            );
            Some((
                code.to_string(),
                action["title"].as_str().unwrap_or_default().to_string(),
                outcome,
            ))
        })
        .collect()
}

const SAME_AS_ANOTHER: &str = "The mapping holds the new key already, or an alias key or a merge key that may bring it in. The two could become one key.";

fn fix(
    code: &str,
    title: &str,
    outcome: Result<&str, &str>,
) -> (String, String, Result<String, String>) {
    (
        code.to_string(),
        title.to_string(),
        outcome.map(str::to_string).map_err(str::to_string),
    )
}

#[rstest]
#[case::boolean_where_text_is_wanted(
    "1.1", json!({ "type": "string" }), "on: 1\n",
    fix("schemaUnquotedString", "Quote as string", Ok("\"on\": 1\n")))]
#[case::number_where_text_is_wanted(
    "1.1", json!({ "type": "string" }), "1_000: 1\n",
    fix("schemaUnquotedString", "Quote as string", Ok("\"1_000\": 1\n")))]
#[case::text_where_a_boolean_is_wanted(
    "1.2", json!({ "type": "boolean" }), "yes: 1\n",
    fix("schemaYaml11BooleanType", "Convert to boolean", Ok("true: 1\n")))]
#[case::text_where_a_number_is_wanted(
    "1.2", json!({ "type": "integer" }), "1_000: 1\n",
    fix("schemaYaml11NumberType", "Write as 1000", Ok("1000: 1\n")))]
// The new key would be the same key as another one of the mapping.
#[case::boolean_beside_the_boolean(
    "1.2", json!({ "type": "boolean" }), "yes: 1\ntrue: 2\n",
    fix("schemaYaml11BooleanType", "Convert to boolean", Err(SAME_AS_ANOTHER)))]
#[case::text_beside_the_text(
    "1.1", json!({ "type": "string" }), "on: 1\n\"on\": 2\n",
    fix("schemaUnquotedString", "Quote as string", Err(SAME_AS_ANOTHER)))]
#[tokio::test]
async fn should_fix_an_explained_error_on_a_key_where_no_other_key_is_the_new_one(
    #[case] version: &str,
    #[case] key_schema: Value,
    #[case] body: &str,
    #[case] expected: (String, String, Result<String, String>),
) {
    let schema = json!({ "propertyNames": key_schema });

    let of_the_error: Vec<_> = fixes(version, &schema, body)
        .await
        .into_iter()
        .filter(|(code, ..)| *code == expected.0)
        .collect();

    assert_eq!(of_the_error, [expected]);
}

// A leading-zero key that the schema wants as text is quoted; beside the
// quoted key the fix is disabled.
#[rstest]
#[case::alone("0755: 1\n", Ok("\"0755\": 1\n"))]
#[case::beside_the_text("0755: 1\n\"0755\": 2\n", Err(SAME_AS_ANOTHER))]
#[tokio::test]
async fn should_quote_a_leading_zero_key_where_no_other_key_is_that_text(
    #[case] body: &str,
    #[case] expected: Result<&str, &str>,
) {
    let of_the_error: Vec<_> = fixes("1.1", &text_keys(), body)
        .await
        .into_iter()
        .filter(|(code, ..)| code == "schemaUnquotedString")
        .collect();

    assert_eq!(
        of_the_error,
        [fix("schemaUnquotedString", "Quote as string", expected)]
    );
}
