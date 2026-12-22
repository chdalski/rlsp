// SPDX-License-Identifier: MIT

/// A position within the input stream.
///
/// `line` is 1-based; `column` is 0-based (codepoints from the start of the line).
///
/// Used internally by the lexer and for error reporting. Consumers that need
/// line/column from a `Span` should use [`LineIndex`] instead.
///
/// In the `Pos` of an error that the parser returns, `line` and `column` are
/// the ones of `byte_offset` in the text, as [`LineIndex`] counts them: the
/// column counts a byte order mark before the error on its line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pos {
    /// Byte offset from the start of the input (0-based).
    pub byte_offset: usize,
    /// Line number (1-based).
    pub line: usize,
    /// Codepoint column within the current line (0-based).
    pub column: usize,
}

impl Pos {
    /// The position representing the start of a document.
    pub const ORIGIN: Self = Self {
        byte_offset: 0,
        line: 1,
        column: 0,
    };

    /// Advance the position by one character.
    ///
    /// If `ch` is a line feed (`\n`) the line counter is incremented and the
    /// column is reset to 0.  For all other characters the column advances by
    /// one.  `byte_offset` advances by `ch.len_utf8()`.
    #[must_use]
    pub const fn advance(self, ch: char) -> Self {
        let byte_offset = self.byte_offset + ch.len_utf8();
        if ch == '\n' {
            Self {
                byte_offset,
                line: self.line + 1,
                column: 0,
            }
        } else {
            Self {
                byte_offset,
                line: self.line,
                column: self.column + 1,
            }
        }
    }
}

/// Compute the 0-based column (codepoint count) for a position within a line.
///
/// `byte_offset_in_line` must be a valid byte-boundary index into `line_content`.
/// Uses an ASCII fast path: if the prefix is pure ASCII, the column equals the
/// byte offset (1 byte = 1 codepoint).
pub fn column_at(line_content: &str, byte_offset_in_line: usize) -> usize {
    let prefix = &line_content[..byte_offset_in_line];
    if prefix.is_ascii() {
        byte_offset_in_line
    } else {
        prefix.chars().count()
    }
}

/// Advance `pos` past `content`, assuming `content` contains no line break.
/// Uses the ASCII fast path in [`column_at`].
pub fn advance_within_line(pos: Pos, content: &str) -> Pos {
    Pos {
        byte_offset: pos.byte_offset + content.len(),
        line: pos.line,
        column: pos.column + column_at(content, content.len()),
    }
}

/// Resolves byte indices of a line to positions by moving from the index it
/// answered last, so that a run of nearby indices costs the distance they
/// cover, not their distance from the line start.
///
/// The flow-collection reader asks for the position of every token of a line.
/// Counting each from the line start makes a line of n tokens cost time with
/// the square of n.
#[derive(Debug, Clone, Copy)]
pub struct ColumnCursor {
    /// Position of the line start the cursor stands in.
    base: Pos,
    /// Address of the line content; with `base` it names the line, because
    /// every content string is a slice of the one input.
    content_addr: usize,
    /// Byte index the cursor stands at, and its position.
    index: usize,
    pos: Pos,
}

impl ColumnCursor {
    /// A cursor that stands in no line yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            base: Pos::ORIGIN,
            content_addr: 0,
            index: 0,
            pos: Pos::ORIGIN,
        }
    }

    /// The position of byte `index` of `content`, a line that starts at `base`.
    ///
    /// The cursor moves by the distance to the index it stood at, in either
    /// direction. A call on another line, or on one the cursor has no position
    /// in, counts from the start of `content`.
    pub fn pos_at(&mut self, base: Pos, content: &str, index: usize) -> Pos {
        let content_addr = content.as_ptr().addr();
        if self.base != base || self.content_addr != content_addr || self.index > content.len() {
            *self = Self {
                base,
                content_addr,
                index: 0,
                pos: base,
            };
        }
        // An index inside a char counts as the start of that char, one past the
        // end as the end: a defined answer for an index no caller gives.
        let index = content.floor_char_boundary(index);
        self.pos = if let Some(forward) = content.get(self.index..index) {
            advance_within_line(self.pos, forward)
        } else {
            let backward = content.get(index..self.index).unwrap_or_default();
            Pos {
                byte_offset: self.pos.byte_offset - backward.len(),
                line: self.pos.line,
                column: self.pos.column - column_at(backward, backward.len()),
            }
        };
        self.index = index;
        self.pos
    }
}

impl Default for ColumnCursor {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// LineIndex
// ---------------------------------------------------------------------------

/// Bytes between two entries of the character-count table of a [`LineIndex`].
///
/// The table costs `4 / CHECKPOINT_STEP` bytes per source byte. A column lookup
/// counts at most [`DIRECT_COUNT_STEPS`] times this many bytes when the offset
/// lies that close to its line start, and otherwise fewer than this many bytes
/// for each end of the range from the line start to the offset.
const CHECKPOINT_STEP: usize = 128;

/// A column lookup counts the characters from the line start itself when the
/// offset lies at most this many checkpoint steps behind it. Most lines are
/// that short, and one count over the prefix costs less than two counts from
/// checkpoints.
const DIRECT_COUNT_STEPS: usize = 2;

/// An index over a document's byte offsets that resolves byte offsets to
/// `(line, column)` pairs on demand.
///
/// Constructed once per document from the source `&str`. Stores the byte
/// offset of each line terminator (`\n`, `\r`, or `\r\n`) in sorted order, and
/// the number of characters before every [`CHECKPOINT_STEP`]-th byte.
/// The line is found by binary search. The column of an offset at most
/// [`DIRECT_COUNT_STEPS`] steps behind its line start is counted over that
/// prefix. The column of any other offset is the difference of two character
/// counts, each taken from the nearest checkpoint plus a count over fewer than
/// [`CHECKPOINT_STEP`] bytes. Either way a lookup reads a number of bytes that
/// [`CHECKPOINT_STEP`] bounds, so it takes O(log n + [`CHECKPOINT_STEP`]) time
/// however long the line is.
///
/// Line numbers are 1-based; column numbers are 0-based codepoint counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineIndex {
    /// Sorted byte offsets of newline characters in the source.
    /// For `\r\n` pairs, stores the offset of the `\r`.
    newlines: Vec<u32>,
    /// `checkpoints[i]` is the number of characters that start before byte
    /// `i * step`. Holds `source.len() / step + 1` entries.
    checkpoints: Vec<u32>,
    /// Bytes between two checkpoints; at least 1.
    step: usize,
    /// Full source kept for codepoint-column computation.
    source: String,
}

/// Line (from 1) and column (from 0, in code points) of the byte `offset` of
/// `source`, counted as [`LineIndex::line_column`] counts them: `\n`, `\r\n`
/// and a lone `\r` each end a line, and every other character is one column,
/// a byte order mark too.
///
/// `None` when `offset` is not a position in `source`: past its end or inside
/// a character.
///
/// Reads the text before `offset` once and allocates nothing, so it serves
/// the one position of an error without the index a [`LineIndex`] builds.
pub fn line_column_at(source: &str, offset: usize) -> Option<(usize, usize)> {
    let before = source.get(..offset)?;
    let bytes = before.as_bytes();
    let mut line = 1usize;
    let mut line_start = 0usize;
    for at in memchr::memchr2_iter(b'\r', b'\n', bytes) {
        // The `\n` of a CRLF pair belongs to the break at its `\r`: the line
        // it ended is counted already, and the next one starts after it.
        let ends_a_crlf_pair =
            at.checked_sub(1).and_then(|before| bytes.get(before..=at)) == Some(b"\r\n".as_slice());
        if !ends_a_crlf_pair {
            line += 1;
        }
        line_start = at + 1;
    }
    let column = before.get(line_start..)?.chars().count();
    Some((line, column))
}

/// Number of characters that start within `bytes` (every byte that is not a
/// UTF-8 continuation byte starts one). Defined for any byte range, also one
/// that starts or ends inside a character.
fn count_char_starts(bytes: &[u8]) -> u32 {
    let count = bytes.iter().filter(|&&b| b & 0xC0 != 0x80).count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

impl LineIndex {
    /// Build a `LineIndex` from the document source string.
    #[must_use]
    pub fn new(source: &str) -> Self {
        Self::with_step(source, CHECKPOINT_STEP)
    }

    /// Build a `LineIndex` with a checkpoint every `step` bytes (at least 1).
    /// Tests use a small step to reach the checkpoint logic with short texts.
    fn with_step(source: &str, step: usize) -> Self {
        let step = step.max(1);
        // `\r` and `\n` are ASCII, and no byte of a longer UTF-8 sequence
        // has their value, so a search of the bytes finds exactly the breaks.
        let bytes = source.as_bytes();
        let newlines = memchr::memchr2_iter(b'\r', b'\n', bytes)
            // The `\n` of a CRLF pair belongs to the break at its `\r`.
            .filter(|&at| {
                at.checked_sub(1).and_then(|before| bytes.get(before..=at))
                    != Some(b"\r\n".as_slice())
            })
            .map(|at| {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "YAML files <= 4 GB; u32 offset is sufficient"
                )]
                let offset = at as u32;
                offset
            })
            .collect();
        let mut checkpoints = Vec::with_capacity(source.len() / step + 1);
        checkpoints.push(0u32);
        let mut total = 0u32;
        for chunk in source.as_bytes().chunks_exact(step) {
            total = total.saturating_add(count_char_starts(chunk));
            checkpoints.push(total);
        }
        Self {
            newlines,
            checkpoints,
            step,
            source: source.to_owned(),
        }
    }

    /// Number of characters that start before `byte`, which must not exceed
    /// the source length.
    fn chars_before(&self, byte: usize) -> u32 {
        let slot = byte / self.step;
        // `slot <= source.len() / step`, so the table holds it, and
        // `slot * step <= byte <= source.len()`, so the range is in bounds;
        // the fallbacks are unreachable.
        let base = self.checkpoints.get(slot).copied().unwrap_or(0);
        let tail = self
            .source
            .as_bytes()
            .get(slot * self.step..byte)
            .unwrap_or_default();
        base.saturating_add(count_char_starts(tail))
    }

    /// The source text that `span` covers: a node as its author wrote it.
    ///
    /// `None` when the span is not a range of the source: past its end,
    /// reversed, or with an end inside a character.
    #[must_use]
    pub fn text_of(&self, span: Span) -> Option<&str> {
        self.source.get(span.start as usize..span.end as usize)
    }

    /// Whether only blanks (spaces and tabs) stand before the byte `offset` on
    /// its line.  An offset that is no position in the source counts as
    /// standing at the start of its line, the place a comment is read at
    /// when nothing tells otherwise.
    pub(crate) fn only_blanks_before(&self, offset: u32) -> bool {
        self.source.get(..offset as usize).is_none_or(|before| {
            before
                .rsplit(['\n', '\r'])
                .next()
                .is_some_and(|line| line.bytes().all(|b| b == b' ' || b == b'\t'))
        })
    }

    /// Resolve a byte offset to a `(line, column)` pair.
    ///
    /// `line` is 1-based; `column` is the 0-based codepoint count from the
    /// start of the line.
    ///
    /// The offset must be a valid byte boundary within the source string; for
    /// any other offset (inside a character, past the end, between the `\r` and
    /// the `\n` of a line break) the column is 0.
    ///
    /// The work is bounded however long the line is: an offset near the line
    /// start is counted from there, an offset further in from the checkpoints
    /// (see [`LineIndex`]).
    #[must_use]
    pub fn line_column(&self, offset: u32) -> (u32, u32) {
        // Binary-search for the number of newlines before `offset`.
        // `partition_point` returns the index of the first element >= offset,
        // so all elements before that index are < offset (i.e., preceding newlines).
        let newline_idx = self.newlines.partition_point(|&nl| nl < offset);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "line count fits u32 for any realistic document"
        )]
        let line = (newline_idx as u32) + 1;

        // Byte offset of the start of this line.
        let line_start_byte = if newline_idx == 0 {
            0usize
        } else {
            // Safety: newline_idx > 0 here, so newline_idx - 1 is valid.
            #[expect(clippy::indexing_slicing, reason = "newline_idx > 0 is checked above")]
            let nl_byte = self.newlines[newline_idx - 1] as usize;
            // The stored byte is the \r or \n character itself.
            // Advance past it (and a following \n for CRLF).
            let nl_char = self
                .source
                .get(nl_byte..)
                .and_then(|s| s.chars().next())
                .unwrap_or('\n');
            if nl_char == '\r'
                && self
                    .source
                    .get(nl_byte + 1..nl_byte + 2)
                    .is_some_and(|s| s == "\n")
            {
                nl_byte + 2
            } else {
                nl_byte + 1
            }
        };

        // Count codepoints from line start to the requested offset.
        let offset = offset as usize;
        let column = if line_start_byte <= offset && self.source.is_char_boundary(offset) {
            self.direct_column(line_start_byte, offset)
                .unwrap_or_else(|| {
                    self.chars_before(offset)
                        .saturating_sub(self.chars_before(line_start_byte))
                })
        } else {
            0
        };

        (line, column)
    }

    /// The number of characters from `line_start` to `offset`, counted over
    /// that prefix, or `None` when the prefix is longer than
    /// [`DIRECT_COUNT_STEPS`] steps: counting a prefix of any length would cost
    /// time with the length of the line.
    fn direct_column(&self, line_start: usize, offset: usize) -> Option<u32> {
        let distance = self.step.saturating_mul(DIRECT_COUNT_STEPS);
        if offset.checked_sub(line_start)? > distance {
            return None;
        }
        let prefix = self.source.get(line_start..offset)?;
        let column = if prefix.is_ascii() {
            prefix.len()
        } else {
            prefix.chars().count()
        };
        Some(u32::try_from(column).unwrap_or(u32::MAX))
    }
}

// ---------------------------------------------------------------------------
// Span
// ---------------------------------------------------------------------------

/// A half-open span `[start, end)` within the input stream, stored as byte
/// offsets.
///
/// Use [`LineIndex`] (available from [`crate::node::Document::line_index`])
/// to convert offsets to `(line, column)` pairs on demand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// Inclusive start byte offset of the span.
    pub start: u32,
    /// Exclusive end byte offset of the span.
    pub end: u32,
}

impl Span {
    /// Construct a `Span` from a `Pos` pair.
    ///
    /// Used internally during parsing to convert eager `Pos` values to compact
    /// byte-offset spans.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "YAML files <= 4 GB; u32 offset is sufficient"
    )]
    pub(crate) const fn from_pos(start: Pos, end: Pos) -> Self {
        Self {
            start: start.byte_offset as u32,
            end: end.byte_offset as u32,
        }
    }

    /// Return this span with its end moved to `end`.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "YAML files <= 4 GB; u32 offset is sufficient"
    )]
    pub(crate) const fn with_end(self, end: Pos) -> Self {
        Self {
            start: self.start,
            end: end.byte_offset as u32,
        }
    }

    /// Return `(line, column)` for the start of this span.
    ///
    /// Line is 1-based; column is 0-based codepoint count from line start.
    #[must_use]
    pub fn start_line_column(&self, index: &LineIndex) -> (u32, u32) {
        index.line_column(self.start)
    }

    /// Return `(line, column)` for the end of this span.
    ///
    /// Line is 1-based; column is 0-based codepoint count from line start.
    #[must_use]
    pub fn end_line_column(&self, index: &LineIndex) -> (u32, u32) {
        index.line_column(self.end)
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::whole_source(0, 7, Some("\"a\": é"))]
    #[case::a_quoted_key_with_its_quotes(0, 3, Some("\"a\""))]
    #[case::empty_at_the_end(7, 7, Some(""))]
    #[case::past_the_end(0, 8, None)]
    #[case::reversed(3, 0, None)]
    #[case::inside_a_character(0, 6, None)]
    fn text_of_is_the_source_a_span_covers(
        #[case] start: u32,
        #[case] end: u32,
        #[case] expected: Option<&str>,
    ) {
        let index = LineIndex::new("\"a\": é");

        assert_eq!(index.text_of(Span { start, end }), expected);
    }

    // Whether a comment at `offset` stands at the start of its line: blanks
    // before it do not count, any other text does, and the line breaks `\n`,
    // `\r\n` and a lone `\r` each start a line.
    #[rstest]
    #[case::start_of_input("# c", 0, true)]
    #[case::after_blanks("  \t# c", 3, true)]
    #[case::after_a_colon(": # c", 2, false)]
    #[case::after_a_tag("a:\n  !t # c", 8, false)]
    #[case::after_blanks_on_a_later_line("a: 1\n  # c", 7, true)]
    #[case::after_crlf("a: 1\r\n  # c", 8, true)]
    #[case::after_a_lone_cr("a: 1\r  # c", 7, true)]
    #[case::past_the_end("ab", 9, true)]
    fn only_blanks_before_tells_a_comment_at_the_start_of_its_line(
        #[case] source: &str,
        #[case] offset: u32,
        #[case] expected: bool,
    ) {
        assert_eq!(LineIndex::new(source).only_blanks_before(offset), expected);
    }

    // -----------------------------------------------------------------------
    // ColumnCursor
    // -----------------------------------------------------------------------

    /// The position a count from the line start gives.
    fn counted_from_start(base: Pos, content: &str, index: usize) -> Pos {
        advance_within_line(base, &content[..index])
    }

    fn char_boundaries(content: &str) -> Vec<usize> {
        (0..=content.len())
            .filter(|&i| content.is_char_boundary(i))
            .collect()
    }

    #[rstest]
    #[case::ascii("[a, b, c]")]
    #[case::two_byte("[\"é\", ü]")]
    #[case::three_and_four_byte("日本語, \u{1F600}x")]
    #[case::empty("")]
    fn cursor_answers_every_index_after_every_other_as_a_count_from_the_start(
        #[case] content: &str,
    ) {
        let base = Pos {
            byte_offset: 40,
            line: 3,
            column: 7,
        };
        let boundaries = char_boundaries(content);
        for &from in &boundaries {
            for &to in &boundaries {
                let mut cursor = ColumnCursor::new();
                cursor.pos_at(base, content, from);
                assert_eq!(
                    cursor.pos_at(base, content, to),
                    counted_from_start(base, content, to),
                    "{content:?}: {from} then {to}"
                );
            }
        }
    }

    #[test]
    fn cursor_counts_a_new_line_from_its_own_start() {
        let first = Pos {
            byte_offset: 0,
            line: 1,
            column: 0,
        };
        let second = Pos {
            byte_offset: 20,
            line: 2,
            column: 0,
        };
        let mut cursor = ColumnCursor::new();
        cursor.pos_at(first, "[é, é, é, é]", 9);
        assert_eq!(
            cursor.pos_at(second, "[a, b]", 4),
            counted_from_start(second, "[a, b]", 4)
        );
    }

    #[test]
    fn cursor_counts_from_the_start_when_a_line_with_the_same_start_is_shorter() {
        let base = Pos {
            byte_offset: 0,
            line: 1,
            column: 0,
        };
        let input = "[é, é, é]";
        let mut cursor = ColumnCursor::new();
        cursor.pos_at(base, input, input.len());
        let shorter = &input[..4];
        assert_eq!(
            cursor.pos_at(base, shorter, 3),
            counted_from_start(base, shorter, 3)
        );
    }

    #[test]
    fn cursor_gives_a_defined_position_for_an_index_inside_a_char_or_past_the_end() {
        let base = Pos::ORIGIN;
        let content = "a\u{e9}b";
        let mut cursor = ColumnCursor::new();
        assert_eq!(
            cursor.pos_at(base, content, 2),
            counted_from_start(base, content, 1)
        );
        assert_eq!(
            cursor.pos_at(base, content, 99),
            counted_from_start(base, content, content.len())
        );
    }

    #[test]
    fn cursor_counts_the_same_text_from_each_of_two_bases() {
        let content = "[a, \u{e9}, c]";
        let mut cursor = ColumnCursor::new();
        for base in [
            Pos {
                byte_offset: 0,
                line: 1,
                column: 0,
            },
            Pos {
                byte_offset: 50,
                line: 2,
                column: 3,
            },
        ] {
            assert_eq!(
                cursor.pos_at(base, content, 6),
                counted_from_start(base, content, 6)
            );
        }
    }

    proptest! {
        // The queries of a run over several lines, forward, backward and across
        // lines, are each a count from the start of their line.
        #[test]
        fn cursor_matches_a_count_from_the_line_start_for_any_run_of_queries(
            lines in proptest::collection::vec(
                proptest::collection::vec(
                    prop_oneof![
                        Just("a"),
                        Just("\u{e9}"),
                        Just("\u{65e5}"),
                        Just("\u{1F600}"),
                        Just(" "),
                        Just("\t"),
                        Just(","),
                    ],
                    0..20,
                ),
                1..4,
            ),
            queries in proptest::collection::vec((0usize..4, 0usize..80), 1..40),
        ) {
            let lines: Vec<String> = lines.iter().map(|parts| parts.concat()).collect();
            let bases: Vec<Pos> = (0..lines.len())
                .map(|n| Pos { byte_offset: 100 * n, line: n + 1, column: n })
                .collect();
            let mut cursor = ColumnCursor::new();
            for (which, wanted) in queries {
                let n = which % lines.len();
                let line = &lines[n];
                let index = line.floor_char_boundary(wanted.min(line.len()));
                prop_assert_eq!(
                    cursor.pos_at(bases[n], line, index),
                    counted_from_start(bases[n], line, index)
                );
            }
        }
    }

    // -----------------------------------------------------------------------
    // Pos tests (kept because Pos is still a public type)
    // -----------------------------------------------------------------------

    #[test]
    fn pos_origin_is_start_of_document() {
        let pos = Pos::ORIGIN;
        assert_eq!(pos.byte_offset, 0);
        assert_eq!(pos.line, 1);
        assert_eq!(pos.column, 0);
    }

    #[test]
    fn pos_fields_are_accessible() {
        let pos = Pos {
            byte_offset: 10,
            line: 3,
            column: 4,
        };
        assert_eq!(pos.byte_offset, 10);
        assert_eq!(pos.line, 3);
        assert_eq!(pos.column, 4);
    }

    #[test]
    fn pos_is_copy() {
        let pos = Pos::ORIGIN;
        let pos2 = pos;
        let _ = pos.byte_offset;
        let _ = pos2.byte_offset;
    }

    #[rstest]
    #[case::ascii_char('a', 1, 1, 1)]
    #[case::newline('\n', 1, 2, 0)]
    #[case::multibyte_cjk('中', 3, 1, 1)]
    fn advance_basic(
        #[case] ch: char,
        #[case] expected_byte_offset: usize,
        #[case] expected_line: usize,
        #[case] expected_column: usize,
    ) {
        let pos = Pos::ORIGIN.advance(ch);
        assert_eq!(pos.byte_offset, expected_byte_offset);
        assert_eq!(pos.line, expected_line);
        assert_eq!(pos.column, expected_column);
    }

    #[test]
    fn advance_multiple_lines() {
        let pos = Pos::ORIGIN
            .advance('a')
            .advance('\n')
            .advance('b')
            .advance('\n')
            .advance('c');
        assert_eq!(pos.line, 3);
        assert_eq!(pos.column, 1);
    }

    // -----------------------------------------------------------------------
    // Span tests
    // -----------------------------------------------------------------------

    // SZ-1
    #[test]
    fn span_size_is_eight_bytes() {
        assert_eq!(std::mem::size_of::<Span>(), 8);
    }

    const _: () = assert!(
        std::mem::size_of::<Span>() == 8,
        "Span must be exactly 8 bytes"
    );

    #[test]
    fn span_is_copy() {
        let span = Span { start: 0, end: 0 };
        let span2 = span;
        let _ = span.start;
        let _ = span2.start;
    }

    // -----------------------------------------------------------------------
    // column_at
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::empty_prefix("hello", 0, 0)]
    #[case::ascii_mid_line("hello world", 5, 5)]
    #[case::ascii_full_line("abc", 3, 3)]
    #[case::multibyte_only_prefix("日本語xyz", 9, 3)]
    #[case::ascii_then_multibyte("ab日本", 8, 4)]
    #[case::multibyte_then_ascii("日ab", 5, 3)]
    #[case::full_multibyte_line("日本語", 9, 3)]
    fn column_at_cases(
        #[case] line_content: &str,
        #[case] byte_offset: usize,
        #[case] expected: usize,
    ) {
        assert_eq!(column_at(line_content, byte_offset), expected);
    }

    // -----------------------------------------------------------------------
    // advance_within_line
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::empty_content(Pos { byte_offset: 5, line: 2, column: 3 }, "", 5, 2, 3)]
    #[case::ascii_from_origin(Pos::ORIGIN, "hello", 5, 1, 5)]
    #[case::ascii_mid_line(Pos { byte_offset: 10, line: 3, column: 4 }, "abc", 13, 3, 7)]
    #[case::multibyte_from_origin(Pos::ORIGIN, "日本語", 9, 1, 3)]
    #[case::multibyte_mid_line(Pos { byte_offset: 4, line: 1, column: 2 }, "日本語", 13, 1, 5)]
    #[case::mixed_ascii_then_multibyte(Pos::ORIGIN, "ab日", 5, 1, 3)]
    fn advance_within_line_fields(
        #[case] start: Pos,
        #[case] content: &str,
        #[case] expected_byte_offset: usize,
        #[case] expected_line: usize,
        #[case] expected_column: usize,
    ) {
        let result = advance_within_line(start, content);
        assert_eq!(result.byte_offset, expected_byte_offset);
        assert_eq!(result.line, expected_line);
        assert_eq!(result.column, expected_column);
    }

    #[test]
    fn advance_within_line_line_field_is_preserved() {
        let pos = Pos {
            byte_offset: 0,
            line: 7,
            column: 0,
        };
        let result = advance_within_line(pos, "xyz");
        assert_eq!(result.line, 7);
    }

    #[test]
    fn advance_within_line_matches_advance_loop_ascii() {
        let pos = Pos {
            byte_offset: 2,
            line: 1,
            column: 2,
        };
        let content = "abc";
        let expected = content.chars().fold(pos, super::Pos::advance);
        assert_eq!(advance_within_line(pos, content), expected);
    }

    #[test]
    fn advance_within_line_matches_advance_loop_multibyte() {
        let pos = Pos {
            byte_offset: 0,
            line: 1,
            column: 0,
        };
        let content = "日本語xyz";
        let expected = content.chars().fold(pos, super::Pos::advance);
        assert_eq!(advance_within_line(pos, content), expected);
    }

    // -----------------------------------------------------------------------
    // LI-*: LineIndex unit tests
    // -----------------------------------------------------------------------

    // LI-1
    #[test]
    fn line_index_empty_string_produces_no_newlines() {
        let idx = LineIndex::new("");
        assert!(idx.newlines.is_empty());
        assert_eq!(idx.line_column(0), (1, 0));
    }

    // LI-2
    #[test]
    fn line_index_single_line_no_newline() {
        let idx = LineIndex::new("hello");
        assert_eq!(idx.line_column(0), (1, 0));
        assert_eq!(idx.line_column(4), (1, 4));
        assert_eq!(idx.line_column(5), (1, 5));
    }

    // LI-3
    #[test]
    fn line_index_single_newline_at_end() {
        let idx = LineIndex::new("hello\n");
        assert_eq!(idx.line_column(0), (1, 0));
        assert_eq!(idx.line_column(4), (1, 4));
        assert_eq!(idx.line_column(5), (1, 5)); // the \n byte itself
        assert_eq!(idx.line_column(6), (2, 0)); // byte past the newline
    }

    // LI-4
    #[test]
    fn line_index_multiple_lines_line_numbers_correct() {
        let idx = LineIndex::new("a\nb\nc");
        assert_eq!(idx.line_column(0), (1, 0));
        assert_eq!(idx.line_column(2), (2, 0));
        assert_eq!(idx.line_column(4), (3, 0));
    }

    // LI-5
    #[test]
    fn line_index_column_is_codepoint_count_not_byte_count() {
        // "日本語\nfoo" — 日本語 is 9 bytes / 3 codepoints
        let idx = LineIndex::new("日本語\nfoo");
        assert_eq!(idx.line_column(9), (1, 3)); // the \n byte
        assert_eq!(idx.line_column(10), (2, 0));
        assert_eq!(idx.line_column(11), (2, 1));
    }

    // LI-6
    #[test]
    fn line_index_ascii_fast_path_matches_general_path() {
        // "abc\nxyz": x=col0, y=col1, z=col2
        let idx = LineIndex::new("abc\nxyz");
        assert_eq!(idx.line_column(5), (2, 1)); // 'y'
    }

    // LI-7
    #[test]
    fn line_index_multibyte_mid_line() {
        // "ab日xyz\nok" — ab=2B, 日=3B, xyz starts at byte 5
        let idx = LineIndex::new("ab日xyz\nok");
        assert_eq!(idx.line_column(2), (1, 2));
        assert_eq!(idx.line_column(5), (1, 3)); // byte after 日 = col 3
        assert_eq!(idx.line_column(6), (1, 4)); // x
        assert_eq!(idx.line_column(8), (1, 6)); // z
        assert_eq!(idx.line_column(9), (2, 0)); // after \n
    }

    // LI-8
    #[test]
    fn line_index_crlf_line_endings() {
        // "a\r\nb" — \r at byte 1, \n at byte 2; 'b' at byte 3
        let idx = LineIndex::new("a\r\nb");
        assert_eq!(idx.line_column(0), (1, 0));
        assert_eq!(idx.line_column(3), (2, 0));
    }

    // LI-9
    #[test]
    fn line_index_bare_cr_line_endings() {
        // "a\rb" — \r at byte 1; 'b' at byte 2
        let idx = LineIndex::new("a\rb");
        assert_eq!(idx.line_column(0), (1, 0));
        assert_eq!(idx.line_column(2), (2, 0));
    }

    // -----------------------------------------------------------------------
    // RT-*: Property tests — round-trip correctness
    // -----------------------------------------------------------------------

    /// Oracle: drive `Pos::advance` through each char up to `offset`, return (line, col).
    fn eager_line_column(source: &str, offset: usize) -> (u32, u32) {
        let mut pos = Pos::ORIGIN;
        for ch in source.chars() {
            if pos.byte_offset >= offset {
                break;
            }
            pos = pos.advance(ch);
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "test oracle: values fit u32 in realistic inputs"
        )]
        (pos.line as u32, pos.column as u32)
    }

    proptest! {
        // RT-1: ASCII inputs
        #[test]
        #[expect(
            clippy::cast_possible_truncation,
            reason = "proptest: offset fits u32 for any string of length <= 50"
        )]
        fn line_index_line_column_matches_advance_loop_ascii(
            input in proptest::string::string_regex("[a-z\n]{0,50}").unwrap()
        ) {
            let idx = LineIndex::new(&input);
            let mut offset = 0usize;
            for ch in input.chars() {
                let expected = eager_line_column(&input, offset);
                let got = idx.line_column(offset as u32);
                prop_assert_eq!(
                    got, expected,
                    "mismatch at offset {} in {:?}", offset, input
                );
                offset += ch.len_utf8();
            }
            // Also test at end-of-string offset.
            if offset <= input.len() {
                let expected = eager_line_column(&input, offset);
                let got = idx.line_column(offset as u32);
                prop_assert_eq!(got, expected, "mismatch at end offset {}", offset);
            }
        }

        // RT-2: Unicode inputs including multibyte characters
        #[test]
        #[expect(
            clippy::cast_possible_truncation,
            reason = "proptest: offset fits u32 for any string of length <= 30"
        )]
        fn line_index_line_column_matches_advance_loop_multibyte(
            input in proptest::string::string_regex("[a-z\n\u{4E00}-\u{4E10}]{0,30}").unwrap()
        ) {
            let idx = LineIndex::new(&input);
            let mut offset = 0usize;
            for ch in input.chars() {
                let expected = eager_line_column(&input, offset);
                let got = idx.line_column(offset as u32);
                prop_assert_eq!(
                    got, expected,
                    "mismatch at offset {} in {:?}", offset, input
                );
                offset += ch.len_utf8();
            }
        }
    }

    // -----------------------------------------------------------------------
    // CP-*: checkpoint table — results equal the per-call counting it replaced
    // -----------------------------------------------------------------------

    /// Reference: the implementation before the checkpoint table, which counts
    /// the code points from the line start on every call. Kept as the oracle
    /// for the results the table must preserve, edge cases included.
    fn old_line_column(idx: &LineIndex, offset: u32) -> (u32, u32) {
        let source = &idx.source;
        let newline_idx = idx.newlines.partition_point(|&nl| nl < offset);
        let line = u32::try_from(newline_idx).unwrap() + 1;
        let line_start_byte = if newline_idx == 0 {
            0usize
        } else {
            let nl_byte = idx.newlines[newline_idx - 1] as usize;
            let nl_char = source
                .get(nl_byte..)
                .and_then(|s| s.chars().next())
                .unwrap_or('\n');
            if nl_char == '\r' && source.get(nl_byte + 1..nl_byte + 2) == Some("\n") {
                nl_byte + 2
            } else {
                nl_byte + 1
            }
        };
        let col_prefix = source.get(line_start_byte..offset as usize).unwrap_or("");
        (line, u32::try_from(col_prefix.chars().count()).unwrap())
    }

    /// Assert that `idx` answers like the oracle at every offset from 0 to one
    /// past the end, and at `u32::MAX`.
    fn assert_matches_old(idx: &LineIndex) {
        let len = u32::try_from(idx.source.len()).unwrap();
        for offset in (0..=len + 1).chain([u32::MAX]) {
            assert_eq!(
                idx.line_column(offset),
                old_line_column(idx, offset),
                "offset {offset} in {:?} with step {}",
                idx.source,
                idx.step
            );
        }
    }

    #[rstest]
    #[case::empty_text("")]
    #[case::ascii_line("abcdefghijklmnop")]
    #[case::two_byte_char_over_a_checkpoint("abc\u{e9}def")]
    #[case::three_byte_char_over_a_checkpoint("ab\u{20ac}cdef")]
    #[case::four_byte_char_over_a_checkpoint("a\u{1f600}bcdef")]
    #[case::mixed_widths("a\u{e9}\u{20ac}\u{1f600}a\u{e9}\u{20ac}\u{1f600}")]
    #[case::crlf_across_a_checkpoint("abc\r\ndef\r\nghi")]
    #[case::cr_on_a_checkpoint("abcd\r\nefgh")]
    #[case::lf_on_a_checkpoint("abcd\nefgh")]
    #[case::line_start_inside_the_previous_char("ab\u{e9}\nxy\u{e9}z")]
    #[case::text_ending_in_cr("abc\r")]
    #[case::text_ending_in_crlf("abc\r\n")]
    #[case::lone_crs_and_empty_lines("a\rb\r\rc\n\n\r\n\r\nd")]
    #[case::long_line_then_short_line("abcdefghijklmnopqrstuvwxyz\nab")]
    #[case::bom("\u{feff}a\nb")]
    fn line_column_matches_the_per_call_count_at_every_offset(
        #[case] text: &str,
        #[values(1, 2, 3, 4, 5, 8, 64)] step: usize,
    ) {
        assert_matches_old(&LineIndex::with_step(text, step));
        assert_matches_old(&LineIndex::new(text));
    }

    #[rstest]
    #[case::before_the_end("abc", 2, (1, 2))]
    #[case::at_the_end("abc", 3, (1, 3))]
    #[case::past_the_end("abc", 4, (1, 0))]
    #[case::at_u32_max("abc", u32::MAX, (1, 0))]
    #[case::past_the_end_on_a_later_line("a\nbc", 100, (2, 0))]
    #[case::inside_a_two_byte_char("a\u{e9}", 2, (1, 0))]
    #[case::inside_a_four_byte_char_on_a_later_line("\u{e9}\n\u{1f600}", 5, (2, 0))]
    #[case::between_cr_and_lf("a\r\nb", 2, (2, 0))]
    #[case::after_crlf("a\r\nb", 3, (2, 0))]
    #[case::after_cr_at_the_end("a\r", 2, (2, 0))]
    #[case::mixed_breaks_second_line("ab\ncd\r\nef\rgh", 4, (2, 1))]
    #[case::mixed_breaks_third_line("ab\ncd\r\nef\rgh", 8, (3, 1))]
    #[case::mixed_breaks_fourth_line("ab\ncd\r\nef\rgh", 11, (4, 1))]
    fn line_column_of_edge_offsets(
        #[case] text: &str,
        #[case] offset: u32,
        #[case] expected: (u32, u32),
    ) {
        assert_eq!(LineIndex::new(text).line_column(offset), expected);
        assert_eq!(LineIndex::with_step(text, 2).line_column(offset), expected);
    }

    fn text_from(parts: &[&str]) -> String {
        parts.concat()
    }

    // -----------------------------------------------------------------------
    // line_column_at
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::empty_text("", 0, Some((1, 0)))]
    #[case::start("ab", 0, Some((1, 0)))]
    #[case::end_of_the_text("ab", 2, Some((1, 2)))]
    #[case::past_the_end("ab", 3, None)]
    #[case::past_the_end_of_an_empty_text("", 1, None)]
    #[case::after_a_two_byte_character("\u{e9}x", 2, Some((1, 1)))]
    #[case::inside_a_two_byte_character("\u{e9}x", 1, None)]
    #[case::inside_a_three_byte_character("\u{65e5}x", 2, None)]
    #[case::inside_a_four_byte_character("\u{1F600}x", 3, None)]
    #[case::after_a_four_byte_character("\u{1F600}x", 4, Some((1, 1)))]
    #[case::at_a_lone_byte_order_mark("\u{FEFF}", 0, Some((1, 0)))]
    #[case::second_byte_of_a_byte_order_mark("\u{FEFF}", 1, None)]
    #[case::third_byte_of_a_byte_order_mark("\u{FEFF}", 2, None)]
    #[case::after_a_byte_order_mark("\u{FEFF}", 3, Some((1, 1)))]
    #[case::byte_order_mark_on_a_later_line("a\n\u{FEFF}b", 5, Some((2, 1)))]
    #[case::after_a_line_feed("a\nb", 2, Some((2, 0)))]
    #[case::after_a_lone_carriage_return("a\rb", 2, Some((2, 0)))]
    #[case::at_the_line_feed_of_a_crlf_pair("a\r\nb", 2, Some((2, 0)))]
    #[case::after_a_crlf_pair("a\r\nb", 3, Some((2, 0)))]
    #[case::after_two_crlf_pairs("a\r\n\r\nb", 6, Some((3, 1)))]
    #[case::after_a_line_feed_and_a_carriage_return("a\n\rb", 3, Some((3, 0)))]
    fn line_column_at_counts_from_the_text(
        #[case] source: &str,
        #[case] offset: usize,
        #[case] expected: Option<(usize, usize)>,
    ) {
        assert_eq!(line_column_at(source, offset), expected);
    }

    proptest! {
        // The one position of an error is counted as the positions of spans
        // are: at every character boundary of a text, `line_column_at` agrees
        // with `LineIndex::line_column`, and inside a character it gives none.
        #[test]
        fn line_column_at_agrees_with_the_line_index_at_every_character_boundary(
            parts in proptest::collection::vec(
                prop_oneof![
                    Just("\n"),
                    Just("\r"),
                    Just("\r\n"),
                    Just("\u{FEFF}"),
                    Just("a"),
                    Just("\u{e9}"),
                    Just("\u{65e5}"),
                    Just("\u{1F600}"),
                ],
                0..40,
            ),
        ) {
            let source = parts.concat();
            let index = LineIndex::new(&source);
            for offset in 0..=source.len() {
                let got = line_column_at(&source, offset);
                if source.is_char_boundary(offset) {
                    let (line, column) = index.line_column(u32::try_from(offset).unwrap());
                    prop_assert_eq!(
                        got,
                        Some((line as usize, column as usize)),
                        "offset {} of {:?}", offset, source
                    );
                } else {
                    prop_assert_eq!(got, None, "offset {} of {:?}", offset, source);
                }
            }
        }
    }

    proptest! {
        // CP-1: small steps put checkpoints inside short texts.
        #[test]
        fn line_column_matches_the_per_call_count_for_small_steps(
            parts in proptest::collection::vec(
                prop_oneof![
                    3 => Just("a"),
                    1 => Just(" "),
                    2 => Just("\n"),
                    2 => Just("\r"),
                    2 => Just("\r\n"),
                    2 => Just("\u{e9}"),
                    1 => Just("\u{20ac}"),
                    1 => Just("\u{1f600}"),
                ],
                0..40,
            ),
            step in prop_oneof![Just(1usize), Just(2), Just(3), Just(4), Just(5), Just(8), Just(64)],
        ) {
            assert_matches_old(&LineIndex::with_step(&text_from(&parts), step));
        }

        // CP-2: texts several checkpoints long with the real step.
        #[test]
        fn line_column_matches_the_per_call_count_for_long_texts(
            parts in proptest::collection::vec(
                prop_oneof![
                    8 => Just("abcdefgh"),
                    1 => Just("\n"),
                    1 => Just("\r\n"),
                    3 => Just("\u{e9}"),
                    2 => Just("\u{20ac}"),
                    2 => Just("\u{1f600}"),
                ],
                0..300,
            ),
        ) {
            assert_matches_old(&LineIndex::new(&text_from(&parts)));
        }
    }

    /// A line whose character `wide` starts `shift` bytes before the distance
    /// up to which a column is counted from the line start: over the shifts,
    /// the distance falls before, inside, at the end of and behind `wide`.
    /// `before` puts the line start behind byte 0, and `first` puts a
    /// character at the line start.
    #[rstest]
    fn line_column_matches_the_per_call_count_around_the_direct_distance(
        #[values("", "x\n", "x\r\n", "x\r", "\u{e9}\n")] before: &str,
        #[values("", "\u{e9}")] first: &str,
        #[values("a", "\u{e9}", "\u{20ac}", "\u{1f600}")] wide: &str,
        #[values(0, 1, 2, 3, 4)] shift: usize,
        #[values(2, CHECKPOINT_STEP)] step: usize,
    ) {
        let distance = step * DIRECT_COUNT_STEPS;
        let padding = "a".repeat(distance.saturating_sub(shift + first.len()));
        let text = format!("{before}{first}{padding}{wide}bc{wide}\nend");
        assert_matches_old(&LineIndex::with_step(&text, step));
    }

    /// Lines one byte shorter than, as long as and one byte longer than the
    /// distance, of characters of every width, behind each kind of line break.
    #[rstest]
    fn line_column_matches_the_per_call_count_on_a_line_about_as_long_as_the_direct_distance(
        #[values(-1, 0, 1)] longer_by: isize,
        #[values("\n", "\r\n", "\r")] line_break: &str,
    ) {
        let bytes = (CHECKPOINT_STEP * DIRECT_COUNT_STEPS).saturating_add_signed(longer_by);
        let mut line = String::new();
        for ch in ["a", "\u{e9}", "\u{20ac}", "\u{1f600}"].iter().cycle() {
            if line.len() + ch.len() > bytes {
                break;
            }
            line.push_str(ch);
        }
        line.push_str(&"a".repeat(bytes - line.len()));
        assert_eq!(line.len(), bytes);
        let text = format!("x{line_break}{line}{line_break}{line}");
        assert_matches_old(&LineIndex::new(&text));
    }

    #[rstest]
    #[case::ascii("a")]
    #[case::two_byte("\u{e9}")]
    #[case::four_byte("\u{1f600}")]
    fn checkpoint_table_of_one_mib_text_takes_at_most_64_kib(#[case] unit: &str) {
        let text = unit.repeat(1024 * 1024 / unit.len());
        let idx = LineIndex::new(&text);
        let bytes = idx.checkpoints.capacity() * size_of::<u32>();
        assert!(bytes <= 64 * 1024, "table takes {bytes} bytes");
    }

    #[test]
    fn checkpoint_table_of_equal_texts_is_equal() {
        assert_eq!(LineIndex::new("a\u{e9}\nb"), LineIndex::new("a\u{e9}\nb"));
        assert_ne!(LineIndex::new("a\u{e9}\nb"), LineIndex::new("a\u{e9}\nc"));
    }

    // LB-*: line breaks — the byte search records what the walk over the
    // characters recorded
    // -----------------------------------------------------------------------

    /// Reference: the construction before the byte search, which walks the
    /// characters. A break is `\r\n`, a lone `\r`, or `\n` (YAML 1.2.2
    /// production [28] `b-break`), recorded at its first byte.
    fn index_from_character_walk(source: &str, step: usize) -> LineIndex {
        let step = step.max(1);
        let mut newlines = Vec::new();
        let mut chars = source.char_indices().peekable();
        while let Some((i, ch)) = chars.next() {
            match ch {
                '\r' => {
                    newlines.push(u32::try_from(i).unwrap());
                    if chars.peek().is_some_and(|(_, next)| *next == '\n') {
                        let _ = chars.next();
                    }
                }
                '\n' => newlines.push(u32::try_from(i).unwrap()),
                _ => {}
            }
        }
        let mut checkpoints = vec![0u32];
        let mut total = 0u32;
        for chunk in source.as_bytes().chunks_exact(step) {
            total = total.saturating_add(count_char_starts(chunk));
            checkpoints.push(total);
        }
        LineIndex {
            newlines,
            checkpoints,
            step,
            source: source.to_owned(),
        }
    }

    #[rstest]
    #[case::empty_input("", &[])]
    #[case::lone_carriage_return("a\rb", &[1])]
    #[case::carriage_return_line_feed("a\r\nb", &[1])]
    #[case::carriage_return_before_a_pair("a\r\r\nb", &[1, 2])]
    #[case::carriage_return_at_the_end("a\r", &[1])]
    #[case::line_feed_then_carriage_return("a\n\rb", &[1, 2])]
    #[case::pair_then_line_feed("a\r\n\nb", &[1, 3])]
    #[case::line_feed_at_offset_zero("\nabc", &[0])]
    #[case::pair_at_offset_zero("\r\nabc", &[0])]
    #[case::only_carriage_returns("\r\r\r", &[0, 1, 2])]
    #[case::only_line_feeds("\n\n", &[0, 1])]
    #[case::only_pairs("\r\n\r\n", &[0, 2])]
    #[case::multi_byte_before_and_after_a_line_feed("\u{e9}\n\u{e9}", &[2])]
    #[case::multi_byte_before_and_after_a_pair("\u{65e5}\r\n\u{1f600}", &[3])]
    #[case::four_byte_character_between_the_two_breaks("\r\u{1f600}\n", &[0, 5])]
    #[case::characters_whose_code_points_hold_the_break_values("\u{0d0d}\u{0a0a}", &[])]
    #[case::next_line_and_line_separator_are_no_breaks("a\u{85}b\u{2028}c", &[])]
    fn line_breaks_are_recorded_at_their_first_byte(
        #[case] source: &str,
        #[case] breaks: &[u32],
        #[values(1, 2, CHECKPOINT_STEP)] step: usize,
    ) {
        let idx = LineIndex::with_step(source, step);
        assert_eq!(idx.newlines, breaks);
        assert_eq!(idx, index_from_character_walk(source, step));
    }

    proptest! {
        #[test]
        fn line_breaks_of_any_text_match_the_character_walk(
            pieces in proptest::collection::vec(
                prop_oneof![
                    Just("\r"), Just("\n"), Just("a"), Just("\u{e9}"), Just("\u{65e5}"),
                    Just("\u{1f600}"), Just("\u{85}"), Just("\u{0d0d}"), Just("\u{0a0a}"),
                ],
                0..40,
            ),
            step in 1usize..6,
        ) {
            let source = pieces.concat();
            prop_assert_eq!(
                LineIndex::with_step(&source, step),
                index_from_character_walk(&source, step)
            );
        }
    }
}
