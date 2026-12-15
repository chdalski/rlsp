// SPDX-License-Identifier: MIT
//
// The check that an error stands at a place the test names in the text.
// Imported via `mod error_position_support;`, next to `mod position_support;`.

use rlsp_yaml_parser::parse_events;

use crate::position_support::position_at;

/// Asserts that the first error of `input` stands at the byte `at`: its byte
/// offset, its line and its column are the ones counted from the text.  The
/// test names the place in the text: `input.rfind("x").unwrap()` for a
/// character, `input.len()` for the end of the input.
pub fn assert_first_error_at(input: &str, at: usize) {
    let error = parse_events(input).find_map(Result::err);
    assert!(error.is_some(), "no error in {input:?}");
    let Some(error) = error else { return };
    assert_eq!(
        (error.pos.byte_offset, error.pos.line, error.pos.column),
        position_at(input, at),
        "{error} in {input:?}"
    );
}
