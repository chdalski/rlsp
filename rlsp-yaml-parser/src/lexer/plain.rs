// SPDX-License-Identifier: MIT

use memchr::memchr2;
use std::borrow::Cow;

use crate::error::Error;
use crate::event_iter::line_mapping::starts_with_value_indicator;
use crate::lines::LineBuffer;
use crate::pos::{Pos, Span};

use super::{Lexer, is_blank_or_comment, is_marker};
use crate::chars::{
    find_non_c_printable, find_non_nb_char, is_c_flow_indicator, is_c_indicator, is_ns_char,
    non_nb_char_error_message, non_printable_error_message,
};
use crate::lines::pos_after_line;

impl<'input> Lexer<'input> {
    /// Try to tokenize a plain scalar starting at the current line.
    ///
    /// Implements YAML 1.2 §7.3.3 `ns-plain` in block context.  The caller
    /// supplies `parent_indent` — the indentation of the innermost open block
    /// collection, or `None` when the scalar is the document's root node:
    /// continuation lines of a scalar inside a collection must be indented past
    /// `parent_indent`, and those of the root node may start at any column
    /// (YAML 1.2.2 [207] `l-bare-document`, [197] `s-l+flow-in-block`: the
    /// root node is at indentation -1).
    ///
    /// Returns `(value, span)` on success or `None` if the current line cannot
    /// start a plain scalar (EOF, blank/comment, or forbidden first character).
    ///
    /// **Borrow contract:** Single-line → `Cow::Borrowed` (zero allocation).
    /// Multi-line → `Cow::Owned` (one allocation for the folded value).
    pub fn try_consume_plain_scalar(
        &mut self,
        parent_indent: Option<usize>,
    ) -> Option<(Cow<'input, str>, Span)> {
        let (leading_spaces, scalar_start_pos, first_value_len) =
            peek_plain_scalar_first_line(&self.buf)?;

        // SAFETY: LineBuffer guarantees consume returns Some when peek returned
        // Some on the same instance (single-threaded, no interleaving).
        let Some(consumed_first) = self.buf.consume_next() else {
            unreachable!("peek returned Some but consume returned None")
        };
        self.current_pos = pos_after_line(&consumed_first);

        // SAFETY: leading_spaces and first_value_len are computed by
        // peek_plain_scalar_first_line from the same line content via
        // char_indices(), guaranteeing char-boundary alignment and bounds.
        let Some(first_value_ref): Option<&'input str> = consumed_first
            .content
            .get(leading_spaces..leading_spaces + first_value_len)
        else {
            unreachable!("scalar slice out of bounds")
        };

        // Detect trailing comment on the same line as the scalar.
        // `scan_plain_line_block` already stopped at `# ` (whitespace-preceded
        // `#`), so the content after `leading_spaces + first_value_len` is
        // either empty, whitespace-only, or `  # comment`.
        // We use char_indices on the suffix — security: byte offsets only.
        let after_scalar_start = leading_spaces + first_value_len;
        if let Some(suffix) = consumed_first.content.get(after_scalar_start..) {
            let suffix_start = crate::pos::advance_within_line(scalar_start_pos, first_value_ref);
            match self.comment_in_suffix(suffix, suffix_start) {
                Ok(Some(comment)) => self.trailing_comment = Some(comment),
                Err(e) => self.plain_scalar_suffix_error = Some(e),
                Ok(None) => {
                    if let Some((bad_i, bad_ch)) = suffix
                        .char_indices()
                        .find(|(_, c)| matches!(*c, '\0' | '\u{FEFF}'))
                    {
                        // Suffix contains NUL (U+0000) or mid-stream BOM (U+FEFF).
                        // These have specific existing error messages — keep them.
                        let bad_col_offset = crate::pos::column_at(
                            consumed_first.content,
                            after_scalar_start + bad_i,
                        );
                        let bad_pos = Pos {
                            byte_offset: consumed_first.pos.byte_offset
                                + after_scalar_start
                                + bad_i,
                            line: consumed_first.pos.line,
                            column: consumed_first.pos.column + bad_col_offset,
                        };
                        self.plain_scalar_suffix_error = Some(Error::invalid_character(
                            bad_pos,
                            format!("invalid character U+{:04X} in plain scalar", bad_ch as u32),
                        ));
                    } else if !self.input_all_printable
                        && let Some((bad_i, bad_ch)) = find_non_c_printable(suffix.as_bytes())
                    {
                        // General c-printable backstop: any non-printable byte in the
                        // suffix that follows the plain scalar value is an error.
                        let bad_col_offset = crate::pos::column_at(
                            consumed_first.content,
                            after_scalar_start + bad_i,
                        );
                        let bad_pos = Pos {
                            byte_offset: consumed_first.pos.byte_offset
                                + after_scalar_start
                                + bad_i,
                            line: consumed_first.pos.line,
                            column: consumed_first.pos.column + bad_col_offset,
                        };
                        self.plain_scalar_suffix_error = Some(Error::invalid_character(
                            bad_pos,
                            non_printable_error_message(bad_ch, "plain scalar"),
                        ));
                    }
                }
            }
        }

        // A trailing comment on the first line terminates the plain scalar —
        // continuation lines after a comment are not part of the scalar.
        let extra = if self.trailing_comment.is_some() || self.plain_scalar_suffix_error.is_some() {
            None
        } else {
            self.collect_plain_continuations(first_value_ref, parent_indent)
        };

        Some(extra.map_or_else(
            || {
                let end_pos = crate::pos::advance_within_line(scalar_start_pos, first_value_ref);
                (
                    Cow::Borrowed(first_value_ref),
                    Span::from_pos(scalar_start_pos, end_pos),
                )
            },
            |(owned, content_end)| {
                (
                    Cow::Owned(owned),
                    Span::from_pos(scalar_start_pos, content_end),
                )
            },
        ))
    }

    /// Collect continuation lines after the first line of a plain scalar.
    ///
    /// Returns the folded value and the position just after the last content
    /// byte if any continuation lines were found (multi-line), or `None` if the
    /// scalar ends after the first line (single-line).  The end position
    /// excludes the line break and any blank lines consumed after the last
    /// content line.
    fn collect_plain_continuations(
        &mut self,
        first_value_ref: &str,
        parent_indent: Option<usize>,
    ) -> Option<(String, Pos)> {
        let mut pending_blanks: usize = 0;
        let mut result: Option<String> = None;
        // Start of the last continuation line and its content up to the last
        // content byte; the scalar's end position is computed from it once.
        let mut last_content: Option<(Pos, &'input str)> = None;

        while let Some(next) = self.buf.peek_next() {
            let trimmed = next.content.trim_start_matches([' ', '\t']);

            // A continuation line inside a collection must be indented past
            // it (`indent > parent_indent`); the root node (`None`) has no
            // parent, so its continuation lines may start at any column
            // (YAML 1.2 spec example 7.12 / tests HS5T).  A tab at the start
            // of a continuation also satisfies `s-separate-in-line` for a
            // collection at column 0.
            let continues = parent_indent.is_none_or(|parent| {
                next.indent > parent || (parent == 0 && next.content.starts_with('\t'))
            });

            // A line of spaces alone is an empty line at any indentation; a
            // white-space line with a tab is one only where a text line would
            // continue the scalar ([70] `l-empty`).  The scalar ends before
            // any other white-space line.
            if trimmed.is_empty() && (next.holds_only_spaces() || continues) {
                pending_blanks += 1;
                // SAFETY: peek succeeded on this iteration; LineBuffer invariant.
                let Some(consumed) = self.buf.consume_next() else {
                    unreachable!("consume blank line failed")
                };
                self.current_pos = pos_after_line(&consumed);
                continue;
            }

            if is_marker(next.content, b'-') || is_marker(next.content, b'.') {
                break;
            }

            if !continues {
                break;
            }

            let cont_value = scan_plain_line_block(trimmed);
            if cont_value.is_empty() {
                break;
            }

            // If the plain scan stops short (not at end of content) and the
            // remaining content starts with a value indicator, this line is an
            // implicit mapping entry — the plain scalar terminates here.  A `:`
            // is scalar text only before an `ns-plain-safe` character ([130]),
            // so a `:` before a tab is an indicator as one before a space is.
            let after_cont = trimmed[cont_value.len()..].trim_start_matches([' ', '\t']);
            if starts_with_value_indicator(after_cont) {
                break;
            }

            // The comment on this line, if any.  A comment ends the scalar; one
            // that is too long or non-printable is an error like a bad suffix.
            let comment = if after_cont.is_empty() {
                Ok(None)
            } else {
                let suffix = &trimmed[cont_value.len()..];
                let suffix_start = crate::pos::advance_within_line(
                    next.pos,
                    &next.content[..next.content.len() - suffix.len()],
                );
                self.comment_in_suffix(suffix, suffix_start)
            };

            if let Err(comment_error) = comment {
                // Consume the line so the parser advances past it.
                let Some(consumed) = self.buf.consume_next() else {
                    unreachable!("consume cont line failed")
                };
                self.current_pos = pos_after_line(&consumed);
                self.plain_scalar_suffix_error = Some(comment_error);
                return result.zip(last_content).map(content_end);
            }
            // A character that is no `nb-char` ([27]) in the suffix that stopped
            // the scan is an error: a plain scalar holds `ns-char` ([34]) only.
            // `after_cont` is a suffix of `trimmed`; compute its byte offset within
            // `next.content` by counting bytes from the end of `trimmed`.
            if !self.input_all_nb_char
                && let Some((bad_byte_i, bad_ch)) = find_non_nb_char(after_cont.as_bytes())
            {
                // Byte offset of `after_cont[0]` within `next.content`:
                //   leading_ws = next.content.len() - trimmed.len()
                //   ws_skipped  = trimmed.len() - after_cont.len() (after cont_value strip)
                // So after_cont starts at next.content.len() - after_cont.len().
                let after_cont_in_content = next.content.len() - after_cont.len();
                let bad_in_content = after_cont_in_content + bad_byte_i;
                let bad_col = crate::pos::column_at(next.content, bad_in_content);
                let bad_pos = Pos {
                    byte_offset: next.offset + bad_in_content,
                    line: next.pos.line,
                    column: next.pos.column + bad_col,
                };
                // Consume the line so the parser advances past it.
                let Some(consumed) = self.buf.consume_next() else {
                    unreachable!("consume cont line failed")
                };
                self.current_pos = pos_after_line(&consumed);
                self.plain_scalar_suffix_error = Some(Error::invalid_character(
                    bad_pos,
                    non_nb_char_error_message(bad_ch, "plain scalar"),
                ));
                return result.zip(last_content).map(content_end);
            }

            // A comment after the scanned value terminates the plain scalar.
            // Include the current line's content but do NOT continue after this.
            let line_comment = comment.ok().flatten();

            let buf = result.get_or_insert_with(|| String::from(first_value_ref));
            // `cont_value` is a prefix of `trimmed`, itself a suffix of the line,
            // so the line prefix up to the end of `cont_value` ends at the last
            // content byte (trailing whitespace and comment excluded).
            let content_len = next.content.len() - trimmed.len() + cont_value.len();
            if pending_blanks > 0 {
                buf.extend(std::iter::repeat_n('\n', pending_blanks));
                pending_blanks = 0;
            } else {
                buf.push(' ');
            }
            buf.push_str(cont_value);

            // SAFETY: peek succeeded on this iteration; LineBuffer invariant.
            let Some(consumed) = self.buf.consume_next() else {
                unreachable!("consume cont line failed")
            };
            self.current_pos = pos_after_line(&consumed);
            last_content = Some((consumed.pos, &consumed.content[..content_len]));

            if line_comment.is_some() {
                self.trailing_comment = line_comment;
                break;
            }
        }

        result.zip(last_content).map(content_end)
    }
}

/// Pair the folded value with the position just after its last content byte.
fn content_end((value, (line_pos, content)): (String, (Pos, &str))) -> (String, Pos) {
    (value, crate::pos::advance_within_line(line_pos, content))
}

// ---------------------------------------------------------------------------
// Plain scalar first-line inspection
// ---------------------------------------------------------------------------

/// Peek at the next line in `buf` and determine whether it can start a plain
/// scalar in block context.
///
/// Returns `(leading_spaces, scalar_start_pos, first_value_len)` on success, or
/// `None` if the line cannot start a plain scalar.
pub(super) fn peek_plain_scalar_first_line(buf: &LineBuffer<'_>) -> Option<(usize, Pos, usize)> {
    let first = buf.peek_next()?;

    if is_blank_or_comment(first) {
        return None;
    }

    let content_trimmed = first.content.trim_start_matches([' ', '\t']);
    if content_trimmed.is_empty() {
        return None;
    }

    let first_char = content_trimmed.chars().next()?;
    if !ns_plain_first_block(first_char, content_trimmed) {
        return None;
    }

    let first_value = scan_plain_line_block(content_trimmed);
    if first_value.is_empty() {
        return None;
    }

    let leading_bytes = first.content.len() - content_trimmed.len();
    let leading_chars = crate::pos::column_at(first.content, leading_bytes);
    let scalar_start_pos = Pos {
        byte_offset: first.offset + leading_bytes,
        line: first.pos.line,
        column: first.pos.column + leading_chars,
    };

    Some((leading_bytes, scalar_start_pos, first_value.len()))
}

// ---------------------------------------------------------------------------
// Plain scalar character predicates (YAML 1.2 §7.3.3)
// ---------------------------------------------------------------------------

/// Whether `ch` at the start of a node is an indicator that no plain scalar may
/// start with ([126] `ns-plain-first`) and that no other construct claims there:
/// the `,` of a flow collection, the `@` and the backtick, which YAML reserves,
/// and the `%` of a directive, which is valid only before `---` ([82], [209])
/// and so never starts a node.  The text is an error, not a scalar.
#[must_use]
pub const fn is_reserved_plain_start(ch: char) -> bool {
    matches!(ch, ',' | '@' | '`' | '%')
}

/// `ns-plain-first(c)` for block context: the first character of a plain scalar.
///
/// A character can start a plain scalar if:
/// - It is a non-indicator `ns-char`, OR
/// - It is `?`, `:`, or `-` AND the next character is a safe plain char.
///
/// YAML 1.2 spec [126]: `ns-plain-first(c) ::= (ns-char – c-indicator) |
///   ((? | : | -) Followed by ns-plain-safe(c))`
pub fn ns_plain_first_block(ch: char, rest: &str) -> bool {
    if is_c_indicator(ch) {
        // Special case: `?`, `:`, `-` are allowed if followed by a safe char.
        if matches!(ch, '?' | ':' | '-') {
            // Look at the character after `ch`.
            let after = &rest[ch.len_utf8()..];
            if let Some(next) = after.chars().next() {
                return ns_plain_safe_block(next);
            }
        }
        // Other indicators or indicator not followed by safe char.
        return false;
    }
    // Non-indicator ns-char.
    is_ns_char(ch)
}

/// `ns-plain-safe(c)` for block context: any `ns-char`.
const fn ns_plain_safe_block(ch: char) -> bool {
    is_ns_char(ch)
}

/// `ns-plain-safe(c)` for flow context: any `ns-char` that is not a flow
/// indicator (YAML 1.2.2 [129]).
const fn ns_plain_safe_flow(ch: char) -> bool {
    is_ns_char(ch) && !is_c_flow_indicator(ch)
}

/// `ns-plain-char(c)` for block context: characters allowed in the body of a plain scalar.
///
/// Rules (YAML 1.2 [130]):
/// - Any `ns-plain-safe(c)` that is not `:` or `#`.
/// - `#` when the preceding character was not whitespace (i.e., `#` here means
///   a `:` or `#` character encountered in the middle of a run, which cannot
///   be whitespace-preceded since we only arrive here after consuming a
///   non-whitespace run).
/// - `:` when followed by an `ns-plain-safe(c)` character.
fn ns_plain_char_block(prev_was_ws: bool, ch: char, next: Option<char>) -> bool {
    if ch == '#' {
        // `#` is allowed only when NOT preceded by whitespace.
        return !prev_was_ws;
    }
    if ch == ':' {
        // `:` is allowed only when followed by a safe plain char.
        return next.is_some_and(ns_plain_safe_block);
    }
    ns_plain_safe_block(ch)
}

/// Scan a plain scalar from `content` (block context, after leading whitespace
/// has been stripped).
///
/// Returns the trimmed value slice (trailing whitespace stripped, comment
/// stripped if preceded by whitespace).  A `#` at offset 0 follows no
/// `ns-char`, so it starts a comment (YAML 1.2.2 [130]) and the result is
/// empty; that ends the continuation loop of a plain scalar ([134]).
///
/// This implements `nb-ns-plain-in-line(c)` applied to the full line content
/// starting at the first non-space character position.
pub fn scan_plain_line_block(content: &str) -> &str {
    &content[..scan_plain_line_block_end(content).0]
}

/// Why the scan of a plain scalar's first line ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlainEnd {
    /// At the end of the text, or at a `#` that starts a comment ([75]): all
    /// the text is the scalar, white space and a comment.
    EndOrComment,
    /// Anywhere else: at a character that is no `ns-char`, or at a `:` that no
    /// `ns-char` follows, such as a value indicator.
    Other,
}

/// [`scan_plain_line_block`] as the length of the slice it returns, with the
/// reason the scan ended there.
pub fn scan_plain_line_block_end(content: &str) -> (usize, PlainEnd) {
    let bytes = content.as_bytes();
    let len = bytes.len();
    let mut pos = 0;
    let mut committed_end: usize = 0;
    // Offset 0 follows no `ns-char` (see the doc comment above).
    let mut prev_was_ws = true;

    while pos < len {
        // Use memchr2 to jump ahead to the next `:` or `#` — the only
        // context-sensitive ASCII terminators. Everything between `pos` and
        // the hit is processed with a fast byte-level scan.
        let candidate =
            memchr2(b':', b'#', bytes.get(pos..).unwrap_or_default()).map(|off| pos + off);

        // Process bytes before the candidate (or the rest of the string).
        let end = candidate.unwrap_or(len);
        while pos < end {
            let Some(&b) = bytes.get(pos) else {
                return (committed_end, PlainEnd::Other);
            };
            if b >= 0x80 {
                // Non-ASCII: decode one char and apply the char predicate.
                // pos is on a char boundary: ASCII advances by 1, non-ASCII
                // advances by ch.len_utf8(), so boundaries are always respected.
                let Some(ch) = content.get(pos..).and_then(|s| s.chars().next()) else {
                    return (committed_end, PlainEnd::Other);
                };
                let ch_len = ch.len_utf8();
                let next_ch = content.get(pos + ch_len..).and_then(|s| s.chars().next());
                if !ns_plain_char_block(prev_was_ws, ch, next_ch) {
                    return (committed_end, PlainEnd::Other);
                }
                committed_end = pos + ch_len;
                prev_was_ws = false;
                pos += ch_len;
            } else {
                match b {
                    b' ' | b'\t' => {
                        prev_was_ws = true;
                        pos += 1;
                    }
                    // NUL, control bytes, DEL, and line breaks are not ns-char.
                    // Note: 0x00..=0x1F covers \t (0x09) but \t is matched above.
                    0x00..=0x1F | 0x7F => {
                        return (committed_end, PlainEnd::Other);
                    }
                    _ => {
                        // Safe printable ASCII (0x21–0x7E excluding `:` and `#`,
                        // which are caught by memchr2 above).
                        committed_end = pos + 1;
                        prev_was_ws = false;
                        pos += 1;
                    }
                }
            }
        }

        // Handle the candidate byte (`:` or `#`), if any.
        let Some(hit) = candidate else { break };
        let Some(&b) = bytes.get(hit) else {
            return (committed_end, PlainEnd::Other);
        };
        if b == b'#' {
            if prev_was_ws {
                return (committed_end, PlainEnd::EndOrComment);
            }
        } else {
            // b == b':'
            // `:` is content only when followed by an ns_plain_safe_block char.
            let next_ch = content.get(hit + 1..).and_then(|s| s.chars().next());
            if !next_ch.is_some_and(ns_plain_safe_block) {
                return (committed_end, PlainEnd::Other);
            }
        }
        committed_end = hit + 1;
        prev_was_ws = false;
        pos = hit + 1;
    }

    // Every other end has returned: the scan has read all of the text.
    (committed_end, PlainEnd::EndOrComment)
}

/// Scan a plain scalar from `content` (flow context, after leading whitespace
/// has been stripped).
///
/// Flow plain scalars (YAML 1.2 §7.3.3) cannot contain flow indicators
/// (`,`, `[`, `]`, `{`, `}`) or a `:` that is not followed by an
/// `ns-plain-safe(flow)` character ([130]).  This function returns the longest prefix of `content` that
/// is a valid flow plain scalar, trimmed of trailing whitespace.
///
/// This is `pub(crate)` so the flow parser in `lib.rs` can call it without
/// routing through the Lexer struct — the input slice is already available at
/// the call site.  Callers must not pass flow-context content to
/// [`scan_plain_line_block`] — the block scanner does not stop at flow
/// indicators.
pub fn scan_plain_line_flow(content: &str) -> &str {
    let bytes = content.as_bytes();
    let len = bytes.len();
    let mut pos = 0;
    let mut committed_end: usize = 0;
    let mut prev_was_ws = false;

    // One pass over the bytes of the scalar itself: the scan ends at the
    // first flow indicator, so its cost depends on the scalar's length and
    // not on the rest of the line.
    while pos < len {
        let Some(&b) = bytes.get(pos) else { break };
        if b >= 0x80 {
            // `pos` is on a char boundary: ASCII advances by 1, non-ASCII by
            // `ch.len_utf8()`.
            let Some(ch) = content.get(pos..).and_then(|s| s.chars().next()) else {
                break;
            };
            if !ns_plain_safe_flow(ch) {
                break;
            }
            pos += ch.len_utf8();
            committed_end = pos;
            prev_was_ws = false;
            continue;
        }
        match b {
            b' ' | b'\t' => prev_was_ws = true,
            // Flow indicators, line breaks, NUL, control bytes, and DEL
            // all terminate the plain scalar.
            b',' | b'[' | b']' | b'{' | b'}' | 0x00..=0x1F | 0x7F => break,
            // `#` after whitespace starts a comment.
            b'#' if prev_was_ws => break,
            // `:` is content only before an `ns-plain-safe(flow)` character
            // ([130]); before anything else, or at the end, it ends the scalar.
            // `pos + 1` follows an ASCII byte, so it is a char boundary.
            b':' => {
                let next = content.get(pos + 1..).and_then(|s| s.chars().next());
                if !next.is_some_and(ns_plain_safe_flow) {
                    break;
                }
                committed_end = pos + 1;
                prev_was_ws = false;
            }
            _ => {
                committed_end = pos + 1;
                prev_was_ws = false;
            }
        }
        pos += 1;
    }

    &content[..committed_end]
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::error::ErrorKind;
    use crate::event_iter::line_mapping::{find_value_indicator_offset, starts_block_collection};
    use std::borrow::Cow;

    fn make_lexer(input: &str) -> super::super::Lexer<'_> {
        super::super::Lexer::new(input)
    }

    // -----------------------------------------------------------------------
    // Group A — scan_plain_line_block: ASCII baseline
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::empty_input_returns_empty("", "")]
    #[case::single_ascii_safe_char("a", "a")]
    #[case::plain_word_no_terminators("hello", "hello")]
    #[case::trailing_whitespace_excluded("abc   ", "abc")]
    #[case::colon_followed_by_space_terminates("key: rest", "key")]
    #[case::colon_at_eol_terminates("key:", "key")]
    #[case::colon_followed_by_alnum_is_content("a:b", "a:b")]
    #[case::hash_after_space_terminates("foo # comment", "foo")]
    #[case::hash_without_preceding_space_is_content("a#b", "a#b")]
    #[case::url_with_colon_slash_slash_is_content("http://example.com", "http://example.com")]
    #[case::hash_at_start_returns_empty("#", "")]
    #[case::hash_then_text_at_start_returns_empty("#x", "")]
    #[case::hash_space_text_at_start_returns_empty("# x", "")]
    #[case::double_hash_at_start_returns_empty("##", "")]
    #[case::hash_at_start_with_trailing_words_returns_empty("#x y", "")]
    #[case::trailing_hash_without_space_is_content("x#", "x#")]
    #[case::hash_after_tab_terminates("a\t#c", "a")]
    #[case::hash_run_after_char_is_content("a##", "a##")]
    fn scan_plain_line_block_cases(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(scan_plain_line_block(input), expected);
    }

    // -----------------------------------------------------------------------
    // scan_plain_line_block_end: the length and the reason, against the spec
    // -----------------------------------------------------------------------

    /// One character of every class the scanner tells apart.
    const ALPHABET: [char; 21] = [
        'a',
        ' ',
        '\t',
        ':',
        '#',
        '-',
        '?',
        '"',
        '\'',
        '&',
        '\u{E9}',    // two bytes
        '\u{65E5}',  // three bytes
        '\u{1F600}', // four bytes
        '\u{1}',     // C0 control
        '\u{80}',    // C1 control
        '\u{7F}',    // DEL
        '\u{85}',    // NEL
        '\u{A0}',
        '\u{FEFF}', // BOM
        '\u{2028}',
        '\u{FFFE}',
    ];

    /// Every string of at most four characters of [`ALPHABET`].
    fn short_strings() -> impl Iterator<Item = String> {
        (0..=4u32).flat_map(|len| {
            (0..ALPHABET.len().pow(len)).map(move |number| {
                (0..len)
                    .scan(number, |rest, _| {
                        let ch = ALPHABET[*rest % ALPHABET.len()];
                        *rest /= ALPHABET.len();
                        Some(ch)
                    })
                    .collect()
            })
        })
    }

    /// [33] `s-white`.
    const fn spec_s_white(ch: char) -> bool {
        matches!(ch, ' ' | '\t')
    }

    /// [34] `ns-char`: [27] `nb-char` without [33] `s-white`, where `nb-char`
    /// is [1] `c-printable` without the line breaks and the byte order mark.
    const fn spec_ns_char(ch: char) -> bool {
        let c_printable = matches!(ch,
            '\t' | '\n' | '\r' | '\u{20}'..='\u{7E}' | '\u{85}'
            | '\u{A0}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}'
            | '\u{10000}'..='\u{10FFFF}');
        let nb_char = c_printable && !matches!(ch, '\n' | '\r' | '\u{FEFF}');
        nb_char && !spec_s_white(ch)
    }

    /// [132] `nb-ns-plain-in-line(c)` in block context, matched from the first
    /// character: the longest run of `( s-white* ns-plain-char(c) )`, where
    /// [130] `ns-plain-char` is an `ns-char` other than `:` and `#`, a `#`
    /// after an `ns-char`, or a `:` before an `ns-char` ([129]
    /// `ns-plain-safe(c)` is `ns-char` in block context).  What follows the
    /// run is only white space, or starts with a `#` at the start of the text
    /// or after white space, which begins a comment ([75], [77]): the end is
    /// `EndOrComment`.  Anything else is `Other`.
    fn spec_plain_line(text: &str) -> (usize, PlainEnd) {
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let mut matched_chars = 0;
        let mut matched_bytes = 0;
        loop {
            let white = chars
                .iter()
                .skip(matched_chars)
                .take_while(|(_, ch)| spec_s_white(*ch))
                .count();
            let at = matched_chars + white;
            let Some(&(offset, ch)) = chars.get(at) else {
                return (matched_bytes, PlainEnd::EndOrComment);
            };
            let before = at.checked_sub(1).and_then(|i| chars.get(i)).map(|c| c.1);
            let after = chars.get(at + 1).map(|c| c.1);
            let plain_char = match ch {
                '#' => before.is_some_and(spec_ns_char),
                ':' => after.is_some_and(spec_ns_char),
                _ => spec_ns_char(ch),
            };
            if !plain_char {
                let comment = ch == '#' && before.is_none_or(spec_s_white);
                let end = if comment {
                    PlainEnd::EndOrComment
                } else {
                    PlainEnd::Other
                };
                return (matched_bytes, end);
            }
            matched_chars = at + 1;
            matched_bytes = offset + ch.len_utf8();
        }
    }

    #[rstest]
    #[case::one_character("a", 1, PlainEnd::EndOrComment)]
    #[case::trailing_spaces("a  ", 1, PlainEnd::EndOrComment)]
    #[case::comment_after_space("a #c", 1, PlainEnd::EndOrComment)]
    #[case::comment_after_tab("a\t#", 1, PlainEnd::EndOrComment)]
    #[case::comment_at_the_start("#", 0, PlainEnd::EndOrComment)]
    #[case::hash_inside_the_scalar("a#b", 3, PlainEnd::EndOrComment)]
    #[case::colon_inside_the_scalar("a:b", 3, PlainEnd::EndOrComment)]
    #[case::colon_at_the_end("a:", 1, PlainEnd::Other)]
    #[case::value_indicator("a: b", 1, PlainEnd::Other)]
    #[case::colon_before_a_bom("a:\u{FEFF}", 1, PlainEnd::Other)]
    #[case::control_character("a\u{1}", 1, PlainEnd::Other)]
    #[case::bom_after_space("a \u{FEFF}", 1, PlainEnd::Other)]
    #[case::non_character("a\u{FFFE}", 1, PlainEnd::Other)]
    fn scan_plain_line_block_end_cases(
        #[case] input: &str,
        #[case] len: usize,
        #[case] end: PlainEnd,
    ) {
        assert_eq!(scan_plain_line_block_end(input), (len, end));
    }

    #[test]
    fn scan_plain_line_block_end_matches_the_productions_for_all_short_strings() {
        for text in short_strings() {
            assert_eq!(
                scan_plain_line_block_end(&text),
                spec_plain_line(&text),
                "{text:?}"
            );
        }
    }

    // What a caller may conclude from `EndOrComment` for a text that starts
    // with an `ns-char` that is no indicator: it is no mapping entry, it starts
    // no block collection, and the first line of its plain scalar has the
    // scanned length.
    #[test]
    fn text_scanned_to_its_end_or_a_comment_is_one_plain_scalar_line() {
        let mut checked = 0;
        for text in short_strings() {
            let starts_plain = text
                .chars()
                .next()
                .is_some_and(|first| is_ns_char(first) && !is_c_indicator(first));
            let (len, end) = scan_plain_line_block_end(&text);
            if !starts_plain || end != PlainEnd::EndOrComment {
                continue;
            }
            assert_eq!(find_value_indicator_offset(&text), None, "{text:?}");
            assert!(!starts_block_collection(&text), "{text:?}");
            let first_line = peek_plain_scalar_first_line(&LineBuffer::new(&text));
            assert_eq!(
                first_line.map(|(leading, _, value_len)| (leading, value_len)),
                Some((0, len)),
                "{text:?}"
            );
            checked += 1;
        }
        assert!(checked > 10_000, "only {checked} texts were checked");
    }

    // -----------------------------------------------------------------------
    // Group B — scan_plain_line_block: memchr candidate bytes in multi-byte positions
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::pure_cjk_no_terminators("日本語", "日本語")]
    #[case::mixed_ascii_then_multibyte_no_terminator("hello日本語", "hello日本語")]
    #[case::mixed_multibyte_then_ascii_no_terminator("日本語hello", "日本語hello")]
    #[case::colon_followed_by_multibyte_is_content("key:値", "key:値")]
    #[case::colon_followed_by_two_byte_char_is_content("key:ñ", "key:ñ")]
    #[case::colon_followed_by_four_byte_char_is_content("key:😀", "key:😀")]
    #[case::hash_after_multibyte_not_whitespace_preceded_is_content("日#本", "日#本")]
    #[case::hash_after_space_in_multibyte_context_terminates("日本 #note", "日本")]
    fn scan_plain_line_block_multibyte_cases(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(scan_plain_line_block(input), expected);
    }

    // -----------------------------------------------------------------------
    // Group C — scan_plain_line_block: NUL and BOM as terminators
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::nul_byte_mid_scalar_terminates_before_nul("hello\0world", "hello")]
    #[case::nul_byte_at_start_returns_empty("\0abc", "")]
    #[case::bom_mid_scalar_terminates_before_bom("hello\u{FEFF}world", "hello")]
    #[case::bom_at_start_returns_empty("\u{FEFF}abc", "")]
    fn scan_plain_line_block_terminator_cases(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(scan_plain_line_block(input), expected);
    }

    // -----------------------------------------------------------------------
    // Group D — scan_plain_line_block: whitespace edge cases
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::tab_between_words_included("abc\tdef", "abc\tdef")]
    #[case::multiple_spaces_between_words_included("foo  bar", "foo  bar")]
    #[case::trailing_tab_excluded("abc\t", "abc")]
    fn scan_plain_line_block_whitespace_cases(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(scan_plain_line_block(input), expected);
    }

    // -----------------------------------------------------------------------
    // Group E — scan_plain_line_flow: multi-byte parity with block
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::pure_cjk_returns_full("日本語", "日本語")]
    #[case::colon_followed_by_multibyte_is_content("key:値", "key:値")]
    #[case::colon_followed_by_flow_indicator_terminates("key:]rest", "key")]
    #[case::nul_mid_scalar_terminates("hello\0world", "hello")]
    #[case::bom_mid_scalar_terminates("hello\u{FEFF}world", "hello")]
    #[case::mixed_ascii_cjk_no_terminator("abc中文", "abc中文")]
    #[case::cjk_before_flow_indicator_ends_at_the_indicator("日本語]rest", "日本語")]
    #[case::colon_after_two_byte_char_is_content("é:b", "é:b")]
    #[case::colon_space_after_two_byte_char_terminates("é: b", "é")]
    #[case::colon_at_end_after_two_byte_char_terminates("é:", "é")]
    #[case::colon_before_two_byte_char_is_content("a:é", "a:é")]
    #[case::colon_before_four_byte_char_is_content("a:😀", "a:😀")]
    #[case::colon_at_start_before_cjk_is_content(":日", ":日")]
    #[case::colon_at_end_after_cjk_terminates("日:", "日")]
    #[case::hash_between_cjk_is_content("日#本", "日#本")]
    #[case::hash_after_space_after_cjk_starts_comment("日 #本", "日")]
    #[case::hash_before_cjk_is_content("a#日", "a#日")]
    #[case::flow_indicator_after_colon_and_multibyte_ends_there("a:é]", "a:é")]
    #[case::comma_after_multibyte_hides_a_later_colon("é,:", "é")]
    #[case::colon_before_nel_is_content("a:\u{85}b", "a:\u{85}b")]
    #[case::colon_before_nel_at_end_is_content("a:\u{85}", "a:\u{85}")]
    #[case::colon_after_nel_at_end_terminates("a:\u{85}:", "a:\u{85}")]
    #[case::colon_before_first_c1_control_terminates("a:\u{80}b", "a")]
    #[case::colon_before_last_c1_control_before_nel_terminates("a:\u{84}b", "a")]
    #[case::colon_before_c1_control_after_nel_terminates("a:\u{86}b", "a")]
    #[case::colon_before_last_c1_control_terminates("a:\u{9F}b", "a")]
    #[case::colon_before_bom_terminates("a:\u{FEFF}b", "a")]
    #[case::colon_before_fffe_terminates("a:\u{FFFE}b", "a")]
    #[case::colon_before_ffff_terminates("a:\u{FFFF}b", "a")]
    #[case::colon_before_bom_after_cjk_terminates("日:\u{FEFF}", "日")]
    #[case::colon_before_nbsp_is_content("a:\u{A0}b", "a:\u{A0}b")]
    #[case::colon_before_line_separator_is_content("a:\u{2028}b", "a:\u{2028}b")]
    #[case::colon_before_paragraph_separator_is_content("a:\u{2029}b", "a:\u{2029}b")]
    #[case::colon_before_last_bmp_char_below_surrogates_is_content("a:\u{D7FF}b", "a:\u{D7FF}b")]
    #[case::colon_before_first_char_above_surrogates_is_content("a:\u{E000}b", "a:\u{E000}b")]
    #[case::colon_before_replacement_char_is_content("a:\u{FFFD}b", "a:\u{FFFD}b")]
    #[case::colon_before_first_supplementary_char_is_content("a:\u{10000}b", "a:\u{10000}b")]
    #[case::colon_before_last_char_is_content("a:\u{10FFFF}b", "a:\u{10FFFF}b")]
    fn scan_plain_line_flow_multibyte_cases(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(scan_plain_line_flow(input), expected);
    }

    // -----------------------------------------------------------------------
    // Group F — slice validity (UTF-8 boundary regression guard)
    // -----------------------------------------------------------------------

    // Tests where result is asserted equal and chars().count() must not panic.
    // Merges Group B last 3 tests + Group F first 2 tests.
    #[rstest]
    #[case::block_two_byte_char_correct_slice(scan_plain_line_block as fn(&str) -> &str, "café", "café")]
    #[case::block_three_byte_char_correct_slice(scan_plain_line_block as fn(&str) -> &str, "中文abc", "中文abc")]
    #[case::block_four_byte_char_correct_slice(scan_plain_line_block as fn(&str) -> &str, "😀abc", "😀abc")]
    #[case::block_colon_then_multibyte(scan_plain_line_block as fn(&str) -> &str, "a:b中文", "a:b中文")]
    #[case::block_termination_before_multibyte(scan_plain_line_block as fn(&str) -> &str, "foo: 日本語", "foo")]
    fn scan_plain_line_slice_no_panic_cases(
        #[case] scan_fn: fn(&str) -> &str,
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        let result = scan_fn(input);
        assert_eq!(result, expected);
        let _ = result.chars().count(); // must not panic (valid UTF-8 boundary)
    }

    // -----------------------------------------------------------------------
    // Group G — try_consume_plain_scalar unit tests
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::single_word("hello", "hello")]
    #[case::multi_word("hello world", "hello world")]
    #[case::with_url("http://x.com", "http://x.com")]
    #[case::with_hash_no_preceding_space("a#b", "a#b")]
    #[case::terminated_by_colon_space("key: value", "key")]
    #[case::terminated_by_hash_with_space("foo # comment", "foo")]
    #[case::trailing_whitespace_stripped("foo   ", "foo")]
    #[case::multiline_folds_single_break_to_space("foo\n  bar\n  baz", "foo bar baz")]
    #[case::multiline_blank_line_folds_to_newline("foo\n\nbar", "foo\nbar")]
    #[case::minus_followed_by_safe_char_is_valid("-a", "-a")]
    #[case::colon_followed_by_safe_char_is_valid(":a", ":a")]
    #[case::forbidden_continuation_stops_at_marker("foo\n---\nbar", "foo")]
    #[case::with_multibyte_utf8("中文", "中文")]
    #[case::with_backslashes("plain\\value\\with\\backslashes", "plain\\value\\with\\backslashes")]
    fn try_consume_plain_scalar_value_cases(#[case] input: &str, #[case] expected: &str) {
        let mut lex = make_lexer(input);
        let (val, _) = lex
            .try_consume_plain_scalar(None)
            .unwrap_or_else(|| unreachable!("should parse"));
        assert_eq!(val, expected);
    }

    #[rstest]
    #[case::cow_borrowed_for_single_line("hello", true)]
    #[case::cow_owned_for_multiline("foo\n  bar", false)]
    fn try_consume_plain_scalar_cow_cases(#[case] input: &str, #[case] expect_borrowed: bool) {
        let mut lex = make_lexer(input);
        let (val, _) = lex
            .try_consume_plain_scalar(None)
            .unwrap_or_else(|| unreachable!("should parse"));
        if expect_borrowed {
            assert!(matches!(val, Cow::Borrowed(_)), "expected Cow::Borrowed");
        } else {
            assert!(matches!(val, Cow::Owned(_)), "expected Cow::Owned");
        }
    }

    #[rstest]
    #[case::empty_input_returns_none("")]
    #[case::blank_line_returns_none("   ")]
    #[case::comment_line_returns_none("# comment")]
    #[case::dash_space_returns_none("- ")]
    #[case::question_space_returns_none("? ")]
    #[case::colon_space_returns_none(": ")]
    fn try_consume_plain_scalar_returns_none_cases(#[case] input: &str) {
        let mut lex = make_lexer(input);
        assert!(lex.try_consume_plain_scalar(None).is_none());
    }

    #[test]
    fn plain_scalar_indicator_chars_return_none() {
        // These characters cannot start a plain scalar when not followed by safe chars.
        // Standalone indicators at the start of a line.
        for indicator in &[
            "[", "{", "&", "!", "*", ":", "?", "-", "|", ">", "'", "\"", "#", "%", ",", "]", "}",
        ] {
            let mut lex = make_lexer(indicator);
            let result = lex.try_consume_plain_scalar(None);
            assert!(
                result.is_none(),
                "indicator '{indicator}' should not start a plain scalar"
            );
        }
    }

    // Span cases: (input, parent_indent, expected_val, expected_start, expected_end)
    // expected_val is checked when Some; None means skip val assertion.
    #[rstest]
    #[case::ascii_word_span("hello", None, Some("hello"), 0, 5)]
    #[case::indented_start_span("  hello", None, Some("hello"), 2, 7)]
    #[case::multibyte_utf8_span("中文", None, Some("中文"), 0, 6)]
    #[case::multibyte_with_leading_space_span("  中", None, Some("中"), 2, 5)]
    #[case::multiline_lf_trailing_newline_span("v\nw\n", None, Some("v w"), 0, 3)]
    #[case::multiline_eof_without_newline_span("v\nw", None, Some("v w"), 0, 3)]
    #[case::multiline_trailing_blank_lines_span("v\nw\n\n\n", None, Some("v w"), 0, 3)]
    #[case::multiline_trailing_spaces_span("v\nw   \n", None, Some("v w"), 0, 3)]
    #[case::multiline_blank_line_between_span("v\n\nw\n\n", None, Some("v\nw"), 0, 4)]
    #[case::multiline_multibyte_span("é\nü\n", None, Some("é ü"), 0, 5)]
    #[case::multiline_crlf_span("v\r\nw\r\n\r\n", None, Some("v w"), 0, 4)]
    #[case::multiline_trailing_comment_span("v\nw # c\n", None, Some("v w"), 0, 3)]
    #[case::single_line_trailing_blank_lines_span("v\n\n\n", None, Some("v"), 0, 1)]
    fn try_consume_plain_scalar_span_cases(
        #[case] input: &str,
        #[case] parent_indent: Option<usize>,
        #[case] expected_val: Option<&str>,
        #[case] expected_start: usize,
        #[case] expected_end: usize,
    ) {
        let mut lex = make_lexer(input);
        let (val, span) = lex
            .try_consume_plain_scalar(parent_indent)
            .unwrap_or_else(|| unreachable!("should parse"));
        if let Some(ev) = expected_val {
            assert_eq!(val, ev);
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "test values fit u32; casting usize to u32 for comparison"
        )]
        {
            assert_eq!(span.start, expected_start as u32);
            assert_eq!(span.end, expected_end as u32);
        }
    }

    #[test]
    fn multiline_plain_scalar_leaves_lexer_after_trailing_blank_lines() {
        // The span stops at the last content byte, but the lexer position must
        // stay after the consumed blank lines: container end spans derive from it.
        let mut lex = make_lexer("  v\n  w\n\n\nnext\n");
        let (_, span) = lex
            .try_consume_plain_scalar(Some(0))
            .unwrap_or_else(|| unreachable!("should parse"));
        assert_eq!(span.end, 7);
        assert_eq!(lex.current_pos().byte_offset, 10);
        assert_eq!(lex.peek_next_line().map(|l| l.content), Some("next"));
    }

    #[test]
    fn plain_scalar_dedented_continuation_stops() {
        // A line at indent < parent_indent stops continuation.
        // For parent_indent=2: "  foo\nbar" — bar at indent 0 < 2, terminates.
        let mut lex = make_lexer("  foo\nbar");
        let (val, _) = lex
            .try_consume_plain_scalar(Some(2))
            .unwrap_or_else(|| unreachable!("should parse"));
        assert_eq!(val, "foo");
    }

    // -----------------------------------------------------------------------
    // Group B (TE additions) — colon termination edge cases
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::colon_tab_terminates("key:\tvalue", "key")]
    #[case::colon_eof_terminates("key:", "key")]
    fn try_consume_plain_scalar_colon_edge_cases(#[case] input: &str, #[case] expected: &str) {
        let mut lex = make_lexer(input);
        let (val, _) = lex
            .try_consume_plain_scalar(None)
            .unwrap_or_else(|| unreachable!("should parse"));
        assert_eq!(val, expected);
    }

    // -----------------------------------------------------------------------
    // Group C (TE additions) — hash with tab preceding
    // -----------------------------------------------------------------------

    #[test]
    fn plain_scalar_hash_preceded_by_tab_terminates() {
        // tab before `#` — tab is s-white, so `#` is whitespace-preceded → terminates.
        let mut lex = make_lexer("foo\t# comment");
        let (val, _) = lex
            .try_consume_plain_scalar(None)
            .unwrap_or_else(|| unreachable!("should parse"));
        assert_eq!(val, "foo");
    }

    // -----------------------------------------------------------------------
    // Group D (TE additions) — multi-line folding edge cases
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::two_blank_lines_fold_to_two_newlines("foo\n\n\nbar", "foo\n\nbar")]
    #[case::continuation_trailing_space_stripped("foo\nbar   \nbaz", "foo bar baz")]
    fn try_consume_plain_scalar_multiline_folding_cases(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        let mut lex = make_lexer(input);
        let (val, _) = lex
            .try_consume_plain_scalar(None)
            .unwrap_or_else(|| unreachable!("should parse"));
        assert_eq!(val, expected);
    }

    // -----------------------------------------------------------------------
    // Group D (TE required) — two blank lines with indented continuation
    // -----------------------------------------------------------------------

    #[test]
    fn plain_scalar_multiline_two_blank_lines_fold_to_two_newlines_indented() {
        // Two blank lines + indented continuation: "foo\n\n\n  bar" → "foo\n\nbar"
        let mut lex = make_lexer("foo\n\n\n  bar");
        let (val, _) = lex
            .try_consume_plain_scalar(None)
            .unwrap_or_else(|| unreachable!("should parse"));
        assert!(matches!(val, Cow::Owned(_)), "multi-line must be Owned");
        assert_eq!(val, "foo\n\nbar");
    }

    // -----------------------------------------------------------------------
    // Group F (TE additions) — c-forbidden disambiguation
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::dots_terminated_by_document_end_marker("foo\n...\nbar", "foo")]
    #[case::dash_dash_dash_word_attached_is_not_forbidden("foo\n---word", "foo ---word")]
    fn try_consume_plain_scalar_forbidden_marker_cases(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        let mut lex = make_lexer(input);
        let (val, _) = lex
            .try_consume_plain_scalar(None)
            .unwrap_or_else(|| unreachable!("should parse"));
        assert_eq!(val, expected);
    }

    // -----------------------------------------------------------------------
    // Group G extension — plain scalar after --- marker
    // -----------------------------------------------------------------------

    #[test]
    fn plain_scalar_after_marker_is_read_from_the_prepended_line() {
        // `--- text` — the marker line leaves the rest as a line of its own, and
        // the plain reader takes it as it takes any root scalar: a zero-copy
        // borrowed slice.
        let mut lex = make_lexer("--- text");
        lex.consume_marker_line(false);
        let (val, span) = lex
            .try_consume_plain_scalar(None)
            .unwrap_or_else(|| unreachable!("should parse the scalar"));
        assert_eq!(val, "text");
        assert!(
            matches!(val, Cow::Borrowed(_)),
            "scalar from marker line must be Cow::Borrowed"
        );
        assert_eq!((span.start, span.end), (4, 8));
    }

    #[test]
    fn plain_scalar_after_marker_keeps_its_comment() {
        let mut lex = make_lexer("--- text # c");
        lex.consume_marker_line(false);
        let (val, span) = lex
            .try_consume_plain_scalar(None)
            .unwrap_or_else(|| unreachable!("should parse the scalar"));
        assert_eq!(val, "text");
        assert_eq!((span.start, span.end), (4, 8));
        let comment = lex
            .trailing_comment
            .map(|(text, span)| (text, span.start, span.end));
        assert_eq!(comment, Some((" c", 9, 12)));
    }

    // -----------------------------------------------------------------------
    // Group G parent indent — root versus a collection at column 0
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::column_zero_continuation_joins("w\nx", "w x")]
    #[case::blank_line_between_is_a_newline("w\n\nx", "w\nx")]
    #[case::tab_continuation_joins("w\n\tx", "w x")]
    #[case::indented_scalar_with_column_zero_continuation("  w\nx", "w x")]
    #[case::marker_ends_the_scalar("w\n---", "w")]
    #[case::document_end_marker_ends_the_scalar("w\n...", "w")]
    #[case::marker_prefix_is_content("w\n---x", "w ---x")]
    #[case::implicit_key_line_ends_the_scalar("w\ny: 1", "w")]
    #[case::key_with_empty_value_ends_the_scalar("w\ny:", "w")]
    #[case::key_with_space_before_colon_ends_the_scalar("w\ny :", "w")]
    fn root_scalar_continues_at_any_column(#[case] input: &str, #[case] expected: &str) {
        let mut lex = make_lexer(input);
        let (val, _) = lex
            .try_consume_plain_scalar(None)
            .unwrap_or_else(|| unreachable!("should parse"));
        assert_eq!(val, expected);
    }

    #[test]
    fn root_scalar_stops_before_the_implicit_key_line() {
        let mut lex = make_lexer("w\ny: 1");
        lex.try_consume_plain_scalar(None);
        assert_eq!(lex.peek_next_line().map(|l| l.content), Some("y: 1"));
    }

    #[rstest]
    #[case::column_zero_line_is_not_a_continuation("w\nx", Some(0), "w")]
    #[case::indented_line_continues("w\n x", Some(0), "w x")]
    #[case::tab_line_continues_at_column_zero_parent("w\n\tx", Some(0), "w x")]
    #[case::line_at_parent_indent_stops("foo\n  bar", Some(2), "foo")]
    #[case::line_past_parent_indent_continues("foo\n   bar", Some(2), "foo bar")]
    fn scalar_in_collection_continues_past_the_parent(
        #[case] input: &str,
        #[case] parent_indent: Option<usize>,
        #[case] expected: &str,
    ) {
        let mut lex = make_lexer(input);
        let (val, _) = lex
            .try_consume_plain_scalar(parent_indent)
            .unwrap_or_else(|| unreachable!("should parse"));
        assert_eq!(val, expected);
    }

    // -----------------------------------------------------------------------
    // Group SPF: scan_plain_line_flow
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::terminates_at_close_bracket("abc]rest", "abc")]
    #[case::terminates_at_close_brace("abc}rest", "abc")]
    #[case::terminates_at_comma("abc,rest", "abc")]
    #[case::terminates_at_open_bracket("abc[rest", "abc")]
    #[case::terminates_at_open_brace("abc{rest", "abc")]
    #[case::returns_full_when_no_terminator("hello", "hello")]
    #[case::empty_input_returns_empty("", "")]
    #[case::hash_after_space_starts_comment("abc # comment", "abc")]
    #[case::hash_at_start_is_content_in_flow_scan("#x", "#x")]
    #[case::hash_space_text_at_start_is_content_in_flow_scan("# x", "# x")]
    #[case::hash_without_preceding_space_is_content("abc#def", "abc#def")]
    #[case::colon_space_terminates("key: rest", "key")]
    #[case::colon_flow_indicator_terminates("key:}rest", "key")]
    #[case::colon_at_eol_terminates("key:", "key")]
    #[case::colon_followed_by_alnum_is_content("a:b", "a:b")]
    #[case::trailing_whitespace_excluded("abc   ", "abc")]
    #[case::lone_colon_terminates(":", "")]
    #[case::colon_at_start_before_safe_char_is_content(":a", ":a")]
    #[case::colon_space_at_start_terminates(": a", "")]
    #[case::double_colon_at_end_keeps_the_first("::", ":")]
    #[case::double_colon_between_chars_is_content("a::b", "a::b")]
    #[case::triple_colon_at_end_keeps_the_first_two("a:::", "a::")]
    #[case::trailing_colon_after_colon_content_terminates("a:b:", "a:b")]
    #[case::colon_tab_terminates("a:\tb", "a")]
    #[case::colon_after_space_before_safe_char_is_content("a :b", "a :b")]
    #[case::space_colon_space_terminates("a : b", "a")]
    #[case::colon_comma_terminates("a:,b", "a")]
    #[case::colon_open_bracket_terminates("a:[b", "a")]
    #[case::colon_close_bracket_terminates("a:]b", "a")]
    #[case::colon_open_brace_terminates("a:{b", "a")]
    #[case::colon_hash_at_start_is_content(":#", ":#")]
    #[case::colon_hash_inside_is_content("a:#b", "a:#b")]
    #[case::hash_colon_inside_is_content("a#:b", "a#:b")]
    #[case::hash_colon_at_end_keeps_the_hash("a#:", "a#")]
    #[case::hash_colon_space_keeps_the_hash("a#: b", "a#")]
    #[case::hash_colon_at_start_keeps_the_hash("#:", "#")]
    #[case::comment_after_space_hides_a_colon("a #:", "a")]
    #[case::hash_after_tab_starts_comment("a\t#c", "a")]
    #[case::hash_after_space_and_tab_starts_comment("a \t#", "a")]
    #[case::lone_hash_after_space_starts_comment("a #", "a")]
    #[case::trailing_hash_is_content("a#", "a#")]
    #[case::double_hash_is_content("a##", "a##")]
    #[case::hash_after_inner_space_text_is_content("a b#c", "a b#c")]
    #[case::second_hash_in_a_comment_is_not_scanned("a #b#c", "a")]
    #[case::hash_after_leading_space_starts_comment(" #x", "")]
    #[case::hash_after_leading_tab_starts_comment("\t#x", "")]
    #[case::trailing_space_and_tab_excluded("a  \t ", "a")]
    #[case::comma_hides_a_later_colon("ab,c:d", "ab")]
    #[case::close_bracket_hides_a_later_hash("ab]cd#e", "ab")]
    #[case::comment_hides_a_later_comma("a #b,c", "a")]
    #[case::control_byte_hides_a_later_colon("a\u{1}:b", "a")]
    #[case::line_break_hides_a_later_colon("a\n:b", "a")]
    #[case::colon_before_control_byte_terminates("a:\u{1}b", "a")]
    #[case::colon_before_control_byte_at_end_terminates("a:\u{1}", "a")]
    #[case::colon_before_nul_terminates("a:\0b", "a")]
    #[case::colon_before_last_c0_control_terminates("a:\u{1F}b", "a")]
    #[case::colon_before_del_terminates("a:\u{7F}b", "a")]
    #[case::colon_before_line_feed_terminates("a:\nb", "a")]
    #[case::colon_before_carriage_return_terminates("a:\rb", "a")]
    #[case::colon_before_crlf_terminates("a:\r\nb", "a")]
    #[case::colon_after_space_before_control_byte_terminates("a :\u{1}", "a")]
    #[case::colon_before_control_byte_after_inner_space_terminates("a b:\u{1}c", "a b")]
    #[case::second_colon_before_control_byte_terminates("a:b:\u{1}", "a:b")]
    #[case::double_colon_before_control_byte_keeps_the_first("a::\u{1}", "a:")]
    #[case::control_byte_after_colon_hides_a_later_colon("a:\u{1}:b", "a")]
    #[case::colon_before_control_byte_at_start_is_empty(":\u{1}", "")]
    #[case::colon_before_bom_at_start_is_empty(":\u{FEFF}", "")]
    #[case::colon_before_hash_is_content("a:#", "a:#")]
    #[case::colon_before_single_quote_is_content("a:'", "a:'")]
    #[case::colon_before_double_quote_is_content("a:\"", "a:\"")]
    fn scan_plain_line_flow_cases(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(scan_plain_line_flow(input), expected);
    }

    // -----------------------------------------------------------------------
    // ns_plain_safe_flow
    // -----------------------------------------------------------------------

    #[test]
    fn ns_plain_safe_flow_matches_the_spec_definition() {
        for ch in char::MIN..=char::MAX {
            assert_eq!(
                ns_plain_safe_flow(ch),
                is_ns_char(ch) && !",[]{}".contains(ch),
                "char: {ch:?}"
            );
        }
    }

    #[rstest]
    #[case::letter('a', true)]
    #[case::colon(':', true)]
    #[case::hash('#', true)]
    #[case::bang('!', true)]
    #[case::tilde('~', true)]
    #[case::nel('\u{85}', true)]
    #[case::nbsp('\u{A0}', true)]
    #[case::line_separator('\u{2028}', true)]
    #[case::paragraph_separator('\u{2029}', true)]
    #[case::e_acute('é', true)]
    #[case::last_before_surrogates('\u{D7FF}', true)]
    #[case::first_after_surrogates('\u{E000}', true)]
    #[case::replacement_char('\u{FFFD}', true)]
    #[case::first_supplementary('\u{10000}', true)]
    #[case::last_char('\u{10FFFF}', true)]
    #[case::space(' ', false)]
    #[case::tab('\t', false)]
    #[case::line_feed('\n', false)]
    #[case::carriage_return('\r', false)]
    #[case::comma(',', false)]
    #[case::open_bracket('[', false)]
    #[case::close_bracket(']', false)]
    #[case::open_brace('{', false)]
    #[case::close_brace('}', false)]
    #[case::nul('\0', false)]
    #[case::soh('\u{1}', false)]
    #[case::last_c0_control('\u{1F}', false)]
    #[case::del('\u{7F}', false)]
    #[case::first_c1_control('\u{80}', false)]
    #[case::last_c1_control_before_nel('\u{84}', false)]
    #[case::first_c1_control_after_nel('\u{86}', false)]
    #[case::last_c1_control('\u{9F}', false)]
    #[case::bom('\u{FEFF}', false)]
    #[case::fffe('\u{FFFE}', false)]
    #[case::ffff('\u{FFFF}', false)]
    fn ns_plain_safe_flow_cases(#[case] ch: char, #[case] expected: bool) {
        assert_eq!(ns_plain_safe_flow(ch), expected);
    }

    // -----------------------------------------------------------------------
    // Group SPF-D: scan_plain_line_flow against a character-by-character
    // reading of YAML 1.2.2 [129] and [130]
    // -----------------------------------------------------------------------

    /// The flow plain scalar prefix of `content` by the specification text:
    /// no bytes, no `memchr2`, and none of the predicates under test.
    fn scan_plain_line_flow_oracle(content: &str) -> &str {
        let is_safe = |ch: char| is_ns_char(ch) && !",[]{}".contains(ch);
        let mut committed_end = 0;
        let mut prev_was_ws = false;
        let mut chars = content.char_indices().peekable();
        while let Some((at, ch)) = chars.next() {
            let ch_end = at + ch.len_utf8();
            match ch {
                ' ' | '\t' => prev_was_ws = true,
                '#' if prev_was_ws => break,
                ':' => {
                    if !chars.peek().is_some_and(|&(_, next)| is_safe(next)) {
                        break;
                    }
                    committed_end = ch_end;
                    prev_was_ws = false;
                }
                _ if is_safe(ch) => {
                    committed_end = ch_end;
                    prev_was_ws = false;
                }
                _ => break,
            }
        }
        &content[..committed_end]
    }

    /// Every string of up to `max_len` characters over `alphabet`.
    fn all_strings(alphabet: &[char], max_len: usize) -> Vec<String> {
        let mut all = vec![String::new()];
        let mut layer = vec![String::new()];
        for _ in 0..max_len {
            layer = layer
                .iter()
                .flat_map(|prefix| {
                    alphabet.iter().map(move |ch| {
                        let mut next = prefix.clone();
                        next.push(*ch);
                        next
                    })
                })
                .collect();
            all.extend(layer.iter().cloned());
        }
        all
    }

    #[rstest]
    #[case::ascii_alphabet_up_to_length_seven(&['a', ' ', '\t', ':', '#', ',', 'é', '\u{1}'], 7)]
    #[case::wide_alphabet_up_to_length_four(
        &['a', ' ', '\t', ':', '#', ',', '[', ']', '{', '}', 'é', '日', '😀', '\u{1}', '\u{85}', '\u{FEFF}', '\n', '\r', '\u{7F}', '\u{80}', '\u{A0}', '\u{2028}', '\u{FFFE}'],
        4
    )]
    fn scan_plain_line_flow_matches_the_spec_oracle(
        #[case] alphabet: &[char],
        #[case] max_len: usize,
    ) {
        for input in all_strings(alphabet, max_len) {
            assert_eq!(
                scan_plain_line_flow(&input),
                scan_plain_line_flow_oracle(&input),
                "input: {input:?}"
            );
        }
    }

    // -----------------------------------------------------------------------
    // Group PS-NP: plain scalar c-printable rejection
    // -----------------------------------------------------------------------

    #[test]
    fn plain_scalar_rejects_nul_in_body() {
        // NUL in a plain scalar body must not pass through — the scan_plain_line_block
        // terminates before NUL (it's a terminator byte), so the value is truncated.
        let mut lex = make_lexer("val\x00ue\n");
        if let Some((val, _)) = lex.try_consume_plain_scalar(None) {
            assert!(
                !val.contains('\x00'),
                "NUL must not appear in plain scalar value"
            );
        }
    }

    #[test]
    fn plain_scalar_rejects_0x01_soh_in_body() {
        let mut lex = make_lexer("val\x01ue\n");
        match lex.try_consume_plain_scalar(None) {
            None => {}
            Some((val, _)) => {
                assert!(
                    !val.contains('\x01'),
                    "SOH (U+0001) must not appear in plain scalar value"
                );
            }
        }
    }

    #[test]
    fn plain_scalar_rejects_bs_0x08_in_body() {
        let mut lex = make_lexer("val\x08ue\n");
        match lex.try_consume_plain_scalar(None) {
            None => {}
            Some((val, _)) => {
                assert!(
                    !val.contains('\x08'),
                    "BS (U+0008) must not appear in plain scalar value"
                );
            }
        }
    }

    #[test]
    fn plain_scalar_rejects_vt_0x0b_in_body() {
        let mut lex = make_lexer("val\x0bue\n");
        match lex.try_consume_plain_scalar(None) {
            None => {}
            Some((val, _)) => {
                assert!(
                    !val.contains('\x0b'),
                    "VT (U+000B) must not appear in plain scalar value"
                );
            }
        }
    }

    #[test]
    fn plain_scalar_rejects_ff_0x0c_in_body() {
        let mut lex = make_lexer("val\x0cue\n");
        match lex.try_consume_plain_scalar(None) {
            None => {}
            Some((val, _)) => {
                assert!(
                    !val.contains('\x0c'),
                    "FF (U+000C) must not appear in plain scalar value"
                );
            }
        }
    }

    #[test]
    fn plain_scalar_rejects_0x0e_so_in_body() {
        let mut lex = make_lexer("val\x0eue\n");
        match lex.try_consume_plain_scalar(None) {
            None => {}
            Some((val, _)) => {
                assert!(
                    !val.contains('\x0e'),
                    "SO (U+000E) must not appear in plain scalar value"
                );
            }
        }
    }

    #[test]
    fn plain_scalar_rejects_0x1f_us_in_body() {
        let mut lex = make_lexer("val\x1fue\n");
        match lex.try_consume_plain_scalar(None) {
            None => {}
            Some((val, _)) => {
                assert!(
                    !val.contains('\x1f'),
                    "US (U+001F) must not appear in plain scalar value"
                );
            }
        }
    }

    #[test]
    fn plain_scalar_rejects_del_0x7f_in_body() {
        // DEL (U+007F) must be rejected by c-printable in plain scalar context.
        // The parse must either error or truncate before DEL.
        let mut lex = make_lexer("val\x7fue\n");
        match lex.try_consume_plain_scalar(None) {
            None => {}
            Some((val, _)) => {
                assert!(
                    !val.contains('\x7f'),
                    "DEL (U+007F) must not appear in plain scalar value"
                );
            }
        }
    }

    #[test]
    fn plain_scalar_rejects_c1_control_0x80_in_body() {
        // U+0080 is a C1 control excluded by c-printable.
        let mut lex = make_lexer("val\u{0080}ue\n");
        match lex.try_consume_plain_scalar(None) {
            None => {}
            Some((val, _)) => {
                assert!(
                    !val.contains('\u{0080}'),
                    "U+0080 must not appear in plain scalar value"
                );
            }
        }
    }

    #[test]
    fn plain_scalar_rejects_0xfffe_in_body() {
        let mut lex = make_lexer("val\u{FFFE}ue\n");
        match lex.try_consume_plain_scalar(None) {
            None => {}
            Some((val, _)) => {
                assert!(
                    !val.contains('\u{FFFE}'),
                    "U+FFFE must not appear in plain scalar value"
                );
            }
        }
    }

    #[test]
    fn plain_scalar_rejects_0xffff_in_body() {
        let mut lex = make_lexer("val\u{FFFF}ue\n");
        match lex.try_consume_plain_scalar(None) {
            None => {}
            Some((val, _)) => {
                assert!(
                    !val.contains('\u{FFFF}'),
                    "U+FFFF must not appear in plain scalar value"
                );
            }
        }
    }

    #[test]
    fn plain_scalar_rejects_non_printable_as_first_char() {
        // Non-printable as the very first content byte must not produce a value
        // containing that character.
        let mut lex = make_lexer("a\x07bc\n");
        match lex.try_consume_plain_scalar(None) {
            None => {}
            Some((val, _)) => {
                assert!(
                    !val.contains('\x07'),
                    "BEL as mid-scalar char must not appear in value"
                );
            }
        }
    }

    #[test]
    fn plain_scalar_non_printable_at_boundary_after_multibyte() {
        // Non-printable byte immediately following a multibyte character.
        let mut lex = make_lexer("val\u{263A}\x07end\n");
        match lex.try_consume_plain_scalar(None) {
            None => {}
            Some((val, _)) => {
                assert!(
                    !val.contains('\x07'),
                    "BEL after multibyte char must not appear in value"
                );
            }
        }
    }

    #[test]
    fn plain_scalar_error_message_contains_uplus_hex() {
        // When a non-printable character is detected in a plain scalar, the error
        // message must include the U+XXXX codepoint notation.
        // try_consume_plain_scalar returns Option<(val, span)> but the internal
        // validation path emits via the event stream; drive through parse_events instead.
        let events: Vec<_> = crate::parse_events("key: val\x07ue\n").collect();
        let err_msg = events
            .iter()
            .find_map(|r| r.as_ref().err().map(|e| e.message.clone()))
            .unwrap_or_else(|| unreachable!("expected an error event"));
        assert!(
            err_msg.contains("U+0007"),
            "error message must contain U+0007, got: {err_msg}"
        );
    }

    // -----------------------------------------------------------------------
    // Group PS-OK: plain scalar c-printable acceptance
    // -----------------------------------------------------------------------

    #[test]
    fn plain_scalar_accepts_tab_in_body() {
        // TAB (U+0009) is allowed by c-printable.
        let mut lex = make_lexer("col1\tcol2\n");
        let (val, _) = lex
            .try_consume_plain_scalar(None)
            .unwrap_or_else(|| unreachable!("should parse"));
        assert!(
            val.contains('\t'),
            "TAB must be accepted in plain scalar body"
        );
    }

    #[test]
    fn plain_scalar_accepts_nel_0x85() {
        // NEL (U+0085) is allowed by c-printable (it is a line break in YAML).
        // In a plain scalar, NEL acts as a line break; no error is expected.
        let mut lex = make_lexer("val\u{0085}ue\n");
        // Should not produce a non-printable error — NEL is c-printable.
        // The value may be truncated by NEL (line-break semantics) but must not error.
        let _result = lex.try_consume_plain_scalar(None);
        // If we got here without panic, the acceptance criterion is satisfied.
        // Verify no error event is emitted when NEL appears.
        let events: Vec<_> = crate::parse_events("key: val\u{0085}ue\n").collect();
        let has_invalid_character_error = events.iter().any(|r| {
            r.as_ref()
                .err()
                .is_some_and(|e| e.kind == ErrorKind::InvalidCharacter)
        });
        assert!(
            !has_invalid_character_error,
            "NEL must not be rejected as non-printable"
        );
    }

    #[test]
    fn plain_scalar_accepts_nbsp_0xa0() {
        // NBSP (U+00A0) is allowed by c-printable (0xA0 is in the 0xA0-0xD7FF range).
        let mut lex = make_lexer("val\u{00A0}ue\n");
        let result = lex.try_consume_plain_scalar(None);
        // If parsed, value must contain the NBSP character without error.
        if let Some((val, _)) = result {
            assert!(
                val.contains('\u{00A0}'),
                "NBSP must be accepted in plain scalar body"
            );
        }
        let events: Vec<_> = crate::parse_events("key: val\u{00A0}ue\n").collect();
        let has_invalid_character_error = events.iter().any(|r| {
            r.as_ref()
                .err()
                .is_some_and(|e| e.kind == ErrorKind::InvalidCharacter)
        });
        assert!(
            !has_invalid_character_error,
            "NBSP must not be rejected as non-printable"
        );
    }
}
