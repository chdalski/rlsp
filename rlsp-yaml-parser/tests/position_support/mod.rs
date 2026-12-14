// SPDX-License-Identifier: MIT
//
// The position of a byte of a text, counted from the text alone.  Tests use it
// to say where an error or a node must stand without asking the parser, whose
// own counting (`LineIndex`) is what they check.  Imported via
// `mod position_support;`.  It stays apart from `support` because a test crate
// that imports a module and leaves one of its functions unused fails the
// dead-code lint.

/// Position of the byte `offset` of `input`: the offset, the line (from 1) and
/// the column (from 0, in code points).  `\n`, `\r\n` and a lone `\r` each end
/// a line; every other character is one column, a byte order mark too.
pub fn position_at(input: &str, offset: usize) -> (usize, usize, usize) {
    let (mut line, mut column) = (1, 0);
    let mut chars = input[..offset].chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\n' || (c == '\r' && chars.peek() != Some(&'\n')) {
            line += 1;
            column = 0;
        } else if c != '\r' {
            column += 1;
        }
    }
    (offset, line, column)
}
