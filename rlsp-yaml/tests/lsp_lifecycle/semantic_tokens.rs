// SPDX-License-Identifier: MIT
use futures::StreamExt;
use rlsp_yaml::server::Backend;
use rstest::rstest;
use serde_json::json;
use tower_lsp::LspService;
use tower_lsp::jsonrpc::Request;

use super::helpers::*;

pub fn semantic_tokens_request(id: i64, uri: &str) -> Request {
    Request::build("textDocument/semanticTokens/full")
        .id(id)
        .params(json!({
            "textDocument": { "uri": uri }
        }))
        .finish()
}

#[tokio::test]
async fn should_return_semantic_tokens_for_valid_yaml() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/tokens.yaml";
    send(
        &mut service,
        did_open_notification(uri, "name: Alice\nage: 30\n"),
    )
    .await;

    let resp = send(&mut service, semantic_tokens_request(2, uri)).await;
    let resp = resp.expect("semanticTokens/full should return a response");
    let result = resp
        .result()
        .expect("semanticTokens/full should have result");
    assert!(
        !result.is_null(),
        "semanticTokens/full result should not be null for valid YAML"
    );
}

/// A block scalar's indicator is an operator token, for a value and for a key.
#[rstest]
#[case::value("k: |\n  text\n", json!([0, 0, 1, 0, 0, 0, 3, 1, 7, 0]))]
#[case::key("? |\n  k\n: v\n", json!([0, 2, 1, 7, 0, 2, 2, 1, 1, 0]))]
#[tokio::test]
async fn block_scalar_header_has_an_operator_token_over_the_server(
    #[case] text: &str,
    #[case] expected: serde_json::Value,
) {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/block-scalar-tokens.yaml";
    send(&mut service, did_open_notification(uri, text)).await;

    let resp = send(&mut service, semantic_tokens_request(2, uri)).await;
    let resp = resp.expect("semanticTokens/full should return a response");
    let result = resp
        .result()
        .expect("semanticTokens/full should have result");

    // Token types: property = 0, string = 1, operator = 7 (the legend's order).
    assert_eq!(result["data"], expected);
}

/// A comment before a parse error keeps its token: the parser emits the events
/// it recognized before the error.  The length is in UTF-16 units.
#[rstest]
#[case::ascii("# c\n%YAML 1.2\n%YAML 1.2\n---\n", json!([0, 0, 3, 6, 0]))]
#[case::two_utf16_units_per_emoji("# \u{1F600}\n%YAML 1.2\n%YAML 1.2\n---\n", json!([0, 0, 4, 6, 0]))]
#[case::flow_sequence("[a, # c\n b, \x01]\n", json!([0, 4, 3, 6, 0]))]
#[case::flow_sequence_after_an_emoji("[\u{1F600}, # c\n b, \x01]\n", json!([0, 5, 3, 6, 0]))]
#[tokio::test]
async fn comment_before_a_parse_error_has_a_token_over_the_server(
    #[case] text: &str,
    #[case] expected: serde_json::Value,
) {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/comment-before-error-tokens.yaml";
    send(&mut service, did_open_notification(uri, text)).await;

    let resp = send(&mut service, semantic_tokens_request(2, uri)).await;
    let resp = resp.expect("semanticTokens/full should return a response");
    let result = resp
        .result()
        .expect("semanticTokens/full should have result");

    // Token type: comment = 6 (the legend's order).
    assert_eq!(result["data"], expected);
}

/// Every comment of a stream of documents has its token: before the first
/// `---`, on the `---` line, between `...` and the next `---`, and behind a
/// value of the last document.
#[tokio::test]
async fn comments_of_a_stream_of_documents_have_tokens_over_the_server() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/stream-comment-tokens.yaml";
    let text = "# c0\n--- # c1\na: 1\n...\n# c2\n---\nb: 2 # c3\n";
    send(&mut service, did_open_notification(uri, text)).await;

    let resp = send(&mut service, semantic_tokens_request(2, uri)).await;
    let resp = resp.expect("semanticTokens/full should return a response");
    let result = resp
        .result()
        .expect("semanticTokens/full should have result");

    // Rows of delta line, delta start, length, token type, modifiers.
    // Token types: property = 0, number = 2, comment = 6 (the legend's order).
    assert_eq!(
        result["data"],
        json!([
            0, 0, 4, 6, 0, // # c0
            1, 4, 4, 6, 0, // # c1
            1, 0, 1, 0, 0, // a
            0, 3, 1, 2, 0, // 1
            2, 0, 4, 6, 0, // # c2
            2, 0, 1, 0, 0, // b
            0, 3, 1, 2, 0, // 2
            0, 2, 4, 6, 0, // # c3
        ])
    );
}
