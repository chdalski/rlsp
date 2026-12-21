// SPDX-License-Identifier: MIT
use std::fmt::Write as _;

use futures::StreamExt;
use rlsp_yaml::server::Backend;
use serde_json::json;
use tower_lsp::LspService;
use tower_lsp::jsonrpc::Request;

use super::helpers::*;

pub fn code_action_request(id: i64, uri: &str, start_line: u32, end_line: u32) -> Request {
    code_action_request_at(id, uri, (start_line, 0), (end_line, 0))
}

/// A code-action request for the range `start..end`, given as `(line, character)`.
pub fn code_action_request_at(id: i64, uri: &str, start: (u32, u32), end: (u32, u32)) -> Request {
    Request::build("textDocument/codeAction")
        .id(id)
        .params(json!({
            "textDocument": { "uri": uri },
            "range": {
                "start": { "line": start.0, "character": start.1 },
                "end":   { "line": end.0,   "character": end.1 }
            },
            "context": { "diagnostics": [] }
        }))
        .finish()
}

pub fn code_action_request_with_diagnostics(
    id: i64,
    uri: &str,
    start_line: u32,
    end_line: u32,
    diagnostics: &serde_json::Value,
) -> Request {
    Request::build("textDocument/codeAction")
        .id(id)
        .params(json!({
            "textDocument": { "uri": uri },
            "range": {
                "start": { "line": start_line, "character": 0 },
                "end":   { "line": end_line,   "character": 0 }
            },
            "context": { "diagnostics": diagnostics }
        }))
        .finish()
}

#[tokio::test]
async fn should_return_code_actions_for_document_with_actions() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/code-action.yaml";
    // Flow mapping triggers a "convert to block" code action
    send(
        &mut service,
        did_open_notification(uri, "config: {key: value}\n"),
    )
    .await;

    let resp = send(&mut service, code_action_request(2, uri, 0, 1)).await;
    let resp = resp.expect("codeAction should return a response");
    let result = resp.result().expect("codeAction should have a result");
    assert!(
        !result.is_null(),
        "codeAction result should not be null for document with actions"
    );
}

/// The answer to a code-action request for line 0 of `text`, from a server
/// whose client announced `capabilities`.
async fn code_action_result(capabilities: &serde_json::Value, text: &str) -> serde_json::Value {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(
        &mut service,
        initialize_request_with_capabilities(1, capabilities),
    )
    .await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/disabled-action.yaml";
    send(&mut service, did_open_notification(uri, text)).await;

    let resp = send(&mut service, code_action_request(2, uri, 0, 0)).await;
    let resp = resp.expect("codeAction should return a response");
    resp.result()
        .expect("codeAction should have a result")
        .clone()
}

const COMMENT_IN_COLLECTION: &str = "a: # note\n  b: 1\n";

const BLOCK_SCALAR_IN_COLLECTION: &str = "a:\n  b: |\n    t\n";

#[tokio::test]
async fn should_offer_block_to_flow_disabled_to_a_client_that_supports_disabled_actions() {
    let capabilities = json!({ "textDocument": { "codeAction": { "disabledSupport": true } } });

    for (text, reason) in [
        (
            COMMENT_IN_COLLECTION,
            "Flow style would lose the comments in this collection",
        ),
        (
            BLOCK_SCALAR_IN_COLLECTION,
            "Flow style cannot hold the block scalar (| or >) in this collection",
        ),
    ] {
        let result = code_action_result(&capabilities, text).await;

        let actions = result.as_array().expect("result should be an array");
        let action = actions
            .iter()
            .find(|a| a["title"] == "Convert block to flow style")
            .unwrap_or_else(|| panic!("block-to-flow action expected; got: {result}"));
        assert_eq!(action["disabled"], json!({ "reason": reason }));
        assert_eq!(action["kind"], "refactor.rewrite");
        assert!(
            action.get("edit").is_none(),
            "no edit expected; got: {action}"
        );
    }
}

/// A value long enough for "Convert to block scalar".
const LONG_VALUE: &str = "this is a long string that exceeds forty chars";

#[tokio::test]
async fn should_offer_block_scalar_with_a_header_that_keeps_the_value() {
    let capabilities = json!({ "textDocument": { "codeAction": { "disabledSupport": true } } });
    let text = format!("\u{1F600}: \"{LONG_VALUE}\" # c\nb: 1\n");

    let result = code_action_result(&capabilities, &text).await;

    let actions = result.as_array().expect("result should be an array");
    for (title, header) in [
        ("Convert to block scalar (literal)", "|- # c\n"),
        ("Convert to block scalar (folded)", ">- # c\n"),
    ] {
        let action = actions
            .iter()
            .find(|a| a["title"] == title)
            .unwrap_or_else(|| panic!("{title} expected; got: {result}"));
        assert!(action.get("disabled").is_none(), "{action}");
        let edit = &action["edit"]["changes"]["file:///test/disabled-action.yaml"][0];
        let new_text = edit["newText"].as_str().expect("the new text");
        assert!(new_text.starts_with(header), "{new_text:?}");
        // The key holds one character of two UTF-16 units: the scalar starts
        // at column 4 for the client, and the edit ends at the end of the line.
        assert_eq!(
            edit["range"],
            json!({
                "start": { "line": 0, "character": 4 },
                "end": { "line": 0, "character": 56 }
            })
        );
        let edited = format!("\u{1F600}: {new_text}\nb: 1\n");
        let docs = rlsp_yaml_parser::load(&edited).expect("the edited text loads");
        let rlsp_yaml_parser::Node::Mapping { entries, .. } = &docs[0].root else {
            panic!("a mapping expected: {edited:?}");
        };
        assert!(
            matches!(&entries[0].1, rlsp_yaml_parser::Node::Scalar { value, .. } if value == LONG_VALUE),
            "{edited:?}"
        );
        assert_eq!(docs[0].comment_spans().len(), 1, "{edited:?}");
    }
}

#[tokio::test]
async fn should_offer_block_scalar_disabled_when_the_edit_would_change_the_document() {
    let capabilities = json!({ "textDocument": { "codeAction": { "disabledSupport": true } } });

    for (text, reason) in [(
        format!("k: \"{LONG_VALUE}\"\n  # note\nm: 1\n"),
        "The block scalar would change the value or the comments of the document",
    )] {
        let result = code_action_result(&capabilities, &text).await;

        let actions = result.as_array().expect("result should be an array");
        for title in [
            "Convert to block scalar (literal)",
            "Convert to block scalar (folded)",
        ] {
            let action = actions
                .iter()
                .find(|a| a["title"] == title)
                .unwrap_or_else(|| panic!("{title} expected; got: {result}"));
            assert_eq!(action["disabled"], json!({ "reason": reason }));
            assert_eq!(action["kind"], "refactor.rewrite");
            assert!(
                action.get("edit").is_none(),
                "no edit expected; got: {action}"
            );
        }
    }
}

#[tokio::test]
async fn should_offer_no_disabled_action_to_a_client_without_disabled_support() {
    for capabilities in [
        json!({}),
        json!({ "textDocument": {} }),
        json!({ "textDocument": { "codeAction": {} } }),
        json!({ "textDocument": { "codeAction": { "disabledSupport": false } } }),
    ] {
        for text in [COMMENT_IN_COLLECTION, BLOCK_SCALAR_IN_COLLECTION] {
            let result = code_action_result(&capabilities, text).await;

            // The collection has no other action, so the answer is empty.
            assert!(
                result.is_null(),
                "capabilities {capabilities}, text {text:?}: expected null; got: {result}"
            );
        }
    }
}

#[tokio::test]
async fn should_keep_the_enabled_actions_for_a_client_without_disabled_support() {
    let result = code_action_result(&json!({}), "a:\n  b: 1\n").await;

    let actions = result.as_array().expect("result should be an array");
    let action = actions
        .iter()
        .find(|a| a["title"] == "Convert block to flow style")
        .unwrap_or_else(|| panic!("block-to-flow action expected; got: {result}"));
    assert!(action.get("disabled").is_none(), "{action}");
    assert!(action.get("edit").is_some(), "{action}");
}

fn disabled_support() -> serde_json::Value {
    json!({ "textDocument": { "codeAction": { "disabledSupport": true } } })
}

fn titles(result: &serde_json::Value) -> Vec<&str> {
    result
        .as_array()
        .expect("result should be an array")
        .iter()
        .filter_map(|a| a["title"].as_str())
        .collect()
}

#[tokio::test]
async fn should_track_the_capability_per_server_instance() {
    let with = code_action_result(&disabled_support(), COMMENT_IN_COLLECTION).await;
    let without = code_action_result(&json!({}), COMMENT_IN_COLLECTION).await;
    let with_again = code_action_result(&disabled_support(), COMMENT_IN_COLLECTION).await;

    assert_eq!(titles(&with), ["Convert block to flow style"]);
    assert!(without.is_null(), "{without}");
    assert_eq!(with_again, with);
}

#[tokio::test]
async fn should_follow_the_edits_of_the_document() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));
    send(
        &mut service,
        initialize_request_with_capabilities(1, &disabled_support()),
    )
    .await;
    send(&mut service, initialized_notification()).await;
    let uri = "file:///test/edits.yaml";
    send(
        &mut service,
        did_open_notification(uri, COMMENT_IN_COLLECTION),
    )
    .await;

    let mut answers = Vec::new();
    for (id, version, text) in [
        (2, None, COMMENT_IN_COLLECTION),
        (3, Some(2), "a:\n  b: 1\n"),
        (4, Some(3), COMMENT_IN_COLLECTION),
    ] {
        if let Some(version) = version {
            send(&mut service, did_change_notification(uri, text, version)).await;
        }
        let resp = send(&mut service, code_action_request(id, uri, 0, 0)).await;
        let result = resp.unwrap().result().unwrap().clone();
        answers.push((
            result[0]["disabled"].is_object(),
            result[0]["edit"].is_object(),
        ));
    }

    assert_eq!(answers, [(true, false), (false, true), (true, false)]);
}

// "To block style" for the sequence inside another flow sequence is disabled;
// the fix for the outer sequence is offered to every client.
#[tokio::test]
async fn should_offer_to_block_style_disabled_for_an_inner_flow_collection() {
    let text = "k: [[a, b], d]\n";

    let with = code_action_result(&disabled_support(), text).await;
    let without = code_action_result(&json!({}), text).await;

    let to_block = |result: &serde_json::Value| -> Vec<serde_json::Value> {
        result
            .as_array()
            .expect("result should be an array")
            .iter()
            .filter(|a| a["title"] == "Convert flow sequence to block style")
            .cloned()
            .collect()
    };
    let (with, without) = (to_block(&with), to_block(&without));
    let [outer, inner] = with.as_slice() else {
        panic!("two actions expected; got: {with:?}");
    };
    assert!(outer.get("disabled").is_none(), "{outer}");
    assert!(outer.get("edit").is_some(), "{outer}");
    assert_eq!(
        inner["disabled"],
        json!({ "reason": "Convert the surrounding flow collection to block style first: a flow collection cannot hold block style" })
    );
    assert_eq!(inner["kind"], "refactor.rewrite");
    assert!(inner.get("edit").is_none(), "{inner}");
    assert_eq!(without.as_slice(), std::slice::from_ref(outer));
}

// A flow collection used as a mapping key gets "to block style" disabled.
#[tokio::test]
async fn should_offer_to_block_style_disabled_for_a_flow_collection_used_as_a_key() {
    for (text, title) in [
        ("[a, b]: 1\n", "Convert flow sequence to block style"),
        ("{a: 1}: v\n", "Convert flow mapping to block style"),
        ("? [a, b]\n: 1\n", "Convert flow sequence to block style"),
    ] {
        let with = code_action_result(&disabled_support(), text).await;
        let without = code_action_result(&json!({}), text).await;

        let actions = with.as_array().expect("result should be an array");
        let action = actions
            .iter()
            .find(|a| a["title"] == title)
            .unwrap_or_else(|| panic!("{text:?}: {title:?} expected; got: {with}"));
        assert_eq!(
            action["disabled"],
            json!({ "reason": "A flow collection used as a mapping key cannot be converted to block style" })
        );
        assert!(action.get("edit").is_none(), "{action}");
        // The key has no other action, so the answer is empty.
        assert!(without.is_null(), "{text:?}: {without}");
    }
}

// The edit of "to block style" is answered in UTF-16 columns, and its indent
// counts the astral character before the collection as one column.
#[tokio::test]
async fn should_answer_to_block_style_after_an_astral_character_in_utf16_columns() {
    for (text, title, start, end, new_text) in [
        (
            "\u{1F600}: !t [a, b]\n",
            "Convert flow sequence to block style",
            7,
            13,
            "\n  - a\n  - b",
        ),
        (
            "- \u{1F600}: {a: 1}\n",
            "Convert flow mapping to block style",
            6,
            12,
            "\n    a: 1",
        ),
    ] {
        let result = code_action_result(&json!({}), text).await;

        let actions = result.as_array().expect("result should be an array");
        let action = actions
            .iter()
            .find(|a| a["title"] == title)
            .unwrap_or_else(|| panic!("{text:?}: {title:?} expected; got: {result}"));
        let edits = &action["edit"]["changes"]["file:///test/disabled-action.yaml"];
        assert_eq!(
            edits,
            &json!([{
                "range": {
                    "start": { "line": 0, "character": start },
                    "end": { "line": 0, "character": end }
                },
                "newText": new_text
            }]),
            "{text:?}"
        );
    }
}

// "To block style" moves the comment after the closing bracket: to the key's
// line with one edit, above a sequence item with two.  Both edits are answered
// in UTF-16 columns.
#[tokio::test]
async fn should_answer_to_block_style_with_the_comment_after_the_closing_bracket() {
    let edit = |start: u32, end: u32, new_text: &str| {
        json!({
            "range": {
                "start": { "line": 0, "character": start },
                "end": { "line": 0, "character": end }
            },
            "newText": new_text
        })
    };
    for (text, expected) in [
        (
            "k: [a, b] # c\n",
            json!([edit(2, 13, " # c\n  - a\n  - b")]),
        ),
        (
            "- &\u{1F600} [a, b] # c\n",
            json!([edit(0, 0, "# c\n"), edit(6, 16, "\n  - a\n  - b")]),
        ),
    ] {
        let result = code_action_result(&json!({}), text).await;

        let actions = result.as_array().expect("result should be an array");
        let action = actions
            .iter()
            .find(|a| a["title"] == "Convert flow sequence to block style")
            .unwrap_or_else(|| panic!("{text:?}: the action is expected; got: {result}"));
        assert_eq!(
            action["edit"]["changes"]["file:///test/disabled-action.yaml"], expected,
            "{text:?}"
        );
    }
}

// Where the block form cannot keep a comment, the action is disabled with the
// reason, and a client without `disabledSupport` gets none.
#[tokio::test]
async fn should_offer_to_block_style_disabled_where_it_cannot_keep_a_comment() {
    for (text, reason) in [
        (
            "[a, b] # c\n",
            "Block style has no place for the comment after the closing bracket here",
        ),
        (
            "k: [a,\n  # own\n  ]\n",
            "Block style would lose or move a comment of this collection",
        ),
    ] {
        let with = code_action_result(&disabled_support(), text).await;
        let without = code_action_result(&json!({}), text).await;

        let actions = with.as_array().expect("result should be an array");
        let action = actions
            .iter()
            .find(|a| a["title"] == "Convert flow sequence to block style")
            .unwrap_or_else(|| panic!("{text:?}: the action is expected; got: {with}"));
        assert_eq!(action["disabled"], json!({ "reason": reason }), "{text:?}");
        assert!(action.get("edit").is_none(), "{action}");
        assert!(without.is_null(), "{text:?}: {without}");
    }
}

#[tokio::test]
async fn should_keep_the_enabled_action_next_to_the_dropped_disabled_one() {
    // The quoted key gives an enabled action on the same line.
    let text = "\"true\": # note\n  b: 1\n";

    let without = code_action_result(&json!({}), text).await;
    let with = code_action_result(&disabled_support(), text).await;

    assert!(!titles(&without).contains(&"Convert block to flow style"));
    assert!(titles(&without).contains(&"Convert quoted string to true"));
    assert!(titles(&with).contains(&"Convert quoted string to true"));
    assert_eq!(titles(&with).len(), titles(&without).len() + 1);
    assert!(titles(&with).contains(&"Convert block to flow style"));
}

#[tokio::test]
async fn should_answer_the_disabled_action_for_text_beyond_the_basic_plane() {
    for text in ["\u{1F600}: # c\n  b: 1\n", "ключ: # コメント\n  b: 1\n"] {
        let result = code_action_result(&disabled_support(), text).await;

        assert_eq!(titles(&result), ["Convert block to flow style"], "{text:?}");
        assert!(result[0]["disabled"].is_object(), "{result}");
    }
}

#[tokio::test]
async fn should_offer_no_action_when_block_style_is_enforced_even_with_disabled_support() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));
    send(
        &mut service,
        Request::build("initialize")
            .id(1)
            .params(json!({
                "capabilities": disabled_support(),
                "processId": null,
                "rootUri": null,
                "initializationOptions": { "formatEnforceBlockStyle": true }
            }))
            .finish(),
    )
    .await;
    send(&mut service, initialized_notification()).await;
    let uri = "file:///test/enforce.yaml";
    send(
        &mut service,
        did_open_notification(uri, COMMENT_IN_COLLECTION),
    )
    .await;

    let resp = send(&mut service, code_action_request(2, uri, 0, 0)).await;

    assert!(resp.unwrap().result().unwrap().is_null());
}

#[tokio::test]
async fn should_return_yaml11_bool_code_actions_via_server_handler() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/yaml11-bool.yaml";
    send(&mut service, did_open_notification(uri, "enabled: yes\n")).await;

    // Relay the yaml11Boolean diagnostic back to the server, as VS Code would.
    // The diagnostic range covers the scalar "yes" at col 9..12 on line 0.
    let diagnostics = json!([{
        "range": {
            "start": { "line": 0, "character": 9 },
            "end":   { "line": 0, "character": 12 }
        },
        "severity": 2,
        "code": "yaml11Boolean",
        "source": "rlsp-yaml",
        "message": "\"yes\" is a boolean in YAML 1.1 but a string in YAML 1.2."
    }]);

    let resp = send(
        &mut service,
        code_action_request_with_diagnostics(2, uri, 0, 1, &diagnostics),
    )
    .await;
    let resp = resp.expect("codeAction should return a response");
    let result = resp.result().expect("codeAction should have a result");

    let actions = result.as_array().expect("result should be an array");
    let titles: Vec<&str> = actions.iter().filter_map(|a| a["title"].as_str()).collect();

    assert!(
        titles.contains(&"Quote value"),
        "should include 'Quote value' action; got: {titles:?}"
    );
    assert!(
        titles.contains(&"Convert to boolean"),
        "should include 'Convert to boolean' action; got: {titles:?}"
    );
}

/// Open `text`, request code actions for lines `start_line..end_line`, and
/// return the action titles (empty for a `null` result).
async fn code_action_titles(text: &str, start_line: u32, end_line: u32) -> Vec<String> {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/code-action-titles.yaml";
    send(&mut service, did_open_notification(uri, text)).await;

    let resp = send(
        &mut service,
        code_action_request(2, uri, start_line, end_line),
    )
    .await;
    let resp = resp.expect("codeAction should return a response");
    let result = resp.result().expect("codeAction should have a result");
    result.as_array().map_or_else(Vec::new, |actions| {
        actions
            .iter()
            .filter_map(|a| a["title"].as_str().map(str::to_string))
            .collect()
    })
}

#[tokio::test]
async fn should_offer_block_to_flow_action_for_loading_document() {
    let titles = code_action_titles("config:\n  key: value\nother: [1, 2]\n", 0, 1).await;

    assert_eq!(titles, vec!["Convert block to flow style"]);
}

// The edit replaces the converted range only: the comment on the last line of
// the collection is outside it, and the new text ends with the flow collection.
#[tokio::test]
async fn should_answer_an_edit_that_leaves_the_comment_after_the_collection() {
    let uri = "file:///test/block-to-flow-keeps-comment.yaml";
    let text = "a:\n  b: 1\n  c: 2 # note\nd: 1\n";
    let mut service = open(text, uri).await;

    let resp = send(&mut service, code_action_request(2, uri, 0, 1)).await;
    let result = resp
        .expect("a response")
        .result()
        .expect("a result")
        .clone();

    let actions = result.as_array().expect("an array");
    assert_eq!(actions.len(), 1, "{result}");
    assert_eq!(
        actions[0]["edit"]["changes"][uri],
        json!([{
            "range": {
                "start": { "line": 0, "character": 2 },
                "end": { "line": 2, "character": 6 }
            },
            "newText": " { b: 1, c: 2 }"
        }])
    );
    assert_eq!(
        apply_action(text, uri, &actions[0]),
        "a: { b: 1, c: 2 } # note\nd: 1\n"
    );
}

#[tokio::test]
async fn should_offer_no_structural_actions_for_document_that_does_not_load() {
    // Same block mapping on line 0 as the loading document above; the
    // unterminated flow sequence on line 2 makes the whole text fail to load,
    // so the structural actions see no AST.
    let titles = code_action_titles("config:\n  key: value\nother: [1, 2\n", 0, 1).await;

    assert!(
        titles.is_empty(),
        "no structural action without an AST; got: {titles:?}"
    );
}

#[tokio::test]
async fn should_offer_text_based_tab_action_for_document_that_does_not_load() {
    // The tab action reads the raw text, so it survives an empty AST.
    let titles = code_action_titles("config:\n  key: value\n\tother: [1, 2\n", 2, 3).await;

    assert_eq!(titles, vec!["Convert tabs to spaces"]);
}

// ---- Delete unused anchor, through the server --------------------------------

/// Open `text`, request code actions for the lines `start_line..end_line` and
/// return the "Delete unused anchor" actions as JSON.
async fn unused_anchor_actions_of(
    service: &mut LspService<Backend>,
    uri: &str,
    start_line: u32,
    end_line: u32,
) -> Vec<serde_json::Value> {
    let resp = send(service, code_action_request(2, uri, start_line, end_line)).await;
    let resp = resp.expect("codeAction should return a response");
    let result = resp.result().expect("codeAction should have a result");
    result.as_array().map_or_else(Vec::new, |actions| {
        actions
            .iter()
            .filter(|a| a["title"] == "Delete unused anchor")
            .cloned()
            .collect()
    })
}

#[tokio::test]
async fn should_delete_an_unused_anchor_through_the_server() {
    let uri = "file:///test/delete-anchor.yaml";
    let cases = [
        ("scalar", "k: &a v\n", "k: v\n"),
        (
            "mapping",
            "defaults: &unused\n  key: val\n",
            "defaults:\n  key: val\n",
        ),
        ("sequence", "k: &s\n  - 1\n", "k:\n  - 1\n"),
        ("empty node", "a: &y\nb: 1\n", "a:\nb: 1\n"),
        (
            "block scalar",
            "a: &x |\n  line one\nb: 1\n",
            "a: |\n  line one\nb: 1\n",
        ),
        ("CRLF", "k: &a\r\n  x: 1\r\n", "k:\r\n  x: 1\r\n"),
        (
            "second document",
            "a: 1\n---\nb: &y 2\n",
            "a: 1\n---\nb: 2\n",
        ),
    ];
    for (name, text, expected) in cases {
        let mut service = open(text, uri).await;
        let actions = unused_anchor_actions_of(&mut service, uri, 0, 99).await;

        assert_eq!(actions.len(), 1, "{name}: {actions:?}");
        assert_eq!(actions[0]["kind"], "quickfix", "{name}");
        assert_eq!(
            actions[0]["diagnostics"][0]["code"], "unusedAnchor",
            "{name}"
        );
        assert_eq!(apply_action(text, uri, &actions[0]), expected, "{name}");
    }
}

/// `leaf` inside `depth` nested flow sequences.
fn nested_flow(depth: usize, leaf: &str) -> String {
    format!("{}{leaf}{}", "[".repeat(depth), "]".repeat(depth))
}

#[tokio::test]
async fn should_delete_an_unused_anchor_nested_deeper_than_a_hundred_levels() {
    let uri = "file:///test/delete-anchor-deep.yaml";
    for depth in [101, 255] {
        let text = format!("a: {}\n", nested_flow(depth, "&x 1"));
        let mut service = open(&text, uri).await;
        let actions = unused_anchor_actions_of(&mut service, uri, 0, 0).await;

        assert_eq!(actions.len(), 1, "depth {depth}: {actions:?}");
        assert_eq!(actions[0]["kind"], "quickfix", "depth {depth}");
        assert_eq!(
            apply_action(&text, uri, &actions[0]),
            format!("a: {}\n", nested_flow(depth, "1")),
            "depth {depth}"
        );
    }
}

#[tokio::test]
async fn should_not_report_an_anchor_whose_alias_is_nested_deeper_than_a_hundred_levels() {
    let uri = "file:///test/delete-anchor-deep-alias.yaml";
    for depth in [101, 255] {
        let text = format!("a: &x 1\nb: {}\n", nested_flow(depth, "*x"));
        let mut service = open(&text, uri).await;

        assert!(
            unused_anchor_actions_of(&mut service, uri, 0, 99)
                .await
                .is_empty(),
            "depth {depth}"
        );
        let diagnostics = format!("{:?}", service.inner().get_diagnostics(uri));
        assert!(!diagnostics.contains("yamlSyntax"), "depth {depth}");
        assert!(!diagnostics.contains("unusedAnchor"), "depth {depth}");
    }
}

#[tokio::test]
async fn should_offer_delete_unused_anchor_on_the_anchor_line_only() {
    let uri = "file:///test/delete-anchor-line.yaml";
    let mut service = open("defaults: &d\n  key: val\n", uri).await;

    let on_the_anchor = unused_anchor_actions_of(&mut service, uri, 0, 0).await;
    let on_the_body = unused_anchor_actions_of(&mut service, uri, 1, 1).await;

    assert_eq!(on_the_anchor.len(), 1);
    assert!(on_the_body.is_empty(), "{on_the_body:?}");
}

#[tokio::test]
async fn should_not_offer_delete_unused_anchor_once_the_anchor_is_gone() {
    let uri = "file:///test/delete-anchor-change.yaml";
    let mut service = open("k: &a v\n", uri).await;
    assert_eq!(
        unused_anchor_actions_of(&mut service, uri, 0, 99)
            .await
            .len(),
        1
    );

    send(&mut service, did_change_notification(uri, "k: v\n", 2)).await;

    assert!(
        unused_anchor_actions_of(&mut service, uri, 0, 99)
            .await
            .is_empty()
    );
}

/// The `(line, start column, end column)` of the edit of a "Delete unused
/// anchor" action.
#[expect(clippy::indexing_slicing, reason = "JSON access in a test helper")]
fn deleted_span(action: &serde_json::Value, uri: &str) -> (u64, u64, u64) {
    let edit = &action["edit"]["changes"][uri][0];
    assert_eq!(edit["newText"], "", "the fix only deletes: {action:?}");
    let range = &edit["range"];
    assert_eq!(range["start"]["line"], range["end"]["line"], "{action:?}");
    (
        range["start"]["line"].as_u64().expect("a line"),
        range["start"]["character"].as_u64().expect("a column"),
        range["end"]["character"].as_u64().expect("a column"),
    )
}

#[tokio::test]
async fn should_offer_one_delete_action_per_unused_anchor_in_line_order_for_a_large_document() {
    let uri = "file:///test/delete-anchor-many.yaml";
    let text = (0..2000).fold(String::new(), |mut text, i| {
        writeln!(text, "k{i}: &a{i} v").expect("writing to a String");
        text
    });
    let mut service = open(&text, uri).await;

    let actions = unused_anchor_actions_of(&mut service, uri, 0, 1999).await;

    assert_eq!(actions.len(), 2000);
    for (i, action) in actions.iter().enumerate() {
        let start = format!("k{i}: ").len() as u64;
        let token = format!("&a{i} ").len() as u64;
        assert_eq!(
            deleted_span(action, uri),
            (i as u64, start, start + token),
            "action {i}"
        );
        assert_eq!(action["kind"], "quickfix", "action {i}");
        assert_eq!(
            action["diagnostics"][0]["code"], "unusedAnchor",
            "action {i}"
        );
    }
}

#[tokio::test]
async fn should_resolve_each_anchor_of_many_documents_through_the_server() {
    let uri = "file:///test/delete-anchor-documents.yaml";
    let text = (0..300).fold(String::new(), |mut text, i| {
        write!(text, "---\nk: &a{i} v\n").expect("writing to a String");
        text
    });
    let mut service = open(&text, uri).await;

    let actions = unused_anchor_actions_of(&mut service, uri, 0, 599).await;

    assert_eq!(actions.len(), 300);
    for (i, action) in actions.iter().enumerate() {
        assert_eq!(
            deleted_span(action, uri),
            (2 * i as u64 + 1, 3, 3 + format!("&a{i} ").len() as u64),
            "action {i}"
        );
    }
}

/// Open `text` and return the code actions the server offers for `line`.
async fn actions_on_line(text: &str, uri: &str, line: u32) -> Vec<serde_json::Value> {
    let mut service = open(text, uri).await;
    let resp = send(&mut service, code_action_request(2, uri, line, line)).await;
    let resp = resp.expect("codeAction should return a response");
    let result = resp.result().expect("codeAction should have a result");
    result.as_array().cloned().unwrap_or_default()
}

fn titles_of(actions: &[serde_json::Value]) -> Vec<&str> {
    actions
        .iter()
        .map(|a| a["title"].as_str().expect("a title"))
        .collect()
}

#[tokio::test]
async fn should_offer_the_context_actions_of_a_lone_cr_document_through_the_server() {
    let uri = "file:///test/context-actions-cr.yaml";
    let lf = "x: 1\n\t# c\nouter:\n  a: 1\n  b: 2\n";
    let cr = lf.replace('\n', "\r");

    let tab_lf = actions_on_line(lf, uri, 1).await;
    let tab_cr = actions_on_line(&cr, uri, 1).await;
    let flow_lf = actions_on_line(lf, uri, 2).await;
    let flow_cr = actions_on_line(&cr, uri, 2).await;

    assert_eq!(titles_of(&tab_lf), ["Convert tabs to spaces"]);
    assert_eq!(tab_cr, tab_lf);
    assert_eq!(titles_of(&flow_lf), ["Convert block to flow style"]);
    assert_eq!(flow_cr, flow_lf);
    assert_eq!(
        apply_action(&cr, uri, &tab_cr[0]),
        "x: 1\r  # c\router:\r  a: 1\r  b: 2\r"
    );
    assert_eq!(
        apply_action(&cr, uri, &flow_cr[0]).replace('\r', "\n"),
        apply_action(lf, uri, &flow_lf[0])
    );
}

// ---------------------------------------------------------------------------
// The requested kinds (`CodeActionContext.only`, LSP 3.17 "Code Action Request")
// ---------------------------------------------------------------------------

/// The document of GitHub issue #115 and the range of its `flowMap` diagnostic.
const FLOW_MAPPING: &str = "config: {a: 1, b: 2}\n";
const FLOW_MAPPING_RANGE: ((u32, u32), (u32, u32)) = ((0, 8), (0, 20));

/// The quoted key gives line 0 a `quickfix` action and the block mapping a
/// `refactor.rewrite` action, for a cursor in the key.
const BOTH_KINDS: &str = "\"true\":\n  b: 1\n";
const BOTH_KINDS_RANGE: ((u32, u32), (u32, u32)) = ((0, 1), (0, 1));

/// The answer to a code-action request for `range` of `text` whose context
/// holds `context`, from a server whose client announced `capabilities`.
async fn code_action_result_with_context(
    capabilities: &serde_json::Value,
    text: &str,
    range: ((u32, u32), (u32, u32)),
    context: &serde_json::Value,
) -> serde_json::Value {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));
    send(
        &mut service,
        initialize_request_with_capabilities(1, capabilities),
    )
    .await;
    send(&mut service, initialized_notification()).await;
    let uri = "file:///test/requested-kinds.yaml";
    send(&mut service, did_open_notification(uri, text)).await;

    let ((start_line, start_character), (end_line, end_character)) = range;
    let request = Request::build("textDocument/codeAction")
        .id(2)
        .params(json!({
            "textDocument": { "uri": uri },
            "range": {
                "start": { "line": start_line, "character": start_character },
                "end":   { "line": end_line,   "character": end_character }
            },
            "context": context
        }))
        .finish();
    let resp = send(&mut service, request).await;
    let resp = resp.expect("codeAction should return a response");
    resp.result()
        .expect("codeAction should have a result")
        .clone()
}

/// The answer to a request for `range` of `text` that asks for the kinds `only`.
async fn result_for_kinds(
    text: &str,
    range: ((u32, u32), (u32, u32)),
    only: &[&str],
) -> serde_json::Value {
    let context = json!({ "diagnostics": [], "only": only });
    code_action_result_with_context(&json!({}), text, range, &context).await
}

/// The answer to a request for `range` of `text` without `only`.
async fn result_without_only(text: &str, range: ((u32, u32), (u32, u32))) -> serde_json::Value {
    let context = json!({ "diagnostics": [] });
    code_action_result_with_context(&json!({}), text, range, &context).await
}

/// The actions of `result`, none for a `null` answer.
fn actions_of(result: &serde_json::Value) -> Vec<serde_json::Value> {
    result.as_array().cloned().unwrap_or_default()
}

fn kinds_of(result: &serde_json::Value) -> Vec<String> {
    actions_of(result)
        .iter()
        .map(|action| action["kind"].as_str().expect("a kind").to_string())
        .collect()
}

#[tokio::test]
async fn should_answer_no_rewrite_action_to_a_request_for_quick_fixes() {
    let unfiltered = result_without_only(FLOW_MAPPING, FLOW_MAPPING_RANGE).await;
    let result = result_for_kinds(FLOW_MAPPING, FLOW_MAPPING_RANGE, &["quickfix"]).await;

    assert!(
        titles(&unfiltered).contains(&"Convert flow mapping to block style"),
        "{unfiltered}"
    );
    assert!(
        !kinds_of(&result).contains(&"refactor.rewrite".to_string()),
        "{result}"
    );
}

#[tokio::test]
async fn should_answer_the_rewrite_action_to_a_request_for_its_kind_or_a_kind_above() {
    for only in [["refactor"], ["refactor.rewrite"]] {
        let result = result_for_kinds(FLOW_MAPPING, FLOW_MAPPING_RANGE, &only).await;

        assert!(
            titles(&result).contains(&"Convert flow mapping to block style"),
            "only {only:?}: {result}"
        );
        assert!(
            kinds_of(&result)
                .iter()
                .all(|kind| kind == "refactor.rewrite"),
            "only {only:?}: {result}"
        );
    }
}

#[tokio::test]
async fn should_answer_exactly_the_quick_fixes_of_a_range_with_actions_of_both_kinds() {
    let range = BOTH_KINDS_RANGE;
    let unfiltered = result_without_only(BOTH_KINDS, range).await;
    let result = result_for_kinds(BOTH_KINDS, range, &["quickfix"]).await;

    let quick_fixes: Vec<_> = actions_of(&unfiltered)
        .into_iter()
        .filter(|action| action["kind"] == "quickfix")
        .collect();
    assert!(!quick_fixes.is_empty(), "{unfiltered}");
    assert!(
        kinds_of(&unfiltered).contains(&"refactor.rewrite".to_string()),
        "{unfiltered}"
    );
    assert_eq!(actions_of(&result), quick_fixes);
}

#[tokio::test]
async fn should_answer_no_action_to_a_kind_that_is_a_text_prefix_or_lies_below() {
    for only in [
        ["quick"],
        ["refactor.rewrite.x"],
        ["refactor."],
        ["refactor.rewrite."],
        ["."],
        ["refactor.rewrit\u{e9}"],
    ] {
        let result = result_for_kinds(BOTH_KINDS, BOTH_KINDS_RANGE, &only).await;

        assert!(result.is_null(), "only {only:?}: {result}");
    }
}

#[tokio::test]
async fn should_answer_every_action_to_a_request_that_names_no_kind_or_the_empty_kind() {
    let range = BOTH_KINDS_RANGE;
    let unfiltered = result_without_only(BOTH_KINDS, range).await;
    assert_eq!(actions_of(&unfiltered).len(), 2, "{unfiltered}");

    for only in [json!([]), json!([""]), json!(["source", ""])] {
        let context = json!({ "diagnostics": [], "only": only });
        let result = code_action_result_with_context(&json!({}), BOTH_KINDS, range, &context).await;

        assert_eq!(result, unfiltered, "only {only}");
    }
}

#[tokio::test]
async fn should_answer_a_disabled_action_only_when_its_kind_is_selected_and_disabled_is_supported()
{
    let range = ((0, 0), (0, 0));
    for (capabilities, only, expected) in [
        (disabled_support(), json!(["refactor.rewrite"]), true),
        (disabled_support(), json!(["refactor"]), true),
        (disabled_support(), json!([]), true),
        (disabled_support(), json!(["quickfix"]), false),
        (json!({}), json!(["refactor.rewrite"]), false),
        (json!({}), json!([]), false),
    ] {
        let context = json!({ "diagnostics": [], "only": only });
        let result =
            code_action_result_with_context(&capabilities, COMMENT_IN_COLLECTION, range, &context)
                .await;

        let answered = actions_of(&result)
            .iter()
            .any(|action| action["disabled"].is_object());
        assert_eq!(
            answered, expected,
            "capabilities {capabilities}, only {only}: {result}"
        );
        assert_eq!(result.is_null(), !expected, "{result}");
    }
}

#[tokio::test]
async fn should_answer_a_request_with_a_very_long_kind_or_very_many_kinds() {
    let long = "k".repeat(1024 * 1024);
    let many: Vec<String> = (0..10_000).map(|n| format!("unknown.kind{n}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();

    let for_long = result_for_kinds(BOTH_KINDS, BOTH_KINDS_RANGE, &[&long]).await;
    let for_many = result_for_kinds(BOTH_KINDS, BOTH_KINDS_RANGE, &many).await;
    let for_many_and_one = result_for_kinds(
        BOTH_KINDS,
        BOTH_KINDS_RANGE,
        &[many.as_slice(), &["quickfix"]].concat(),
    )
    .await;

    assert!(for_long.is_null(), "{for_long}");
    assert!(for_many.is_null(), "{for_many}");
    assert_eq!(kinds_of(&for_many_and_one), ["quickfix"]);
}

// ---------------------------------------------------------------------------
// The capability (`codeActionProvider` of `ServerCapabilities`, LSP 3.17)
// ---------------------------------------------------------------------------

/// Client capabilities that announce `codeActionLiteralSupport` for the kinds
/// `value_set`, and `disabledSupport` as given.
fn literal_support(value_set: &[&str], disabled_support: bool) -> serde_json::Value {
    json!({ "textDocument": { "codeAction": {
        "disabledSupport": disabled_support,
        "codeActionLiteralSupport": { "codeActionKind": { "valueSet": value_set } }
    } } })
}

/// The capabilities the server answers to a client that announced `capabilities`.
async fn server_capabilities(capabilities: &serde_json::Value) -> serde_json::Value {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    let resp = send(
        &mut service,
        initialize_request_with_capabilities(1, capabilities),
    )
    .await;
    let resp = resp.expect("initialize should return a response");
    resp.result().expect("initialize should have a result")["capabilities"].clone()
}

#[tokio::test]
async fn should_tell_a_client_with_literal_support_the_kinds_it_provides() {
    for capabilities in [
        literal_support(&["", "quickfix", "refactor", "refactor.rewrite"], false),
        // The kinds the client lists do not narrow the answer.
        literal_support(&["source"], false),
        literal_support(&[], false),
        literal_support(&["quickfix"], true),
    ] {
        let answered = server_capabilities(&capabilities).await;

        assert_eq!(
            answered["codeActionProvider"],
            json!({ "codeActionKinds": ["quickfix", "refactor.rewrite"] }),
            "capabilities {capabilities}"
        );
    }
}

#[tokio::test]
async fn should_offer_no_code_actions_to_a_client_without_literal_support() {
    for capabilities in [
        json!({}),
        json!({ "textDocument": {} }),
        json!({ "textDocument": { "codeAction": {} } }),
        json!({ "textDocument": { "codeAction": { "disabledSupport": true } } }),
    ] {
        let answered = server_capabilities(&capabilities).await;

        let answered = answered.as_object().expect("capabilities are an object");
        assert!(
            !answered.contains_key("codeActionProvider"),
            "capabilities {capabilities}: {answered:?}"
        );
        // The other capabilities do not depend on it.
        assert!(answered.contains_key("hoverProvider"), "{answered:?}");
    }
}

#[tokio::test]
async fn should_answer_a_disabled_action_to_a_literal_client_by_its_disabled_support() {
    let with = literal_support(&["refactor"], true);
    let without = literal_support(&["refactor"], false);

    let with = code_action_result(&with, COMMENT_IN_COLLECTION).await;
    let without = code_action_result(&without, COMMENT_IN_COLLECTION).await;

    assert_eq!(titles(&with), ["Convert block to flow style"]);
    assert!(with[0]["disabled"].is_object(), "{with}");
    assert!(without.is_null(), "{without}");
}

// A kept departure from the `codeActionLiteralSupport` clause of
// `CodeActionClientCapabilities` (LSP 3.17 "Code Action Request"): a client
// that does not announce it accepts only `Command` literals as the answer. The
// server offers such a client no code actions, and still answers `CodeAction`
// literals when it asks all the same. See the entry "Requests from a client
// that is no literal client" in the Decisions of the plan
// `2026-12-08-code-actions-honor-requested-kinds`.
#[tokio::test]
async fn should_still_answer_a_code_action_request_of_a_client_without_literal_support() {
    let capabilities = json!({});
    assert!(
        server_capabilities(&capabilities).await["codeActionProvider"].is_null(),
        "the client is offered no code actions"
    );

    let result = code_action_result(&capabilities, "a:\n  b: 1\n").await;

    assert_eq!(titles(&result), ["Convert block to flow style"]);
    assert_eq!(result[0]["kind"], "refactor.rewrite");
    assert!(result[0]["edit"].is_object(), "{result}");
}

// ---- Convert tabs to spaces, through the server -----------------------------

/// The text of the first value of the root mapping of `text`.
fn first_value(text: &str) -> String {
    use rlsp_yaml_parser::Node;

    let docs = rlsp_yaml_parser::load(text).expect("the text loads");
    let Node::Mapping { entries, .. } = &docs.first().expect("a document").root else {
        unreachable!("a mapping at the root of {text:?}");
    };
    let Some((_, Node::Scalar { value, .. })) = entries.first() else {
        unreachable!("a scalar as the first value of {text:?}");
    };
    value.clone()
}

// The edit covers the blanks at the start of the line: applied by a client it
// gives the text with two spaces for the tab, which loads to the same value.
// The byte order mark takes one column, and it stays.
#[tokio::test]
async fn should_replace_the_leading_tab_of_a_line_and_keep_the_data() {
    for (text, line, columns) in [
        ("k: \"a\r\n \tb\"\r\nm: 1\r\n", 1, (0, 2)),
        ("k: \"a\r \tb\"\rm: 1\r", 1, (0, 2)),
        ("k: \"a\n \tb\"\nm: 1\n", 1, (0, 2)),
        ("\u{FEFF}\t# c\nk: v\n", 0, (1, 2)),
    ] {
        let range = ((line, 0), (line, 0));
        let result = code_action_result_with_context(
            &disabled_support(),
            text,
            range,
            &json!({ "diagnostics": [] }),
        )
        .await;

        let action = actions_of(&result)
            .into_iter()
            .find(|a| a["title"] == "Convert tabs to spaces")
            .unwrap_or_else(|| panic!("the tab action expected for {text:?}; got: {result}"));
        assert!(action.get("disabled").is_none(), "{action}");
        assert_eq!(action["kind"], "quickfix");
        let edit = &action["edit"]["changes"]["file:///test/requested-kinds.yaml"][0];
        assert_eq!(
            edit["range"],
            json!({
                "start": { "line": line, "character": columns.0 },
                "end": { "line": line, "character": columns.1 }
            }),
            "{text:?}"
        );
        let new_text = edit["newText"].as_str().expect("the new text");
        assert_eq!(new_text.replace(' ', ""), "", "{text:?}");
        // Each of these lines holds one tab, in its leading blanks, and the
        // blanks before it are part of the edit.
        let edited = text
            .replacen(" \t", new_text, 1)
            .replacen('\t', new_text, 1);
        assert!(!edited.contains('\t'), "{edited:?}");
        assert_eq!(edited.starts_with('\u{FEFF}'), text.starts_with('\u{FEFF}'));
        assert_eq!(first_value(&edited), first_value(text), "{edited:?}");
    }
}

// Decisions entry "The test for the disabled tab action pins an input that
// loads only through a kept deviation" of the decided-backlog plan: with
// spaces for the tab, the third line would be content of the block scalar.
#[tokio::test]
async fn should_offer_the_tab_action_disabled_when_the_edit_would_change_the_document() {
    let text = "- |\n  a\n \t\n- b\n";
    let range = ((2, 0), (2, 0));
    let context = json!({ "diagnostics": [] });

    let with = code_action_result_with_context(&disabled_support(), text, range, &context).await;
    let without = code_action_result_with_context(&json!({}), text, range, &context).await;

    let action = actions_of(&with)
        .into_iter()
        .find(|a| a["title"] == "Convert tabs to spaces")
        .unwrap_or_else(|| panic!("the tab action expected; got: {with}"));
    assert_eq!(
        action["disabled"],
        json!({ "reason": "Replacing the tabs would change the value or the comments of the document" })
    );
    assert_eq!(action["kind"], "quickfix");
    assert!(action.get("edit").is_none(), "{action}");
    assert!(
        !titles_of(&actions_of(&without)).contains(&"Convert tabs to spaces"),
        "{without}"
    );
}

#[tokio::test]
async fn should_offer_no_tab_action_for_a_tab_it_does_not_replace_or_a_line_off_the_text() {
    let context = json!({ "diagnostics": [] });
    for (text, line) in [
        ("k:\tv # a\tb\n", 0),
        ("k: \"a\tb\"\n", 0),
        ("\u{FEFF}", 0),
        ("\u{FEFF}\n\tk: v\n", 0),
        ("\tk: v\n", 7),
    ] {
        let range = ((line, 0), (line, 0));
        let result =
            code_action_result_with_context(&disabled_support(), text, range, &context).await;

        assert!(
            !titles_of(&actions_of(&result)).contains(&"Convert tabs to spaces"),
            "{text:?}: {result}"
        );
    }
}

/// The quoted-boolean action follows the YAML version of the document: the
/// modeline chooses YAML 1.1, where `yes` is a boolean, and a `%YAML 1.2`
/// directive chooses YAML 1.2 for its own document, where it is text.
#[tokio::test]
async fn should_offer_the_quoted_boolean_action_by_the_version_of_the_document() {
    let modeline = "# yaml-language-server: $yamlVersion=1.1\n";
    let cursor_on_the_value = ((1, 4), (1, 4));
    let context = json!({ "diagnostics": [] });

    let yaml_1_1 = format!("{modeline}a: \"yes\"\n");
    let result =
        code_action_result_with_context(&json!({}), &yaml_1_1, cursor_on_the_value, &context).await;
    let actions = result.as_array().expect("actions");
    let action = actions
        .iter()
        .find(|a| a["title"] == "Convert quoted string to yes")
        .unwrap_or_else(|| panic!("the action is expected; got: {result}"));
    let edits = action["edit"]["changes"]
        .as_object()
        .and_then(|changes| changes.values().next())
        .expect("edits");
    assert_eq!(
        edits,
        &json!([{
            "range": {
                "start": { "line": 1, "character": 3 },
                "end": { "line": 1, "character": 8 }
            },
            "newText": "yes"
        }])
    );

    let without_modeline = "#\na: \"yes\"\n";
    let directive = format!("{modeline}%YAML 1.2\n---\na: \"yes\"\n");
    for (text, range) in [
        (without_modeline, cursor_on_the_value),
        (directive.as_str(), ((3, 4), (3, 4))),
    ] {
        let result = code_action_result_with_context(&json!({}), text, range, &context).await;
        let offered = result.as_array().is_some_and(|actions| {
            titles_of(actions)
                .iter()
                .any(|t| t.contains("Convert quoted"))
        });
        assert!(!offered, "{text:?}: {result}");
    }
}
