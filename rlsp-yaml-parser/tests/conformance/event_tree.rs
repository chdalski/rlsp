// SPDX-License-Identifier: MIT
//
// Event conformance test: for every valid case of the yaml-test-suite that has
// a `tree` field, the events of `parse_events` equal that field, event by
// event: kind, anchor, tag, style, and value.  The field is in the notation of
// `libfyaml_events`.

use std::path::PathBuf;

use rstest::rstest;

use super::libfyaml_events::render_events;
use super::load_cases_from_file;

/// The lines of an event tree without the indentation that shows its nesting.
fn event_lines(tree: &str) -> Vec<&str> {
    tree.lines()
        .map(str::trim_start)
        .filter(|line| !line.is_empty())
        .collect()
}

#[rstest]
fn events_of_valid_suite_case_equal_its_tree(
    #[files("../tests/yaml-test-suite/src/*.yaml")] path: PathBuf,
) {
    for case in load_cases_from_file(&path) {
        let Some(tree) = case.tree.as_deref().filter(|_| !case.fail) else {
            continue;
        };
        let events = render_events(&case.yaml);
        assert_eq!(
            events.as_deref().map(event_lines),
            Ok(event_lines(tree)),
            "{}[{}]",
            case.file,
            case.index
        );
    }
}
