// SPDX-License-Identifier: MIT
//
// The check that the line and the column of an error are the ones of its byte
// offset.  Imported via `mod error_offset_support;`, next to
// `mod position_support;`.

use rlsp_yaml_parser::parse_events;

use crate::position_support::position_at;

/// What is wrong with the position of the first error of `input`, if it has
/// an error: its line and column must be the ones counted from the text at
/// its byte offset.
///
/// One condition is exempt: a byte order mark before the error on the error's
/// line.  The parser does not count the mark in the column there.
///
/// The check reads a bounded number of events, so a stream that never ends is
/// an input without an error here and not a test that hangs.
pub fn error_off_its_byte_offset(input: &str) -> Option<String> {
    let error = parse_events(input).take(10_000).find_map(Result::err)?;
    let at = error.pos.byte_offset;
    if !input.is_char_boundary(at) {
        return Some(format!("{error}: byte {at} is inside a character"));
    }
    let (_, line, column) = position_at(input, at);
    let line_start = input[..at].rfind(['\n', '\r']).map_or(0, |end| end + 1);
    let mark_before_the_error = input[line_start..at].contains('\u{FEFF}');
    ((error.pos.line, error.pos.column) != (line, column) && !mark_before_the_error)
        .then(|| format!("{error}: the text has line {line}, column {column} at byte {at}"))
}
