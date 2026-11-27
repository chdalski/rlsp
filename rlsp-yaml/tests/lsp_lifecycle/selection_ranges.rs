// SPDX-License-Identifier: MIT
use futures::StreamExt;
use rlsp_yaml::server::Backend;
use rstest::rstest;
use serde_json::json;
use tower_lsp::LspService;
use tower_lsp::jsonrpc::Request;

use super::helpers::*;

pub fn selection_range_request(id: i64, uri: &str, line: u32, character: u32) -> Request {
    selection_range_request_for(id, uri, &[(line, character)])
}

pub fn selection_range_request_for(id: i64, uri: &str, positions: &[(u32, u32)]) -> Request {
    let positions: Vec<_> = positions
        .iter()
        .map(|&(line, character)| json!({ "line": line, "character": character }))
        .collect();
    Request::build("textDocument/selectionRange")
        .id(id)
        .params(json!({
            "textDocument": { "uri": uri },
            "positions": positions
        }))
        .finish()
}

#[tokio::test]
async fn should_return_selection_ranges_for_valid_yaml() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/selection.yaml";
    send(
        &mut service,
        did_open_notification(uri, "server:\n  host: localhost\n"),
    )
    .await;

    let resp = send(&mut service, selection_range_request(2, uri, 0, 0)).await;
    let resp = resp.expect("selectionRange should return a response");
    let result = resp.result().expect("selectionRange should have a result");
    assert!(
        !result.is_null(),
        "selectionRange result should not be null for valid YAML"
    );
}

#[tokio::test]
async fn selection_range_after_multiline_value_comment_returns_only_the_root() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/selection_comment.yaml";
    send(
        &mut service,
        did_open_notification(uri, "k: \"aaa\n  bbb\" # c\n"),
    )
    .await;

    let resp = send(&mut service, selection_range_request(2, uri, 1, 9)).await;
    let resp = resp.expect("selectionRange should return a response");
    let result = resp.result().expect("selectionRange should have a result");
    assert_eq!(
        result,
        &json!([{
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": { "line": 2, "character": 0 }
            }
        }]),
        "a cursor on the comment must get the document root only"
    );
}

#[tokio::test]
async fn selection_range_inside_multiline_value_keeps_the_full_chain() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/selection_inside.yaml";
    send(
        &mut service,
        did_open_notification(uri, "k: \"aaa\n  bbb\" # c\n"),
    )
    .await;

    let resp = send(&mut service, selection_range_request(2, uri, 1, 5)).await;
    let resp = resp.expect("selectionRange should return a response");
    let result = resp.result().expect("selectionRange should have a result");
    assert_eq!(
        result,
        &json!([{
            "range": {
                "start": { "line": 0, "character": 3 },
                "end": { "line": 1, "character": 6 }
            },
            "parent": {
                "range": {
                    "start": { "line": 0, "character": 0 },
                    "end": { "line": 1, "character": 6 }
                },
                "parent": {
                    "range": {
                        "start": { "line": 0, "character": 0 },
                        "end": { "line": 2, "character": 0 }
                    }
                }
            }
        }]),
    );
}

fn range_json(start: (u32, u32), end: (u32, u32)) -> serde_json::Value {
    json!({
        "start": { "line": start.0, "character": start.1 },
        "end": { "line": end.0, "character": end.1 }
    })
}

#[tokio::test]
async fn selection_range_on_a_later_sibling_after_a_multiline_value_selects_that_sibling() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/selection_later_sibling.yaml";
    send(
        &mut service,
        did_open_notification(uri, "- a: 1\n  b: \"p\n    q\"\n- c: 2\n"),
    )
    .await;

    let resp = send(&mut service, selection_range_request(2, uri, 3, 2)).await;
    let resp = resp.expect("selectionRange should return a response");
    let result = resp.result().expect("selectionRange should have a result");
    assert_eq!(
        result,
        &json!([{
            "range": range_json((3, 2), (3, 3)),
            "parent": {
                "range": range_json((3, 2), (3, 6)),
                "parent": {
                    "range": range_json((3, 2), (4, 0)),
                    "parent": { "range": range_json((0, 0), (4, 0)) }
                }
            }
        }]),
    );
}

fn empty_range_entry(line: u32, character: u32) -> serde_json::Value {
    json!({
        "range": {
            "start": { "line": line, "character": character },
            "end": { "line": line, "character": character }
        }
    })
}

#[tokio::test]
async fn selection_range_outside_every_range_returns_the_empty_range() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/selection_outside.yaml";
    send(&mut service, did_open_notification(uri, "key: value")).await;

    let resp = send(&mut service, selection_range_request(2, uri, 0, 11)).await;
    let resp = resp.expect("selectionRange should return a response");
    let result = resp.result().expect("selectionRange should have a result");
    assert_eq!(result, &json!([empty_range_entry(0, 11)]));
}

#[tokio::test]
async fn selection_range_returns_one_entry_per_position_in_order() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/selection_order.yaml";
    send(&mut service, did_open_notification(uri, "k: v\n# c\n")).await;

    let resp = send(
        &mut service,
        selection_range_request_for(2, uri, &[(1, 1), (0, 0)]),
    )
    .await;
    let resp = resp.expect("selectionRange should return a response");
    let result = resp.result().expect("selectionRange should have a result");
    assert_eq!(
        result,
        &json!([
            empty_range_entry(1, 1),
            {
                "range": {
                    "start": { "line": 0, "character": 0 },
                    "end": { "line": 0, "character": 1 }
                },
                "parent": {
                    "range": {
                        "start": { "line": 0, "character": 0 },
                        "end": { "line": 0, "character": 4 }
                    },
                    "parent": {
                        "range": {
                            "start": { "line": 0, "character": 0 },
                            "end": { "line": 2, "character": 0 }
                        }
                    }
                }
            }
        ])
    );
}

#[tokio::test]
async fn selection_range_for_document_without_ast_returns_an_empty_range_per_position() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/selection_empty.yaml";
    send(&mut service, did_open_notification(uri, "")).await;

    let resp = send(
        &mut service,
        selection_range_request_for(2, uri, &[(0, 0), (2, 5)]),
    )
    .await;
    let resp = resp.expect("selectionRange should return a response");
    let result = resp.result().expect("selectionRange should have a result");
    assert_eq!(
        result,
        &json!([empty_range_entry(0, 0), empty_range_entry(2, 5)])
    );
}

#[tokio::test]
async fn selection_range_with_no_positions_returns_null() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/selection_no_positions.yaml";
    send(&mut service, did_open_notification(uri, "k: v\n")).await;

    let resp = send(&mut service, selection_range_request_for(2, uri, &[])).await;
    let resp = resp.expect("selectionRange should return a response");
    let result = resp.result().expect("selectionRange should have a result");
    assert!(result.is_null(), "got {result}");
}

#[tokio::test]
async fn selection_range_on_a_key_of_a_flow_single_pair_grows_through_the_pair() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/selection_flow_pair.yaml";
    send(&mut service, did_open_notification(uri, "[a: 1, b: 2]\n")).await;

    let resp = send(&mut service, selection_range_request(2, uri, 0, 1)).await;
    let resp = resp.expect("selectionRange should return a response");
    let result = resp.result().expect("selectionRange should have a result");

    // The chain from the key outwards, each range as (start, end) columns on line 0.
    let mut chain = Vec::new();
    let mut node = &result[0];
    loop {
        chain.push((
            node["range"]["start"]["character"].as_u64().unwrap(),
            node["range"]["end"]["character"].as_u64().unwrap(),
        ));
        match node.get("parent") {
            Some(parent) => node = parent,
            None => break,
        }
    }
    assert_eq!(chain, [(1, 2), (1, 5), (0, 11)]);
}

/// The ranges of the selection chain at `(line, character)` of `text`, from
/// the innermost outwards, each as `((start line, start character), (end line,
/// end character))`.
async fn selection_chain(text: &str, line: u32, character: u32) -> Vec<((u64, u64), (u64, u64))> {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/selection_chain.yaml";
    send(&mut service, did_open_notification(uri, text)).await;

    let resp = send(
        &mut service,
        selection_range_request(2, uri, line, character),
    )
    .await;
    let resp = resp.expect("selectionRange should return a response");
    let result = resp.result().expect("selectionRange should have a result");

    let position = |point: Option<&serde_json::Value>| {
        let point = point.expect("range has start and end");
        (
            point["line"].as_u64().expect("line is a number"),
            point["character"].as_u64().expect("character is a number"),
        )
    };
    let mut chain = Vec::new();
    let mut node = result.get(0).expect("one chain for one position");
    loop {
        chain.push((
            position(node.pointer("/range/start")),
            position(node.pointer("/range/end")),
        ));
        match node.get("parent") {
            Some(parent) => node = parent,
            None => break,
        }
    }
    chain
}

/// A comment after the flow tokens of a line does not move the end of the
/// block sequence that holds them: it ends at the start of the next line, as
/// it does without the comment.
#[tokio::test]
async fn selection_range_chain_ends_with_the_block_sequence_after_a_flow_line_with_a_tail() {
    let chain = selection_chain("- [a] # c\n", 0, 3).await;

    assert_eq!(chain.last(), Some(&((0, 0), (1, 0))), "{chain:?}");
    assert_eq!(chain, selection_chain("- [a]\n", 0, 3).await);
}

#[rstest]
#[case::comment_crlf("- [a] # c\r\n", "- [a]\r\n", 3)]
#[case::quoted_item("- [\"a\"] # c\n", "- [\"a\"]\n", 4)]
#[case::astral_item_counts_utf16_units("- [\"😀\"] # c\n", "- [\"😀\"]\n", 4)]
#[case::flow_key_value("[a]: v # c\n", "[a]: v\n", 5)]
#[tokio::test]
async fn selection_range_chain_does_not_change_with_a_tail_after_the_flow_tokens(
    #[case] with_tail: &str,
    #[case] without_tail: &str,
    #[case] character: u32,
) {
    let with_tail = selection_chain(with_tail, 0, character).await;
    let without_tail = selection_chain(without_tail, 0, character).await;

    assert_eq!(with_tail, without_tail);
}
