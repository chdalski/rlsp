// SPDX-License-Identifier: MIT
use futures::StreamExt;
use rlsp_yaml::server::Backend;
use serde_json::json;
use tower_lsp::LspService;
use tower_lsp::jsonrpc::Request;

use super::helpers::*;

pub fn definition_request(id: i64, uri: &str, line: u32, character: u32) -> Request {
    Request::build("textDocument/definition")
        .id(id)
        .params(json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character }
        }))
        .finish()
}

pub fn references_request(
    id: i64,
    uri: &str,
    line: u32,
    character: u32,
    include_declaration: bool,
) -> Request {
    Request::build("textDocument/references")
        .id(id)
        .params(json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character },
            "context": { "includeDeclaration": include_declaration }
        }))
        .finish()
}

pub fn document_symbol_request(id: i64, uri: &str) -> Request {
    Request::build("textDocument/documentSymbol")
        .id(id)
        .params(json!({
            "textDocument": { "uri": uri }
        }))
        .finish()
}

#[tokio::test]
async fn should_return_definition_for_alias() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/anchors.yaml";
    send(
        &mut service,
        did_open_notification(
            uri,
            "defaults: &defaults\n  key: val\nproduction:\n  <<: *defaults\n",
        ),
    )
    .await;

    let resp = send(&mut service, definition_request(2, uri, 3, 6)).await;
    let resp = resp.expect("definition should return a response");
    let result = resp.result().expect("definition should have a result");
    assert!(!result.is_null(), "definition result should not be null");
    let result_str = serde_json::to_string(result).expect("serialize result");
    assert!(
        result_str.contains("\"line\":0"),
        "definition should point to line 0 where &defaults is, got: {result_str}"
    );
}

#[tokio::test]
async fn should_return_references_for_anchor() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/refs.yaml";
    send(
        &mut service,
        did_open_notification(
            uri,
            "defaults: &shared\n  key: val\ndev:\n  <<: *shared\nprod:\n  <<: *shared\n",
        ),
    )
    .await;

    let resp = send(&mut service, references_request(2, uri, 0, 10, true)).await;
    let resp = resp.expect("references should return a response");
    let result = resp.result().expect("references should have a result");
    assert!(!result.is_null(), "references result should not be null");
    let arr = result.as_array().expect("references should be an array");
    assert!(
        arr.len() >= 3,
        "should find at least 3 locations (1 anchor + 2 aliases), got: {}",
        arr.len()
    );
}

#[tokio::test]
async fn should_return_document_symbols_for_valid_yaml() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/symbols.yaml";
    send(
        &mut service,
        did_open_notification(uri, "name: Alice\nage: 30\n"),
    )
    .await;

    let resp = send(&mut service, document_symbol_request(2, uri)).await;
    let resp = resp.expect("documentSymbol should return a response");
    let result = resp.result().expect("documentSymbol should have result");
    assert!(
        !result.is_null(),
        "documentSymbol result should not be null"
    );
    let result_str = serde_json::to_string(result).expect("serialize result");
    assert!(result_str.contains("name"), "symbols should contain 'name'");
    assert!(result_str.contains("age"), "symbols should contain 'age'");
}

/// The names and selection starts of the document symbols of `text`, and the diagnostics of the
/// server for it with the severity ERROR, as `(line, character)` of their start.
async fn symbol_names_and_errors(
    text: &str,
    uri: &str,
) -> (Vec<(String, (u32, u32))>, Vec<(u32, u32)>) {
    let mut service = open(text, uri).await;
    let errors = service
        .inner()
        .get_diagnostics(uri)
        .expect("diagnostics should exist")
        .iter()
        .filter(|d| d.severity == Some(tower_lsp::lsp_types::DiagnosticSeverity::ERROR))
        .map(|d| (d.range.start.line, d.range.start.character))
        .collect();
    let resp = send(&mut service, document_symbol_request(2, uri)).await;
    let result = resp
        .expect("documentSymbol should return a response")
        .result()
        .expect("documentSymbol should have a result")
        .clone();
    let names = result
        .as_array()
        .map(|symbols| {
            symbols
                .iter()
                .filter_map(|symbol| {
                    let start = symbol.pointer("/selectionRange/start")?;
                    Some((
                        symbol.get("name")?.as_str()?.to_owned(),
                        (
                            u32::try_from(start.get("line")?.as_u64()?).ok()?,
                            u32::try_from(start.get("character")?.as_u64()?).ok()?,
                        ),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    (names, errors)
}

// YAML 1.2.2 [202] puts the BOM in the document prefix and [63] makes the
// indentation of a line its spaces, so the BOM does not change the indentation
// of the first line.
#[tokio::test]
async fn should_open_a_document_with_an_indented_first_line_after_a_bom() {
    let (names, errors) =
        symbol_names_and_errors("\u{FEFF}  a: 1\n  b: 2\n", "file:///test/bom-indent.yaml").await;
    assert_eq!(errors, Vec::<(u32, u32)>::new());
    // The BOM is one UTF-16 code unit of the first line (LSP 3.17, "Position").
    assert_eq!(names, [("a".to_owned(), (0, 3)), ("b".to_owned(), (1, 2))]);
}

#[tokio::test]
async fn should_report_an_error_for_a_bom_line_whose_later_line_leaves_the_sequence() {
    let (_, errors) = symbol_names_and_errors(
        "\u{FEFF}  - \"k\": v\n  c: d\n",
        "file:///test/bom-indent-error.yaml",
    )
    .await;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0], (1, 2), "{errors:?}");
}
