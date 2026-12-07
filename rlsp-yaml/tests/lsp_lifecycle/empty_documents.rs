// SPDX-License-Identifier: MIT
//! A document without content has an empty root at its end (YAML 1.2.2
//! [208]).  What the server reports for that root stands at that place, and
//! the documents around it keep their answers.
use rstest::rstest;
use serde_json::{Value, json};
use tower_lsp::LspService;
use tower_lsp::jsonrpc::Request;
use tower_lsp::lsp_types::NumberOrString;

use rlsp_yaml::server::Backend;

use super::completion::completion_request;
use super::helpers::*;
use super::hover::hover_request;
use super::navigation::document_symbol_request;
use super::selection_ranges::selection_range_request;

const URI: &str = "file:///test/empty-documents.yaml";

async fn result_of(service: &mut LspService<Backend>, request: Request) -> Value {
    send(service, request)
        .await
        .expect("a response")
        .result()
        .expect("a result")
        .clone()
}

/// Every position of `text`, in the UTF-16 columns of the protocol.
fn positions(text: &str) -> Vec<(u32, u32)> {
    text.split('\n')
        .zip(0u32..)
        .flat_map(|(content, line)| {
            let width = content.trim_end_matches('\r').encode_utf16().count();
            (0u32..).take(width + 1).map(move |column| (line, column))
        })
        .collect()
}

#[rstest]
#[case::after_a_document("a: 1\n---\n", json!({ "line": 2, "character": 0 }))]
#[case::without_a_final_line_break("a: 1\n---", json!({ "line": 1, "character": 3 }))]
#[case::with_crlf_line_breaks("a: 1\r\n---\r\n", json!({ "line": 2, "character": 0 }))]
#[case::after_a_line_with_a_surrogate_pair("😀: 1\n---\n", json!({ "line": 2, "character": 0 }))]
#[tokio::test]
async fn symbol_of_a_document_without_content_stands_at_its_end(
    #[case] text: &str,
    #[case] position: Value,
) {
    let mut service = open(text, URI).await;

    let symbols = result_of(&mut service, document_symbol_request(2, URI)).await;

    let second = &symbols[1];
    assert_eq!(second["name"], "Document 2", "{symbols}");
    assert_eq!(
        second["range"],
        json!({ "start": position, "end": position }),
        "{symbols}"
    );
    assert_eq!(second["selectionRange"], second["range"], "{symbols}");
}

#[tokio::test]
async fn symbol_of_a_single_document_without_content_stands_at_its_end() {
    let mut service = open("---\n...\n", URI).await;

    let symbols = result_of(&mut service, document_symbol_request(2, URI)).await;

    let position = json!({ "line": 1, "character": 0 });
    assert_eq!(
        symbols[0]["range"],
        json!({ "start": position, "end": position }),
        "{symbols}"
    );
}

#[tokio::test]
async fn document_before_one_without_content_keeps_its_hover_and_selection() {
    let mut alone = open("a: 1\n", URI).await;
    let mut followed = open("a: 1\n---\n", URI).await;

    let hover = result_of(&mut followed, hover_request(2, URI, 0, 0)).await;
    let selection = result_of(&mut followed, selection_range_request(3, URI, 0, 0)).await;

    assert!(!hover.is_null());
    assert_eq!(
        hover,
        result_of(&mut alone, hover_request(2, URI, 0, 0)).await
    );
    assert_eq!(
        selection,
        result_of(&mut alone, selection_range_request(3, URI, 0, 0)).await
    );
}

/// Without a schema these documents have no completion items, at the marker
/// lines and at the empty root alike; hover and selection answer at every
/// position, the last one of the text included.
#[rstest]
#[case::marker_and_document_end("---\n...\n")]
#[case::after_a_document("a: 1\n---\n")]
#[case::without_a_final_line_break("a: 1\n---")]
#[case::with_crlf_line_breaks("a: 1\r\n---\r\n")]
#[case::after_a_line_with_a_surrogate_pair("😀: 1\n---\n")]
#[tokio::test]
async fn every_position_of_a_text_with_a_document_without_content_is_answered(#[case] text: &str) {
    let mut service = open(text, URI).await;

    for (line, character) in positions(text) {
        let completion = result_of(&mut service, completion_request(2, URI, line, character)).await;
        assert!(completion.is_null(), "({line},{character}): {completion}");
        result_of(&mut service, hover_request(3, URI, line, character)).await;
        let selection = result_of(
            &mut service,
            selection_range_request(4, URI, line, character),
        )
        .await;
        assert!(selection.is_array(), "({line},{character}): {selection}");
    }
}

/// The `---` line of a document without content is a marker line like any
/// other: with a schema, completion offers nothing there, and it still offers
/// the missing keys in the document before it.  (Plan decision "No completion
/// on the `---` line of an empty document".)
#[tokio::test]
async fn completion_with_a_schema_offers_nothing_on_the_marker_line_of_a_document_without_content()
{
    let schema_url = "https://example.com/empty-document-completion.json";
    let schema = json!({
        "type": "object",
        "properties": {
            "a": { "type": "integer" },
            "b": { "type": "string" },
            "c": { "type": "string" }
        }
    });
    let (mut service, mut log) = start_server(json!({})).await;
    service.inner().seed_schema_cache(
        schema_url,
        rlsp_yaml::schema::parse_schema(&schema).expect("test schema"),
    );
    let text = format!("# yaml-language-server: $schema={schema_url}\na: 1\n---\n");
    send(&mut service, did_open_notification(URI, &text)).await;
    warnings_before_sentinel(&mut service, &mut log).await;

    // The order of the items is not part of the answer.
    let labels = |completion: &Value| -> Vec<String> {
        let mut labels: Vec<String> = completion
            .as_array()
            .or_else(|| completion["items"].as_array())
            .into_iter()
            .flatten()
            .filter_map(|item| item["label"].as_str().map(str::to_owned))
            .collect();
        labels.sort();
        labels
    };
    let in_the_first_document = result_of(&mut service, completion_request(2, URI, 1, 0)).await;
    assert_eq!(labels(&in_the_first_document), ["b", "c"]);
    for character in 0..=3 {
        let on_the_marker = result_of(&mut service, completion_request(3, URI, 2, character)).await;
        assert!(
            labels(&on_the_marker).is_empty(),
            "(2,{character}): {on_the_marker}"
        );
    }
}

#[tokio::test]
async fn schema_diagnostic_of_a_document_without_content_stands_at_its_end() {
    let schema_url = "https://example.com/empty-document.json";
    let schema = json!({ "type": "object", "required": ["a"] });
    let (mut service, mut log) = start_server(json!({})).await;
    service.inner().seed_schema_cache(
        schema_url,
        rlsp_yaml::schema::parse_schema(&schema).expect("test schema"),
    );

    let text = format!("# yaml-language-server: $schema={schema_url}\na: 1\n---\n");
    send(&mut service, did_open_notification(URI, &text)).await;
    warnings_before_sentinel(&mut service, &mut log).await;

    let diagnostics = service
        .inner()
        .get_diagnostics(URI)
        .expect("diagnostics should exist");
    let starts: Vec<_> = diagnostics
        .iter()
        .filter(|d| matches!(&d.code, Some(NumberOrString::String(code)) if code == "schemaType"))
        .map(|d| (d.range.start.line, d.range.start.character))
        .collect();
    assert_eq!(starts, [(3, 0)], "{diagnostics:?}");
}
