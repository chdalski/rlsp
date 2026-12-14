// SPDX-License-Identifier: MIT

//! The line and the column of an error are the ones of its byte offset.
//!
//! Checked on every yaml-test-suite input that ends in an error.  The check
//! counts from the text, not with the parser's `LineIndex`.

use std::path::PathBuf;
use std::time::Duration;

use rstest::rstest;

use super::error_offset_support::error_off_its_byte_offset;
use super::load_cases_from_file;

#[rstest]
#[timeout(Duration::from_secs(60))]
pub fn an_error_of_a_suite_input_has_the_line_and_column_of_its_byte_offset(
    #[files("../tests/yaml-test-suite/src/*.yaml")] path: PathBuf,
) {
    let off: Vec<String> = load_cases_from_file(&path)
        .iter()
        .filter_map(|case| {
            error_off_its_byte_offset(&case.yaml).map(|why| {
                format!(
                    "{}[{}] {}: {:?}: {why}",
                    case.file, case.index, case.name, case.yaml
                )
            })
        })
        .collect();
    assert!(off.is_empty(), "{}", off.join("\n"));
}
