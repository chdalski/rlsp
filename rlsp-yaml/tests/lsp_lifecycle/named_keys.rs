// SPDX-License-Identifier: MIT
//! A mapping key that the schema of its file names at its place gets no hint
//! about YAML 1.1: the schema says what was meant.  Every other key keeps its
//! hint, and so does every value.
use rstest::rstest;
use serde_json::{Value, json};
use tower_lsp::LspService;
use tower_lsp::lsp_types::{Diagnostic, NumberOrString};

use rlsp_yaml::server::Backend;

use super::configuration::did_change_configuration_notification;
use super::fake_proxy::{FakeProxy, Reply};
use super::helpers::*;

const DOC_URI: &str = "file:///test/named-keys.yaml";
const SCHEMA_URL: &str = "https://example.com/named-keys.json";

fn code(diagnostic: &Diagnostic) -> &str {
    match &diagnostic.code {
        Some(NumberOrString::String(code)) => code,
        _ => "",
    }
}

fn is_hint(diagnostic: &Diagnostic) -> bool {
    matches!(
        code(diagnostic),
        "yaml11Boolean" | "yaml11Octal" | "yaml11Number"
    )
}

/// The hints the server holds for [`DOC_URI`] as `(line, character, code)`.
fn hints(service: &LspService<Backend>) -> Vec<(u32, u32, String)> {
    service
        .inner()
        .get_diagnostics(DOC_URI)
        .expect("diagnostics should exist")
        .iter()
        .filter(|d| is_hint(d))
        .map(|d| {
            (
                d.range.start.line,
                d.range.start.character,
                code(d).to_string(),
            )
        })
        .collect()
}

/// A server with `options` that knows `schema` at [`SCHEMA_URL`].
async fn server_with(options: Value, schema: &Value) -> LspService<Backend> {
    let (service, _log) = start_server(options).await;
    service.inner().seed_schema_cache(
        SCHEMA_URL,
        rlsp_yaml::schema::parse_schema(schema).expect("test schema"),
    );
    service
}

/// The hints of `text` under `schema`, with the default settings.  The first
/// line of `text` is line 0: the line that names the schema comes last.
async fn hints_under(schema: &Value, text: &str) -> Vec<(u32, u32, String)> {
    let mut service = server_with(json!({}), schema).await;
    let text = format!("{text}# yaml-language-server: $schema={SCHEMA_URL}\n");
    send(&mut service, did_open_notification(DOC_URI, &text)).await;
    hints(&service)
}

fn hint(line: u32, character: u32, code: &str) -> (u32, u32, String) {
    (line, character, code.to_string())
}

/// Names `on`, `0755` and `1_000` at the root and under `list`, and `deep`
/// without them.
fn naming_schema() -> Value {
    let named = json!({ "on": {}, "0755": {}, "1_000": {} });
    json!({
        "properties": {
            "on": {}, "0755": {}, "1_000": {},
            "deep": { "properties": { "other": {} } },
            "list": { "items": { "properties": named } }
        }
    })
}

// ---- a named key ----

// The case of GitHub issue 125: a workflow's `on:` under a schema that names it.
#[tokio::test]
async fn a_workflow_gets_no_hint_on_the_key_its_schema_names() {
    let mut schema = workflow_schema();
    schema["properties"]["on"] = json!({ "description": "Trigger docs" });

    let found = hints_under(
        &schema,
        "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n",
    )
    .await;

    assert_eq!(found, []);
}

#[rstest]
#[case::at_the_root("on: 1\n0755: 2\n1_000: 3\n")]
#[case::in_an_item("list:\n  - on: 1\n    0755: 2\n    1_000: 3\n")]
#[case::in_a_flow_mapping("list: [{on: 1, 0755: 2}, {1_000: 3}]\n")]
#[tokio::test]
async fn a_key_the_schema_names_at_its_place_gets_no_hint(#[case] text: &str) {
    assert_eq!(hints_under(&naming_schema(), text).await, []);
}

#[tokio::test]
async fn the_same_keys_keep_their_hints_where_the_schema_does_not_name_them() {
    let found = hints_under(&naming_schema(), "deep:\n  on: 1\n  0755: 2\n  1_000: 3\n").await;

    assert_eq!(
        found,
        [
            hint(1, 2, "yaml11Boolean"),
            hint(2, 2, "yaml11Octal"),
            hint(3, 2, "yaml11Number")
        ]
    );
}

#[tokio::test]
async fn a_value_keeps_its_hint_under_a_named_key() {
    let found = hints_under(&naming_schema(), "on: yes\n0755: 0644\n1_000: 2_000\n").await;

    assert_eq!(
        found,
        [
            hint(0, 4, "yaml11Boolean"),
            hint(1, 6, "yaml11Octal"),
            hint(2, 7, "yaml11Number")
        ]
    );
}

#[tokio::test]
async fn every_document_of_a_file_is_judged_by_the_schema_of_the_file() {
    let found = hints_under(&naming_schema(), "on: 1\n---\non: 2\ndeep:\n  on: 3\n").await;

    assert_eq!(found, [hint(4, 2, "yaml11Boolean")]);
}

#[tokio::test]
async fn a_kubernetes_manifest_is_judged_by_the_schema_found_for_its_kind() {
    let (mut service, _log) = start_server(json!({})).await;
    service.inner().seed_schema_cache(
        "https://raw.githubusercontent.com/yannh/kubernetes-json-schema/master/master-standalone-strict/pod-v1.json",
        rlsp_yaml::schema::parse_schema(&json!({
            "properties": { "apiVersion": {}, "kind": {}, "on": {}, "spec": {} }
        }))
        .expect("test schema"),
    );

    let text = "apiVersion: v1\nkind: Pod\non: 1\nspec:\n  on: 2\n";
    send(&mut service, did_open_notification(DOC_URI, text)).await;

    assert_eq!(hints(&service), [hint(4, 2, "yaml11Boolean")]);
}

// ---- a key that is not named ----

#[rstest]
#[case::by_a_pattern_only(json!({"patternProperties": {"^o": {}}}))]
#[case::by_additional_properties_only(json!({"additionalProperties": {}}))]
#[case::in_a_condition_only(json!({
    "if": {"properties": {"on": {}}},
    "then": {"properties": {"on": {}}},
    "else": {"properties": {"on": {}}}
}))]
#[case::in_dependent_schemas_only(json!({
    "properties": {"x": {}},
    "dependentSchemas": {"x": {"properties": {"on": {}}}}
}))]
#[case::in_dependencies_only(json!({
    "properties": {"x": {}},
    "dependencies": {"x": {"properties": {"on": {}}}}
}))]
// JSON Schema 2020-12 lets keywords stand beside `$ref`; the server ignores
// them there (feature log, "A Key the Schema Names Gets No Hint").
#[case::beside_a_reference_only(json!({
    "$ref": "#/definitions/other",
    "properties": {"on": {}},
    "definitions": {"other": {"properties": {"x": {}}}}
}))]
#[case::with_the_schema_false(json!({"properties": {"on": false}}))]
#[case::with_a_reference_to_the_schema_false(json!({
    "properties": {"on": {"$ref": "#/definitions/never"}},
    "definitions": {"never": false}
}))]
#[tokio::test]
async fn a_key_that_no_properties_entry_names_keeps_its_hint(#[case] schema: Value) {
    let found = hints_under(&schema, "x: 1\non: 2\n").await;

    assert_eq!(found, [hint(1, 0, "yaml11Boolean")]);
}

// Completion takes the first branch that knows `job`; the key is judged the
// same way.
#[tokio::test]
async fn a_key_named_only_in_a_branch_of_an_ancestor_that_completion_does_not_take_keeps_its_hint()
{
    let schema = json!({ "anyOf": [
        { "properties": { "job": { "properties": { "other": {} } } } },
        { "properties": { "job": { "properties": { "on": {} } } } }
    ] });

    let found = hints_under(&schema, "job:\n  on: 1\n").await;

    assert_eq!(found, [hint(1, 2, "yaml11Boolean")]);
}

// A schema cannot name a key that is a collection, and an alias key has no
// name: no schema says what was meant in or below such a key.
#[rstest]
#[case::in_the_value_of_a_key_that_is_a_sequence("? [k]\n: {on: 1}\n", hint(1, 3, "yaml11Boolean"))]
#[case::in_the_value_of_a_key_that_is_a_mapping(
    "? {k: v}\n: {on: 1}\n",
    hint(1, 3, "yaml11Boolean")
)]
#[case::inside_a_key_that_is_a_mapping("? {on: 1}\n: v\n", hint(0, 3, "yaml11Boolean"))]
#[case::in_the_value_of_an_alias_key("a: &a k\n*a : {on: 1}\n", hint(1, 6, "yaml11Boolean"))]
#[case::below_a_sequence_in_such_a_value("? [k]\n: [{on: 1}]\n", hint(1, 4, "yaml11Boolean"))]
#[tokio::test]
async fn a_key_in_or_below_a_key_without_a_name_keeps_its_hint(
    #[case] text: &str,
    #[case] expected: (u32, u32, String),
) {
    // Names `on` wherever a path could lead, also through the name of the
    // anchor.
    let schema = json!({
        "definitions": { "any": {
            "properties": {
                "on": {},
                "a": { "$ref": "#/definitions/any" },
                "k": { "$ref": "#/definitions/any" }
            },
            "additionalProperties": { "$ref": "#/definitions/any" },
            "items": { "$ref": "#/definitions/any" }
        } },
        "$ref": "#/definitions/any"
    });

    assert_eq!(hints_under(&schema, text).await, [expected]);
}

// ---- aliases and merge keys ----

// `on` is written under `base`, and merged into `use`.
#[rstest]
#[case::named_where_it_is_written(
    json!({"properties": {"base": {"properties": {"on": {}}}, "use": {}}}),
    vec![]
)]
#[case::named_where_it_is_merged_in(
    json!({"properties": {"base": {}, "use": {"properties": {"on": {}}}}}),
    vec![hint(1, 2, "yaml11Boolean")]
)]
#[tokio::test]
async fn a_merged_key_is_judged_where_it_is_written(
    #[case] schema: Value,
    #[case] expected: Vec<(u32, u32, String)>,
) {
    let found = hints_under(&schema, "base: &b\n  on: 1\nuse:\n  <<: *b\n").await;

    assert_eq!(found, expected);
}

#[tokio::test]
async fn a_mapping_used_through_an_alias_is_judged_where_it_is_written() {
    let schema = json!({ "properties": {
        "base": {},
        "use": { "properties": { "on": {} } }
    } });

    let found = hints_under(&schema, "base: &b\n  on: 1\nuse: *b\n").await;

    assert_eq!(found, [hint(1, 2, "yaml11Boolean")]);
}

// ---- no schema ----

#[tokio::test]
async fn a_key_keeps_its_hint_when_no_schema_applies() {
    let (mut service, _log) = start_server(json!({ "schemaStore": false })).await;

    send(&mut service, did_open_notification(DOC_URI, "on: 1\n")).await;

    assert_eq!(hints(&service), [hint(0, 0, "yaml11Boolean")]);
}

#[tokio::test]
async fn a_key_keeps_its_hint_when_the_fetch_of_the_schema_failed() {
    let proxy = FakeProxy::start(Reply::not_found());
    let (mut service, _log) = start_server(json!({ "httpProxy": proxy.url() })).await;

    let text = "on: 1\n# yaml-language-server: $schema=http://schema.invalid/named-keys.json\n";
    send(&mut service, did_open_notification(DOC_URI, text)).await;

    assert_eq!(hints(&service), [hint(0, 0, "yaml11Boolean")]);
}

// The schema of an earlier state of the document names nothing any more.
#[rstest]
#[case::the_schema_none("none")]
#[case::a_schema_that_cannot_be_fetched("http://schema.invalid/named-keys.json")]
#[case::a_url_that_is_not_permitted("ftp://schema.invalid/named-keys.json")]
#[tokio::test]
async fn the_hint_returns_when_the_document_names_another_schema(#[case] other: &str) {
    let proxy = FakeProxy::start(Reply::not_found());
    let mut service = server_with(json!({ "httpProxy": proxy.url() }), &naming_schema()).await;
    let named = format!("on: 1\n# yaml-language-server: $schema={SCHEMA_URL}\n");
    send(&mut service, did_open_notification(DOC_URI, &named)).await;
    assert_eq!(hints(&service), []);

    let changed = format!("on: 1\n# yaml-language-server: $schema={other}\n");
    send(&mut service, did_change_notification(DOC_URI, &changed, 2)).await;

    assert_eq!(hints(&service), [hint(0, 0, "yaml11Boolean")]);
}

// ---- the setting ----

#[rstest]
#[case::off(json!({"yaml11KeysFollowSchema": false}), vec![hint(0, 0, "yaml11Boolean")])]
#[case::on(json!({"yaml11KeysFollowSchema": true}), vec![])]
// A value of the wrong type is reported and the default stays.
#[case::a_text(json!({"yaml11KeysFollowSchema": "false"}), vec![])]
#[case::a_number(json!({"yaml11KeysFollowSchema": 0}), vec![])]
#[tokio::test]
async fn the_setting_brings_the_hint_on_a_named_key_back(
    #[case] options: Value,
    #[case] expected: Vec<(u32, u32, String)>,
) {
    let mut service = server_with(options, &naming_schema()).await;

    let text = format!("on: 1\n# yaml-language-server: $schema={SCHEMA_URL}\n");
    send(&mut service, did_open_notification(DOC_URI, &text)).await;

    assert_eq!(hints(&service), expected);
}

#[tokio::test]
async fn a_change_of_the_setting_takes_effect_with_the_next_change_of_the_document() {
    let mut service = server_with(json!({}), &naming_schema()).await;
    let text = format!("on: 1\n# yaml-language-server: $schema={SCHEMA_URL}\n");
    send(&mut service, did_open_notification(DOC_URI, &text)).await;

    let off = json!({ "yaml11KeysFollowSchema": false });
    send(&mut service, did_change_configuration_notification(&off)).await;
    let before_the_change = hints(&service);
    send(&mut service, did_change_notification(DOC_URI, &text, 2)).await;

    assert_eq!(before_the_change, []);
    assert_eq!(hints(&service), [hint(0, 0, "yaml11Boolean")]);
}

// ---- the other mode ----

#[rstest]
#[case::with_the_default(json!({}))]
#[case::with_the_setting_off(json!({"yaml11KeysFollowSchema": false}))]
#[tokio::test]
async fn a_document_read_as_yaml_1_1_gets_no_hint_either_way(#[case] options: Value) {
    let mut service = server_with(options, &naming_schema()).await;

    let text = format!(
        "on: 1\ndeep:\n  on: yes\n# yaml-language-server: $schema={SCHEMA_URL}\n\
         # yaml-language-server: $yamlVersion=1.1\n"
    );
    send(&mut service, did_open_notification(DOC_URI, &text)).await;

    assert_eq!(hints(&service), []);
}

// ---- the order of the diagnostics ----

#[tokio::test]
async fn the_hints_stand_before_the_diagnostics_of_the_schema() {
    let schema = json!({ "properties": { "n": { "type": "integer" } } });
    let mut service = server_with(json!({}), &schema).await;

    let text = format!("n: x\nyes: 1\n# yaml-language-server: $schema={SCHEMA_URL}\n");
    send(&mut service, did_open_notification(DOC_URI, &text)).await;

    let codes: Vec<String> = service
        .inner()
        .get_diagnostics(DOC_URI)
        .expect("diagnostics should exist")
        .iter()
        .map(|d| code(d).to_string())
        .collect();
    assert_eq!(codes, ["yaml11Boolean", "schemaType"]);
}

// ---- the step allowance of the path resolution ----

/// A schema whose second pass for the path to `m` costs `branches + 1` steps:
/// one for each branch, none in a branch, and one for the schema that
/// `additionalProperties` gives `m`, which names `on`.
fn costing(branches: usize) -> Value {
    json!({
        "anyOf": vec![json!({}); branches],
        "additionalProperties": { "properties": { "on": {} } }
    })
}

/// `KEY_FALLBACK_STEP_ALLOWANCE` in `src/schema/path.rs`.
const STEP_ALLOWANCE: usize = 100_000;

#[rstest]
#[case::one_below(STEP_ALLOWANCE - 2, vec![])]
#[case::at_the_allowance(STEP_ALLOWANCE - 1, vec![])]
#[case::one_above(STEP_ALLOWANCE, vec![hint(1, 2, "yaml11Boolean")])]
#[tokio::test]
async fn a_key_keeps_its_hint_when_the_path_to_its_mapping_is_not_resolved_within_the_allowance(
    #[case] branches: usize,
    #[case] expected: Vec<(u32, u32, String)>,
) {
    let found = hints_under(&costing(branches), "m:\n  on: 1\n").await;

    assert_eq!(found, expected);
}

// ---- the step budget of one file ----

// The schema of the items has 1,561 branches, and the last one names `on`.
// The lookups for one item cost 3,125 steps: one for its place in the path,
// one for the schema of the items, and for the walk that asks for `on` one
// and twice the branches.  So 320 items use the budget up exactly.  The
// line that names the schema comes first here: a modeline is read only at the
// head of a file.
#[rstest]
#[case::below_the_budget(319, vec![])]
#[case::at_the_budget(320, vec![])]
#[case::one_item_above_the_budget(321, vec![321])]
#[case::every_later_key_keeps_its_hint(340, (321..=340).collect())]
#[tokio::test]
async fn the_lookups_of_a_file_end_at_its_step_budget(
    #[case] items: usize,
    #[case] expected: Vec<u32>,
) {
    let mut branches = vec![json!({}); 1_560];
    branches.push(json!({ "properties": { "on": {} } }));
    let schema = json!({ "items": { "anyOf": branches } });
    let mut service = server_with(json!({}), &schema).await;
    let text = format!(
        "# yaml-language-server: $schema={SCHEMA_URL}\n{}",
        "- on: 1\n".repeat(items)
    );

    send(&mut service, did_open_notification(DOC_URI, &text)).await;

    let lines: Vec<u32> = hints(&service).iter().map(|(line, _, _)| *line).collect();
    assert_eq!(lines, expected);
}
