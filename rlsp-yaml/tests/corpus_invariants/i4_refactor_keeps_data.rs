use std::path::Path;

use rlsp_yaml::editing::code_actions::code_actions;
use rlsp_yaml::editing::formatter::YamlFormatOptions;
use rlsp_yaml::parser::parse_yaml;
use tower_lsp::lsp_types::{CodeActionKind, Position, Range};

use super::i2_range_validity::char_count;
use super::i3_code_action_round_trip::apply_text_edits;
use super::shared::{collect_all_diagnostics, documents_equivalent, fmt_range};

/// A `refactor.rewrite` action changes how the data is written, not the data:
/// the text after each such action loads to the same data as the text before.
/// (A quick fix may change the data on purpose, so only these actions count.)
pub fn check_i4_refactor_keeps_data(path: &Path, text: &str) -> Result<(), String> {
    let parse_result = parse_yaml(text);
    let all_diagnostics = collect_all_diagnostics(&parse_result.documents);

    let lines: Vec<&str> = text.lines().collect();
    let last_line = lines.len().saturating_sub(1) as u32;
    let last_char = lines.last().map_or(0, |l| char_count(l) as u32);
    let whole_file = Range::new(Position::new(0, 0), Position::new(last_line, last_char));

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown");
    let uri = tower_lsp::lsp_types::Url::parse(&format!("file:///corpus/{file_name}"))
        .expect("valid URI");

    let actions = code_actions(
        &parse_result.documents,
        text,
        whole_file,
        &all_diagnostics,
        &uri,
        &YamlFormatOptions::default(),
    );

    for action in &actions {
        if action.kind.as_ref() != Some(&CodeActionKind::REFACTOR_REWRITE) {
            continue;
        }
        let Some(edit) = &action.edit else {
            continue;
        };
        let Some(changes) = &edit.changes else {
            continue;
        };
        let Some(text_edits) = changes.get(&uri) else {
            continue;
        };
        if text_edits.is_empty() {
            continue;
        }

        let edited = apply_text_edits(text, text_edits);
        if let Err(difference) = same_loaded_data(text, &edited) {
            let (diag_code, diag_range) = action
                .diagnostics
                .as_ref()
                .and_then(|v| v.first())
                .map_or_else(
                    || ("<no-code>".to_string(), "unknown".to_string()),
                    |d| {
                        let code = d
                            .code
                            .as_ref()
                            .map_or_else(|| "<no-code>".to_string(), |c| format!("{c:?}"));
                        (code, fmt_range(d.range))
                    },
                );
            return Err(format!(
                r#"action "{}": edit for diagnostic {} at {} changed the loaded data: {}"#,
                action.title, diag_code, diag_range, difference
            ));
        }
    }

    Ok(())
}

/// `Ok` when `after` loads to the same data as `before`: the same documents,
/// and in each the same nodes with the same tags, values, anchors and aliases.
/// `Err` names the first difference.
pub fn same_loaded_data(before: &str, after: &str) -> Result<(), String> {
    documents_equivalent(&parse_yaml(before).documents, &parse_yaml(after).documents)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::another_style("k: [a, b]\n", "k:\n  - a\n  - b\n")]
    #[case::another_scalar_style("k: 'a'\n", "k: a\n")]
    #[case::comments_do_not_count("k: v # c\n", "k: v\n")]
    fn text_that_loads_to_the_same_data_passes(#[case] before: &str, #[case] after: &str) {
        assert_eq!(same_loaded_data(before, after), Ok(()));
    }

    // Each of these is a change a style conversion made before it was fixed.
    #[rstest]
    #[case::lost_collection_tag("k: [!!set {a, b}, c]\n", "k:\n  - { a: , b:  }\n  - c\n")]
    #[case::entry_moved_to_another_mapping("- k: {a: 1}\n", "- k:\n  a: 1\n")]
    #[case::lost_value("k: [a, b]\n", "k:\n  - a\n")]
    #[case::another_scalar("k: [a, b]\n", "k:\n  - a\n  - c\n")]
    #[case::text_that_does_not_load("k: [[a, b], d]\n", "k: [\n  - a\n  - b, d]\n")]
    #[case::another_number_of_documents("a: 1\n", "a: 1\n---\nb: 2\n")]
    fn text_that_loads_to_other_data_fails(#[case] before: &str, #[case] after: &str) {
        let result = same_loaded_data(before, after);

        assert!(
            result.is_err(),
            "{before:?} and {after:?} count as the same data"
        );
    }

    // The check runs on real code actions: it fails for none of the style
    // conversions the corpus document below offers.
    #[test]
    fn a_document_whose_refactor_actions_keep_the_data_passes() {
        let text = "k: [a, !!set {b}]\nm:\n  x: 1\n";

        assert_eq!(
            check_i4_refactor_keeps_data(Path::new("inline-test.yml"), text),
            Ok(())
        );
    }
}
