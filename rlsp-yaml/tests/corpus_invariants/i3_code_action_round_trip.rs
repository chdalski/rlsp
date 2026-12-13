use std::path::Path;

use rlsp_yaml::editing::code_actions::code_actions;
use rlsp_yaml::editing::formatter::YamlFormatOptions;
use rlsp_yaml::parser::parse_yaml;
use rlsp_yaml_parser::{Event, parse_events};
use tower_lsp::lsp_types::{Position, Range, TextEdit};

use super::i2_range_validity::char_count;
use super::shared::{
    collect_all_diagnostics, collect_error_diagnostics, error_key, error_key_set, fmt_range,
};

/// The text after each code action has no error the text before did not have,
/// and holds the same comments, compared by their text and their number.
pub fn check_i3_code_action_round_trip(path: &Path, text: &str) -> Result<(), String> {
    let parse_result = parse_yaml(text);
    let docs = parse_result.documents;
    let all_diagnostics = collect_all_diagnostics(&docs);

    // Build pre-edit error set: only DiagnosticSeverity::Error entries.
    let pre_edit_errors = error_key_set(&collect_error_diagnostics(text));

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
        &docs,
        text,
        whole_file,
        &all_diagnostics,
        &uri,
        &YamlFormatOptions::default(),
    );

    for action in &actions {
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
        let post_edit_diagnostics = collect_error_diagnostics(&edited);
        let post_edit_errors = error_key_set(&post_edit_diagnostics);
        let new_error_keys: Vec<_> = post_edit_errors.difference(&pre_edit_errors).collect();

        if !new_error_keys.is_empty() {
            // Find the triggering diagnostic for the action (first associated diag, if any)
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
                        let range = fmt_range(d.range);
                        (code, range)
                    },
                );

            // Find the full diagnostic for the first new error key.
            let new_key = new_error_keys[0];
            let new_diag = post_edit_diagnostics
                .iter()
                .find(|d| &error_key(d) == new_key)
                .expect("key came from this collection");
            let new_code = new_diag
                .code
                .as_ref()
                .map_or_else(|| "<no-code>".to_string(), |c| format!("{c:?}"));
            let new_range = fmt_range(new_diag.range);
            return Err(format!(
                r#"action "{}": edit for diagnostic {} at {} introduced new error [{}] "{}" at {}"#,
                action.title, diag_code, diag_range, new_code, new_diag.message, new_range
            ));
        }

        // After the error check: the parser stops at a syntax error, so text
        // that does not load would show here as lost comments.
        if let Err(difference) = same_comments(text, &edited) {
            return Err(format!(
                r#"action "{}": edit changed the comments: {difference}"#,
                action.title
            ));
        }
    }

    Ok(())
}

/// `Ok` when `after` holds the comments of `before`: the same texts, each as
/// often.  Where a comment stands is not compared.  `Err` names the first
/// comment that `after` holds less often or more often than `before`.
pub fn same_comments(before: &str, after: &str) -> Result<(), String> {
    let mut before = comment_texts(before);
    let mut after = comment_texts(after);
    before.sort_unstable();
    after.sort_unstable();
    let count = |texts: &[&str], text: &str| texts.iter().filter(|t| **t == text).count();
    let changed = before
        .iter()
        .chain(&after)
        .find(|text| count(&before, text) != count(&after, text));
    changed.map_or(Ok(()), |text| {
        Err(format!(
            "{text:?} is there {} time(s) before and {} time(s) after",
            count(&before, text),
            count(&after, text)
        ))
    })
}

/// The text of every comment the parser finds in `text`, `#` included.
fn comment_texts(text: &str) -> Vec<&str> {
    parse_events(text)
        .filter_map(|event| match event {
            Ok((Event::Comment { .. }, span)) => text.get(span.start as usize..span.end as usize),
            _ => None,
        })
        .collect()
}

/// Apply a list of `TextEdit`s to `text`, working in reverse start-position order so
/// that applying one edit does not shift byte offsets for earlier (lower-position) edits.
///
/// # Panics / undefined behaviour
/// Overlapping edits are the caller's responsibility (LSP spec §3.16.2 forbids them).
/// This function does not detect or guard against overlapping ranges.
pub fn apply_text_edits(text: &str, edits: &[TextEdit]) -> String {
    // Sort edits by start position descending.
    let mut sorted: Vec<&TextEdit> = edits.iter().collect();
    sorted.sort_by(|a, b| {
        b.range
            .start
            .line
            .cmp(&a.range.start.line)
            .then_with(|| b.range.start.character.cmp(&a.range.start.character))
    });

    let mut result = text.to_string();
    for edit in sorted {
        let start_byte = lsp_pos_to_byte_offset(&result, edit.range.start);
        let end_byte = lsp_pos_to_byte_offset(&result, edit.range.end);
        result.replace_range(start_byte..end_byte, &edit.new_text);
    }
    result
}

/// Convert a `Position` of the features (column in code points) to a UTF-8 byte
/// offset in `text`.
pub fn lsp_pos_to_byte_offset(text: &str, pos: Position) -> usize {
    let mut line_start = 0;
    for (i, line) in text.split('\n').enumerate() {
        if i == pos.line as usize {
            // Column is at or past end of line (e.g., pointing to the newline)
            // when the line has no such character.
            return line_start
                + line
                    .char_indices()
                    .nth(pos.character as usize)
                    .map_or(line.len(), |(byte_pos, _)| byte_pos);
        }
        line_start += line.len() + 1; // +1 for '\n'
    }
    // Position past end of text.
    text.len()
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use tower_lsp::lsp_types::{Position, Range, TextEdit};

    use super::*;

    #[rstest]
    #[case::unchanged("k: [a, b] # c\n", "k: [a, b] # c\n")]
    #[case::comment_at_another_place("k: [a, b] # c\n", "k:  # c\n  - a\n  - b\n")]
    #[case::two_comments_in_another_order("a: 1 # x\nb: 2 # y\n", "b: 2 # y\na: 1 # x\n")]
    #[case::hash_inside_a_scalar_is_no_comment("k: 'a # b' # c\n", "k: \"a # b\" # c\n")]
    fn text_with_the_same_comments_passes(#[case] before: &str, #[case] after: &str) {
        assert_eq!(same_comments(before, after), Ok(()));
    }

    // Each of these is a change "to block style" made before it was fixed, or
    // a change to the text of a comment.
    #[rstest]
    #[case::lost_comment(
        "k: [a,\n  # own\n  ]\n",
        "k:\n  - a\n",
        "\"# own\" is there 1 time(s) before and 0 time(s) after"
    )]
    #[case::comment_printed_twice(
        "k:\n  # lead\n  [a, b]\n",
        "k:\n  # lead\n  # lead\n  - a\n  - b\n",
        "\"# lead\" is there 1 time(s) before and 2 time(s) after"
    )]
    #[case::one_of_two_equal_comments_lost(
        "a: 1 # c\nb: 2 # c\n",
        "a: 1 # c\nb: 2\n",
        "\"# c\" is there 2 time(s) before and 1 time(s) after"
    )]
    #[case::comment_text_changed(
        "a: 1 #\tc\n",
        "a: 1 #  c\n",
        "\"#\\tc\" is there 1 time(s) before and 0 time(s) after"
    )]
    #[case::new_comment(
        "a: 1\n",
        "a: 1 # c\n",
        "\"# c\" is there 0 time(s) before and 1 time(s) after"
    )]
    fn text_with_other_comments_fails(
        #[case] before: &str,
        #[case] after: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(same_comments(before, after), Err(expected.to_string()));
    }

    // UT-1: single edit replacing a range
    #[test]
    fn i3_at1_single_edit_replaces_range() {
        let edits = vec![TextEdit {
            range: Range::new(Position::new(0, 6), Position::new(0, 11)),
            new_text: "Rust".to_string(),
        }];
        assert_eq!(apply_text_edits("hello world", &edits), "hello Rust");
    }

    // UT-2: two non-overlapping edits given in forward order; function must re-sort to reverse
    #[test]
    fn i3_at2_two_non_overlapping_edits_applied_in_reverse_order() {
        let edits = vec![
            TextEdit {
                range: Range::new(Position::new(0, 0), Position::new(0, 3)),
                new_text: "X".to_string(),
            },
            TextEdit {
                range: Range::new(Position::new(0, 8), Position::new(0, 11)),
                new_text: "Z".to_string(),
            },
        ];
        assert_eq!(apply_text_edits("abc def ghi", &edits), "X def Z");
    }

    // UT-3: edit at start of text
    #[test]
    fn i3_at3_edit_at_start_of_text() {
        let edits = vec![TextEdit {
            range: Range::new(Position::new(0, 0), Position::new(0, 3)),
            new_text: "NEW".to_string(),
        }];
        assert_eq!(apply_text_edits("old value", &edits), "NEW value");
    }

    // UT-4: edit at end of text
    #[test]
    fn i3_at4_edit_at_end_of_text() {
        let edits = vec![TextEdit {
            range: Range::new(Position::new(0, 5), Position::new(0, 8)),
            new_text: "new".to_string(),
        }];
        assert_eq!(apply_text_edits("key: val", &edits), "key: new");
    }

    // UT-5: edit spanning multiple lines
    #[test]
    fn i3_at5_edit_spanning_multiple_lines() {
        let edits = vec![TextEdit {
            range: Range::new(Position::new(0, 5), Position::new(1, 5)),
            new_text: " MIDDLE ".to_string(),
        }];
        assert_eq!(
            apply_text_edits("line0\nline1\nline2", &edits),
            "line0 MIDDLE \nline2"
        );
    }

    // UT-6: empty new_text deletes range
    #[test]
    fn i3_at6_empty_new_text_deletes_range() {
        let edits = vec![TextEdit {
            range: Range::new(Position::new(0, 5), Position::new(0, 6)),
            new_text: String::new(),
        }];
        assert_eq!(apply_text_edits("hello  world", &edits), "hello world");
    }

    // UT-7: zero-width range inserts text
    #[test]
    fn i3_at7_zero_width_range_inserts_text() {
        let edits = vec![TextEdit {
            range: Range::new(Position::new(0, 3), Position::new(0, 3)),
            new_text: "l".to_string(),
        }];
        assert_eq!(apply_text_edits("helo", &edits), "hello");
    }

    // UT-8: empty edits slice returns text unchanged
    #[test]
    fn i3_at8_empty_edits_returns_text_unchanged() {
        assert_eq!(apply_text_edits("unchanged", &[]), "unchanged");
    }

    // UT-9: edit after multi-byte char uses code-point columns
    #[test]
    fn i3_at9_edit_after_multibyte_char_uses_code_point_columns() {
        // "a😀b" — emoji is 1 code point; 'b' is at col 2
        let edits = vec![TextEdit {
            range: Range::new(Position::new(0, 2), Position::new(0, 3)),
            new_text: "X".to_string(),
        }];
        assert_eq!(apply_text_edits("a\u{1F600}b", &edits), "a\u{1F600}X");
    }
}
