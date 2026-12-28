// SPDX-License-Identifier: MIT
//! The schema checks follow the reading of a scalar: the tag the author wrote,
//! else what the YAML version of the document reads.
use rstest::rstest;
use serde_json::{Value, json};
use tower_lsp::LspService;
use tower_lsp::lsp_types::{Diagnostic, DiagnosticSeverity, NumberOrString};

use rlsp_yaml::server::Backend;

use super::code_actions::code_action_request_at;
use super::configuration::did_change_configuration_notification;
use super::formatting_integration::formatting_request_with_tab_size;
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
    // The error stands alone: the hint at the other version, which reads
    // text in `0899`, is dropped beside it.
    let [diagnostic] = diagnostics.as_slice() else {
        panic!("the error alone: {diagnostics:?}");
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

// ---- the YAML version of a document ----

const BOOLEAN_A: &str = r#"{ "properties": { "a": { "type": "boolean" } } }"#;

/// A server with the settings `settings` and the schema `schema` in its cache.
async fn server_with(
    settings: Value,
    schema: &Value,
) -> (
    LspService<Backend>,
    tokio::sync::mpsc::UnboundedReceiver<tower_lsp::lsp_types::LogMessageParams>,
) {
    let (mut service, log) = start_server(json!({})).await;
    service.inner().seed_schema_cache(
        SCHEMA_URL,
        rlsp_yaml::schema::parse_schema(schema).expect("test schema"),
    );
    send(
        &mut service,
        did_change_configuration_notification(&settings),
    )
    .await;
    (service, log)
}

/// The published diagnostics of `uri` as line and code, without the hints.
fn problems_of(service: &LspService<Backend>, uri: &str) -> Vec<(u32, String)> {
    service
        .inner()
        .get_diagnostics(uri)
        .expect("diagnostics should exist")
        .iter()
        .filter(|d| d.severity == Some(DiagnosticSeverity::ERROR))
        .map(|d| (d.range.start.line, code(d).to_string()))
        .collect()
}

/// The kind of each symbol of the outline of `uri`, by name.
async fn outline_kinds(service: &mut LspService<Backend>, uri: &str) -> Vec<(Value, Value)> {
    let response = send(service, document_symbol_request(9, uri))
        .await
        .expect("documentSymbol should return a response");
    response
        .result()
        .expect("a result")
        .as_array()
        .expect("symbols")
        .iter()
        .map(|symbol| (symbol["name"].clone(), symbol["kind"].clone()))
        .collect()
}

// SymbolKind: 17 is Boolean, 16 is Number, 15 is String.
const BOOLEAN: i64 = 17;
const NUMBER: i64 = 16;
const STRING: i64 = 15;

#[tokio::test]
async fn should_retype_open_documents_when_the_yaml_version_setting_changes() {
    let schema: Value = serde_json::from_str(BOOLEAN_A).expect("json");
    let (mut service, mut log) = server_with(json!({}), &schema).await;
    let follows = "file:///test/follows-the-setting.yaml";
    let pinned = "file:///test/pinned-by-modeline.yaml";
    let body = format!("# yaml-language-server: $schema={SCHEMA_URL}\na: yes\n");
    send(&mut service, did_open_notification(follows, &body)).await;
    send(
        &mut service,
        did_open_notification(
            pinned,
            &format!("# yaml-language-server: $yamlVersion=1.2\n{body}"),
        ),
    )
    .await;
    warnings_before_sentinel(&mut service, &mut log).await;
    let type_error = |line| vec![(line, "schemaYaml11BooleanType".to_string())];
    assert_eq!(problems_of(&service, follows), type_error(1));
    assert_eq!(problems_of(&service, pinned), type_error(2));
    assert_eq!(
        outline_kinds(&mut service, follows).await,
        [(json!("a"), json!(STRING))]
    );

    // No edit follows: the change of the setting alone loads the documents again.
    send(
        &mut service,
        did_change_configuration_notification(&json!({ "yamlVersion": "1.1" })),
    )
    .await;
    warnings_before_sentinel(&mut service, &mut log).await;

    assert_eq!(problems_of(&service, follows), []);
    assert_eq!(
        outline_kinds(&mut service, follows).await,
        [(json!("a"), json!(BOOLEAN))]
    );
    // The modeline of a file goes before the setting, on this load too.
    assert_eq!(problems_of(&service, pinned), type_error(2));
    assert_eq!(
        outline_kinds(&mut service, pinned).await,
        [(json!("a"), json!(STRING))]
    );
}

#[tokio::test]
async fn should_read_a_file_as_its_yaml_version_modeline_says() {
    let schema = json!({
        "properties": {
            "a": { "type": "boolean" },
            "mode": { "type": "integer", "maximum": 492 },
            "name": { "type": "string" }
        }
    });
    let (mut service, mut log) = server_with(json!({}), &schema).await;
    let text = format!(
        "# yaml-language-server: $schema={SCHEMA_URL}\n\
         # yaml-language-server: $yamlVersion=1.1\n\
         a: yes\nmode: 0755\nname: no\nday: 2001-12-14\n"
    );
    send(&mut service, did_open_notification(DOC_URI, &text)).await;
    warnings_before_sentinel(&mut service, &mut log).await;

    // `0755` is 493, above the maximum; `no` is a boolean at a string site.
    let diagnostics = published(&service);
    let found: Vec<_> = diagnostics
        .iter()
        .map(|d| (d.range.start.line, code(d), d.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (3, "schemaMaximum", diagnostics[0].message.as_str()),
            (
                4,
                "schemaUnquotedString",
                "Value at name is the boolean false in YAML 1.1, and the schema expects a \
                 string. Quote it to keep the text \"no\"."
            ),
        ]
    );
    assert_eq!(
        outline_kinds(&mut service, DOC_URI).await,
        [
            (json!("a"), json!(BOOLEAN)),
            (json!("mode"), json!(NUMBER)),
            (json!("name"), json!(BOOLEAN)),
            // A timestamp of YAML 1.1 is a string for the outline.
            (json!("day"), json!(STRING))
        ]
    );

    // The quick fix of the explanation quotes the text.
    let response = send(
        &mut service,
        code_action_request_at(2, DOC_URI, (4, 6), (4, 8)),
    )
    .await
    .expect("codeAction should return a response");
    let actions = response.result().expect("a result").as_array().cloned();
    let actions = actions.unwrap_or_default();
    let quote = actions
        .iter()
        .find(|action| action["title"] == "Quote as string")
        .unwrap_or_else(|| panic!("the quick fix is offered: {actions:?}"));
    assert!(apply_action(&text, DOC_URI, quote).ends_with("name: \"no\"\nday: 2001-12-14\n"));
}

#[tokio::test]
async fn should_read_each_document_of_a_file_as_its_own_directive_says() {
    let schema: Value = serde_json::from_str(BOOLEAN_A).expect("json");
    let (mut service, mut log) = server_with(json!({ "yamlVersion": "1.1" }), &schema).await;
    let text = format!(
        "# yaml-language-server: $schema={SCHEMA_URL}\n\
         %YAML 1.1\n---\na: yes\n...\n---\na: yes\n...\n%YAML 1.2\n---\na: yes\n"
    );
    send(&mut service, did_open_notification(DOC_URI, &text)).await;
    warnings_before_sentinel(&mut service, &mut log).await;

    // The third document says YAML 1.2, in a file the setting gives to 1.1:
    // it is validated as YAML 1.2, and it alone gets the error that explains
    // what YAML 1.2 reads, in place of the hint about YAML 1.1.
    assert_eq!(
        problems_of(&service, DOC_URI),
        [(10, "schemaYaml11BooleanType".to_string())]
    );
    let hints: Vec<_> = published(&service)
        .iter()
        .filter(|d| code(d).starts_with("yaml11"))
        .map(|d| d.range.start.line)
        .collect();
    assert_eq!(hints, [0u32; 0]);
}

#[tokio::test]
async fn should_format_a_yaml_1_2_document_in_a_file_of_yaml_1_1() {
    let schema: Value = serde_json::from_str(BOOLEAN_A).expect("json");
    let settings = json!({ "yamlVersion": "1.1", "formatRemoveUnneededQuotes": true });
    let (mut service, _log) = server_with(settings, &schema).await;
    let text = "%YAML 1.2\n---\na:   \"yes\"\nb:   \"x\"\nc:   yes\n";
    send(&mut service, did_open_notification(DOC_URI, text)).await;

    let response = send(
        &mut service,
        formatting_request_with_tab_size(2, DOC_URI, 2),
    )
    .await
    .expect("formatting should return a response");
    let edits = response.result().expect("a result");

    // The document is read as YAML 1.2, where `c: yes` is a string; `"yes"`
    // keeps its quotes for a program that reads the file as YAML 1.1.
    assert_eq!(
        edits[0]["newText"],
        "%YAML 1.2\n---\na: \"yes\"\nb: x\nc: yes\n"
    );
    assert_eq!(
        outline_kinds(&mut service, DOC_URI).await,
        [
            (json!("a"), json!(STRING)),
            (json!("b"), json!(STRING)),
            (json!("c"), json!(STRING))
        ]
    );
}

// A code action that rewrites text loads its result the way the document was
// loaded and offers the edit when the data stays.
#[tokio::test]
async fn should_offer_a_guarded_code_action_in_a_document_read_as_yaml_1_1() {
    let (mut service, _log) = server_with(json!({ "yamlVersion": "1.1" }), &json!({})).await;
    let long = "this is a long string that exceeds forty chars";
    let text = format!("enabled: yes\nmode: 0755\ntext: \"{long}\"\n");
    send(&mut service, did_open_notification(DOC_URI, &text)).await;

    let response = send(
        &mut service,
        code_action_request_at(2, DOC_URI, (2, 8), (2, 8)),
    )
    .await
    .expect("codeAction should return a response");
    let actions = response.result().expect("a result").as_array().cloned();
    let actions = actions.unwrap_or_default();
    let literal = actions
        .iter()
        .find(|action| action["title"] == "Convert to block scalar (literal)")
        .unwrap_or_else(|| panic!("the action is offered: {actions:?}"));

    assert!(literal.get("disabled").is_none(), "{literal}");
    assert_eq!(
        apply_action(&text, DOC_URI, literal),
        format!("enabled: yes\nmode: 0755\ntext: |-\n  {long}\n")
    );
}

// ---- a number that one YAML version alone reads ----

/// A server with `settings`, and `body` open under the schema `schema`; the
/// text it holds.
async fn open_with(settings: Value, schema: &Value, body: &str) -> (LspService<Backend>, String) {
    let (mut service, mut log) = server_with(settings, schema).await;
    let text = format!("# yaml-language-server: $schema={SCHEMA_URL}\n{body}");
    send(&mut service, did_open_notification(DOC_URI, &text)).await;
    warnings_before_sentinel(&mut service, &mut log).await;
    (service, text)
}

/// The published diagnostics as code and severity.
fn codes_and_severities(
    service: &LspService<Backend>,
) -> Vec<(String, Option<DiagnosticSeverity>)> {
    published(service)
        .iter()
        .map(|d| (code(d).to_string(), d.severity))
        .collect()
}

/// `text` with the quick fix titled `title` applied, which the server offers
/// for the diagnostic `diagnostic_code` it published on the second line.
async fn apply_fix(
    service: &mut LspService<Backend>,
    text: &str,
    diagnostic_code: &str,
    title: &str,
) -> String {
    let diagnostics = published(service);
    let diagnostic = diagnostics
        .iter()
        .find(|d| code(d) == diagnostic_code)
        .expect("the diagnostic is published");
    let (start, end) = (diagnostic.range.start, diagnostic.range.end);
    let response = send(
        service,
        code_action_request_at(
            2,
            DOC_URI,
            (start.line, start.character),
            (end.line, end.character),
        ),
    )
    .await
    .expect("codeAction should return a response");
    let actions = response.result().expect("a result").as_array().cloned();
    let actions = actions.unwrap_or_default();
    let action = actions
        .iter()
        .find(|action| action["title"] == title)
        .expect("the quick fix is offered");
    apply_action(text, DOC_URI, action)
}

// The YAML 1.1 type page for int reads `1_000` as 1000 and `22:22` as 1342;
// YAML 1.2.2 section 10.3.2 reads `0o17` as 15.  The fix keeps what YAML 1.2
// reads.
#[rstest]
#[case::number_of_yaml_1_1("size: 1_000 # rows\n", "Text: \"1_000\"", "size: \"1_000\" # rows\n")]
#[case::base_60("名前: 22:22\n", "Text: \"22:22\"", "名前: \"22:22\"\n")]
#[case::number_of_yaml_1_2("mode: 0o17 # rwx\n", "Decimal number: 15", "mode: 15 # rwx\n")]
#[tokio::test]
async fn should_hint_at_a_number_of_one_yaml_version_and_fix_it(
    #[case] body: &str,
    #[case] title: &str,
    #[case] fixed_body: &str,
) {
    let (mut service, text) = open_under(&json!({}), body).await;

    assert_eq!(
        codes_and_severities(&service),
        [(
            "yaml11Number".to_string(),
            Some(DiagnosticSeverity::INFORMATION)
        )]
    );

    let fixed = apply_fix(&mut service, &text, "yaml11Number", title).await;
    assert_eq!(
        fixed,
        format!("# yaml-language-server: $schema={SCHEMA_URL}\n{fixed_body}")
    );

    let (service, _) = open_under(&json!({}), fixed_body).await;
    assert_eq!(published(&service), []);
}

#[tokio::test]
async fn should_not_hint_at_a_number_of_one_yaml_version_in_a_yaml_1_1_document() {
    let (service, _) = open_with(
        json!({ "yamlVersion": "1.1" }),
        &json!({}),
        "size: 1_000\nmode: 0o17\n",
    )
    .await;

    assert_eq!(published(&service), []);
}

// Rule 3 of "The Type of a Scalar": where the schema wants a number and the
// other version reads one, the error says so and its fix writes the number
// for both versions.
#[rstest]
#[case::yaml_1_2(
    "1.2",
    "size: 1_000 # rows\n",
    "1.1",
    "Write as 1000",
    "size: 1000 # rows\n"
)]
#[case::yaml_1_1("1.1", "size: 0o17 # rwx\n", "1.2", "Write as 15", "size: 15 # rwx\n")]
#[tokio::test]
async fn should_explain_a_number_of_the_other_version_at_a_number_site_and_fix_it(
    #[case] version: &str,
    #[case] body: &str,
    #[case] reads: &str,
    #[case] title: &str,
    #[case] fixed_body: &str,
) {
    let schema = json!({ "properties": { "size": { "type": "integer", "maximum": 2000 } } });
    let settings = json!({ "yamlVersion": version });
    let (mut service, text) = open_with(settings.clone(), &schema, body).await;

    let errors: Vec<_> = published(&service)
        .into_iter()
        .filter(|d| d.severity == Some(DiagnosticSeverity::ERROR))
        .collect();
    let [error] = errors.as_slice() else {
        panic!("one error: {errors:?}");
    };
    assert_eq!(code(error), "schemaYaml11NumberType");
    let number = title.trim_start_matches("Write as ");
    assert_eq!(
        error.message,
        format!(
            "Value at size is the number {number} in YAML {reads} and a string in YAML \
             {version}, which the schema does not accept. Write {number} for the number in \
             both versions."
        )
    );
    assert_eq!(
        (error.range.start.character, error.range.end.character),
        (
            6,
            6 + u32::try_from(body.split(' ').nth(1).unwrap().len()).unwrap()
        )
    );

    let fixed = apply_fix(&mut service, &text, "schemaYaml11NumberType", title).await;
    assert_eq!(
        fixed,
        format!("# yaml-language-server: $schema={SCHEMA_URL}\n{fixed_body}")
    );

    // Both versions read the number now.
    for version in ["1.1", "1.2"] {
        let settings = json!({ "yamlVersion": version });
        let (service, _) = open_with(settings, &schema, fixed_body).await;
        assert_eq!(published(&service), [], "YAML {version}");
    }
}

#[rstest]
#[case::listed_number(json!({ "enum": [1000, 2000] }), "size: 1_000\n", "schemaYaml11NumberType")]
#[case::named_number(json!({ "const": 1000 }), "size: 1_000\n", "schemaYaml11NumberType")]
#[case::listed_boolean(json!({ "enum": [true, false] }), "size: yes\n", "schemaYaml11BooleanType")]
#[case::named_boolean(json!({ "const": false }), "size: off\n", "schemaYaml11BooleanType")]
// Outside the explained cases the ordinary code stands.
#[case::enum_without_the_number(json!({ "enum": [1, 2] }), "size: 1_000\n", "schemaEnum")]
#[case::tagged(json!({ "type": "boolean" }), "size: !!str yes\n", "schemaType")]
#[tokio::test]
async fn should_explain_what_yaml_1_1_reads_against_listed_values(
    #[case] keywords: Value,
    #[case] body: &str,
    #[case] expected: &str,
) {
    let schema = json!({ "properties": { "size": keywords } });
    let (service, _) = open_under(&schema, body).await;

    let errors: Vec<_> = published(&service)
        .iter()
        .filter(|d| d.severity == Some(DiagnosticSeverity::ERROR))
        .map(|d| code(d).to_string())
        .collect();
    assert_eq!(errors, [expected]);
}

#[tokio::test]
async fn should_convert_a_yaml_1_1_boolean_that_an_enum_of_booleans_wants() {
    let schema = json!({ "properties": { "debug": { "enum": [true, false] } } });
    let (mut service, text) = open_under(&schema, "debug: yes\n").await;

    let fixed = apply_fix(
        &mut service,
        &text,
        "schemaYaml11BooleanType",
        "Convert to boolean",
    )
    .await;

    assert_eq!(
        fixed,
        format!("# yaml-language-server: $schema={SCHEMA_URL}\ndebug: true\n")
    );
}

// "Diagnostics" in `rlsp-yaml/AGENTS.md`: every code can be suppressed.
#[rstest]
#[case::hint_next_line("# rlsp-yaml-disable-next-line yaml11Number\nsize: 1_000\n", &["schemaYaml11NumberType"])]
#[case::hint_file("# rlsp-yaml-disable-file yaml11Number\nsize: 1_000\n", &["schemaYaml11NumberType"])]
#[case::error_next_line("# rlsp-yaml-disable-next-line schemaYaml11NumberType\nsize: 1_000\n", &["yaml11Number"])]
#[case::error_file("# rlsp-yaml-disable-file schemaYaml11NumberType\nsize: 1_000\n", &["yaml11Number"])]
#[case::neither("size: 1_000\n", &["schemaYaml11NumberType"])]
#[case::both_next_line("# rlsp-yaml-disable-next-line schemaYaml11NumberType, yaml11Number\nsize: 1_000\n", &[])]
#[case::both_file("# rlsp-yaml-disable-file schemaYaml11NumberType, yaml11Number\nsize: 1_000\n", &[])]
#[tokio::test]
async fn should_suppress_the_number_diagnostics_by_their_codes(
    #[case] body: &str,
    #[case] expected: &[&str],
) {
    let schema = json!({ "properties": { "size": { "type": "integer" } } });
    let (service, _) = open_under(&schema, body).await;

    let mut codes: Vec<_> = published(&service)
        .iter()
        .map(|d| code(d).to_string())
        .collect();
    codes.sort();
    assert_eq!(codes, expected);
}

// Rule 1 of "The Type of a Scalar": a written tag fixes the type, and no
// hint about the other version applies.
#[tokio::test]
async fn should_not_hint_at_a_scalar_with_a_written_tag() {
    let body = "a: !!str yes\nb: !mytag yes\nc: !!str 1_000\nd: !!int 0755\ne: !!str 0o17\n";
    let schema = json!({ "properties": { "a": { "type": "string" } } });
    let (service, _) = open_under(&schema, body).await;

    assert_eq!(published(&service), []);
}

// ---- a schema that is only tried on a node ----

/// The codes of everything published, in the published order.
fn all_codes(service: &LspService<Backend>) -> Vec<String> {
    published(service)
        .iter()
        .map(|d| code(d).to_string())
        .collect()
}

// JSON Schema: a schema tried on an instance (`anyOf`, `oneOf`, `not`, `if`,
// `contains`) fails only when the instance is invalid against it. In YAML 1.2
// `on` is a string, and the warning that YAML 1.1 reads a boolean is no
// violation; in YAML 1.1 `on` is a boolean (YAML 1.1 type page `bool`).
#[rstest]
#[case::any_of(json!({ "anyOf": [{ "type": "string" }, { "type": "null" }] }), "k: on\n", &["yaml11Boolean"], &["schemaType"])]
#[case::one_of(json!({ "oneOf": [{ "type": "string" }, { "type": "null" }] }), "k: on\n", &["yaml11Boolean"], &["schemaType"])]
#[case::one_of_two_that_take_a_string(json!({ "oneOf": [{ "type": "string" }, { "type": ["string", "null"] }] }), "k: on\n", &["yaml11Boolean", "schemaType"], &["schemaType"])]
#[case::not(json!({ "not": { "type": "string" } }), "k: on\n", &["yaml11Boolean", "schemaNot"], &[])]
#[case::if_then(json!({ "if": { "type": "string" }, "then": { "maxLength": 1 } }), "k: on\n", &["yaml11Boolean", "schemaMaxLength"], &[])]
#[case::contains(json!({ "contains": { "type": "string" } }), "k: [on]\n", &["yaml11Boolean"], &["schemaContains"])]
#[case::max_contains(json!({ "contains": { "type": "string" }, "maxContains": 1 }), "k: [on, a]\n", &["yaml11Boolean", "schemaContains"], &[])]
// A value that is a string in neither version keeps its error.
#[case::no_string_at_all(json!({ "anyOf": [{ "type": "string" }, { "type": "null" }] }), "k: 5\n", &["schemaType"], &["schemaType"])]
#[tokio::test]
async fn should_not_fail_a_tried_schema_for_the_yaml_1_1_warning(
    #[case] keywords: Value,
    #[case] body: &str,
    #[case] in_yaml_1_2: &[&str],
    #[case] in_yaml_1_1: &[&str],
) {
    let schema = json!({ "properties": { "k": keywords } });
    for (version, expected) in [("1.2", in_yaml_1_2), ("1.1", in_yaml_1_1)] {
        let settings = json!({ "yamlVersion": version, "flowStyle": "off" });
        let (service, _) = open_with(settings, &schema, body).await;
        assert_eq!(all_codes(&service), expected, "YAML {version}");
    }
}

#[tokio::test]
async fn should_say_that_two_schemas_of_a_one_of_take_a_yaml_1_2_string() {
    let schema = json!({ "properties": { "k": {
        "oneOf": [{ "type": "string" }, { "type": ["string", "null"] }]
    } } });
    let (service, _) = open_under(&schema, "k: on\n").await;

    let errors: Vec<_> = published(&service)
        .into_iter()
        .filter(|d| d.severity == Some(DiagnosticSeverity::ERROR))
        .map(|d| d.message)
        .collect();
    assert_eq!(
        errors,
        ["Value at k matches 2 of the 2 oneOf schemas (expected exactly 1)"]
    );
}

// ---- a quick fix serves the scalar at its diagnostic's exact range ----

/// Every quick fix the server offers over the whole document: the code of its
/// diagnostic, the text the diagnostic covers, its title, and the body with
/// its edit applied. The edit of each covers what its diagnostic covers.
async fn fixes_per_diagnostic(
    service: &mut LspService<Backend>,
    text: &str,
) -> Vec<(String, String, String, String)> {
    let response = send(
        service,
        code_action_request_at(2, DOC_URI, (0, 0), (1_000, 0)),
    )
    .await
    .expect("codeAction should return a response");
    let actions = response.result().expect("a result").as_array().cloned();
    let (_, body) = text
        .split_once('\n')
        .expect("the line that names the schema");
    actions
        .unwrap_or_default()
        .iter()
        .filter_map(|action| {
            let diagnostic = action.pointer("/diagnostics/0")?;
            let range = diagnostic.get("range").expect("a range");
            assert_eq!(
                action.pointer(&format!(
                    "/edit/changes/{}/0/range",
                    DOC_URI.replace('/', "~1")
                )),
                Some(range),
                "{action}"
            );
            let covered = &text[offset_of(text, &range["start"])..offset_of(text, &range["end"])];
            let (_, fixed_body) = apply_action(text, DOC_URI, action)
                .split_once('\n')
                .map(|(first, rest)| (first.to_string(), rest.to_string()))
                .expect("the line that names the schema");
            assert_ne!(fixed_body, body, "{action}");
            Some((
                diagnostic["code"].as_str().expect("a code").to_string(),
                covered.to_string(),
                action["title"].as_str().expect("a title").to_string(),
                fixed_body,
            ))
        })
        .collect()
}

fn fix(
    code: &str,
    covered: &str,
    title: &str,
    fixed_body: &str,
) -> (String, String, String, String) {
    (
        code.to_string(),
        covered.to_string(),
        title.to_string(),
        fixed_body.to_string(),
    )
}

// A scalar carries one version diagnostic: the warning of the schema stands
// without the hint, with its own fixes.
#[tokio::test]
async fn should_fix_each_of_two_values_on_a_line_that_the_schema_wants_as_strings() {
    let schema = json!({ "properties": { "a": { "items": { "type": "string" } } } });
    let (mut service, text) =
        open_with(json!({ "flowStyle": "off" }), &schema, "a: [yes, no]\n").await;

    assert_eq!(
        fixes_per_diagnostic(&mut service, &text).await,
        [
            fix(
                "schemaYaml11Boolean",
                "yes",
                "Quote value",
                "a: [\"yes\", no]\n"
            ),
            fix(
                "schemaYaml11Boolean",
                "yes",
                "Convert to boolean",
                "a: [true, no]\n"
            ),
            fix(
                "schemaYaml11Boolean",
                "no",
                "Quote value",
                "a: [yes, \"no\"]\n"
            ),
            fix(
                "schemaYaml11Boolean",
                "no",
                "Convert to boolean",
                "a: [yes, false]\n"
            ),
        ]
    );
}

#[tokio::test]
async fn should_fix_each_of_two_values_on_a_line_that_the_schema_wants_as_booleans() {
    let schema = json!({ "properties": { "a": { "items": { "type": "boolean" } } } });
    let (mut service, text) =
        open_with(json!({ "flowStyle": "off" }), &schema, "a: [yes, no]\n").await;

    assert_eq!(
        fixes_per_diagnostic(&mut service, &text).await,
        [
            fix(
                "schemaYaml11BooleanType",
                "yes",
                "Convert to boolean",
                "a: [true, no]\n"
            ),
            fix(
                "schemaYaml11BooleanType",
                "no",
                "Convert to boolean",
                "a: [yes, false]\n"
            ),
        ]
    );
}

// Columns count UTF-16 units for the client: the character before the values
// takes two.
#[tokio::test]
async fn should_fix_each_of_two_values_behind_a_character_outside_the_bmp() {
    let (mut service, text) =
        open_with(json!({ "flowStyle": "off" }), &json!({}), "😀: [yes, no]\n").await;

    assert_eq!(
        fixes_per_diagnostic(&mut service, &text).await,
        [
            fix("yaml11Boolean", "yes", "Quote value", "😀: [\"yes\", no]\n"),
            fix(
                "yaml11Boolean",
                "yes",
                "Convert to boolean",
                "😀: [true, no]\n"
            ),
            fix("yaml11Boolean", "no", "Quote value", "😀: [yes, \"no\"]\n"),
            fix(
                "yaml11Boolean",
                "no",
                "Convert to boolean",
                "😀: [yes, false]\n"
            ),
        ]
    );
}

#[tokio::test]
async fn should_fix_a_scalar_that_is_the_whole_document() {
    let (mut service, text) = open_under(&json!({ "type": "boolean" }), "yes\n").await;

    assert_eq!(
        fixes_per_diagnostic(&mut service, &text).await,
        [fix(
            "schemaYaml11BooleanType",
            "yes",
            "Convert to boolean",
            "true\n"
        ),]
    );
}

// A diagnostic on a key gets the fixes of a key, which rewrite the key and
// not the value beside it.  The key itself gets the hint and no warning of the
// schema.
#[tokio::test]
async fn should_fix_the_key_for_a_diagnostic_on_a_key() {
    let schema = json!({ "propertyNames": { "type": "string" } });
    let (mut service, text) = open_under(&schema, "on: yes\n").await;

    let on_the_key: Vec<_> = published(&service)
        .iter()
        .filter(|d| (d.range.start.character, d.range.end.character) == (0, 2))
        .map(|d| code(d).to_string())
        .collect();
    assert_eq!(on_the_key, ["yaml11Boolean"]);
    assert_eq!(
        fixes_per_diagnostic(&mut service, &text).await,
        [
            fix(
                "yaml11Boolean",
                "on",
                "Make the key text: \"on\"",
                "\"on\": yes\n"
            ),
            fix("yaml11Boolean", "yes", "Quote value", "on: \"yes\"\n"),
            fix("yaml11Boolean", "yes", "Convert to boolean", "on: true\n"),
        ]
    );
}

// ---- YAML in a string that the schema describes (`contentSchema`) ----

/// A schema whose key `e` holds YAML that `content` describes.
fn holding(content: &Value) -> Value {
    json!({ "properties": { "e": { "type": "string", "contentSchema": content } } })
}

// The content's `yes` has the line and column of the `yes` above it in the
// document. Its diagnostic stands on the string, so no fix for the value of
// `a` answers it.
#[tokio::test]
async fn should_offer_no_fix_of_another_value_for_a_diagnostic_about_content() {
    let schema = holding(&json!({ "properties": { "a": { "type": "string" } } }));
    let (mut service, text) = open_under(&schema, "a: yes\ne: \"\\na: yes\"\n").await;

    assert_eq!(
        fixes_per_diagnostic(&mut service, &text).await,
        [
            fix(
                "yaml11Boolean",
                "yes",
                "Quote value",
                "a: \"yes\"\ne: \"\\na: yes\"\n"
            ),
            fix(
                "yaml11Boolean",
                "yes",
                "Convert to boolean",
                "a: true\ne: \"\\na: yes\"\n"
            ),
        ]
    );
}

/// The byte offset in `text` of the position `at`, which counts code points
/// as the server does inside.
fn offset_of_stored(text: &str, at: tower_lsp::lsp_types::Position) -> usize {
    let line_start: usize = text
        .split_inclusive('\n')
        .take(at.line as usize)
        .map(str::len)
        .sum();
    let line = &text[line_start..];
    line_start
        + line
            .char_indices()
            .nth(at.character as usize)
            .map_or(line.len(), |(offset, _)| offset)
}

/// What the server holds for the document: the code, the text the diagnostic
/// covers, and the path its message names.
fn found_with_paths(service: &LspService<Backend>, text: &str) -> Vec<(String, String, String)> {
    published(service)
        .iter()
        .map(|d| {
            let covered =
                &text[offset_of_stored(text, d.range.start)..offset_of_stored(text, d.range.end)];
            let path = d
                .message
                .split_whitespace()
                .find(|word| word.starts_with("e.") || *word == "e")
                .unwrap_or_default();
            (code(d).to_string(), covered.to_string(), path.to_string())
        })
        .collect()
}

fn at(code: &str, covered: &str, path: &str) -> (String, String, String) {
    (code.to_string(), covered.to_string(), path.to_string())
}

// The key `a` of the content wants an integer. The line and column of the
// content's value lie elsewhere in the document than the string.
#[rstest]
#[case::double_quoted("x: 1\ne: \"a: b\"\n", "\"a: b\"")]
#[case::single_quoted("x: 1\ne: 'a: b'\n", "'a: b'")]
#[case::block_scalar("e: |\n  a: b\n  c: d\nz: 1\n", "|\n  a: b\n  c: d\n")]
#[case::crlf("x: 1\r\ne: \"a: b\"\r\nz: 1\r\n", "\"a: b\"")]
#[case::characters_outside_the_bmp("{\"😀\": 1, e: \"a: b😀\"}\n", "\"a: b😀\"")]
#[case::second_document("x: 1\n---\ne: \"a: b\"\n", "\"a: b\"")]
#[tokio::test]
async fn should_report_a_finding_about_embedded_content_on_the_string_that_holds_it(
    #[case] body: &str,
    #[case] holder: &str,
) {
    let schema = holding(&json!({ "properties": { "a": { "type": "integer" } } }));
    let (service, text) = open_with(json!({ "flowStyle": "off" }), &schema, body).await;

    assert_eq!(
        found_with_paths(&service, &text),
        [at("schemaType", holder, "e.(content).a")]
    );
}

#[tokio::test]
async fn should_report_a_finding_about_encoded_content_on_the_string_that_holds_it() {
    let schema = json!({ "properties": { "e": {
        "contentEncoding": "base64",
        "contentSchema": { "properties": { "a": { "type": "integer" } } }
    } } });
    // base64 of `a: b`
    let (service, text) = open_under(&schema, "x: 1\ne: YTogYg==\n").await;

    assert_eq!(
        found_with_paths(&service, &text),
        [at("schemaType", "YTogYg==", "e.(content).a")]
    );
}

// Of content in content, the string of the document holds both.
#[tokio::test]
async fn should_report_a_finding_about_content_in_content_on_the_outermost_string() {
    let schema = holding(&json!({ "properties": { "inner": {
        "type": "string",
        "contentSchema": { "properties": { "a": { "type": "integer" } } }
    } } }));
    let (service, text) = open_under(&schema, "x: 1\ne: \"inner: 'a: b'\"\n").await;

    assert_eq!(
        found_with_paths(&service, &text),
        [at(
            "schemaType",
            "\"inner: 'a: b'\"",
            "e.(content).inner.(content).a"
        )]
    );
}

// In a document, `0644` at a place for strings gets the error that explains
// the reading, once. In content each keyword reports its ordinary error, and
// two findings of one code are two diagnostics.
#[rstest]
#[case::two_values_of_one_code(
    json!({ "properties": { "a": { "type": "string" }, "b": { "type": "string" } } }),
    "e: \"a: 0644\\nb: 0755\"\n",
    &[("schemaType", "e.(content).a"), ("schemaType", "e.(content).b")]
)]
#[case::enum_and_const_of_one_value(
    json!({ "properties": { "a": { "enum": ["0644"], "const": "0644" } } }),
    "e: 'a: 0644'\n",
    &[("schemaEnum", "e.(content).a"), ("schemaConst", "e.(content).a")]
)]
#[case::boolean_of_yaml_1_1_where_a_boolean_is_wanted(
    json!({ "properties": { "a": { "type": "boolean" } } }),
    "e: 'a: yes'\n",
    &[("schemaType", "e.(content).a")]
)]
#[case::boolean_of_yaml_1_1_where_a_string_is_wanted(
    json!({ "properties": { "a": { "type": "string" } } }),
    "e: 'a: yes'\n",
    &[]
)]
#[case::number_of_yaml_1_1_where_a_number_is_wanted(
    json!({ "properties": { "a": { "type": "number" } } }),
    "e: 'a: 1_000'\n",
    &[("schemaType", "e.(content).a")]
)]
#[case::content_in_content(
    json!({ "properties": { "inner": { "contentSchema": { "properties": { "a": { "type": "string" } } } } } }),
    "e: \"inner: 'a: 0644'\"\n",
    &[("schemaType", "e.(content).inner.(content).a")]
)]
#[tokio::test]
async fn should_report_no_diagnostic_about_a_yaml_version_for_embedded_content(
    #[case] content: Value,
    #[case] body: &str,
    #[case] expected: &[(&str, &str)],
) {
    let (service, text) = open_under(&holding(&content), body).await;

    let found: Vec<_> = found_with_paths(&service, &text)
        .into_iter()
        .map(|(code, _, path)| (code, path))
        .collect();
    let expected: Vec<_> = expected
        .iter()
        .map(|(code, path)| ((*code).to_string(), (*path).to_string()))
        .collect();
    assert_eq!(found, expected);
}

// A schema that is only tried on a value of the content fails where the value
// is invalid, as in a document: `yes` is a string in YAML 1.2.
#[rstest]
#[case::any_of(json!({ "anyOf": [{ "type": "boolean" }, { "type": "null" }] }), &["schemaType"])]
#[case::not(json!({ "not": { "type": "boolean" } }), &[])]
#[case::not_a_string(json!({ "not": { "type": "string" } }), &["schemaNot"])]
#[case::if_then(json!({ "if": { "enum": [true] }, "then": false, "else": { "maxLength": 1 } }), &["schemaMaxLength"])]
#[case::enum_of_booleans(json!({ "enum": [true, false] }), &["schemaEnum"])]
#[case::const_boolean(json!({ "const": true }), &["schemaConst"])]
#[tokio::test]
async fn should_fail_a_schema_tried_on_embedded_content_as_on_a_document(
    #[case] content: Value,
    #[case] expected: &[&str],
) {
    let (service, _) = open_under(&holding(&content), "e: \"yes\"\n").await;

    assert_eq!(all_codes(&service), expected);
}

// The string is plain, so the schema's warning about it stands, with its
// fixes; the finding about the content has none and drops nothing.
#[tokio::test]
async fn should_keep_the_fixes_of_a_plain_string_that_holds_content() {
    let schema = holding(&json!({ "type": "boolean" }));
    let (mut service, text) = open_under(&schema, "e: yes\n").await;

    assert_eq!(
        found_with_paths(&service, &text),
        [
            at("schemaYaml11Boolean", "yes", "e"),
            at("schemaType", "yes", "e.(content)"),
        ]
    );
    assert_eq!(
        fixes_per_diagnostic(&mut service, &text).await,
        [
            fix("schemaYaml11Boolean", "yes", "Quote value", "e: \"yes\"\n"),
            fix(
                "schemaYaml11Boolean",
                "yes",
                "Convert to boolean",
                "e: true\n"
            ),
        ]
    );
}

// A comment above the line where the string starts switches off a finding
// about its content, by the code of the finding.
#[rstest]
#[case::no_comment("", &["schemaType"])]
#[case::its_code("# rlsp-yaml-disable-next-line schemaType\n", &[])]
#[case::another_code("# rlsp-yaml-disable-next-line schemaEnum\n", &["schemaType"])]
#[tokio::test]
async fn should_switch_off_a_finding_about_embedded_content_above_its_string(
    #[case] comment: &str,
    #[case] expected: &[&str],
) {
    let schema = holding(&json!({ "properties": { "a": { "type": "integer" } } }));
    let (service, _) = open_under(&schema, &format!("x: 1\n{comment}e: |\n  a: b\n")).await;

    assert_eq!(all_codes(&service), expected);
}

// ---- one version diagnostic per scalar ----

/// Everything published, as line, column and code, in the published order.
fn found_at(service: &LspService<Backend>) -> Vec<(u32, u32, String)> {
    published(service)
        .iter()
        .map(|d| {
            (
                d.range.start.line,
                d.range.start.character,
                code(d).to_string(),
            )
        })
        .collect()
}

/// The code and title of every quick fix offered over the whole document.
async fn fix_titles(service: &mut LspService<Backend>, text: &str) -> Vec<(String, String)> {
    fixes_per_diagnostic(service, text)
        .await
        .into_iter()
        .map(|(code, _, title, _)| (code, title))
        .collect()
}

fn titled(code: &str, title: &str) -> (String, String) {
    (code.to_string(), title.to_string())
}

// Rule 5 of "The Type of a Scalar": the explained error stands before the
// warning of the schema, and the warning before the hint.  The fixes of the
// hint go with it: beside an explained error those that only the hint offers
// would not satisfy the schema.
#[rstest]
#[case::a_leading_zero_number_at_a_string_site(
    json!({ "properties": { "k": { "type": "string" } } }),
    "k: 0755\n",
    vec![titled("schemaUnquotedString", "Quote as string")]
)]
#[case::a_leading_zero_number_as_a_key_under_property_names(
    json!({ "propertyNames": { "type": "string" } }),
    "0755: 1\n",
    vec![titled("schemaUnquotedString", "Quote as string")]
)]
#[case::a_number_of_yaml_1_2_only_at_a_string_site(
    json!({ "properties": { "k": { "type": "string" } } }),
    "k: 0o17\n",
    vec![titled("schemaUnquotedString", "Quote as string")]
)]
#[case::a_boolean_of_yaml_1_1_at_a_boolean_site(
    json!({ "properties": { "k": { "type": "boolean" } } }),
    "k: yes\n",
    vec![titled("schemaYaml11BooleanType", "Convert to boolean")]
)]
#[case::a_number_of_yaml_1_1_at_a_number_site(
    json!({ "properties": { "k": { "type": "number" } } }),
    "k: 1_000\n",
    vec![titled("schemaYaml11NumberType", "Write as 1000")]
)]
#[case::a_boolean_of_yaml_1_1_at_a_string_site(
    json!({ "properties": { "k": { "type": "string" } } }),
    "k: yes\n",
    vec![
        titled("schemaYaml11Boolean", "Quote value"),
        titled("schemaYaml11Boolean", "Convert to boolean"),
    ]
)]
#[tokio::test]
async fn should_report_one_version_diagnostic_on_a_scalar_with_its_fixes(
    #[case] schema: Value,
    #[case] body: &str,
    #[case] fixes: Vec<(String, String)>,
) {
    let (mut service, text) = open_under(&schema, body).await;

    let expected_code = fixes.first().map(|(code, _)| code.clone());
    assert_eq!(all_codes(&service), Vec::from_iter(expected_code));
    assert_eq!(fix_titles(&mut service, &text).await, fixes);
}

// One schema allows a string where another keyword at the same place wants a
// boolean: the explained error stands alone.
#[rstest]
#[case::an_enum_beside_the_type(json!({ "properties": { "k": {
    "type": ["string", "boolean"], "enum": [true, false]
} } }))]
#[case::a_branch_of_all_of(json!({
    "properties": { "k": { "type": ["string", "boolean"] } },
    "allOf": [{ "properties": { "k": { "type": "boolean" } } }]
}))]
#[case::a_then(json!({
    "properties": { "k": { "type": ["string", "boolean"] } },
    "if": {}, "then": { "properties": { "k": { "enum": [true] } } }
}))]
#[tokio::test]
async fn should_report_the_explained_error_alone_where_another_keyword_allows_a_string(
    #[case] schema: Value,
) {
    let (service, _) = open_under(&schema, "k: yes\n").await;

    assert_eq!(
        found_at(&service),
        [(1, 3, "schemaYaml11BooleanType".to_string())]
    );
}

// Three schemas type one place as a string.
#[tokio::test]
async fn should_warn_once_about_a_scalar_that_several_schemas_want_as_a_string() {
    let text_k = json!({ "properties": { "k": { "type": "string" } } });
    let schema = json!({
        "properties": { "k": { "type": "string" } },
        "allOf": [text_k.clone()],
        "if": {}, "then": text_k
    });
    let (service, _) = open_under(&schema, "k: yes\n").await;

    assert_eq!(
        found_at(&service),
        [(1, 3, "schemaYaml11Boolean".to_string())]
    );
}

// A composition that fails as a whole reports the ordinary error, which
// explains nothing about the versions: the hint stays.
#[tokio::test]
async fn should_keep_the_hint_beside_the_ordinary_error_of_a_composition() {
    let schema = json!({ "properties": { "k": {
        "anyOf": [{ "type": "boolean" }, { "type": "null" }]
    } } });
    let (service, _) = open_under(&schema, "k: yes\n").await;

    assert_eq!(
        found_at(&service),
        [
            (1, 3, "yaml11Boolean".to_string()),
            (1, 3, "schemaType".to_string()),
        ]
    );
}

// A suppressed diagnostic drops nothing: the next one in rank stands.
#[rstest]
#[case::nothing("", &["schemaYaml11BooleanType"])]
#[case::the_error("schemaYaml11BooleanType", &["schemaYaml11Boolean"])]
#[case::the_error_and_the_warning("schemaYaml11BooleanType, schemaYaml11Boolean", &["yaml11Boolean"])]
#[case::the_warning_and_the_hint("schemaYaml11Boolean, yaml11Boolean", &["schemaYaml11BooleanType"])]
#[case::all_three("schemaYaml11BooleanType, schemaYaml11Boolean, yaml11Boolean", &[])]
#[tokio::test]
async fn should_let_the_next_version_diagnostic_stand_beside_a_suppressed_one(
    #[case] suppressed: &str,
    #[case] expected: &[&str],
    #[values("# rlsp-yaml-disable-next-line", "# rlsp-yaml-disable-file")] comment: &str,
) {
    let schema = json!({ "properties": { "k": {
        "type": ["string", "boolean"], "enum": [true, false]
    } } });
    let comment = if suppressed.is_empty() {
        String::new()
    } else {
        format!("{comment} {suppressed}\n")
    };
    let (service, _) = open_under(&schema, &format!("{comment}k: yes\n")).await;

    assert_eq!(all_codes(&service), expected);
}

// Only a diagnostic on the same scalar drops a hint.
#[rstest]
#[case::two_scalars_on_one_line(
    json!({ "properties": { "a": { "type": "string" } } }),
    "{a: yes, b: yes}\n",
    vec![(1, 12, "yaml11Boolean"), (1, 4, "schemaYaml11Boolean")]
)]
#[case::a_key_and_its_value(
    json!({ "additionalProperties": { "type": "string" } }),
    "on: yes\n",
    vec![(1, 0, "yaml11Boolean"), (1, 4, "schemaYaml11Boolean")]
)]
#[case::the_same_columns_in_two_documents(
    json!({ "properties": { "a": { "type": "string" } } }),
    "a: yes\n---\nb: yes\n",
    vec![(3, 3, "yaml11Boolean"), (1, 3, "schemaYaml11Boolean")]
)]
#[tokio::test]
async fn should_keep_the_hint_of_a_neighbour_of_a_scalar_the_schema_reports(
    #[case] schema: Value,
    #[case] body: &str,
    #[case] expected: Vec<(u32, u32, &str)>,
) {
    let (service, _) = open_with(json!({ "flowStyle": "off" }), &schema, body).await;

    let expected: Vec<_> = expected
        .into_iter()
        .map(|(line, column, code)| (line, column, code.to_string()))
        .collect();
    assert_eq!(found_at(&service), expected);
}

// The finding about the node an alias key refers to stands on the alias, with
// an ordinary code: it drops no hint, and the anchored scalar keeps its own.
#[tokio::test]
async fn should_keep_the_hint_of_a_scalar_that_an_alias_key_refers_to() {
    let schema = json!({ "propertyNames": { "enum": ["x", "v"] } });
    let (service, _) = open_under(&schema, "x: &a yes\n*a : 1\n").await;

    assert_eq!(
        found_at(&service),
        [
            (1, 6, "yaml11Boolean".to_string()),
            (2, 0, "schemaEnum".to_string()),
        ]
    );
}
