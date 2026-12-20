// SPDX-License-Identifier: MIT
//
// Pins that the published diagnostics and the answers of the requests
// describe the same load of a document: after `didOpen`, after `didChange`,
// after a change of `maxNestingDepth`, and after a watched-file event.
use rlsp_yaml::server::Backend;
use serde_json::json;
use tower_lsp::LspService;
use tower_lsp::lsp_types::{Diagnostic, NumberOrString};

use super::configuration::did_change_configuration_notification;
use super::helpers::*;
use super::nesting_depth::{diagnostics_of, has_symbols};
use super::watched_files::did_change_watched_files_notification;

const LOADS: &str = "name: value\nitems:\n  - 1\n";
/// The unclosed flow sequence keeps the text from loading.
const DOES_NOT_LOAD: &str = "name: value\nitems: [1, 2\n";
/// Three nested block mappings: loads with a limit of 3, not with 2.
const THREE_LEVELS: &str = "a:\n  b:\n    c: 1\n";

fn is_syntax_error(diagnostic: &Diagnostic) -> bool {
    diagnostic.code == Some(NumberOrString::String("yamlSyntax".to_string()))
}

/// The document did not load: one syntax diagnostic, and no symbol, which
/// `documentSymbol` finds only in a document the store holds an AST of.
async fn assert_not_loaded(service: &mut LspService<Backend>, uri: &str) {
    let diagnostics = diagnostics_of(service, uri);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert!(diagnostics.iter().all(is_syntax_error), "{diagnostics:?}");
    assert!(!has_symbols(service, uri).await);
}

async fn assert_loaded(service: &mut LspService<Backend>, uri: &str) {
    let diagnostics = diagnostics_of(service, uri);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert!(has_symbols(service, uri).await);
}

#[tokio::test]
async fn opening_a_text_with_a_syntax_error_gives_its_diagnostic_and_no_ast() {
    let uri = "file:///test/agree-open.yaml";
    let (mut service, _log) = start_server(json!({})).await;

    send(&mut service, did_open_notification(uri, DOES_NOT_LOAD)).await;

    assert_not_loaded(&mut service, uri).await;
}

#[tokio::test]
async fn each_change_gives_the_diagnostics_and_the_ast_of_the_new_text() {
    let uri = "file:///test/agree-change.yaml";
    let (mut service, _log) = start_server(json!({})).await;
    send(&mut service, did_open_notification(uri, LOADS)).await;
    assert_loaded(&mut service, uri).await;

    send(&mut service, did_change_notification(uri, DOES_NOT_LOAD, 2)).await;
    assert_not_loaded(&mut service, uri).await;

    send(&mut service, did_change_notification(uri, LOADS, 3)).await;
    assert_loaded(&mut service, uri).await;
}

#[tokio::test]
async fn each_change_of_the_limit_gives_the_diagnostics_and_the_ast_of_the_new_limit() {
    let uri = "file:///test/agree-limit.yaml";
    let (mut service, _log) = start_server(json!({ "maxNestingDepth": 3 })).await;
    send(&mut service, did_open_notification(uri, THREE_LEVELS)).await;
    assert_loaded(&mut service, uri).await;

    send(
        &mut service,
        did_change_configuration_notification(&json!({ "maxNestingDepth": 2 })),
    )
    .await;
    assert_not_loaded(&mut service, uri).await;

    send(
        &mut service,
        did_change_configuration_notification(&json!({ "maxNestingDepth": 3 })),
    )
    .await;
    assert_loaded(&mut service, uri).await;
}

#[tokio::test]
async fn a_watched_file_event_publishes_every_open_document_again_unchanged() {
    let (loads, does_not_load) = (
        "file:///test/agree-watched-a.yaml",
        "file:///test/agree-watched-b.yaml",
    );
    let (mut service, socket) = LspService::new(Backend::new);
    let mut published = collect_published_diagnostics(socket);
    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;
    send(&mut service, did_open_notification(loads, LOADS)).await;
    send(
        &mut service,
        did_open_notification(does_not_load, DOES_NOT_LOAD),
    )
    .await;
    publishes_before_sentinel(&mut service, &mut published, 1).await;
    let before = [loads, does_not_load].map(|uri| diagnostics_of(&service, uri));

    send(&mut service, did_change_watched_files_notification(loads)).await;

    let after = publishes_before_sentinel(&mut service, &mut published, 2).await;
    for (uri, diagnostics) in [loads, does_not_load].into_iter().zip(before) {
        let again: Vec<_> = after
            .iter()
            .filter(|publication| publication.uri.as_str() == uri)
            .collect();
        assert_eq!(again.len(), 1, "{uri}: {after:?}");
        assert!(
            again.iter().all(|p| p.diagnostics == diagnostics),
            "{uri}: {after:?}"
        );
    }
    assert_loaded(&mut service, loads).await;
    assert_not_loaded(&mut service, does_not_load).await;
}

/// LSP 3.17, "Did Change Text Document": a client opens a document before it
/// changes it. A change of a document that was never opened is not stored and
/// gets no diagnostics; opening it afterwards gives the usual ones.
#[tokio::test]
async fn a_change_of_a_document_that_was_never_opened_publishes_nothing() {
    let uri = "file:///test/agree-never-opened.yaml";
    let (mut service, socket) = LspService::new(Backend::new);
    let mut published = collect_published_diagnostics(socket);
    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    send(&mut service, did_change_notification(uri, DOES_NOT_LOAD, 2)).await;

    let after_change = publishes_before_sentinel(&mut service, &mut published, 1).await;
    assert!(after_change.is_empty(), "{after_change:?}");

    send(&mut service, did_open_notification(uri, DOES_NOT_LOAD)).await;

    let after_open = publishes_before_sentinel(&mut service, &mut published, 2).await;
    assert_eq!(after_open.len(), 1, "{after_open:?}");
    assert_not_loaded(&mut service, uri).await;
}
