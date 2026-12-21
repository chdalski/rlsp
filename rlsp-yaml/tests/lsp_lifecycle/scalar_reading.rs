// SPDX-License-Identifier: MIT
//! The schema checks follow the reading of a scalar: the tag the author wrote,
//! else what the YAML version of the document reads.
use rstest::rstest;
use serde_json::{Value, json};
use tower_lsp::LspService;
use tower_lsp::lsp_types::{Diagnostic, DiagnosticSeverity, NumberOrString};

use rlsp_yaml::server::Backend;

use super::code_actions::code_action_request_at;
use super::helpers::*;
use super::navigation::document_symbol_request;

const SCHEMA_URL: &str = "https://example.com/scalar-reading.json";
const DOC_URI: &str = "file:///test/scalar-reading.yaml";

#[tokio::test]
async fn should_publish_no_numeric_diagnostic_for_a_scalar_with_a_written_string_tag() {
    let schema = json!({
        "properties": { "tagged": { "maximum": 3 }, "plain": { "maximum": 3 } }
    });
    let (mut service, mut log) = start_server(json!({})).await;
    service.inner().seed_schema_cache(
        SCHEMA_URL,
        rlsp_yaml::schema::parse_schema(&schema).expect("test schema"),
    );

    let text = format!("# yaml-language-server: $schema={SCHEMA_URL}\ntagged: !!str 5\nplain: 5\n");
    send(&mut service, did_open_notification(DOC_URI, &text)).await;
    warnings_before_sentinel(&mut service, &mut log).await;

    let diagnostics = service
        .inner()
        .get_diagnostics(DOC_URI)
        .expect("diagnostics should exist");
    let found: Vec<_> = diagnostics
        .iter()
        .map(|d| (d.range.start.line, d.code.clone()))
        .collect();
    // Only `plain: 5` on the third line is a number above the maximum.
    assert_eq!(
        found,
        [(2, Some(NumberOrString::String("schemaMaximum".to_string())))],
        "{diagnostics:?}"
    );
}

// ---- a number with a leading zero ----

/// A server with `body` open under the schema `schema`, and the text it holds.
async fn open_under(schema: &Value, body: &str) -> (LspService<Backend>, String) {
    let (mut service, mut log) = start_server(json!({})).await;
    service.inner().seed_schema_cache(
        SCHEMA_URL,
        rlsp_yaml::schema::parse_schema(schema).expect("test schema"),
    );
    let text = format!("# yaml-language-server: $schema={SCHEMA_URL}\n{body}");
    send(&mut service, did_open_notification(DOC_URI, &text)).await;
    warnings_before_sentinel(&mut service, &mut log).await;
    (service, text)
}

fn published(service: &LspService<Backend>) -> Vec<Diagnostic> {
    service
        .inner()
        .get_diagnostics(DOC_URI)
        .expect("diagnostics should exist")
}

fn code(diagnostic: &Diagnostic) -> &str {
    match &diagnostic.code {
        Some(NumberOrString::String(code)) => code,
        _ => "",
    }
}

/// The codes of the published errors and warnings, without the hints.
fn problems(service: &LspService<Backend>) -> Vec<String> {
    published(service)
        .iter()
        .filter(|d| d.severity != Some(DiagnosticSeverity::INFORMATION))
        .map(|d| code(d).to_string())
        .collect()
}

// YAML 1.2.2 section 10.3.2: `0644` is the integer 644.
#[rstest]
#[case::within_the_maximum(644, &[])]
#[case::above_the_maximum(643, &["schemaMaximum"])]
#[tokio::test]
async fn should_read_a_leading_zero_number_as_an_integer_at_an_integer_site(
    #[case] maximum: i64,
    #[case] expected: &[&str],
) {
    let schema = json!({
        "properties": { "defaultMode": { "type": "integer", "maximum": maximum } }
    });
    let (service, _) = open_under(&schema, "defaultMode: 0644\n").await;

    assert_eq!(problems(&service), expected);
    // The hint at the other version stays.
    let hints: Vec<_> = published(&service)
        .iter()
        .filter(|d| code(d) == "yaml11Octal")
        .map(|d| (d.severity, d.message.clone()))
        .collect();
    assert_eq!(
        hints,
        [(
            Some(DiagnosticSeverity::INFORMATION),
            "\"0644\" is the octal number 420 in YAML 1.1 and the decimal number 644 in \
             YAML 1.2. Write 0o644 for the octal number in YAML 1.2, 644 for the decimal \
             number, or quote it for the text."
                .to_string()
        )]
    );
}

#[tokio::test]
async fn should_explain_a_leading_zero_number_at_a_string_site_and_quote_it() {
    let schema = json!({ "additionalProperties": { "type": "string" } });
    // A character of more than one byte stands before the scalar.
    let (mut service, text) = open_under(&schema, "名前: 0899 # the build\n").await;

    let diagnostics = published(&service);
    let [diagnostic] = diagnostics.as_slice() else {
        panic!("one diagnostic: {diagnostics:?}");
    };
    assert_eq!(code(diagnostic), "schemaUnquotedString");
    assert_eq!(diagnostic.severity, Some(DiagnosticSeverity::ERROR));
    assert_eq!(
        diagnostic.message,
        "Value at 名前 is the number 899 in YAML 1.2, and the schema expects a string. \
         Quote it to keep the text \"0899\"."
    );
    assert_eq!(
        (
            diagnostic.range.start.character,
            diagnostic.range.end.character
        ),
        (4, 8)
    );

    let response = send(
        &mut service,
        code_action_request_at(2, DOC_URI, (1, 4), (1, 8)),
    )
    .await
    .expect("codeAction should return a response");
    let actions = response.result().expect("a result").as_array().cloned();
    let actions = actions.unwrap_or_default();
    let quote = actions
        .iter()
        .find(|action| action["title"] == "Quote as string")
        .unwrap_or_else(|| panic!("the quick fix is offered: {actions:?}"));
    let fixed = apply_action(&text, DOC_URI, quote);
    assert_eq!(
        fixed,
        format!("# yaml-language-server: $schema={SCHEMA_URL}\n名前: \"0899\" # the build\n")
    );

    let (service, _) = open_under(&schema, "名前: \"0899\" # the build\n").await;
    assert_eq!(published(&service), []);
}

#[tokio::test]
async fn should_explain_a_leading_zero_number_against_an_enum_that_holds_its_text() {
    let schema = json!({ "properties": { "mode": { "enum": ["0644", "0755"] } } });
    let (service, _) = open_under(&schema, "mode: 0644\n").await;

    assert_eq!(problems(&service), ["schemaUnquotedString"]);
}

#[rstest]
#[case::its_own_code("schemaUnquotedString", &[])]
// A code that is gone suppresses nothing and is no error.
#[case::the_removed_code("schemaYaml11Octal", &["schemaUnquotedString"])]
#[tokio::test]
async fn should_suppress_the_unquoted_string_error_by_its_code_only(
    #[case] suppressed: &str,
    #[case] expected: &[&str],
) {
    let schema = json!({ "properties": { "mode": { "type": "string" } } });
    let body = format!("# rlsp-yaml-disable-next-line {suppressed}\nmode: 0644\n");
    let (service, _) = open_under(&schema, &body).await;

    assert_eq!(problems(&service), expected);
}

// Rule 1 of "The Type of a Scalar": a written tag fixes the type; the server
// neither explains it nor hints at another version.
#[tokio::test]
async fn should_neither_explain_nor_hint_at_a_scalar_with_a_written_tag() {
    let schema = json!({ "properties": { "mode": { "type": "string" } } });
    let (service, _) = open_under(&schema, "mode: !!int 0644\nother: !!str 0644\n").await;

    let found: Vec<_> = published(&service)
        .iter()
        .map(|d| (d.range.start.line, code(d).to_string()))
        .collect();
    assert_eq!(found, [(1, "schemaType".to_string())]);
}

#[tokio::test]
async fn should_show_a_leading_zero_number_as_a_number_in_the_outline() {
    let mut service = open("mode: 0644\nname: \"0644\"\n", DOC_URI).await;

    let response = send(&mut service, document_symbol_request(2, DOC_URI))
        .await
        .expect("documentSymbol should return a response");
    let symbols = response.result().expect("a result");
    let kinds: Vec<_> = symbols
        .as_array()
        .expect("symbols")
        .iter()
        .map(|symbol| (symbol["name"].clone(), symbol["kind"].clone()))
        .collect();
    // SymbolKind: 16 is Number, 15 is String.
    assert_eq!(
        kinds,
        [(json!("mode"), json!(16)), (json!("name"), json!(15))]
    );
}
