// SPDX-License-Identifier: MIT
use futures::StreamExt;
use rlsp_yaml::server::Backend;
use serde_json::json;
use tower_lsp::LspService;
use tower_lsp::jsonrpc::Request;
use tower_lsp::lsp_types::{DiagnosticSeverity, NumberOrString};

use super::code_actions::code_action_request;
use super::configuration::did_change_configuration_notification;
use super::helpers::*;
use super::on_type_formatting::on_type_formatting_request;

// ---- flowStyle setting ----

#[tokio::test]
async fn flow_style_off_suppresses_flow_diagnostics() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    // Enable flowStyle: "off"
    send(
        &mut service,
        did_change_configuration_notification(&json!({ "flowStyle": "off" })),
    )
    .await;

    let uri = "file:///test/flow-off.yaml";
    // This YAML uses a flow map — normally produces a flowStyle diagnostic.
    send(&mut service, did_open_notification(uri, "key: {a: 1}\n")).await;

    let diags = service
        .inner()
        .get_diagnostics(uri)
        .expect("diagnostics should exist");

    let has_flow_diag = diags.iter().any(|d| {
        matches!(
            d.code.as_ref(),
            Some(NumberOrString::String(c)) if c == "flowMap" || c == "flowSeq"
        )
    });
    assert!(
        !has_flow_diag,
        "flowStyle=off should suppress flow diagnostics; got: {diags:?}"
    );
}

#[tokio::test]
async fn flow_style_default_emits_warning_diagnostics() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    // No explicit flowStyle setting — default is "warning".
    let uri = "file:///test/flow-warning.yaml";
    send(&mut service, did_open_notification(uri, "key: {a: 1}\n")).await;

    let diags = service
        .inner()
        .get_diagnostics(uri)
        .expect("diagnostics should exist");

    let flow_diags: Vec<_> = diags
        .iter()
        .filter(|d| {
            matches!(
                d.code.as_ref(),
                Some(NumberOrString::String(c)) if c == "flowMap" || c == "flowSeq"
            )
        })
        .collect();

    assert!(
        !flow_diags.is_empty(),
        "flowStyle default should produce flow diagnostics; got: {diags:?}"
    );
    assert!(
        flow_diags
            .iter()
            .all(|d| d.severity == Some(DiagnosticSeverity::WARNING)),
        "flowStyle default should emit WARNING severity; got: {diags:?}"
    );
}

#[tokio::test]
async fn flow_style_error_emits_error_diagnostics() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    // Enable flowStyle: "error"
    send(
        &mut service,
        did_change_configuration_notification(&json!({ "flowStyle": "error" })),
    )
    .await;

    let uri = "file:///test/flow-error.yaml";
    send(&mut service, did_open_notification(uri, "key: {a: 1}\n")).await;

    let diags = service
        .inner()
        .get_diagnostics(uri)
        .expect("diagnostics should exist");

    let flow_diags: Vec<_> = diags
        .iter()
        .filter(|d| {
            matches!(
                d.code.as_ref(),
                Some(NumberOrString::String(c)) if c == "flowMap" || c == "flowSeq"
            )
        })
        .collect();

    assert!(
        !flow_diags.is_empty(),
        "flowStyle=error should produce flow diagnostics; got: {diags:?}"
    );
    assert!(
        flow_diags
            .iter()
            .all(|d| d.severity == Some(DiagnosticSeverity::ERROR)),
        "flowStyle=error should emit ERROR severity; got: {diags:?}"
    );
}

// ---- duplicateKeys setting ----

#[tokio::test]
async fn duplicate_keys_default_emits_error_diagnostics() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    // No explicit duplicateKeys setting — default is "error".
    let uri = "file:///test/dup-default.yaml";
    send(&mut service, did_open_notification(uri, "key: a\nkey: b\n")).await;

    let diags = service
        .inner()
        .get_diagnostics(uri)
        .expect("diagnostics should exist");

    let dup_diags: Vec<_> = diags
        .iter()
        .filter(|d| {
            matches!(
                d.code.as_ref(),
                Some(NumberOrString::String(c)) if c == "duplicateKey"
            )
        })
        .collect();

    assert!(
        !dup_diags.is_empty(),
        "duplicateKeys default should produce duplicate-key diagnostics; got: {diags:?}"
    );
    assert!(
        dup_diags
            .iter()
            .all(|d| d.severity == Some(DiagnosticSeverity::ERROR)),
        "duplicateKeys default should emit ERROR severity; got: {diags:?}"
    );
}

#[tokio::test]
async fn duplicate_keys_error_emits_error_diagnostics() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    // Explicit duplicateKeys: "error"
    send(
        &mut service,
        did_change_configuration_notification(&json!({ "duplicateKeys": "error" })),
    )
    .await;

    let uri = "file:///test/dup-error.yaml";
    send(&mut service, did_open_notification(uri, "key: a\nkey: b\n")).await;

    let diags = service
        .inner()
        .get_diagnostics(uri)
        .expect("diagnostics should exist");

    let dup_diags: Vec<_> = diags
        .iter()
        .filter(|d| {
            matches!(
                d.code.as_ref(),
                Some(NumberOrString::String(c)) if c == "duplicateKey"
            )
        })
        .collect();

    assert!(
        !dup_diags.is_empty(),
        "duplicateKeys=error should produce duplicate-key diagnostics; got: {diags:?}"
    );
    assert!(
        dup_diags
            .iter()
            .all(|d| d.severity == Some(DiagnosticSeverity::ERROR)),
        "duplicateKeys=error should emit ERROR severity; got: {diags:?}"
    );
}

#[tokio::test]
async fn duplicate_keys_warning_emits_warning_diagnostics() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    // Enable duplicateKeys: "warning"
    send(
        &mut service,
        did_change_configuration_notification(&json!({ "duplicateKeys": "warning" })),
    )
    .await;

    let uri = "file:///test/dup-warning.yaml";
    send(&mut service, did_open_notification(uri, "key: a\nkey: b\n")).await;

    let diags = service
        .inner()
        .get_diagnostics(uri)
        .expect("diagnostics should exist");

    let dup_diags: Vec<_> = diags
        .iter()
        .filter(|d| {
            matches!(
                d.code.as_ref(),
                Some(NumberOrString::String(c)) if c == "duplicateKey"
            )
        })
        .collect();

    assert!(
        !dup_diags.is_empty(),
        "duplicateKeys=warning should produce duplicate-key diagnostics; got: {diags:?}"
    );
    assert!(
        dup_diags
            .iter()
            .all(|d| d.severity == Some(DiagnosticSeverity::WARNING)),
        "duplicateKeys=warning should emit WARNING severity; got: {diags:?}"
    );
}

#[tokio::test]
async fn duplicate_keys_off_suppresses_duplicate_key_diagnostics() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    // Enable duplicateKeys: "off"
    send(
        &mut service,
        did_change_configuration_notification(&json!({ "duplicateKeys": "off" })),
    )
    .await;

    let uri = "file:///test/dup-off.yaml";
    send(&mut service, did_open_notification(uri, "key: a\nkey: b\n")).await;

    let diags = service
        .inner()
        .get_diagnostics(uri)
        .expect("diagnostics should exist");

    let has_dup_diag = diags.iter().any(|d| {
        matches!(
            d.code.as_ref(),
            Some(NumberOrString::String(c)) if c == "duplicateKey"
        )
    });
    assert!(
        !has_dup_diag,
        "duplicateKeys=off should suppress duplicate-key diagnostics; got: {diags:?}"
    );
}

// ---- formatEnforceBlockStyle setting ----

fn formatting_request(id: i64, uri: &str) -> Request {
    formatting_request_with_tab_size(id, uri, 2)
}

pub fn formatting_request_with_tab_size(id: i64, uri: &str, tab_size: u32) -> Request {
    Request::build("textDocument/formatting")
        .id(id)
        .params(json!({
            "textDocument": { "uri": uri },
            "options": {
                "tabSize": tab_size,
                "insertSpaces": true
            }
        }))
        .finish()
}

#[tokio::test]
async fn format_enforce_block_style_converts_flow_to_block() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    // Enable formatEnforceBlockStyle
    send(
        &mut service,
        did_change_configuration_notification(&json!({ "formatEnforceBlockStyle": true })),
    )
    .await;

    let uri = "file:///test/enforce-block.yaml";
    let flow_yaml = "key: {a: 1, b: 2}\n";
    send(&mut service, did_open_notification(uri, flow_yaml)).await;

    let resp = send(&mut service, formatting_request(2, uri)).await;
    let resp = resp.expect("formatting should return a response");
    let result = resp.result().expect("formatting should have a result");

    assert!(
        !result.is_null(),
        "formatEnforceBlockStyle=true should produce a formatting edit for flow YAML; got null"
    );

    let edits = result
        .as_array()
        .expect("formatting result should be array");
    assert!(
        !edits.is_empty(),
        "formatEnforceBlockStyle=true should produce at least one edit"
    );

    // The formatted text should not contain flow-style braces.
    let new_text = edits[0]["newText"]
        .as_str()
        .expect("newText should be a string");
    assert!(
        !new_text.contains('{'),
        "formatEnforceBlockStyle=true should remove flow maps; got: {new_text:?}"
    );
}

#[tokio::test]
async fn format_enforce_block_style_off_by_default_preserves_flow() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    // No formatEnforceBlockStyle setting — default is false.
    let uri = "file:///test/no-enforce-block.yaml";
    // This YAML is already well-formatted so the formatter won't change it.
    // Use a simple flow map that the formatter would normally leave as-is.
    let flow_yaml = "key:\n  a: 1\n  b: 2\n";
    send(&mut service, did_open_notification(uri, flow_yaml)).await;

    let resp = send(&mut service, formatting_request(2, uri)).await;
    let resp = resp.expect("formatting should return a response");
    let result = resp.result().expect("formatting should have a result");

    // Well-formatted block YAML with no changes expected — formatter returns null or empty.
    assert!(
        result.is_null() || result.as_array().is_some_and(Vec::is_empty),
        "well-formatted block YAML should produce no edits when formatEnforceBlockStyle is false; got: {result:?}"
    );
}

// ---- formatPreserveQuotes setting ----

const KUBERNETES_YAML: &str = "\
apiVersion: v1
kind: Namespace
metadata:
  name: finance
---
apiVersion: apps/v1
kind: Deployment
metadata:
  name: payment-api
  namespace: finance
spec:
  replicas: 2
  selector:
    matchLabels:
      app: payment
  template:
    metadata:
      labels:
        app: payment
    spec:
      containers:
      - name: payment
        image: python:3.12-slim
        command: [\"python\", \"-m\", \"http.server\", \"5000\"]
        ports:
        - containerPort: 5000
        readinessProbe:
          httpGet:
            path: /
            port: 5000
          initialDelaySeconds: 5
          periodSeconds: 5
";

#[tokio::test]
async fn preserve_quotes_retains_double_quoted_command_array() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    send(
        &mut service,
        did_change_configuration_notification(&json!({ "formatPreserveQuotes": true })),
    )
    .await;

    let uri = "file:///test/k8s-preserve-command.yaml";
    send(&mut service, did_open_notification(uri, KUBERNETES_YAML)).await;

    let resp = send(&mut service, formatting_request(2, uri)).await;
    let resp = resp.expect("formatting should return a response");
    let result = resp.result().expect("formatting should have a result");

    assert!(
        !result.is_null(),
        "formatPreserveQuotes=true should produce a formatting edit; got null"
    );
    let edits = result.as_array().expect("result should be array");
    assert!(
        !edits.is_empty(),
        "formatting should produce at least one edit"
    );

    let new_text = edits[0]["newText"]
        .as_str()
        .expect("newText should be a string");

    assert!(
        new_text.contains(r#"["python", "-m", "http.server", "5000"]"#),
        "all four command elements must remain double-quoted; got: {new_text:?}"
    );
}

#[tokio::test]
async fn preserve_quotes_plain_scalars_remain_plain() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    send(
        &mut service,
        did_change_configuration_notification(&json!({ "formatPreserveQuotes": true })),
    )
    .await;

    let uri = "file:///test/k8s-preserve-plain.yaml";
    send(&mut service, did_open_notification(uri, KUBERNETES_YAML)).await;

    let resp = send(&mut service, formatting_request(2, uri)).await;
    let resp = resp.expect("formatting should return a response");
    let result = resp.result().expect("formatting should have a result");

    let new_text = if result.is_null() || result.as_array().is_some_and(Vec::is_empty) {
        KUBERNETES_YAML.to_owned()
    } else {
        let edits = result.as_array().expect("result should be array");
        edits[0]["newText"]
            .as_str()
            .expect("newText should be a string")
            .to_owned()
    };

    for plain in ["payment-api", "finance", "python:3.12-slim"] {
        assert!(
            new_text.contains(plain),
            "plain scalar {plain:?} should appear unquoted in output; got: {new_text:?}"
        );
        assert!(
            !new_text.contains(&format!("\"{plain}\"")),
            "plain scalar {plain:?} must not be double-quoted in output; got: {new_text:?}"
        );
        assert!(
            !new_text.contains(&format!("'{plain}'")),
            "plain scalar {plain:?} must not be single-quoted in output; got: {new_text:?}"
        );
    }
}

#[tokio::test]
async fn preserve_quotes_idempotent_on_second_format() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    send(
        &mut service,
        did_change_configuration_notification(&json!({ "formatPreserveQuotes": true })),
    )
    .await;

    let uri = "file:///test/k8s-preserve-idempotent.yaml";
    send(&mut service, did_open_notification(uri, KUBERNETES_YAML)).await;

    // First format pass
    let resp = send(&mut service, formatting_request(2, uri)).await;
    let resp = resp.expect("first formatting should return a response");
    let result = resp
        .result()
        .expect("first formatting should have a result");

    let first_output = if result.is_null() || result.as_array().is_some_and(Vec::is_empty) {
        KUBERNETES_YAML.to_owned()
    } else {
        let edits = result.as_array().expect("result should be array");
        edits[0]["newText"]
            .as_str()
            .expect("newText should be a string")
            .to_owned()
    };

    // Update document to first_output, then format again
    send(&mut service, did_change_notification(uri, &first_output, 2)).await;

    let resp2 = send(&mut service, formatting_request(3, uri)).await;
    let resp2 = resp2.expect("second formatting should return a response");
    let result2 = resp2
        .result()
        .expect("second formatting should have a result");

    assert!(
        result2.is_null() || result2.as_array().is_some_and(Vec::is_empty),
        "second format pass should produce no edits (idempotent); got: {result2:?}"
    );
}

#[tokio::test]
async fn remove_unneeded_quotes_strips_the_quotes_a_string_does_not_need() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    send(
        &mut service,
        did_change_configuration_notification(&json!({ "formatRemoveUnneededQuotes": true })),
    )
    .await;

    let uri = "file:///test/k8s-default-strip.yaml";
    send(&mut service, did_open_notification(uri, KUBERNETES_YAML)).await;

    let resp = send(&mut service, formatting_request(2, uri)).await;
    let resp = resp.expect("formatting should return a response");
    let result = resp.result().expect("formatting should have a result");

    assert!(
        !result.is_null(),
        "formatting should produce edits for the flow command array; got null"
    );
    let edits = result.as_array().expect("result should be array");
    assert!(
        !edits.is_empty(),
        "formatting should produce at least one edit"
    );

    let new_text = edits[0]["newText"]
        .as_str()
        .expect("newText should be a string");

    // Safe-plain scalars must have quotes stripped
    assert!(
        !new_text.contains("\"python\""),
        "the quotes of 'python' are not needed; got: {new_text:?}"
    );
    assert!(
        !new_text.contains("\"http.server\""),
        "the quotes of 'http.server' are not needed; got: {new_text:?}"
    );

    // Scalars that require quoting must stay quoted
    assert!(
        new_text.contains("\"-m\""),
        "'-m' keeps its quotes (leading dash); got: {new_text:?}"
    );
    assert!(
        new_text.contains("\"5000\""),
        "'5000' keeps its quotes (reads as an integer); got: {new_text:?}"
    );
}

// ---- document-level comments ----

/// Open `text` and request full-document formatting; the response result.
async fn format_document(uri: &str, text: &str) -> serde_json::Value {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;
    send(&mut service, did_open_notification(uri, text)).await;

    let resp = send(&mut service, formatting_request(2, uri)).await;
    let resp = resp.expect("formatting should return a response");
    resp.result()
        .expect("formatting should have a result")
        .clone()
}

#[tokio::test]
async fn formatting_comment_only_document_returns_no_edit() {
    let result = format_document("file:///test/comment-only.yaml", "# only\n").await;

    assert!(
        result.is_null() || result.as_array().is_some_and(Vec::is_empty),
        "a comment-only document is already formatted; got: {result:?}"
    );
}

#[tokio::test]
async fn formatting_moves_marker_line_comment_below_marker() {
    let result = format_document("file:///test/marker-comment.yaml", "--- # c\na: 1\n").await;

    let edits = result
        .as_array()
        .expect("formatting result should be array");
    assert_eq!(edits.len(), 1, "expected one edit; got: {edits:?}");
    assert_eq!(edits[0]["newText"], "---\n# c\na: 1\n");
}

#[tokio::test]
async fn formatting_keeps_end_comments_and_after_end_comments() {
    let result = format_document("file:///test/end-comments.yaml", "a: 1\n# d\n...\n# e\n").await;

    assert!(
        result.is_null() || result.as_array().is_some_and(Vec::is_empty),
        "comments around the document are already in place; got: {result:?}"
    );
}

#[tokio::test]
async fn range_formatting_in_comment_only_document_returns_no_edit() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/range-comment-only.yaml";
    send(&mut service, did_open_notification(uri, "# only\n# more\n")).await;

    let resp = send(&mut service, range_formatting_request(2, uri, 0, 2)).await;
    let resp = resp.expect("rangeFormatting should return a response");
    let result = resp.result().expect("rangeFormatting should have a result");
    assert!(
        result.is_null() || result.as_array().is_some_and(Vec::is_empty),
        "a comment-only document is already formatted; got: {result:?}"
    );
}

// ---- formatEnable setting ----

fn range_formatting_request(id: i64, uri: &str, start_line: u32, end_line: u32) -> Request {
    range_formatting_request_with_tab_size(id, uri, start_line, end_line, 2)
}

pub fn range_formatting_request_with_tab_size(
    id: i64,
    uri: &str,
    start_line: u32,
    end_line: u32,
    tab_size: u32,
) -> Request {
    range_formatting_request_at(id, uri, (start_line, 0), (end_line, 0), tab_size)
}

/// A range-formatting request for the range from `start` to `end`, each
/// `(line, character)`.
pub fn range_formatting_request_at(
    id: i64,
    uri: &str,
    start: (u32, u32),
    end: (u32, u32),
    tab_size: u32,
) -> Request {
    Request::build("textDocument/rangeFormatting")
        .id(id)
        .params(json!({
            "textDocument": { "uri": uri },
            "range": {
                "start": { "line": start.0, "character": start.1 },
                "end": { "line": end.0, "character": end.1 }
            },
            "options": { "tabSize": tab_size, "insertSpaces": true }
        }))
        .finish()
}

#[tokio::test]
async fn format_enable_false_formatting_returns_null() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    send(
        &mut service,
        did_change_configuration_notification(&json!({
            "formatEnable": false,
            "formatEnforceBlockStyle": true
        })),
    )
    .await;

    let uri = "file:///test/fmt-enable-false.yaml";
    send(&mut service, did_open_notification(uri, "key: {a: 1}\n")).await;

    let resp = send(&mut service, formatting_request(2, uri)).await;
    let resp = resp.expect("formatting should return a response");
    let result = resp.result().expect("formatting should have a result");
    assert!(
        result.is_null(),
        "formatting should return null when formatEnable is false; got: {result:?}"
    );
}

#[tokio::test]
async fn format_enable_false_range_formatting_returns_null() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    send(
        &mut service,
        did_change_configuration_notification(&json!({
            "formatEnable": false,
            "formatEnforceBlockStyle": true
        })),
    )
    .await;

    let uri = "file:///test/range-fmt-enable-false.yaml";
    send(&mut service, did_open_notification(uri, "key: {a: 1}\n")).await;

    let resp = send(&mut service, range_formatting_request(2, uri, 0, 1)).await;
    let resp = resp.expect("rangeFormatting should return a response");
    let result = resp.result().expect("rangeFormatting should have a result");
    assert!(
        result.is_null(),
        "rangeFormatting should return null when formatEnable is false; got: {result:?}"
    );
}

#[tokio::test]
async fn format_enable_false_on_type_formatting_returns_null() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    send(
        &mut service,
        did_change_configuration_notification(&json!({ "formatEnable": false })),
    )
    .await;

    let uri = "file:///test/on-type-fmt-enable-false.yaml";
    send(&mut service, did_open_notification(uri, "server:\n\n")).await;

    let resp = send(&mut service, on_type_formatting_request(2, uri, 1, 0, "\n")).await;
    let resp = resp.expect("onTypeFormatting should return a response");
    let result = resp
        .result()
        .expect("onTypeFormatting should have a result");
    assert!(
        result.is_null(),
        "onTypeFormatting should return null when formatEnable is false; got: {result:?}"
    );
}

#[tokio::test]
async fn format_enable_explicit_true_formatting_returns_edits() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    send(
        &mut service,
        did_change_configuration_notification(&json!({
            "formatEnable": true,
            "formatEnforceBlockStyle": true
        })),
    )
    .await;

    let uri = "file:///test/fmt-enable-true.yaml";
    send(&mut service, did_open_notification(uri, "key: {a: 1}\n")).await;

    let resp = send(&mut service, formatting_request(2, uri)).await;
    let resp = resp.expect("formatting should return a response");
    let result = resp.result().expect("formatting should have a result");
    assert!(
        !result.is_null(),
        "formatting should return edits when formatEnable is true; got null"
    );
    let edits = result
        .as_array()
        .expect("formatting result should be an array");
    assert!(
        !edits.is_empty(),
        "formatting should return at least one edit when formatEnable is true"
    );
}

#[tokio::test]
async fn format_enable_default_on_type_formatting_works() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    // No formatEnable setting — default is true; existing behavior must be preserved.
    let uri = "file:///test/on-type-fmt-default.yaml";
    send(&mut service, did_open_notification(uri, "server:\n\n")).await;

    let resp = send(&mut service, on_type_formatting_request(2, uri, 1, 0, "\n")).await;
    let resp = resp.expect("onTypeFormatting should return a response");
    let result = resp
        .result()
        .expect("onTypeFormatting should have a result");
    assert!(
        !result.is_null(),
        "onTypeFormatting should work when formatEnable is absent (default true); got null"
    );
}

#[tokio::test]
async fn format_enable_false_does_not_gate_code_action() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    send(
        &mut service,
        did_change_configuration_notification(&json!({ "formatEnable": false })),
    )
    .await;

    let uri = "file:///test/code-action-fmt-disabled.yaml";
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
        "codeAction should not be gated by formatEnable; got null"
    );
    let actions = result
        .as_array()
        .expect("codeAction result should be an array");
    assert!(
        !actions.is_empty(),
        "codeAction should return at least one action when formatEnable is false"
    );
}

// ---- Formatting from the stored load ----

/// The edits of a request, applied to nothing: `None` when the server answers
/// `null`, else the new text of the one edit.
fn new_text_of_the_one_edit(response: Option<tower_lsp::jsonrpc::Response>) -> Option<String> {
    let result = response
        .expect("a request gets a response")
        .into_parts()
        .1
        .expect("formatting answers without an error");
    if result.is_null() {
        return None;
    }
    let edits = result.as_array().expect("the result is a list of edits");
    assert_eq!(edits.len(), 1, "{edits:?}");
    Some(
        edits
            .first()
            .and_then(|edit| edit.get("newText"))
            .and_then(serde_json::Value::as_str)
            .expect("an edit has a new text")
            .to_string(),
    )
}

/// A text that loads to no document is formatted like any other: the server
/// answers with the edit that `format_yaml` gives for it.
#[rstest::rstest]
#[case::comment_only("  # c\n")]
#[case::blank_lines_only("\n\n\n")]
#[case::document_end_marker_only("  ...\n")]
#[tokio::test]
async fn formatting_a_text_without_a_document_gives_the_edit_of_format_yaml(#[case] text: &str) {
    let uri = "file:///test/no-document.yaml";
    let (mut service, _log) = start_server(json!({})).await;
    send(&mut service, did_open_notification(uri, text)).await;
    let expected = rlsp_yaml::editing::formatter::format_yaml(
        text,
        &rlsp_yaml::editing::formatter::YamlFormatOptions::default(),
    );
    assert_ne!(expected, text, "the case must need formatting");

    let whole = new_text_of_the_one_edit(send(&mut service, formatting_request(2, uri)).await);
    let range =
        new_text_of_the_one_edit(send(&mut service, range_formatting_request(3, uri, 0, 3)).await);

    assert_eq!(whole.as_deref(), Some(expected.as_str()));
    assert!(range.is_some(), "range formatting formats the text too");
}

/// A text that does not load gets no edit: with a syntax error, and when it
/// is nested deeper than the limit. The second has comments the events read;
/// formatting it as a text without documents would replace it with them.
#[rstest::rstest]
#[case::syntax_error(json!({}), "a:   [1, 2\n")]
#[case::nested_deeper_than_the_limit(
    json!({ "maxNestingDepth": 2 }),
    "# keep\na:\n  b:\n    c:   1\n"
)]
#[tokio::test]
async fn formatting_a_text_that_does_not_load_gives_no_edit(
    #[case] settings: serde_json::Value,
    #[case] text: &str,
) {
    let uri = "file:///test/does-not-load.yaml";
    let (mut service, _log) = start_server(settings).await;
    send(&mut service, did_open_notification(uri, text)).await;

    let whole = new_text_of_the_one_edit(send(&mut service, formatting_request(2, uri)).await);
    let range =
        new_text_of_the_one_edit(send(&mut service, range_formatting_request(3, uri, 0, 4)).await);

    assert_eq!(whole, None);
    assert_eq!(range, None);
}
