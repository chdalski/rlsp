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

// An alias in a checked key is the node it refers to, which is not followed:
// no schema reports the key because of it.
#[rstest]
#[case::as_the_key(json!({ "type": "integer" }), "? *a\n: 1\n")]
#[case::as_the_key_under_a_tried_schema(
    json!({ "anyOf": [{ "type": "integer" }, { "type": "boolean" }] }), "? *a\n: 1\n")]
#[case::inside_the_key(json!({ "items": { "type": "integer" } }), "? [*a]\n: 1\n")]
#[case::inside_the_key_under_a_tried_schema(
    json!({ "not": { "items": { "type": "integer" } } }), "? [*a]\n: 1\n")]
#[case::as_a_key_inside_the_key(json!({ "required": ["x"] }), "? {*a : 1}\n: 1\n")]
#[case::as_a_key_inside_the_key_under_a_tried_schema(
    json!({ "not": { "additionalProperties": false } }), "? {*a : 1}\n: 1\n")]
#[tokio::test]
async fn should_report_nothing_because_of_an_alias_in_a_key(
    #[case] key_schema: Value,
    #[case] entry: &str,
) {
    let schema = json!({ "properties": {
        "anchor": {},
        "map": { "propertyNames": key_schema }
    } });
    let entry = ["  ", &entry.replace('\n', "\n  ")].concat();

    let body = format!("anchor: &a x\nmap:\n{}\n", entry.trim_end());
    let found = found("1.2", &schema, &body).await;

    assert_eq!(found, []);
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
