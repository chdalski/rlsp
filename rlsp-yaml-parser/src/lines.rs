// SPDX-License-Identifier: MIT

//! Line-at-a-time buffer with one-line lookahead for the streaming parser.
//!
//! `LineBuffer` wraps an `&'input str` and yields one [`Line`] at a time,
//! always keeping the *next* line primed in an internal slot so callers can
//! peek at the next line's indent without consuming it.  It never scans the
//! full input up front, giving O(1) first-event latency.

use std::collections::VecDeque;

use crate::pos::Pos;

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// The type of line terminator that ends a [`Line`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakType {
    /// `\n` (line feed)
    Lf,
    /// `\r` (bare carriage return — no following `\n`)
    Cr,
    /// `\r\n` (CRLF pair)
    CrLf,
    /// End of input — the line has no terminator.
    Eof,
}

impl BreakType {
    /// Byte length of this line terminator (0 for Eof).
    #[must_use]
    pub const fn byte_len(self) -> usize {
        match self {
            Self::Lf | Self::Cr => 1,
            Self::CrLf => 2,
            Self::Eof => 0,
        }
    }

    /// Advance `pos` past this line break.
    ///
    /// Each break type requires distinct logic because `Pos::advance(char)`
    /// operates on individual characters and cannot distinguish bare `\r`
    /// from `\r\n`.
    #[must_use]
    pub const fn advance(self, mut pos: Pos) -> Pos {
        match self {
            Self::Lf => pos.advance('\n'),
            Self::CrLf => {
                pos.byte_offset += '\r'.len_utf8();
                pos.advance('\n')
            }
            Self::Cr => {
                pos.byte_offset += '\r'.len_utf8();
                pos.line += 1;
                pos.column = 0;
                pos
            }
            Self::Eof => pos,
        }
    }
}

/// A single logical line extracted from the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line<'input> {
    /// The line content slice, **excluding** the terminator.
    pub content: &'input str,
    /// Byte offset of `content` within the original input string.
    pub offset: usize,
    /// Number of leading `SPACE` (`\x20`) characters.  Leading tabs do not
    /// contribute to indent — they are a YAML syntax error in indentation
    /// context and are reported by the lexer, not here.  The rest of a
    /// physical line carries the indent it has as a node instead (see
    /// [`Line::rest_of_line`]).
    pub indent: usize,
    /// The terminator that ends this line.
    pub break_type: BreakType,
    /// Position of the first byte of this line (after BOM stripping when applicable).
    pub pos: Pos,
}

impl<'input> Line<'input> {
    /// The position `offset` bytes into the line; the start of the line when
    /// `offset` is no character boundary of it.
    #[must_use]
    pub(crate) fn pos_at(&self, offset: usize) -> Pos {
        self.content.get(..offset).map_or(self.pos, |before| {
            crate::pos::advance_within_line(self.pos, before)
        })
    }

    /// The position of the first character after the spaces and tabs the
    /// line starts with; the end of the line when it holds nothing else.
    #[must_use]
    pub(crate) fn first_content_pos(&self) -> Pos {
        let content = self.content.trim_start_matches([' ', '\t']);
        self.pos_at(self.content.len() - content.len())
    }

    /// True for a line that holds spaces alone, or nothing.  Such a line is
    /// an empty line (YAML 1.2.2 [70] `l-empty`) whatever its indentation,
    /// since `s-indent-less-than(n)` takes spaces only.  A white-space line
    /// that holds a tab is empty only where its indentation is enough for a
    /// line prefix, so a reader checks its indentation as for a text line.
    ///
    /// It tests the text, not `indent`: the indent of a rest line comes from
    /// its caller (see [`Line::rest_of_line`]).
    #[must_use]
    pub(crate) fn holds_only_spaces(&self) -> bool {
        self.content.bytes().all(|byte| byte == b' ')
    }

    /// Build the line for the rest of a physical line: the text after a
    /// token that the parser hands back to the lexer as a line of its own.
    ///
    /// `pos` is where `content` starts in the input.  `indent` is the indent
    /// the rest has as a node: the rest of `- k: v` after the dash starts at
    /// indent 2, as if two spaces led it.  It is the caller's to give because
    /// it is not always `pos.column`: after the explicit `:` of an alias or
    /// flow key, and after a quoted key, the indent of the rest is not its
    /// column.  `break_type` is the terminator the rest carries: the break of
    /// the physical line it is cut from, or `Eof` where that line has none.
    /// The position after the rest is then the position after the physical
    /// line.
    #[must_use]
    pub const fn rest_of_line(
        content: &'input str,
        pos: Pos,
        indent: usize,
        break_type: BreakType,
    ) -> Self {
        Self {
            content,
            offset: pos.byte_offset,
            indent,
            break_type,
            pos,
        }
    }
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Detect the line break at the start of `s` and return `(BreakType, rest)`.
///
/// CRLF is checked first so that `\r\n` is consumed as a unit rather than
/// treating `\r` as a bare CR.
fn detect_break(s: &str) -> (BreakType, &str) {
    if let Some(rest) = s.strip_prefix("\r\n") {
        return (BreakType::CrLf, rest);
    }
    if let Some(rest) = s.strip_prefix('\r') {
        return (BreakType::Cr, rest);
    }
    if let Some(rest) = s.strip_prefix('\n') {
        return (BreakType::Lf, rest);
    }
    (BreakType::Eof, s)
}

/// The indent of a line: the number of its leading `SPACE` characters.  Tabs
/// do not count (YAML 1.2.2 [63] `s-indent`).
fn indent_of(content: &str) -> usize {
    content.chars().take_while(|&ch| ch == ' ').count()
}

/// Scan one line from `remaining`, starting at `pos`.
///
/// Returns `Some((line, rest))` or `None` if `remaining` is empty.
fn scan_line(remaining: &str, pos: Pos) -> Option<(Line<'_>, &str)> {
    if remaining.is_empty() {
        return None;
    }

    // Find the end of line content (position of the first \n or \r).
    let line_end = remaining.find(['\n', '\r']).unwrap_or(remaining.len());

    let content = &remaining[..line_end];
    let after_content = &remaining[line_end..];

    // Determine break type and advance past the terminator.
    // Try CRLF first (must be checked before bare CR).
    let (break_type, after_break) = detect_break(after_content);

    let indent = indent_of(content);

    // `offset` is the byte offset of `content` within the original input.
    let offset = pos.byte_offset;

    let line = Line {
        content,
        offset,
        indent,
        break_type,
        pos,
    };

    Some((line, after_break))
}

// ---------------------------------------------------------------------------
// LineBuffer
// ---------------------------------------------------------------------------

/// A one-line-lookahead buffer over a `&'input str`.
///
/// Always holds the *next* line pre-parsed.  Callers use [`Self::peek_next`]
/// to inspect without consuming and [`Self::consume_next`] to advance.
pub struct LineBuffer<'input> {
    /// Remaining unparsed input (past the next line's terminator).
    remaining: &'input str,
    /// Synthetic lines prepended by the caller (e.g. inline content extracted
    /// from a sequence- or mapping-entry line).  Drained front-first before
    /// `next`.  A `VecDeque` supports multiple pending prepends when parsing
    /// implicit mapping entries that need to inject both key and value lines.
    prepend: VecDeque<Line<'input>>,
    /// The pre-parsed next line, if any.
    next: Option<Line<'input>>,
    /// Position at the start of `remaining`.
    remaining_pos: Pos,
    /// Lookahead buffer for [`Self::peek_until_dedent`].
    lookahead: Vec<Line<'input>>,
}

impl<'input> LineBuffer<'input> {
    /// Construct a new `LineBuffer` and prime the next-line slot.
    #[must_use]
    pub fn new(input: &'input str) -> Self {
        let mut buf = Self {
            remaining: input,
            prepend: VecDeque::new(),
            next: None,
            remaining_pos: Pos::ORIGIN,
            lookahead: Vec::new(),
        };
        buf.prime();
        buf
    }

    /// Prepend a synthetic line that will be returned by the next call to
    /// [`Self::peek_next`] / [`Self::consume_next`], ahead of any real lines.
    ///
    /// Used to re-present inline content extracted from a sequence- or
    /// mapping-entry line as if it were a separate line.  Multiple prepends
    /// are supported: each call pushes to the front of the queue, so the last
    /// prepended line is returned first (LIFO order).  Callers that need FIFO
    /// order (key before value) should prepend value first, then key.
    pub fn prepend_line(&mut self, line: Line<'input>) {
        self.lookahead.clear();
        self.prepend.push_front(line);
    }

    /// Look at the next line without consuming it.
    ///
    /// Returns the frontmost prepended synthetic line first (if any), then the
    /// normally buffered next line.
    #[must_use]
    pub fn peek_next(&self) -> Option<&Line<'input>> {
        self.prepend.front().or(self.next.as_ref())
    }

    /// Returns `true` if the next line comes from the prepend queue (synthetic),
    /// rather than from the original input stream.
    #[must_use]
    pub fn is_next_synthetic(&self) -> bool {
        !self.prepend.is_empty()
    }

    /// Convenience: the indent of the next line, without consuming it.
    #[must_use]
    pub fn peek_next_indent(&self) -> Option<usize> {
        self.peek_next().map(|l| l.indent)
    }

    /// Peek at the second upcoming line without consuming either.
    ///
    /// Handles the prepend queue: the second line may come from the prepend
    /// queue or from the primed `next` slot or from `remaining`.
    #[must_use]
    pub fn peek_second(&self) -> Option<Line<'input>> {
        // Determine where the "first" line comes from, then find the "second".
        if !self.prepend.is_empty() {
            // First line is prepend[0]. Second is prepend[1] if it exists,
            // else self.next.
            if self.prepend.len() >= 2 {
                return self.prepend.get(1).cloned();
            }
            return self.next.clone();
        }
        // First line is self.next. Second is the first line from `remaining`.
        self.next.as_ref()?; // ensure first exists
        scan_line(self.remaining, self.remaining_pos).map(|(line, _)| line)
    }

    /// Peek at the first line that has content among the lines after the next
    /// one, without consuming anything.
    ///
    /// Blank lines (only spaces and tabs) are skipped.  Returns `None` when
    /// there is no next line or every line after it is blank.  The scan stops
    /// at the first line with content, so a run of blank lines is walked once
    /// per call.
    #[must_use]
    pub(crate) fn peek_first_content_line_after_next(&self) -> Option<Line<'input>> {
        self.peek_first_line_after_next_where(|line| {
            !line.content.trim_start_matches([' ', '\t']).is_empty()
        })
    }

    /// Peek at the first line, the next one included, for which `is_wanted`
    /// holds, without consuming anything.
    ///
    /// Returns `None` when there is no next line or no line is wanted.  The
    /// scan stops at the first wanted line, so a run of unwanted lines is
    /// walked once per call.
    #[must_use]
    pub(crate) fn peek_first_line_where(
        &self,
        is_wanted: impl Fn(&Line<'input>) -> bool,
    ) -> Option<Line<'input>> {
        if let Some(first) = self.peek_next()
            && is_wanted(first)
        {
            return Some(first.clone());
        }
        self.peek_first_line_after_next_where(is_wanted)
    }

    /// The lines that [`Self::consume_next`] will return, in its order: the
    /// prepend queue from its front, the primed `next` line, then the lines of
    /// `remaining`.  Nothing is consumed and no line is stored.
    pub(crate) fn upcoming_lines(&self) -> impl Iterator<Item = Line<'input>> + '_ {
        let mut rest = self.remaining;
        let mut pos = self.remaining_pos;
        self.prepend
            .iter()
            .chain(&self.next)
            .cloned()
            .chain(std::iter::from_fn(move || {
                let (line, after) = scan_line(rest, pos)?;
                pos = pos_after_line(&line);
                rest = after;
                Some(line)
            }))
    }

    /// Peek at the first line after the next one for which `is_wanted` holds.
    ///
    /// Walks the lines in input order: the rest of the prepend queue, the
    /// primed `next` line, then `remaining`.
    pub(crate) fn peek_first_line_after_next_where(
        &self,
        is_wanted: impl Fn(&Line<'input>) -> bool,
    ) -> Option<Line<'input>> {
        self.peek_next()?;
        // Lines queued ahead of `remaining`: the rest of the prepend queue and
        // the primed `next` line, unless `next` is itself the line peeked first.
        let primed_after_prepend = if self.prepend.is_empty() {
            None
        } else {
            self.next.clone()
        };
        if let Some(line) = self
            .prepend
            .iter()
            .skip(1)
            .cloned()
            .chain(primed_after_prepend)
            .find(&is_wanted)
        {
            return Some(line);
        }
        let mut rest = self.remaining;
        let mut pos = self.remaining_pos;
        while let Some((line, after)) = scan_line(rest, pos) {
            if is_wanted(&line) {
                return Some(line);
            }
            pos = pos_after_line(&line);
            rest = after;
        }
        None
    }

    /// Advance: return the currently primed next line and prime the following
    /// one from the remaining input.  Returns `None` when no lines remain.
    ///
    /// Drains prepended synthetic lines (front-first) before the real buffer.
    pub fn consume_next(&mut self) -> Option<Line<'input>> {
        // Drain prepend queue front-first.
        if let Some(line) = self.prepend.pop_front() {
            return Some(line);
        }
        // Clear any cached lookahead — it was based on the old position.
        self.lookahead.clear();
        let line = self.next.take()?;
        self.prime();
        Some(line)
    }

    /// True when no more lines are available (buffer is empty, no prepend, and
    /// input is exhausted).
    #[must_use]
    pub fn at_eof(&self) -> bool {
        self.prepend.is_empty() && self.next.is_none()
    }

    /// Strip a leading BOM from the already-primed `next` line if present.
    ///
    /// This is the **sole BOM-strip site**.  It must be called at every document
    /// prefix position — including stream start, each position after a `...`
    /// document-end marker, and every line of a blank-line run between
    /// documents, so that a line holding only a BOM is seen as blank.
    /// Per YAML 1.2 §5.2 / production [202]
    /// `l-document-prefix = c-byte-order-mark? l-comment*`, a BOM is valid at
    /// the start of any document prefix.
    ///
    /// If `next` starts with U+FEFF, content, offset, and byte position are
    /// advanced past the 3-byte UTF-8 encoding, and the indent is counted
    /// again on the rest of the line.  Only the first BOM is stripped;
    /// a second consecutive BOM in the same line is left as illegal content.
    ///
    /// Rationale: a BOM inside document body content (not at a document boundary)
    /// is illegal per §5.2 and should be surfaced as a parse error, not silently
    /// consumed.  Centralising stripping here ensures the lexer sees a BOM-free
    /// first byte at every valid boundary position, and sees a raw `U+FEFF` (which
    /// fails `c-printable`) everywhere else.
    pub fn signal_document_boundary(&mut self) {
        // Strip at most one BOM from the already-primed next line.
        if let Some(ref mut next) = self.next
            && next.content.starts_with('\u{FEFF}')
        {
            let bom_len = '\u{FEFF}'.len_utf8(); // 3 bytes
            next.content = &next.content[bom_len..];
            next.offset += bom_len;
            next.pos.byte_offset += bom_len;
            // Column is unchanged: BOM is zero-width in column terms.
            // The indent is counted again: `scan_line` counted it with the
            // BOM at the start of the line, and the BOM is no part of it
            // (it belongs to the document prefix, [202]).
            next.indent = indent_of(next.content);
        }
        // Invalidate lookahead that may have peeked the unstripped BOM line.
        self.lookahead.clear();
    }

    /// Scan forward without consuming to collect all lines with
    /// `indent > base_indent`, stopping at the first line with
    /// `indent <= base_indent`.  `None` (the root node) has no threshold and
    /// collects every line.  Blank lines (empty content) are transparent
    /// to the scan and are included in the result regardless of their indent.
    ///
    /// Returns a slice of the buffered lookahead lines.  Calling this method
    /// repeatedly (without consuming) returns the same slice.
    ///
    /// Note: trailing blank lines in the returned slice are **not** part of
    /// the block scalar content — per YAML chomping rules, trailing blank
    /// lines are stripped, clipped, or kept based on the chomping indicator.
    /// The consumer (lexer, Task 8) is responsible for trimming them.
    pub fn peek_until_dedent(&mut self, base_indent: Option<usize>) -> &[Line<'input>] {
        // Rebuild the lookahead starting from the next line.
        self.lookahead.clear();

        // We need to scan from the next primed line plus additional lines
        // from `remaining`.  Use a local cursor.
        let mut cursor_remaining = self.remaining;
        let mut cursor_pos = self.remaining_pos;

        // The first line in the lookahead is `self.next` (if any).
        // We include it if it is blank or its indent > base_indent.
        let start_line = match self.next.as_ref() {
            None => return &self.lookahead,
            Some(l) => l.clone(),
        };

        // Process lines in order: start with `self.next`, then scan from
        // `remaining`.
        let mut scanning_next = Some(start_line);

        loop {
            let line = match scanning_next.take() {
                Some(l) => l,
                None => {
                    // Fetch from remaining input.
                    match scan_line(cursor_remaining, cursor_pos) {
                        None => break,
                        Some((l, rest)) => {
                            cursor_pos = pos_after_line(&l);
                            cursor_remaining = rest;
                            l
                        }
                    }
                }
            };

            // Blank lines (empty content) are transparent: include them and
            // keep scanning.
            if line.content.is_empty() {
                self.lookahead.push(line);
                continue;
            }

            // Stop before the first non-blank line that is dedented.
            // `None` is the root node: no indent threshold, so every non-blank
            // line is included.
            if base_indent.is_some_and(|base| line.indent <= base) {
                break;
            }

            self.lookahead.push(line);
        }

        &self.lookahead
    }

    // -----------------------------------------------------------------------
    // Private helpers
    // -----------------------------------------------------------------------

    /// Parse one more line from `remaining` into `self.next`.
    fn prime(&mut self) {
        match scan_line(self.remaining, self.remaining_pos) {
            None => {
                self.next = None;
            }
            Some((line, rest)) => {
                // Advance `remaining_pos` past the line we just parsed.
                let new_pos = pos_after_line(&line);
                self.remaining_pos = new_pos;
                self.remaining = rest;
                self.next = Some(line);
            }
        }
    }
}

/// Compute the `Pos` immediately after the terminator of `line`.
///
/// O(1) for `Lf`/`Cr`/`CrLf` — the next line is at `line+1, column=0`.
/// O(content) for `Eof` — the final line has no terminator, so position stays
/// on the same line; column advances by the char count of the content via the
/// ASCII fast path in [`crate::pos::column_at`].
pub fn pos_after_line(line: &Line<'_>) -> Pos {
    let byte_offset = line.offset + line.content.len() + line.break_type.byte_len();
    match line.break_type {
        BreakType::Eof => Pos {
            byte_offset,
            line: line.pos.line,
            column: line.pos.column + crate::pos::column_at(line.content, line.content.len()),
        },
        BreakType::Lf | BreakType::Cr | BreakType::CrLf => Pos {
            byte_offset,
            line: line.pos.line + 1,
            column: 0,
        },
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    // -----------------------------------------------------------------------
    // Line::holds_only_spaces
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::empty("", true)]
    #[case::spaces("   ", true)]
    #[case::space_and_tab(" \t", false)]
    #[case::tab("\t", false)]
    #[case::tab_and_space("\t ", false)]
    #[case::space_and_text(" a", false)]
    fn holds_only_spaces_takes_spaces_alone(#[case] content: &str, #[case] expected: bool) {
        let line = Line {
            content,
            offset: 0,
            indent: indent_of(content),
            break_type: BreakType::Lf,
            pos: Pos::ORIGIN,
        };

        assert_eq!(line.holds_only_spaces(), expected, "{content:?}");
    }

    // -----------------------------------------------------------------------
    // BreakType::advance
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::break_type_advance_lf(BreakType::Lf, Pos::ORIGIN, 1, 2, 0)]
    #[case::break_type_advance_crlf(BreakType::CrLf, Pos::ORIGIN, 2, 2, 0)]
    // \r = 1 byte, \n = 1 byte → 2 bytes total for CrLf
    #[case::break_type_advance_lf_at_non_origin_pos(BreakType::Lf, Pos { byte_offset: 5, line: 2, column: 3 }, 6, 3, 0)]
    #[case::break_type_advance_crlf_at_non_origin_pos(BreakType::CrLf, Pos { byte_offset: 5, line: 2, column: 3 }, 7, 3, 0)]
    #[case::break_type_advance_cr_resets_column(BreakType::Cr, Pos { byte_offset: 3, line: 1, column: 3 }, 4, 2, 0)]
    fn break_type_advance_all_fields(
        #[case] break_type: BreakType,
        #[case] input: Pos,
        #[case] expected_byte_offset: usize,
        #[case] expected_line: usize,
        #[case] expected_column: usize,
    ) {
        let after = break_type.advance(input);
        assert_eq!(after.byte_offset, expected_byte_offset);
        assert_eq!(after.line, expected_line);
        assert_eq!(after.column, expected_column);
    }

    #[test]
    fn break_type_advance_cr_increments_line() {
        let pos = Pos::ORIGIN;
        let after = BreakType::Cr.advance(pos);
        assert_eq!(after.line, 2);
    }

    #[test]
    fn break_type_advance_eof_is_noop() {
        let pos = Pos {
            byte_offset: 5,
            line: 3,
            column: 2,
        };
        let after = BreakType::Eof.advance(pos);
        assert_eq!(after, pos);
    }

    // -----------------------------------------------------------------------
    // new and initial state
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::new_single_line_with_lf_primes_first_line("foo\n", "foo", BreakType::Lf)]
    #[case::new_input_with_only_lf_primes_empty_line("\n", "", BreakType::Lf)]
    fn new_single_line_peek(
        #[case] input: &str,
        #[case] expected_content: &str,
        #[case] expected_break: BreakType,
    ) {
        let buf = LineBuffer::new(input);
        let Some(line) = buf.peek_next() else {
            unreachable!("expected a line");
        };
        assert_eq!(line.content, expected_content);
        assert_eq!(line.break_type, expected_break);
    }

    #[test]
    fn new_empty_input_at_eof_immediately() {
        let buf = LineBuffer::new("");
        assert!(buf.peek_next().is_none());
        assert!(buf.at_eof());
    }

    #[test]
    fn new_single_line_no_newline_primes_eof_line() {
        let buf = LineBuffer::new("foo");
        let Some(line) = buf.peek_next() else {
            unreachable!("expected a line");
        };
        assert_eq!(line.content, "foo");
        assert_eq!(line.break_type, BreakType::Eof);
        assert_eq!(line.offset, 0);
    }

    // -----------------------------------------------------------------------
    // consume_next sequencing
    // -----------------------------------------------------------------------

    #[test]
    fn consume_returns_primed_line_and_advances() {
        let mut buf = LineBuffer::new("a\nb\n");
        let Some(first) = buf.consume_next() else {
            unreachable!("expected first line");
        };
        assert_eq!(first.content, "a");
        assert_eq!(first.break_type, BreakType::Lf);
        let Some(second) = buf.consume_next() else {
            unreachable!("expected second line");
        };
        assert_eq!(second.content, "b");
        assert_eq!(second.break_type, BreakType::Lf);
    }

    #[test]
    fn consume_after_last_line_returns_none() {
        let mut buf = LineBuffer::new("foo");
        assert!(buf.consume_next().is_some());
        assert!(buf.consume_next().is_none());
    }

    #[test]
    fn at_eof_false_before_consuming_last_and_true_after() {
        let mut buf = LineBuffer::new("foo");
        assert!(!buf.at_eof());
        buf.consume_next();
        assert!(buf.at_eof());
    }

    #[test]
    fn consume_all_lines_then_peek_returns_none() {
        let mut buf = LineBuffer::new("a\nb");
        buf.consume_next();
        buf.consume_next();
        assert!(buf.peek_next().is_none());
    }

    // -----------------------------------------------------------------------
    // line terminator types
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::only_lf_produces_one_empty_line("\n", BreakType::Lf)]
    #[case::only_cr_produces_one_empty_line("\r", BreakType::Cr)]
    #[case::only_crlf_produces_one_empty_line_not_two("\r\n", BreakType::CrLf)]
    fn single_terminator_produces_empty_line(
        #[case] input: &str,
        #[case] expected_break: BreakType,
    ) {
        let mut buf = LineBuffer::new(input);
        let Some(line) = buf.consume_next() else {
            unreachable!("expected a line");
        };
        assert_eq!(line.content, "");
        assert_eq!(line.break_type, expected_break);
        assert!(buf.consume_next().is_none());
    }

    #[test]
    fn lf_terminator_produces_lf_break_type() {
        let mut buf = LineBuffer::new("a\n");
        let Some(line) = buf.consume_next() else {
            unreachable!("expected a line");
        };
        assert_eq!(line.break_type, BreakType::Lf);
    }

    #[test]
    fn crlf_terminator_produces_crlf_break_type_not_two_lines() {
        let mut buf = LineBuffer::new("a\r\nb");
        let Some(first) = buf.consume_next() else {
            unreachable!("expected first");
        };
        assert_eq!(first.content, "a");
        assert_eq!(first.break_type, BreakType::CrLf);
        let Some(second) = buf.consume_next() else {
            unreachable!("expected second");
        };
        assert_eq!(second.content, "b");
        assert_eq!(second.break_type, BreakType::Eof);
        assert!(buf.consume_next().is_none());
    }

    #[test]
    fn bare_cr_terminator_produces_cr_break_type() {
        let mut buf = LineBuffer::new("a\rb");
        let Some(first) = buf.consume_next() else {
            unreachable!("expected first");
        };
        assert_eq!(first.content, "a");
        assert_eq!(first.break_type, BreakType::Cr);
        let Some(second) = buf.consume_next() else {
            unreachable!("expected second");
        };
        assert_eq!(second.content, "b");
        assert_eq!(second.break_type, BreakType::Eof);
    }

    #[test]
    fn no_terminator_on_last_line_produces_eof_break_type() {
        let mut buf = LineBuffer::new("a\nb");
        buf.consume_next();
        let Some(second) = buf.consume_next() else {
            unreachable!("expected second");
        };
        assert_eq!(second.content, "b");
        assert_eq!(second.break_type, BreakType::Eof);
    }

    #[test]
    fn mixed_line_endings_each_line_has_correct_break_type() {
        let mut buf = LineBuffer::new("a\nb\r\nc\rd");
        let types: Vec<BreakType> = (0..4)
            .filter_map(|_| buf.consume_next().map(|l| l.break_type))
            .collect();
        assert_eq!(
            types,
            [
                BreakType::Lf,
                BreakType::CrLf,
                BreakType::Cr,
                BreakType::Eof
            ]
        );
    }

    #[test]
    fn two_consecutive_lf_produce_two_empty_lines() {
        let mut buf = LineBuffer::new("\n\n");
        let Some(first) = buf.consume_next() else {
            unreachable!("expected first");
        };
        assert_eq!(first.content, "");
        assert_eq!(first.break_type, BreakType::Lf);
        let Some(second) = buf.consume_next() else {
            unreachable!("expected second");
        };
        assert_eq!(second.content, "");
        assert_eq!(second.break_type, BreakType::Lf);
        assert!(buf.consume_next().is_none());
    }

    #[test]
    fn trailing_lf_does_not_produce_extra_empty_line() {
        // A trailing newline terminates the last line; it does not introduce
        // a new empty line.
        let mut buf = LineBuffer::new("foo\n");
        let Some(line) = buf.consume_next() else {
            unreachable!("expected a line");
        };
        assert_eq!(line.content, "foo");
        assert!(buf.consume_next().is_none());
    }

    // -----------------------------------------------------------------------
    // offset and Pos tracking
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::pos_line_increments_after_bare_cr("a\rb")]
    #[case::pos_line_increments_after_crlf("a\r\nb")]
    fn pos_line_increments_after_terminator(#[case] input: &str) {
        let mut buf = LineBuffer::new(input);
        let Some(first) = buf.consume_next() else {
            unreachable!("expected first");
        };
        assert_eq!(first.pos.line, 1);
        let Some(second) = buf.consume_next() else {
            unreachable!("expected second");
        };
        assert_eq!(second.pos.line, 2);
        assert_eq!(second.pos.column, 0);
    }

    #[test]
    fn offset_is_byte_offset_of_content_start() {
        let mut buf = LineBuffer::new("foo\nbar\n");
        let Some(first) = buf.consume_next() else {
            unreachable!("expected first");
        };
        assert_eq!(first.offset, 0);
        let Some(second) = buf.consume_next() else {
            unreachable!("expected second");
        };
        assert_eq!(second.offset, 4); // "foo\n" = 4 bytes
    }

    #[test]
    fn offset_and_pos_byte_offset_agree() {
        let mut buf = LineBuffer::new("foo\nbar");
        while let Some(line) = buf.consume_next() {
            assert_eq!(line.offset, line.pos.byte_offset);
        }
    }

    #[test]
    fn pos_line_number_increments_per_line() {
        let mut buf = LineBuffer::new("a\nb\nc");
        let lines: Vec<Line<'_>> = (0..3).filter_map(|_| buf.consume_next()).collect();
        assert_eq!(lines.len(), 3, "expected 3 lines");
        assert_eq!(lines.first().map(|l| l.pos.line), Some(1));
        assert_eq!(lines.get(1).map(|l| l.pos.line), Some(2));
        assert_eq!(lines.get(2).map(|l| l.pos.line), Some(3));
    }

    #[test]
    fn pos_column_is_zero_at_start_of_each_line() {
        let mut buf = LineBuffer::new("a\nb");
        while let Some(line) = buf.consume_next() {
            assert_eq!(line.pos.column, 0);
        }
    }

    #[test]
    fn pos_column_resets_after_bare_cr() {
        // After consuming a line that ends with bare \r, the next line's
        // column must be 0, not the column that followed the last content char.
        let mut buf = LineBuffer::new("abc\rd");
        buf.consume_next(); // consume "abc"
        let Some(second) = buf.consume_next() else {
            unreachable!("expected second");
        };
        assert_eq!(second.pos.column, 0);
    }

    #[test]
    fn pos_after_mixed_endings_tracks_lines_correctly() {
        // Input has four lines with three different terminator types.
        let mut buf = LineBuffer::new("a\nb\r\nc\rd");
        let lines: Vec<Line<'_>> = (0..4).filter_map(|_| buf.consume_next()).collect();
        assert_eq!(lines.len(), 4, "expected 4 lines");
        let line_nums: Vec<usize> = lines.iter().map(|l| l.pos.line).collect();
        assert_eq!(line_nums, [1, 2, 3, 4]);
        for line in &lines {
            assert_eq!(
                line.pos.column, 0,
                "line {} should start at column 0",
                line.pos.line
            );
        }
    }

    #[test]
    fn multibyte_content_byte_offset_is_byte_based_not_char_based() {
        // '中' is 3 UTF-8 bytes
        let mut buf = LineBuffer::new("中\nfoo");
        let Some(first) = buf.consume_next() else {
            unreachable!("expected first");
        };
        assert_eq!(first.offset, 0);
        assert_eq!(first.content, "中");
        let Some(second) = buf.consume_next() else {
            unreachable!("expected second");
        };
        // 3 bytes for '中' + 1 byte for '\n' = 4
        assert_eq!(second.offset, 4);
    }

    // -----------------------------------------------------------------------
    // BOM handling
    // -----------------------------------------------------------------------

    #[test]
    fn bom_not_stripped_by_new_before_boundary_signal() {
        // LineBuffer::new no longer strips the BOM — signal_document_boundary
        // is the sole BOM-strip site, and it must be called before the first
        // line is consumed.
        let input = "\u{FEFF}foo\n";
        let buf = LineBuffer::new(input);
        let Some(line) = buf.peek_next() else {
            unreachable!("expected a line");
        };
        assert_eq!(line.content, "\u{FEFF}foo");
    }

    #[test]
    fn bom_not_stripped_on_non_boundary_mid_content_line() {
        // A BOM in a non-first, non-boundary line is preserved as data —
        // `signal_document_boundary` was never called, so it is an error.
        let input = "foo\n\u{FEFF}bar\n";
        let mut buf = LineBuffer::new(input);
        buf.consume_next(); // consume "foo"
        let Some(second) = buf.consume_next() else {
            unreachable!("expected second");
        };
        assert_eq!(second.content, "\u{FEFF}bar");
        // The line is not counted again either: the BOM stands at its start.
        assert_eq!(second.indent, 0);
    }

    #[test]
    fn signal_document_boundary_strips_bom_from_primed_next_line() {
        // signal_document_boundary() strips the BOM from the already-primed
        // next line only.  Subsequent lines are not affected — the signal is
        // a one-shot strip of the primed next slot.
        let input = "...\n\u{FEFF}doc1\n\u{FEFF}doc2\n";
        let mut buf = LineBuffer::new(input);
        buf.consume_next(); // consume "..."; primes "\u{FEFF}doc1" into next

        buf.signal_document_boundary();

        // The already-primed next line has its BOM stripped.
        let first = buf.consume_next().expect("first line");
        assert_eq!(
            first.content, "doc1",
            "BOM stripped from primed next by signal"
        );

        // The following line was scanned by prime() without a boundary signal,
        // so its BOM is NOT stripped — it is illegal content (as in a real stream,
        // signal_document_boundary would be called again for the next boundary).
        let second = buf.peek_next().expect("second line");
        assert_eq!(
            second.content, "\u{FEFF}doc2",
            "BOM on subsequent line preserved — not affected by one-shot signal"
        );
    }

    // The BOM belongs to the document prefix ([202]) and the indent of a line
    // is its leading spaces ([63]), so the line keeps the indent it has
    // without the BOM.
    #[rstest]
    #[case::first_line("\u{FEFF}foo\n", false, "foo", 0, 3)]
    #[case::key_value_line("\u{FEFF}key: value\n", false, "key: value", 0, 3)]
    #[case::line_after_a_consumed_line("foo\n\u{FEFF}bar\n", true, "bar", 0, 4 + 3)]
    #[case::line_after_the_end_marker("...\n\u{FEFF}key: value\n", true, "key: value", 0, 4 + 3)]
    #[case::spaces_after_the_bom("\u{FEFF}  k", false, "  k", 2, 3)]
    #[case::no_spaces("\u{FEFF}k", false, "k", 0, 3)]
    #[case::tab_after_the_bom("\u{FEFF}\tk", false, "\tk", 0, 3)]
    #[case::space_then_tab("\u{FEFF} \tk", false, " \tk", 1, 3)]
    #[case::only_spaces("\u{FEFF}   ", false, "   ", 3, 3)]
    #[case::only_the_bom("\u{FEFF}", false, "", 0, 3)]
    #[case::bom_line_with_a_break("\u{FEFF}\n", false, "", 0, 3)]
    #[case::crlf("\u{FEFF}  k\r\n", false, "  k", 2, 3)]
    #[case::second_bom_stays("\u{FEFF}\u{FEFF}  k", false, "\u{FEFF}  k", 0, 3)]
    #[case::after_the_end_marker("...\n\u{FEFF}  k", true, "  k", 2, 4 + 3)]
    #[case::no_bom("  k", false, "  k", 2, 0)]
    fn indent_after_boundary_signal(
        #[case] input: &str,
        #[case] consume_first: bool,
        #[case] content: &str,
        #[case] indent: usize,
        #[case] offset: usize,
    ) {
        let mut buf = LineBuffer::new(input);
        if consume_first {
            buf.consume_next();
        }
        buf.signal_document_boundary();
        let Some(line) = buf.peek_next() else {
            unreachable!("expected a line");
        };
        assert_eq!(line.content, content);
        assert_eq!(line.indent, indent);
        assert_eq!(line.offset, offset);
        assert_eq!(line.pos.byte_offset, offset);
        assert_eq!(buf.peek_next_indent(), Some(indent));
    }

    #[test]
    fn signalling_twice_keeps_the_indent_of_a_bom_line() {
        let mut buf = LineBuffer::new("\u{FEFF}  k");
        buf.signal_document_boundary();
        buf.signal_document_boundary();
        let Some(line) = buf.peek_next() else {
            unreachable!("expected a line");
        };
        assert_eq!((line.content, line.indent, line.offset), ("  k", 2, 3));
    }

    #[test]
    fn a_line_read_from_the_input_has_the_indent_of_its_leading_spaces() {
        let input = "  a\n\u{FEFF}  b\n\u{FEFF}\u{FEFF}  c\n";
        let mut buf = LineBuffer::new(input);
        // Stream start and the next line after a boundary signal, as the
        // lexer reads the document prefix.
        for _ in 0..3 {
            buf.signal_document_boundary();
            let Some(line) = buf.consume_next() else {
                unreachable!("expected a line");
            };
            assert_eq!(
                line.indent,
                line.content.chars().take_while(|&c| c == ' ').count(),
                "{:?}",
                line.content
            );
        }
    }

    // -----------------------------------------------------------------------
    // indent counting
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::indent_counts_only_leading_spaces("   foo", 3)]
    #[case::indent_is_zero_for_no_leading_spaces("foo", 0)]
    #[case::leading_tab_does_not_count_toward_indent("\tfoo", 0)]
    #[case::tab_after_spaces_does_not_count("  \tfoo", 2)]
    #[case::indent_of_blank_line_is_zero("\n", 0)]
    fn indent_value(#[case] input: &str, #[case] expected: usize) {
        let buf = LineBuffer::new(input);
        let Some(line) = buf.peek_next() else {
            unreachable!("expected a line");
        };
        assert_eq!(line.indent, expected);
    }

    #[test]
    fn indent_of_spaces_only_line_equals_space_count() {
        let buf = LineBuffer::new("   \n");
        let Some(line) = buf.peek_next() else {
            unreachable!("expected a line");
        };
        assert_eq!(line.indent, 3);
        assert_eq!(line.content, "   ");
    }

    // -----------------------------------------------------------------------
    // peek_next_indent
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::peek_next_indent_returns_indent_of_next_line("   foo", Some(3))]
    #[case::peek_next_indent_returns_none_at_eof("", None)]
    fn peek_next_indent_returns(#[case] input: &str, #[case] expected: Option<usize>) {
        let buf = LineBuffer::new(input);
        assert_eq!(buf.peek_next_indent(), expected);
    }

    #[test]
    fn peek_next_indent_does_not_consume() {
        let mut buf = LineBuffer::new("  foo");
        assert_eq!(buf.peek_next_indent(), Some(2));
        assert_eq!(buf.peek_next_indent(), Some(2));
        let Some(line) = buf.consume_next() else {
            unreachable!("expected a line");
        };
        assert_eq!(line.content, "  foo");
    }

    // -----------------------------------------------------------------------
    // peek_until_dedent
    // -----------------------------------------------------------------------

    #[test]
    fn peek_until_dedent_empty_input_returns_empty_slice() {
        let mut buf = LineBuffer::new("");
        assert!(buf.peek_until_dedent(Some(0)).is_empty());
    }

    #[test]
    fn peek_until_dedent_returns_lines_until_indent_le_base() {
        let mut buf = LineBuffer::new("  a\n  b\nc\n");
        let lines = buf.peek_until_dedent(Some(1));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines.first().map(|l| l.content), Some("  a"));
        assert_eq!(lines.get(1).map(|l| l.content), Some("  b"));
    }

    #[test]
    fn peek_until_dedent_does_not_consume_lines() {
        let mut buf = LineBuffer::new("  a\n  b\nc\n");
        let _ = buf.peek_until_dedent(Some(1));
        let Some(first) = buf.consume_next() else {
            unreachable!("expected first");
        };
        assert_eq!(first.content, "  a");
    }

    #[test]
    fn peek_until_dedent_includes_all_lines_when_no_dedent_occurs() {
        let mut buf = LineBuffer::new("  a\n  b\n  c");
        let lines = buf.peek_until_dedent(Some(1));
        assert_eq!(lines.len(), 3);
    }

    #[test]
    fn peek_until_dedent_returns_empty_slice_when_first_line_already_dedented() {
        let mut buf = LineBuffer::new("a\n  b\n");
        let lines = buf.peek_until_dedent(Some(1));
        // "a" has indent 0 <= 1, so stop immediately
        assert!(lines.is_empty());
    }

    #[test]
    fn peek_until_dedent_second_call_returns_same_slice() {
        let mut buf = LineBuffer::new("  a\n  b\nc");
        let first_call: Vec<String> = buf
            .peek_until_dedent(Some(1))
            .iter()
            .map(|l| l.content.to_owned())
            .collect();
        let second_call: Vec<String> = buf
            .peek_until_dedent(Some(1))
            .iter()
            .map(|l| l.content.to_owned())
            .collect();
        assert_eq!(first_call, second_call);
        assert_eq!(first_call, ["  a", "  b"]);
    }

    #[test]
    fn peek_until_dedent_base_zero_stops_at_non_indented_lines() {
        // base_indent=0: stop at lines with indent <= 0 (i.e., indent == 0).
        // Both lines here have indent > 0, so all are included.
        let mut buf = LineBuffer::new("  a\n  b\n");
        let lines = buf.peek_until_dedent(Some(0));
        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn peek_until_dedent_blank_lines_are_transparent() {
        // Blank lines (empty content) are transparent: they are included in
        // the result and do not halt the scan.
        // "  a" (indent 2 > 1) -> included
        // ""    (blank)         -> transparent, included
        // "  b" (indent 2 > 1) -> included
        // "c"   (indent 0 <= 1) -> stop
        let mut buf = LineBuffer::new("  a\n\n  b\nc");
        let lines = buf.peek_until_dedent(Some(1));
        assert_eq!(lines.len(), 3);
        assert_eq!(lines.first().map(|l| l.content), Some("  a"));
        assert_eq!(lines.get(1).map(|l| l.content), Some(""));
        assert_eq!(lines.get(2).map(|l| l.content), Some("  b"));
    }

    #[test]
    fn peek_until_dedent_none_collects_lines_at_every_indent() {
        // `None` is the root node: no line is a dedent, blank lines stay
        // transparent as they do for `Some(_)`.
        let mut buf = LineBuffer::new("a\n b\n\nc\n");
        let contents: Vec<&str> = buf
            .peek_until_dedent(None)
            .iter()
            .map(|l| l.content)
            .collect();
        assert_eq!(contents, ["a", " b", "", "c"]);
    }

    #[test]
    fn peek_until_dedent_some_stops_at_the_first_dedent_that_none_passes() {
        let mut buf = LineBuffer::new(" a\n\nc\n");
        let contents: Vec<&str> = buf
            .peek_until_dedent(Some(0))
            .iter()
            .map(|l| l.content)
            .collect();
        assert_eq!(contents, [" a", ""]);
        let mut buf = LineBuffer::new("a\n b\n\nc\n");
        assert!(buf.peek_until_dedent(Some(0)).is_empty());
    }

    // -----------------------------------------------------------------------
    // peek_first_content_line_after_next
    // -----------------------------------------------------------------------

    fn synthetic_line(content: &'static str) -> Line<'static> {
        Line {
            content,
            offset: 0,
            indent: content.len() - content.trim_start_matches(' ').len(),
            break_type: BreakType::Lf,
            pos: Pos::ORIGIN,
        }
    }

    fn first_content_after_next(buf: &LineBuffer<'_>) -> Option<String> {
        buf.peek_first_content_line_after_next()
            .map(|line| line.content.to_owned())
    }

    // Without prepended lines the next line is the first one; the answer comes
    // from `remaining`, past the blank lines.
    #[rstest]
    #[case::directly_after_next("a\nb\n", Some("b"))]
    #[case::after_empty_line("a\n\nb\n", Some("b"))]
    #[case::after_whitespace_and_tab_only_lines("a\n  \n\t\n \t \nb\n", Some("b"))]
    #[case::keeps_indent_of_content_line("a\n\n  b\n", Some("  b"))]
    #[case::all_following_lines_blank("a\n\n  \n", None)]
    #[case::no_following_line("a\n", None)]
    #[case::next_line_is_last_without_newline("a", None)]
    fn first_content_line_after_next_from_remaining(
        #[case] input: &str,
        #[case] expected: Option<&str>,
    ) {
        let buf = LineBuffer::new(input);
        assert_eq!(first_content_after_next(&buf).as_deref(), expected);
    }

    #[test]
    fn first_content_line_after_next_on_empty_buffer_is_none() {
        let buf = LineBuffer::new("");
        assert_eq!(first_content_after_next(&buf), None);
    }

    // One prepended line: the primed `next` line is the first one after it,
    // even when it is blank the scan goes on into `remaining`.
    #[rstest]
    #[case::next_has_content("x\nb\n", Some("x"))]
    #[case::next_blank_then_remaining_content("\n\nb\n", Some("b"))]
    #[case::next_and_remaining_blank("\n\n", None)]
    fn first_content_line_after_next_with_one_prepended_line(
        #[case] input: &str,
        #[case] expected: Option<&str>,
    ) {
        let mut buf = LineBuffer::new(input);
        buf.prepend_line(synthetic_line("s"));
        assert_eq!(first_content_after_next(&buf).as_deref(), expected);
    }

    // Further prepended lines come before `next` and `remaining`.
    #[test]
    fn first_content_line_after_next_uses_further_prepended_lines() {
        let mut buf = LineBuffer::new("x\ny\n");
        buf.prepend_line(synthetic_line("second"));
        buf.prepend_line(synthetic_line("first"));
        assert_eq!(first_content_after_next(&buf).as_deref(), Some("second"));
    }

    #[test]
    fn first_content_line_after_next_skips_blank_prepended_lines() {
        let mut buf = LineBuffer::new("x\ny\n");
        buf.prepend_line(synthetic_line("  "));
        buf.prepend_line(synthetic_line(""));
        buf.prepend_line(synthetic_line("first"));
        assert_eq!(first_content_after_next(&buf).as_deref(), Some("x"));
    }

    #[test]
    fn first_content_line_after_next_with_only_blank_lines_after_prepended_line_is_none() {
        let mut buf = LineBuffer::new("");
        buf.prepend_line(synthetic_line("s"));
        assert_eq!(first_content_after_next(&buf), None);
    }

    // The lookahead consumes nothing and changes no later answer.
    #[test]
    fn first_content_line_after_next_does_not_move_the_buffer() {
        let mut buf = LineBuffer::new("a\n\n\nb\nc\n");
        buf.prepend_line(synthetic_line("s"));
        let before_next = buf.peek_next().map(|l| l.content);
        let before_second = buf.peek_second().map(|l| l.content);

        assert_eq!(first_content_after_next(&buf).as_deref(), Some("a"));
        assert_eq!(first_content_after_next(&buf).as_deref(), Some("a"));

        assert_eq!(buf.peek_next().map(|l| l.content), before_next);
        assert_eq!(buf.peek_second().map(|l| l.content), before_second);
        let consumed: Vec<_> = std::iter::from_fn(|| buf.consume_next())
            .map(|l| l.content)
            .collect();
        assert_eq!(consumed, ["s", "a", "", "", "b", "c"]);
    }

    // -----------------------------------------------------------------------
    // Line::rest_of_line
    // -----------------------------------------------------------------------

    // The constructor stores what it is given; the offset is the position's
    // byte offset, and the indent is the caller's, not the position's column
    // (a byte order mark moves the column of the first line).
    #[rstest]
    #[case::ascii("abc", Pos { byte_offset: 7, line: 3, column: 4 }, 4, BreakType::Lf)]
    #[case::column_counts_characters_not_bytes("x", Pos { byte_offset: 9, line: 1, column: 3 }, 3, BreakType::Lf)]
    #[case::indent_differs_from_column("x", Pos { byte_offset: 4, line: 1, column: 3 }, 2, BreakType::Lf)]
    #[case::origin("a", Pos::ORIGIN, 0, BreakType::Eof)]
    #[case::empty_content("", Pos { byte_offset: 5, line: 2, column: 5 }, 5, BreakType::Lf)]
    #[case::crlf("a", Pos::ORIGIN, 0, BreakType::CrLf)]
    #[case::cr("a", Pos::ORIGIN, 0, BreakType::Cr)]
    fn rest_of_line_stores_its_arguments(
        #[case] content: &'static str,
        #[case] pos: Pos,
        #[case] indent: usize,
        #[case] break_type: BreakType,
    ) {
        let line = Line::rest_of_line(content, pos, indent, break_type);
        assert_eq!(line.content, content);
        assert_eq!(line.offset, pos.byte_offset);
        assert_eq!(line.indent, indent);
        assert_eq!(line.break_type, break_type);
        assert_eq!(line.pos, pos);
    }

    // -----------------------------------------------------------------------
    // pos_after_line
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::pos_after_line_lf_ascii(Line { content: "hello", offset: 0, indent: 0, break_type: BreakType::Lf, pos: Pos { byte_offset: 0, line: 1, column: 0 } }, 6, 2, 0)]
    #[case::pos_after_line_lf_empty_content(Line { content: "", offset: 10, indent: 0, break_type: BreakType::Lf, pos: Pos { byte_offset: 10, line: 3, column: 0 } }, 11, 4, 0)]
    #[case::pos_after_line_lf_multibyte(Line { content: "日本", offset: 0, indent: 0, break_type: BreakType::Lf, pos: Pos { byte_offset: 0, line: 1, column: 0 } }, 7, 2, 0)]
    // 6 bytes + 1 for \n = 7
    #[case::pos_after_line_cr_ascii(Line { content: "abc", offset: 0, indent: 0, break_type: BreakType::Cr, pos: Pos { byte_offset: 0, line: 1, column: 0 } }, 4, 2, 0)]
    #[case::pos_after_line_cr_empty_content(Line { content: "", offset: 5, indent: 0, break_type: BreakType::Cr, pos: Pos { byte_offset: 5, line: 2, column: 0 } }, 6, 3, 0)]
    #[case::pos_after_line_crlf_ascii(Line { content: "key: val", offset: 0, indent: 0, break_type: BreakType::CrLf, pos: Pos { byte_offset: 0, line: 1, column: 0 } }, 10, 2, 0)]
    #[case::pos_after_line_crlf_empty_content(Line { content: "", offset: 0, indent: 0, break_type: BreakType::CrLf, pos: Pos { byte_offset: 0, line: 1, column: 0 } }, 2, 2, 0)]
    #[case::pos_after_line_eof_empty_content(Line { content: "", offset: 20, indent: 0, break_type: BreakType::Eof, pos: Pos { byte_offset: 20, line: 5, column: 0 } }, 20, 5, 0)]
    #[case::pos_after_line_eof_ascii(Line { content: "last", offset: 10, indent: 0, break_type: BreakType::Eof, pos: Pos { byte_offset: 10, line: 3, column: 0 } }, 14, 3, 4)]
    #[case::pos_after_line_eof_ascii_nonzero_start_column(Line { content: "end", offset: 7, indent: 0, break_type: BreakType::Eof, pos: Pos { byte_offset: 7, line: 2, column: 5 } }, 10, 2, 8)]
    #[case::pos_after_line_eof_multibyte(Line { content: "日本語", offset: 0, indent: 0, break_type: BreakType::Eof, pos: Pos { byte_offset: 0, line: 1, column: 0 } }, 9, 1, 3)]
    #[case::pos_after_line_eof_mixed_content(Line { content: "ab日", offset: 0, indent: 0, break_type: BreakType::Eof, pos: Pos { byte_offset: 0, line: 1, column: 0 } }, 5, 1, 3)]
    fn pos_after_line_cases(
        #[case] line: Line<'static>,
        #[case] expected_byte_offset: usize,
        #[case] expected_line: usize,
        #[case] expected_column: usize,
    ) {
        let result = pos_after_line(&line);
        assert_eq!(result.byte_offset, expected_byte_offset);
        assert_eq!(result.line, expected_line);
        assert_eq!(result.column, expected_column);
    }
}
