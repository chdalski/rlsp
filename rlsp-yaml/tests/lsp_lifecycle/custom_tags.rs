// SPDX-License-Identifier: MIT
use futures::StreamExt;
use rlsp_yaml::server::Backend;
use rstest::rstest;
use serde_json::json;
use tower_lsp::LspService;
use tower_lsp::jsonrpc::Request;
use tower_lsp::lsp_types::NumberOrString;

use super::helpers::*;

pub fn initialize_request_with_custom_tags(id: i64, tags: &[&str]) -> Request {
    let tag_array: Vec<serde_json::Value> = tags.iter().map(|t| json!(t)).collect();
    Request::build("initialize")
        .id(id)
        .params(json!({
            "capabilities": {},
            "processId": null,
            "rootUri": null,
            "initializationOptions": { "customTags": tag_array }
        }))
        .finish()
}

#[tokio::test]
async fn should_emit_unknown_tag_for_tag_not_in_custom_tags_list() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(
        &mut service,
        initialize_request_with_custom_tags(1, &["!include"]),
    )
    .await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/tags.yaml";
    // !unknown is not in the allowed list → unknownTag diagnostic
    send(
        &mut service,
        did_open_notification(uri, "value: !unknown foo\n"),
    )
    .await;

    let diags = service
        .inner()
        .get_diagnostics(uri)
        .expect("diagnostics should exist");
    let unknown_tag_count = diags
        .iter()
        .filter(|d| matches!(d.code.as_ref(), Some(NumberOrString::String(s)) if s == "unknownTag"))
        .count();
    assert_eq!(
        unknown_tag_count, 1,
        "expected 1 unknownTag diagnostic, got: {diags:?}"
    );
}

#[tokio::test]
async fn should_emit_tag_type_mismatch_when_tag_type_annotation_does_not_match_node() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    // Configure !include to expect a scalar, but the YAML has !include on a mapping
    send(
        &mut service,
        initialize_request_with_custom_tags(1, &["!include scalar", "!ref"]),
    )
    .await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/tag-type.yaml";
    // !include expects scalar but gets a mapping → tagTypeMismatch
    // !ref has no type annotation → no diagnostic (it's in the allowed list)
    send(
        &mut service,
        did_open_notification(uri, "a: !include {key: val}\nb: !ref bar\n"),
    )
    .await;

    let diags = service
        .inner()
        .get_diagnostics(uri)
        .expect("diagnostics should exist");
    let mismatch_count = diags
        .iter()
        .filter(|d| {
            matches!(d.code.as_ref(), Some(NumberOrString::String(s)) if s == "tagTypeMismatch")
        })
        .count();
    let has_unknown = diags
        .iter()
        .any(|d| matches!(d.code.as_ref(), Some(NumberOrString::String(s)) if s == "unknownTag"));
    assert_eq!(
        mismatch_count, 1,
        "expected 1 tagTypeMismatch diagnostic for !include on mapping, got: {diags:?}"
    );
    assert!(
        !has_unknown,
        "!ref is in allowed list and has no type annotation — no unknownTag expected, got: {diags:?}"
    );
}

#[tokio::test]
async fn should_emit_no_diagnostic_when_tag_type_annotation_matches_node() {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    // Configure !include to expect a scalar; YAML has a scalar → no diagnostic
    send(
        &mut service,
        initialize_request_with_custom_tags(1, &["!include scalar"]),
    )
    .await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/tag-match.yaml";
    send(
        &mut service,
        did_open_notification(uri, "value: !include path/to/file.yaml\n"),
    )
    .await;

    let diags = service
        .inner()
        .get_diagnostics(uri)
        .expect("diagnostics should exist");
    let has_tag_diag = diags.iter().any(|d| {
        matches!(d.code.as_ref(), Some(NumberOrString::String(s)) if s == "unknownTag" || s == "tagTypeMismatch")
    });
    assert!(
        !has_tag_diag,
        "scalar !include matches expected type scalar — no tag diagnostics expected, got: {diags:?}"
    );
}

#[rstest]
#[case::lf("\n")]
#[case::crlf("\r\n")]
#[case::lone_cr("\r")]
#[tokio::test]
async fn should_allow_exactly_the_tags_of_the_modeline_for_every_line_break(
    #[case] line_break: &str,
) {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));
    send(&mut service, initialize_request(1)).await;
    send(&mut service, initialized_notification()).await;

    let uri = "file:///test/tags-modeline-breaks.yaml";
    let text = [
        "# yaml-language-server: $tags=!include,!ref",
        "a: !include x",
        "b: !ref y",
        "c: !other z",
        "",
    ]
    .join(line_break);
    send(&mut service, did_open_notification(uri, &text)).await;

    let diags = service
        .inner()
        .get_diagnostics(uri)
        .expect("diagnostics should exist");
    let unknown_tag_lines: Vec<u32> = diags
        .iter()
        .filter(|d| matches!(d.code.as_ref(), Some(NumberOrString::String(s)) if s == "unknownTag"))
        .map(|d| d.range.start.line)
        .collect();
    assert_eq!(
        unknown_tag_lines,
        vec![3],
        "only !other is unknown; !include and !ref come from the modeline, got: {diags:?}"
    );
}

#[rstest]
#[case::without_bom("", false)]
#[case::with_bom("\u{FEFF}", false)]
#[case::without_modeline("", true)]
#[tokio::test]
async fn should_read_the_tags_modeline_on_line_one_with_or_without_a_bom(
    #[case] bom: &str,
    #[case] omit_modeline: bool,
) {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));

    send(
        &mut service,
        initialize_request_with_custom_tags(1, &["!include"]),
    )
    .await;
    send(&mut service, initialized_notification()).await;

    let modeline = if omit_modeline {
        ""
    } else {
        "# yaml-language-server: $tags=!x\n"
    };
    let uri = "file:///test/bom-tags.yaml";
    let text = format!("{bom}{modeline}value: !x foo\n");
    send(&mut service, did_open_notification(uri, &text)).await;

    let has_unknown_tag = service
        .inner()
        .get_diagnostics(uri)
        .expect("diagnostics should exist")
        .iter()
        .any(|d| matches!(d.code.as_ref(), Some(NumberOrString::String(s)) if s == "unknownTag"));
    assert_eq!(
        has_unknown_tag, omit_modeline,
        "unknownTag is reported exactly when the modeline is missing"
    );
}

// A tag diagnostic starts at its tag, so the suppression comment goes on the
// line before the tag, also when the tagged node starts a line later or is
// empty.
#[rstest]
#[case::unknown_tag_above_a_collection("!other", "unknownTag", "k: !t\n  a: 1\n")]
#[case::unknown_tag_on_an_empty_node("!other", "unknownTag", "k: !t\n")]
#[case::type_mismatch_above_a_collection("!t scalar", "tagTypeMismatch", "k: !t\n  a: 1\n")]
#[case::type_mismatch_on_an_empty_node("!t mapping", "tagTypeMismatch", "k: !t\n")]
#[tokio::test]
async fn a_comment_on_the_line_before_the_tag_suppresses_its_diagnostic(
    #[case] allowed: &str,
    #[case] code: &str,
    #[case] yaml: &str,
) {
    let (mut service, socket) = LspService::new(Backend::new);
    tokio::spawn(socket.for_each(|_| async {}));
    send(
        &mut service,
        initialize_request_with_custom_tags(1, &[allowed]),
    )
    .await;
    send(&mut service, initialized_notification()).await;

    let reported = "file:///test/tag-reported.yaml";
    send(
        &mut service,
        did_open_notification(reported, &format!("# a comment\n{yaml}")),
    )
    .await;
    let suppressed = "file:///test/tag-suppressed.yaml";
    send(
        &mut service,
        did_open_notification(
            suppressed,
            &format!("# rlsp-yaml-disable-next-line {code}\n{yaml}"),
        ),
    )
    .await;

    let code = Some(NumberOrString::String(code.to_string()));
    let reported = service.inner().get_diagnostics(reported).unwrap();
    assert!(reported.iter().any(|d| d.code == code), "{reported:?}");
    let suppressed = service.inner().get_diagnostics(suppressed).unwrap();
    assert!(!suppressed.iter().any(|d| d.code == code), "{suppressed:?}");
}
