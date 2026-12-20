// SPDX-License-Identifier: MIT

#![expect(
    clippy::expect_used,
    missing_docs,
    reason = "bench setup panics are acceptable"
)]

mod fixtures;

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use futures::StreamExt;
use rlsp_yaml::analysis::semantic_tokens::{absolute_tokens, encode_deltas};
use rlsp_yaml::completion::complete_at;
use rlsp_yaml::document_store::DocumentStore;
use rlsp_yaml::server::Backend;
use rlsp_yaml_parser::node::Document;
use rlsp_yaml_parser::{DEFAULT_MAX_NESTING_DEPTH, Span};
use serde_json::json;
use tower::Service;
use tower_lsp::LspService;
use tower_lsp::jsonrpc::Request;
use tower_lsp::lsp_types::{Position, Url};

// ──────────────────────────────────────────────────────────────────────────────
// Tier 2 — user-perceivable latency benchmarks
// ──────────────────────────────────────────────────────────────────────────────

/// Completion at varying cursor depths with schema.
///
/// Measures schema path resolution cost as cursor depth increases.
/// Uses `generate_nested_yaml(20, 3)` — each nesting level adds 3 lines
/// (2 leaf properties + 1 nested mapping key).
fn bench_completion(c: &mut Criterion) {
    let schema = fixtures::generate_schema(50, 3);
    let text = fixtures::generate_nested_yaml(20, 3);
    // Completion now uses rlsp-yaml-parser types.
    let docs: Vec<Document<Span>> = rlsp_yaml_parser::load(&text).unwrap_or_default();

    // Cursor positions at known nesting depths.
    // Each depth level occupies 3 lines: 2 leaf props + 1 nested key.
    // Line = depth * 3, col = depth * 2 (indentation of leaf key).
    let positions = [
        ("root", Position::new(0, 0)),
        ("depth_3", Position::new(9, 6)),
        ("depth_8", Position::new(24, 16)),
    ];

    // The same request in the realistic document: the cursor on a key four
    // mappings deep, below comments, block scalars and non-ASCII text.
    let realistic = fixtures::realistic();
    let realistic_docs: Vec<Document<Span>> =
        rlsp_yaml_parser::load(&realistic).expect("bench fixture must parse");
    let (line, column) = fixtures::position_after(&realistic, "service12:", "memory:");
    let realistic_pos = Position::new(line, column);

    let mut group = c.benchmark_group("completion");
    for (label, pos) in positions {
        group.bench_with_input(BenchmarkId::from_parameter(label), &pos, |b, pos| {
            b.iter(|| complete_at(&docs, *pos, Some(&schema)));
        });
    }
    group.bench_with_input(
        BenchmarkId::from_parameter("realistic"),
        &realistic_pos,
        |b, pos| {
            b.iter(|| complete_at(&realistic_docs, *pos, Some(&schema)));
        },
    );
    group.finish();
}

/// Semantic token scan across document sizes.
///
/// Pure text scan — measures O(n) scaling with document size.
fn bench_semantic_tokens(c: &mut Criterion) {
    let sizes = [
        ("tiny", fixtures::tiny()),
        ("medium", fixtures::medium()),
        ("large", fixtures::large()),
        ("huge", fixtures::huge()),
        ("realistic", fixtures::realistic()),
    ];

    let mut group = c.benchmark_group("semantic_tokens");
    for (name, text) in &sizes {
        group.bench_with_input(BenchmarkId::from_parameter(name), text, |b, text| {
            let docs = rlsp_yaml_parser::load(text).expect("bench fixture must parse");
            b.iter(|| encode_deltas(absolute_tokens(&docs, text)));
        });
    }
    group.finish();
}

/// `DocumentStore::change()` — measures the parse cost.
///
/// Each call re-parses via rlsp-yaml-parser.
/// The document is pre-opened so only the change path is measured.
fn bench_document_store_change(c: &mut Criterion) {
    let sizes = [
        ("tiny", fixtures::tiny()),
        ("medium", fixtures::medium()),
        ("large", fixtures::large()),
        ("huge", fixtures::huge()),
        ("realistic", fixtures::realistic()),
    ];

    let uri: Url = "file:///bench/doc.yaml"
        .parse()
        .expect("valid URI in benchmark setup");

    let mut group = c.benchmark_group("document_store_change");
    for (name, text) in &sizes {
        // Pre-open the document so `change` only measures the update path.
        let mut store = DocumentStore::new();
        store.open(uri.clone(), text.clone(), DEFAULT_MAX_NESTING_DEPTH);

        group.bench_with_input(BenchmarkId::from_parameter(name), text, |b, text| {
            b.iter(|| store.change(&uri, text.clone(), DEFAULT_MAX_NESTING_DEPTH));
        });
    }
    group.finish();
}

/// One `textDocument/didChange` through the server: the store takes the new
/// text, the validators run, and the diagnostics are published.
///
/// The server is initialized, so its notifications reach the client side.
/// The setup's messages are read before the measurement, and each measured
/// call hands the turn to the client side once, which reads the diagnostics
/// that call published. No schema is associated with the
/// document and `schemaStore` is off, so the measured path consults no schema
/// source and reaches no network. Everything runs on one thread: the runtime
/// polls the server and the client side in turn.
fn bench_server_did_change(c: &mut Criterion) {
    let uri = "file:///bench/doc.yaml";
    let text = fixtures::realistic();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a current-thread runtime in benchmark setup");
    let (mut service, socket) = LspService::new(Backend::new);
    runtime.spawn(socket.for_each(|_| async {}));
    let notification =
        |method: &'static str, params| Request::build(method).params(params).finish();
    let setup = [
        Request::build("initialize")
            .id(1)
            .params(json!({
                "capabilities": {},
                "processId": null,
                "rootUri": null,
                "initializationOptions": { "schemaStore": false }
            }))
            .finish(),
        notification("initialized", json!({})),
        notification(
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": uri, "languageId": "yaml", "version": 1, "text": text } }),
        ),
    ];
    for request in setup {
        runtime
            .block_on(service.call(request))
            .expect("the server answers the setup of the benchmark");
    }
    // Let the client side read what the setup sent, so that a measured call
    // reads only its own notification.
    runtime.block_on(tokio::task::yield_now());
    let did_change = notification(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": 2 },
            "contentChanges": [{ "text": text }]
        }),
    );

    let mut group = c.benchmark_group("server_did_change");
    group.bench_function("realistic", |b| {
        b.iter(|| {
            runtime.block_on(async {
                let answer = service
                    .call(did_change.clone())
                    .await
                    .expect("the server takes the change");
                // Hand the turn to the client side, which reads the published
                // diagnostics before the call ends.
                tokio::task::yield_now().await;
                answer
            })
        });
    });
    group.finish();
}

criterion_group!(
    benches,
    bench_completion,
    bench_semantic_tokens,
    bench_document_store_change,
    bench_server_did_change
);
criterion_main!(benches);
