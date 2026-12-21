// SPDX-License-Identifier: MIT
//! The schema checks follow the tag the author wrote on a scalar.
use serde_json::json;
use tower_lsp::lsp_types::NumberOrString;

use super::helpers::*;

const SCHEMA_URL: &str = "https://example.com/scalar-reading.json";
const DOC_URI: &str = "file:///test/scalar-reading.yaml";

#[tokio::test]
async fn should_publish_no_numeric_diagnostic_for_a_scalar_with_a_written_string_tag() {
    let schema = json!({
        "properties": { "tagged": { "maximum": 3 }, "plain": { "maximum": 3 } }
    });
    let (mut service, mut log) = start_server(json!({})).await;
    service.inner().seed_schema_cache(
        SCHEMA_URL,
        rlsp_yaml::schema::parse_schema(&schema).expect("test schema"),
    );

    let text = format!("# yaml-language-server: $schema={SCHEMA_URL}\ntagged: !!str 5\nplain: 5\n");
    send(&mut service, did_open_notification(DOC_URI, &text)).await;
    warnings_before_sentinel(&mut service, &mut log).await;

    let diagnostics = service
        .inner()
        .get_diagnostics(DOC_URI)
        .expect("diagnostics should exist");
    let found: Vec<_> = diagnostics
        .iter()
        .map(|d| (d.range.start.line, d.code.clone()))
        .collect();
    // Only `plain: 5` on the third line is a number above the maximum.
    assert_eq!(
        found,
        [(2, Some(NumberOrString::String("schemaMaximum".to_string())))],
        "{diagnostics:?}"
    );
}
