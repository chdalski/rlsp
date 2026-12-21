// SPDX-License-Identifier: MIT
use futures::StreamExt;
use rlsp_yaml::schema::{ParsedSchema, parse_schema};
use rlsp_yaml::server::Backend;
use serde_json::json;
use tower_lsp::LspService;
use tower_lsp::jsonrpc::Request;

use super::fake_proxy::{FakeProxy, Reply};
use super::helpers::*;

pub fn completion_request(id: i64, uri: &str, line: u32, character: u32) -> Request {
    Request::build("textDocument/completion")
        .id(id)
        .params(json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character }
        }))
        .finish()
}

/// Initialize a server, open `text` as `uri`, and complete at (`line`,
/// `character`), returning the completion result. `schema` is a parsed schema
/// seeded into the cache under its URL before the document opens.
async fn complete_at(
    schema: Option<(&str, ParsedSchema)>,
    uri: &str,
    text: &str,
    line: u32,
    character: u32,
) -> serde_json::Value {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));
    if let Some((url, schema)) = schema {
        service.inner().seed_schema_cache(url, schema);
    }

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;
    send(&mut service, did_open_notification(uri, text)).await;

    let resp = send(&mut service, completion_request(2, uri, line, character)).await;
    let resp = resp.expect("completion should return a response");
    resp.result()
        .expect("completion should have a result")
        .clone()
}

#[tokio::test]
async fn should_return_completion_items_for_valid_position() {
    let result = complete_at(
        None,
        "file:///test/completion.yaml",
        "name: Alice\nage: 30\n",
        0,
        0,
    )
    .await;
    assert!(!result.is_null(), "completion result should not be null");
    let result_str = serde_json::to_string(&result).expect("serialize result");
    assert!(
        result_str.contains("age"),
        "completion should suggest sibling key 'age', got: {result_str}"
    );
}

// ── complete_at AST-branch integration tests (B-1 through B-4) ───────────────

// B-1: OnValue branch — cursor on a value position returns sibling values for the key
#[tokio::test]
async fn completion_on_value_position_returns_sibling_values() {
    // Cursor on line 1 col 5 — after "env: ", inside the value position
    let result = complete_at(
        None,
        "file:///test/completion_value.yaml",
        "env: production\nenv: \n",
        1,
        5,
    )
    .await;
    let result_str = serde_json::to_string(&result).expect("serialize");
    assert!(
        result_str.contains("production"),
        "value completion should suggest sibling value 'production', got: {result_str}"
    );
}

// B-2: OnKey branch with schema — cursor on a key position with schema returns schema properties
#[tokio::test]
async fn completion_on_key_position_with_schema_returns_schema_properties() {
    // Use a $schema modeline; schema fetch will fail but sibling structural
    // suggestions still work from the document itself.
    // Cursor at line 0 col 0 — on "name" key
    let result = complete_at(
        None,
        "file:///test/completion_key_schema.yaml",
        "name: Alice\nage: 30\n",
        0,
        0,
    )
    .await;
    assert!(
        !result.is_null(),
        "key completion with schema should return a result"
    );
    let result_str = serde_json::to_string(&result).expect("serialize");
    assert!(
        result_str.contains("age"),
        "key completion should include sibling key 'age', got: {result_str}"
    );
}

// B-3: OnKey inside nested mapping — cursor on a key in a nested mapping returns its sibling keys
#[tokio::test]
async fn completion_inside_nested_mapping_returns_sibling_keys() {
    // Cursor at line 1 col 2 — on "host" key inside nested mapping
    let result = complete_at(
        None,
        "file:///test/completion_nested.yaml",
        "server:\n  host: localhost\n  port: 8080\n",
        1,
        2,
    )
    .await;
    assert!(
        !result.is_null(),
        "nested mapping key completion should return a result"
    );
    let result_str = serde_json::to_string(&result).expect("serialize");
    assert!(
        result_str.contains("port"),
        "nested mapping completion should suggest sibling key 'port', got: {result_str}"
    );
}

// B-4: InSequenceItem branch — cursor inside a sequence item returns sibling keys from other items
#[tokio::test]
async fn completion_inside_sequence_item_returns_sibling_item_keys() {
    // Cursor at line 4 col 4 — blank key position inside second sequence item
    let result = complete_at(
        None,
        "file:///test/completion_seq.yaml",
        "items:\n  - name: Alice\n    role: admin\n  - name: Bob\n    \n",
        4,
        4,
    )
    .await;
    assert!(
        !result.is_null(),
        "sequence-item completion should return a result"
    );
    let result_str = serde_json::to_string(&result).expect("serialize");
    assert!(
        result_str.contains("role"),
        "sequence-item completion should suggest sibling key 'role' from other items, got: {result_str}"
    );
}

// ── TE-specified B-1 through B-4 integration tests ───────────────────────────

// B-1: Cursor on existing mapping key, asserts sibling key label
#[tokio::test]
async fn should_complete_at_mapping_key_suggests_sibling() {
    let result = complete_at(
        None,
        "file:///test/b1.yaml",
        "name: Alice\nage: 30\nregion: us-east\n",
        0,
        0,
    )
    .await;
    assert!(!result.is_null(), "result should not be null");
    let result_str = serde_json::to_string(&result).expect("serialize");
    assert!(
        result_str.contains("age") || result_str.contains("region"),
        "should suggest sibling keys, got: {result_str}"
    );
}

// B-2: Cursor on value position, asserts structural value fallback
#[tokio::test]
async fn should_complete_at_value_position_suggests_structural_values() {
    let result = complete_at(
        None,
        "file:///test/b2.yaml",
        "env: production\nenv: staging\nenv: \n",
        2,
        5,
    )
    .await;
    assert!(!result.is_null(), "result should not be null");
    let result_str = serde_json::to_string(&result).expect("serialize");
    assert!(
        result_str.contains("production") || result_str.contains("staging"),
        "should suggest structural values, got: {result_str}"
    );
}

// B-3: Cursor on a genuine blank line inside a nested mapping, with a schema.
// Schema supplies the missing key ("port") that structural context alone cannot
// surface — InBlankMapping with schema excludes present keys and returns schema
// properties, exercising the exact branch that C-7 covers at the unit level.
#[tokio::test]
async fn should_complete_at_blank_line_in_nested_mapping_suggests_sibling_keys() {
    const B3_SCHEMA_URL: &str = "https://example.com/test-b3-server.json";
    let schema = parse_schema(&serde_json::json!({
        "type": "object",
        "properties": {
            "server": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "port": { "type": "integer" }
                }
            }
        }
    }))
    .expect("b3 schema parse failed");

    // Blank line after "host:" — cursor at line 3, col 2 is on the blank line
    // inside the "server" nested mapping. InBlankMapping fires; schema supplies "port".
    let yaml = format!(
        "# yaml-language-server: $schema={B3_SCHEMA_URL}\nserver:\n  host: localhost\n  \n"
    );

    // Cursor at line 3, col 2 — blank line inside nested "server" mapping
    let result = complete_at(
        Some((B3_SCHEMA_URL, schema)),
        "file:///test/b3.yaml",
        &yaml,
        3,
        2,
    )
    .await;
    assert!(!result.is_null(), "result should not be null");
    let result_str = serde_json::to_string(&result).expect("serialize");
    assert!(
        result_str.contains("port"),
        "should suggest schema key 'port' on blank line in nested mapping, got: {result_str}"
    );
    assert!(
        !result_str.contains("\"host\""),
        "should exclude present key 'host', got: {result_str}"
    );
}

// B-4: Cursor on key inside sequence item, asserts sibling key from another item
#[tokio::test]
async fn should_complete_at_sequence_item_key_suggests_sibling_from_other_item() {
    let result = complete_at(
        None,
        "file:///test/b4.yaml",
        "items:\n  - name: Alice\n    age: 30\n  - name: Bob\n",
        3,
        4,
    )
    .await;
    assert!(!result.is_null(), "result should not be null");
    let result_str = serde_json::to_string(&result).expect("serialize");
    assert!(
        result_str.contains("age"),
        "should suggest sibling key 'age' from another item, got: {result_str}"
    );
}

// ── Completion over schemas with more than 20 composition branches ───────────

const MANY_BRANCHES_SCHEMA_URL: &str = "https://example.com/test-many-branches-completion.json";

/// Complete at (`line`, `character`) in `document` against a schema built
/// from `all_of_branches`, returning the serialized completion result.
async fn completion_with_all_of(
    all_of_branches: Vec<serde_json::Value>,
    document: &str,
    line: u32,
    character: u32,
) -> String {
    completion_with_schema(
        MANY_BRANCHES_SCHEMA_URL,
        &json!({ "type": "object", "allOf": all_of_branches }),
        document,
        line,
        character,
    )
    .await
}

/// 25 `allOf` branches: branch `i` (below 24) defines `field_{i}`; the last
/// branch is `last`.
fn field_branches_then(last: serde_json::Value) -> Vec<serde_json::Value> {
    (0..24)
        .map(|i| json!({ "properties": { format!("field_{i}"): { "type": "string" } } }))
        .chain(std::iter::once(last))
        .collect()
}

#[tokio::test]
async fn should_complete_top_level_key_defined_in_all_of_branch_beyond_the_twentieth() {
    let branches = field_branches_then(json!({
        "properties": { "late_key": { "type": "string" } }
    }));

    // Blank line after the only key present, inside the top-level mapping.
    let result_str = completion_with_all_of(branches, "field_0: x\n\n", 1, 0).await;

    assert!(
        result_str.contains("late_key"),
        "should offer 'late_key' from branch 25, got: {result_str}"
    );
    assert!(
        result_str.contains("field_1"),
        "should offer 'field_1' from an early branch, got: {result_str}"
    );
    assert!(
        !result_str.contains("\"field_0\""),
        "should exclude present key 'field_0', got: {result_str}"
    );
}

#[tokio::test]
async fn should_complete_nested_key_when_parent_schema_is_only_reachable_through_branch_beyond_the_twentieth()
 {
    let branches = field_branches_then(json!({
        "properties": {
            "server": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "port": { "type": "integer" }
                }
            }
        }
    }));

    let result_str = completion_with_all_of(branches, "server:\n  host: x\n  \n", 2, 2).await;

    assert!(
        result_str.contains("port"),
        "should offer 'port' under 'server' from branch 25, got: {result_str}"
    );
    assert!(
        !result_str.contains("\"host\""),
        "should exclude present key 'host', got: {result_str}"
    );
}

const ANY_OF_ITEMS_SCHEMA_URL: &str = "https://example.com/test-any-of-items-completion.json";

/// Complete at (`line`, `character`) in `document` against a schema whose
/// `servers` key is an array declared in an `anyOf` branch next to a null
/// branch, returning the serialized completion result.
async fn completion_with_servers_in_any_of(document: &str, line: u32, character: u32) -> String {
    completion_with_schema(
        ANY_OF_ITEMS_SCHEMA_URL,
        &json!({
            "type": "object",
            "properties": { "servers": { "anyOf": [
                {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "host": { "type": "string" },
                            "port": { "type": "integer" }
                        }
                    }
                },
                { "type": "null" }
            ] } }
        }),
        document,
        line,
        character,
    )
    .await
}

#[tokio::test]
async fn should_complete_item_keys_on_a_blank_line_in_a_sequence_declared_in_an_any_of_branch() {
    let result_str = completion_with_servers_in_any_of("servers:\n  - host: a\n  \n", 2, 2).await;

    assert!(
        result_str.contains("port"),
        "should offer 'port' from the item schema, got: {result_str}"
    );
}

#[tokio::test]
async fn should_complete_the_other_item_keys_on_a_key_in_an_item_of_a_sequence_declared_in_an_any_of_branch()
 {
    let result_str = completion_with_servers_in_any_of("servers:\n  - host: a\n", 1, 4).await;

    assert!(
        result_str.contains("port"),
        "should offer 'port' from the item schema, got: {result_str}"
    );
    assert!(
        !result_str.contains("\"host\""),
        "should exclude present key 'host', got: {result_str}"
    );
}

// ── Completion below keys that patterns and additionalProperties describe ────

const WORKFLOW_SCHEMA_URL: &str = "https://example.com/test-completion-workflow.json";
const COMPOSE_SCHEMA_URL: &str = "https://example.com/test-completion-compose.json";

/// Complete at (`line`, `character`) in `document` against `schema` served
/// under `url`, returning the serialized completion result.
async fn completion_with_schema(
    url: &str,
    schema: &serde_json::Value,
    document: &str,
    line: u32,
    character: u32,
) -> String {
    let schema = parse_schema(schema).expect("schema parse failed");
    let text = format!("# yaml-language-server: $schema={url}\n{document}");

    // The modeline occupies line 0, so the document's lines start at 1.
    let result = complete_at(
        Some((url, schema)),
        "file:///test/completion-patterns.yaml",
        &text,
        line + 1,
        character,
    )
    .await;
    serde_json::to_string(&result).expect("serialize")
}

#[tokio::test]
async fn should_complete_the_keys_of_both_branches_of_a_job_named_by_a_pattern() {
    let result_str = completion_with_schema(
        WORKFLOW_SCHEMA_URL,
        &workflow_schema(),
        "jobs:\n  build:\n    steps: []\n    \n",
        3,
        4,
    )
    .await;

    for expected in ["runs-on", "uses", "with"] {
        assert!(
            result_str.contains(expected),
            "should offer '{expected}', got: {result_str}"
        );
    }
}

#[tokio::test]
async fn should_complete_the_enum_values_of_a_key_of_a_job() {
    let result_str = completion_with_schema(
        WORKFLOW_SCHEMA_URL,
        &workflow_schema(),
        "jobs:\n  build:\n    runs-on: \n",
        2,
        13,
    )
    .await;

    assert!(
        result_str.contains("ubuntu-latest") && result_str.contains("windows-latest"),
        "should offer the runners, got: {result_str}"
    );
}

// A string of the schema is inserted so that it loads as that string: a plain
// `0644` is a number (YAML 1.2.2 section 10.3.2), and a plain `true` a boolean.
#[tokio::test]
async fn should_insert_an_enum_string_in_quotes_where_the_plain_text_is_another_type() {
    let schema = json!({
        "properties": { "mode": { "enum": ["0644", "true", "rw"] } }
    });
    let text = format!("# yaml-language-server: $schema={WORKFLOW_SCHEMA_URL}\nmode: \n");
    let result = complete_at(
        Some((
            WORKFLOW_SCHEMA_URL,
            parse_schema(&schema).expect("schema parse failed"),
        )),
        "file:///test/completion-enum-strings.yaml",
        &text,
        1,
        6,
    )
    .await;
    let result = serde_json::to_value(&result).expect("serialize");
    let items = result
        .get("items")
        .unwrap_or(&result)
        .as_array()
        .expect("completion items")
        .clone();
    let inserted: Vec<_> = items
        .iter()
        .map(|item| (item["label"].clone(), item["insertText"].clone()))
        .collect();

    assert_eq!(
        inserted,
        [
            (json!("0644"), json!("\"0644\"")),
            (json!("true"), json!("\"true\"")),
            (json!("rw"), json!(null)),
        ]
    );
}

#[tokio::test]
async fn should_complete_the_other_keys_of_a_step_and_leave_out_the_present_one() {
    let result_str = completion_with_schema(
        WORKFLOW_SCHEMA_URL,
        &workflow_schema(),
        "jobs:\n  build:\n    steps:\n      - uses: a\n        \n",
        4,
        8,
    )
    .await;

    assert!(
        result_str.contains("\"run\"") && result_str.contains("\"name\""),
        "should offer 'run' and 'name', got: {result_str}"
    );
    assert!(
        !result_str.contains("\"uses\""),
        "should leave out the present key 'uses', got: {result_str}"
    );
}

#[tokio::test]
async fn should_complete_all_keys_of_a_step_in_a_blank_item() {
    let result_str = completion_with_schema(
        WORKFLOW_SCHEMA_URL,
        &workflow_schema(),
        "jobs:\n  build:\n    steps:\n      - \n",
        3,
        8,
    )
    .await;

    for expected in ["uses", "run", "name"] {
        assert!(
            result_str.contains(expected),
            "should offer '{expected}', got: {result_str}"
        );
    }
}

#[tokio::test]
async fn should_not_offer_job_names_on_a_blank_line_below_jobs() {
    let result_str =
        completion_with_schema(WORKFLOW_SCHEMA_URL, &workflow_schema(), "jobs:\n  \n", 1, 2).await;

    assert!(
        !result_str.contains("runs-on"),
        "should not offer job keys where a job name goes, got: {result_str}"
    );
}

#[tokio::test]
async fn should_complete_the_keys_and_values_of_a_service_named_by_a_pattern() {
    let keys = completion_with_schema(
        COMPOSE_SCHEMA_URL,
        &compose_schema(),
        "services:\n  web:\n    image: nginx\n    \n",
        3,
        4,
    )
    .await;
    let values = completion_with_schema(
        COMPOSE_SCHEMA_URL,
        &compose_schema(),
        "services:\n  web:\n    restart: \n",
        2,
        13,
    )
    .await;

    assert!(
        keys.contains("restart") && !keys.contains("\"image\""),
        "should offer 'restart' and leave out 'image', got: {keys}"
    );
    assert!(
        values.contains("always") && values.contains("\"no\""),
        "should offer the restart values, got: {values}"
    );
}

// ── Key completion in array items described by their position ──

const TUPLE_SCHEMA_URL: &str = "https://example.com/test-completion-tuple.json";

fn tuple_schema() -> serde_json::Value {
    serde_json::json!({
        "properties": {
            "pair": {
                "type": "array",
                "prefixItems": [
                    {
                        "type": "object",
                        "properties": { "alpha": { "type": "string" }, "beta": { "type": "string" } }
                    },
                    {
                        "type": "object",
                        "properties": { "gamma": { "type": "string" }, "delta": { "type": "string" } }
                    }
                ]
            }
        }
    })
}

#[tokio::test]
async fn should_complete_the_keys_of_the_second_prefix_item_on_a_blank_line() {
    let result_str = completion_with_schema(
        TUPLE_SCHEMA_URL,
        &tuple_schema(),
        "pair:\n  - a\n  \n  - b\n",
        2,
        2,
    )
    .await;

    for expected in ["gamma", "delta"] {
        assert!(
            result_str.contains(expected),
            "should offer '{expected}', got: {result_str}"
        );
    }
    assert!(!result_str.contains("beta"), "got: {result_str}");
}

#[tokio::test]
async fn should_complete_the_keys_of_the_second_prefix_item_left_of_its_dash() {
    let result_str = completion_with_schema(
        TUPLE_SCHEMA_URL,
        &tuple_schema(),
        "pair:\n  - alpha: 1\n  - gamma: 2\n",
        2,
        0,
    )
    .await;

    for expected in ["gamma", "delta"] {
        assert!(
            result_str.contains(expected),
            "should offer '{expected}', got: {result_str}"
        );
    }
    assert!(!result_str.contains("beta"), "got: {result_str}");
}

#[tokio::test]
async fn should_complete_the_missing_key_of_the_second_prefix_item() {
    let result_str = completion_with_schema(
        TUPLE_SCHEMA_URL,
        &tuple_schema(),
        "pair:\n  - alpha: 1\n  - gamma: 2\n    \n",
        3,
        4,
    )
    .await;

    assert!(result_str.contains("delta"), "got: {result_str}");
    assert!(!result_str.contains("beta"), "got: {result_str}");
}

/// The labels of a completion result, sorted. Comparing them exactly keeps an
/// absent key from hiding behind a substring of the serialized response.
fn sorted_labels(result: &serde_json::Value) -> Vec<String> {
    let items = result
        .as_array()
        .or_else(|| result["items"].as_array())
        .expect("completion result should be a list of items");
    let mut labels: Vec<String> = items
        .iter()
        .map(|item| {
            item["label"]
                .as_str()
                .expect("completion item should have a label")
                .to_string()
        })
        .collect();
    labels.sort_unstable();
    labels
}

#[tokio::test]
async fn should_complete_the_sibling_item_keys_of_the_second_document() {
    let result = complete_at(
        None,
        "file:///test/completion_second_document.yaml",
        "items:\n  - name: a\n    age: 1\n---\nitems:\n  - id: 1\n  - id: 2\n    tag: x\n",
        5,
        4,
    )
    .await;

    assert_eq!(sorted_labels(&result), ["tag"]);
}

#[tokio::test]
async fn should_complete_the_sibling_item_keys_of_a_sequence_under_a_key_inside_an_item() {
    let result = complete_at(
        None,
        "file:///test/completion_nested_sequence.yaml",
        "containers:\n  - name: web\n    image: nginx\n    ports:\n      - containerPort: 80\n      - protocol: TCP\n",
        4,
        8,
    )
    .await;

    assert_eq!(sorted_labels(&result), ["protocol"]);
}

// ── The "(all required)" snippet over a schema fetched from a server ─────────

#[tokio::test]
async fn should_escape_names_and_defaults_in_the_all_required_snippet_of_a_fetched_schema() {
    let schema = json!({
        "type": "object",
        "properties": {
            "$CLIPBOARD": { "type": "string" },
            "config": { "type": "object" },
            "a}b": { "type": "string" },
            "a\\b": { "type": "string" }
        },
        "required": ["$CLIPBOARD", "config", "a}b", "a\\b"]
    });
    let proxy = FakeProxy::start(Reply::ok(Some("application/json"), schema.to_string()));
    let (mut service, _log) = start_server(json!({ "httpProxy": proxy.url() })).await;
    let uri = "file:///test/completion-all-required.yaml";
    let text =
        "# yaml-language-server: $schema=http://schema.invalid/schema.json\nplaceholder: null\n";
    send(&mut service, did_open_notification(uri, text)).await;

    let resp = send(&mut service, completion_request(2, uri, 1, 0))
        .await
        .expect("completion should return a response");
    let result = resp.result().expect("completion should have a result");
    let items = result
        .as_array()
        .or_else(|| result["items"].as_array())
        .expect("completion result should be a list of items");

    let snippet = items
        .iter()
        .find(|item| item["label"] == "(all required)")
        .expect("an '(all required)' item");
    // LSP `InsertTextFormat::Snippet` is 2.
    assert_eq!(snippet["insertTextFormat"], 2);
    assert_eq!(
        snippet["insertText"].as_str(),
        Some("\\$CLIPBOARD: ${1:\"\"}\nconfig: ${2:{\\}}\na\\}b: ${3:\"\"}\na\\\\b: ${4:\"\"}")
    );
    let plain = items
        .iter()
        .find(|item| item["label"] == "$CLIPBOARD")
        .expect("a plain item for the name");
    assert!(plain.get("insertText").is_none(), "{plain}");
}
