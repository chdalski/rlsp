// SPDX-License-Identifier: MIT

//! The line and the column of an error are the ones of its byte offset.
//!
//! Checked on every yaml-test-suite input that ends in an error.  The check
//! counts from the text, not with the parser's `LineIndex`.
//!
//! A byte order mark is a character of its line, so the column of an error
//! after one counts it, though the mark is no part of the line's indentation.

use std::path::PathBuf;
use std::time::Duration;

use rlsp_yaml_parser::loader::LoadError;
use rlsp_yaml_parser::{load, parse_events};
use rstest::rstest;

use super::error_offset_support::error_off_its_byte_offset;
use super::load_cases_from_file;
use super::position_support::position_at;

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

#[rstest]
#[case::control_character_in_a_value("\u{FEFF}k: \x07", 1, 4)]
#[case::control_character_in_a_flow_sequence("\u{FEFF}- [a, \x01]", 1, 7)]
#[case::mark_on_the_second_line("# c\n\u{FEFF}a: @x", 2, 4)]
#[case::second_mark("\u{FEFF}\u{FEFF}a", 1, 1)]
#[case::mark_after_crlf_lines("a\r\n...\r\n\u{FEFF}k: \x07", 3, 4)]
#[case::astral_character_after_the_mark("\u{FEFF}\u{1F600}: \x07", 1, 4)]
#[case::no_mark("k: \x07", 1, 3)]
fn the_column_of_an_error_counts_a_byte_order_mark_before_it(
    #[case] input: &str,
    #[case] line: usize,
    #[case] column: usize,
) {
    let error = parse_events(input).find_map(Result::err).unwrap();
    assert_eq!(
        (error.pos.line, error.pos.column),
        (line, column),
        "{error}"
    );
    assert_eq!(
        position_at(input, error.pos.byte_offset),
        (error.pos.byte_offset, line, column),
        "the expectation of the case is the position of the error's byte"
    );
    let Err(LoadError::Parse { pos, .. }) = load(input) else {
        panic!("load gives no parse error for {input:?}");
    };
    assert_eq!(
        pos, error.pos,
        "load reports the position of the event stream"
    );
}
