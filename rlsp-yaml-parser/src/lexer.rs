// SPDX-License-Identifier: MIT

//! Line-level lexer: wraps [`LineBuffer`] and provides marker-detection and
//! line-consumption primitives consumed by the [`EventIter`] state machine.
//!
//! The lexer is lazy — it never buffers the whole input.  It advances through
//! the [`LineBuffer`] one line at a time, driven by the state machine.

use crate::chars::{find_non_c_printable, is_c_indicator};
use crate::error::Error;
use crate::event_iter::line_mapping::{
    glued_property_end, has_content_after_complete_node, is_implicit_key_line,
};
use crate::lines::{BreakType, Line, LineBuffer, pos_after_line};
use crate::pos::{Pos, Span};

pub use crate::chars::is_ns_char;
pub use plain::scan_plain_line_flow;

use block::parse_block_header;
use plain::{PlainEnd, scan_plain_line_block_end};

mod block;
mod comment;
pub mod plain;
mod quoted;

// ---------------------------------------------------------------------------
// Lexer
// ---------------------------------------------------------------------------

/// Line-level lexer over a `&'input str`.
///
/// Wraps a [`LineBuffer`] and exposes line-classification and consumption
/// primitives.  The `EventIter` state machine calls into this rather than
/// operating on the `LineBuffer` directly, keeping the grammar logic clean.
pub struct Lexer<'input> {
    pub(super) buf: LineBuffer<'input>,
    /// Position after the last consumed line (or `Pos::ORIGIN` at start).
    pub(super) current_pos: Pos,
    /// Comment found on the line of the node or indicator just consumed.
    ///
    /// Populated by [`Self::try_consume_plain_scalar`] (first and last line),
    /// the quoted-scalar tail check, the block scalar header, the mapping key
    /// consumer (`k: # c`, `? # c`) and the sequence fast path.  Drained by the
    /// state machine after emitting the event the comment belongs to.
    pub trailing_comment: Option<(&'input str, Span)>,
    /// Content that follows the closing quote of a multiline double- or
    /// single-quoted scalar (on the same line as the closing quote).
    ///
    /// Set by [`Self::try_consume_double_quoted`] and
    /// [`Self::try_consume_single_quoted`] when the scalar spans multiple
    /// lines.  The tail is a [`Line`] of its own that starts after the closing
    /// quote and has no break.  Drained by the flow parser after calling those
    /// methods, which prepends it so the flow parser can continue processing
    /// `,`, `]`, `}`, etc. that follow the closing quote.
    pub pending_multiline_tail: Option<Line<'input>>,
    /// Error detected in the suffix of a plain scalar (content after the
    /// scalar value that is neither whitespace nor a valid trailing comment).
    ///
    /// Set by [`Self::try_consume_plain_scalar`] when an invalid suffix is
    /// found (e.g. a NUL byte or mid-stream BOM).  Drained by the caller
    /// after the scalar event is emitted, so the error is reported after the
    /// scalar rather than instead of it.
    pub plain_scalar_suffix_error: Option<Error>,
    /// Error produced by [`Self::consume_marker_line`] when the marker line
    /// carries content that cannot start the document's root node (e.g.
    /// `--- key: value`, `--- - a`, `--- ,`, or any content on a `...` marker
    /// line).
    ///
    /// Taken by the callers in `event_iter/` immediately after calling
    /// `consume_marker_line`.
    pub marker_inline_error: Option<Error>,
    /// `true` when the entire input contains no non-c-printable bytes.
    ///
    /// Set once at construction by a single O(n) pre-scan.  When `true`, all
    /// per-scanner `find_non_c_printable` / `find_non_nb_json` calls are
    /// skipped — valid YAML never contains non-printable bytes, so the
    /// common case pays no per-scalar validation overhead.
    pub(super) input_all_printable: bool,
    /// `true` when every character of the input is an `nb-char` or a line
    /// break: [`Self::input_all_printable`] holds, and no byte order mark
    /// stands after the start of the input.
    ///
    /// When `true`, the `find_non_nb_char` checks of comment text, block scalar
    /// lines, and plain scalar continuation lines are skipped.  A mark at the
    /// very start of the input does not clear the flag: it is the stream's
    /// prefix, and none of those texts can start there.
    pub(super) input_all_nb_char: bool,
    /// The last line content whose characters [`Self::set_current_pos_after`]
    /// counted, with their number.  The flow reader gives the lexer the rest of
    /// its line again after every quoted scalar; each rest is a suffix of the one
    /// before, so counting it takes the difference to that one, not the length
    /// of the line.
    counted_content: Option<(&'input str, usize)>,
    /// A text that [`Self::scan_plain_line`] found to be one plain scalar
    /// line, with the length of the scalar's text: see there.
    plain_line: Option<(&'input str, usize)>,
    /// Makes [`Self::scan_plain_line`] remember nothing, so that tests can
    /// compare the lexer with and without what it remembers.
    #[cfg(test)]
    remembers_nothing: bool,
}

impl<'input> Lexer<'input> {
    /// Create a new `Lexer` over the given input.
    #[must_use]
    pub fn new(input: &'input str) -> Self {
        let input_all_printable = find_non_c_printable(input.as_bytes()).is_none();
        Self {
            buf: LineBuffer::new(input),
            current_pos: Pos::ORIGIN,
            trailing_comment: None,
            pending_multiline_tail: None,
            plain_scalar_suffix_error: None,
            marker_inline_error: None,
            input_all_printable,
            input_all_nb_char: input_all_printable
                && !input
                    .strip_prefix('\u{FEFF}')
                    .unwrap_or(input)
                    .contains('\u{FEFF}'),
            counted_content: None,
            plain_line: None,
            #[cfg(test)]
            remembers_nothing: false,
        }
    }

    /// Scans `text`, the value on the line of a block mapping key, and
    /// remembers it when it is one plain scalar line: its first character is
    /// an `ns-char` and no `c-indicator` ([126] `ns-plain-first`), and the scan
    /// of the scalar's first line ([133]) ends at the end of the text or at a
    /// comment.  Returns whether it remembered the text.
    ///
    /// Such a text holds no value indicator and starts no block collection,
    /// and the first line of its plain scalar has the remembered length, so
    /// the steps that read the text again as a line of its own take these
    /// answers from [`Self::plain_line_len`] and do not scan it again.
    ///
    /// Nothing clears what is remembered, and a stale entry is still true:
    /// the answers follow from the bytes of the text alone, the borrow for
    /// `'input` keeps those bytes unchanged, and [`Self::plain_line_len`]
    /// answers only for a slice at the same address with the same length,
    /// which holds the same bytes wherever it turns up again.
    pub fn scan_plain_line(&mut self, text: &'input str) -> bool {
        #[cfg(test)]
        if self.remembers_nothing {
            return false;
        }
        let starts_plain = text
            .chars()
            .next()
            .is_some_and(|first| is_ns_char(first) && !is_c_indicator(first));
        if !starts_plain {
            return false;
        }
        let (len, end) = scan_plain_line_block_end(text);
        if end != PlainEnd::EndOrComment {
            return false;
        }
        self.plain_line = Some((text, len));
        true
    }

    /// The length of the plain scalar text of `text` when `text` is the slice
    /// that [`Self::scan_plain_line`] remembers: the same address and the same
    /// length.  `None` for every other slice, also for a part of that one.
    #[must_use]
    pub fn plain_line_len(&self, text: &str) -> Option<usize> {
        self.plain_line
            .filter(|(known, _)| {
                known.as_ptr().addr() == text.as_ptr().addr() && known.len() == text.len()
            })
            .map(|(_, len)| len)
    }

    /// Makes this lexer remember no plain scalar line.
    #[cfg(test)]
    pub const fn remember_nothing(&mut self) {
        self.remembers_nothing = true;
    }

    /// Skip blank lines (empty or whitespace-only), stopping at comment lines.
    ///
    /// Returns the position after the last consumed line.
    ///
    /// Unlike the previous behaviour, this does **not** consume comment lines —
    /// they are yielded as `Event::Comment` by the state machine.
    ///
    /// Use this inside a document body (`InDocument`), where `%`-prefixed lines
    /// are not directives and are not skipped.
    pub fn skip_empty_lines(&mut self) -> Pos {
        loop {
            let skip = self
                .buf
                .peek_next()
                .is_some_and(|line| is_blank_not_comment(line));
            if skip {
                if let Some(line) = self.buf.consume_next() {
                    self.current_pos = pos_after_line(&line);
                }
            } else {
                return self.current_pos;
            }
        }
    }

    /// Skip blank lines between documents, stopping at directive (`%`), comment
    /// (`#`), content, or marker lines.
    ///
    /// Use this between documents (`BetweenDocs`) after directive and comment
    /// lines have already been consumed by the caller.
    ///
    /// `after_directive` is `true` once a directive of the document was read.
    ///
    /// In a document prefix (`after_directive == false`) a BOM is stripped
    /// from the primed next line at the top of every pass, before the blank
    /// test, so a line that holds only a BOM (with or without blanks) is
    /// skipped like any other blank line.  Per YAML 1.2 §5.2 / production
    /// [202] `l-document-prefix = c-byte-order-mark? l-comment*`, a BOM is
    /// valid at the start of any document prefix, and [211] `l-yaml-stream`
    /// allows several prefixes in a row, so stripping once per gap would
    /// reject two BOM lines in a row.
    ///
    /// After a directive, [209] `l-directive-document` allows no prefix before
    /// `---`, so no BOM is stripped there: a line that starts with one is
    /// neither blank, nor a comment, a directive, or the marker, and the
    /// caller reports it as the line that stands where `---` must be.
    pub fn skip_blank_lines_between_docs(&mut self, after_directive: bool) -> Pos {
        loop {
            if !after_directive {
                self.buf.signal_document_boundary();
            }
            let skip = self
                .buf
                .peek_next()
                .is_some_and(|line| is_blank_not_comment(line));
            if !skip {
                return self.current_pos;
            }
            if let Some(line) = self.buf.consume_next() {
                self.current_pos = pos_after_line(&line);
            }
        }
    }

    /// True when the next line is a directive (`%`-prefixed).
    #[must_use]
    pub fn is_directive_line(&self) -> bool {
        self.buf
            .peek_next()
            .is_some_and(|line| line.content.starts_with('%'))
    }

    /// Try to consume the next line as a directive.
    ///
    /// Returns `Some((directive_content, start_pos))` when the next line starts
    /// with `%`, where `directive_content` is the full line content (including
    /// the `%`).  Returns `None` when the next line is not a directive.
    pub fn try_consume_directive_line(&mut self) -> Option<(&'input str, Pos)> {
        let line = self.buf.peek_next()?;
        if !line.content.starts_with('%') {
            return None;
        }
        let start_pos = line.pos;
        let content: &'input str = line.content;
        // SAFETY: peek succeeded above; LineBuffer invariant.
        let Some(consumed) = self.buf.consume_next() else {
            unreachable!("try_consume_directive_line: peek returned Some but consume returned None")
        };
        self.current_pos = pos_after_line(&consumed);
        Some((content, start_pos))
    }

    /// True when the next line is a comment (starts with `#` after optional
    /// leading whitespace).
    #[must_use]
    pub fn is_comment_line(&self) -> bool {
        self.buf.peek_next().is_some_and(|line| {
            let trimmed = line.content.trim_start_matches([' ', '\t']);
            trimmed.starts_with('#')
        })
    }

    /// True if the currently-primed next line is a `---` (directives-end)
    /// marker.
    ///
    /// A line is a `---` marker when its content starts with `"---"` and the
    /// 4th byte (if any) is space or tab.  Column 0 is implicit: every line
    /// produced by [`LineBuffer`] starts at the beginning of a physical line.
    #[must_use]
    pub fn is_directives_end(&self) -> bool {
        self.buf
            .peek_next()
            .is_some_and(|line| is_marker(line.content, b'-'))
    }

    /// True if the currently-primed next line is a `...` (document-end)
    /// marker.
    ///
    /// Same rules as [`Self::is_directives_end`] but for `'.'`.
    #[must_use]
    pub fn is_document_end(&self) -> bool {
        self.buf
            .peek_next()
            .is_some_and(|line| is_marker(line.content, b'.'))
    }

    /// True if there is any remaining non-blank, non-comment line in the
    /// buffer (including the currently-primed line).
    #[must_use]
    pub fn has_content(&self) -> bool {
        self.buf
            .peek_next()
            .is_some_and(|line| !is_blank_or_comment(line))
    }

    /// Consume the currently-primed marker line (`---` or `...`).
    ///
    /// Returns `(marker_pos, after_pos)` where `marker_pos` is the start
    /// position of the marker line and `after_pos` is the position immediately
    /// after the line terminator.
    ///
    /// Content after a `---` is the root node of the document and is read by
    /// the dispatch of a later line (see [`Self::handle_marker_inline`]); a
    /// comment is stored in [`Self::trailing_comment`].
    ///
    /// `reject_all_inline` — when `true` (used for `...` markers), any
    /// non-comment content after the marker is flagged as an error in
    /// [`Self::marker_inline_error`].  When `false` (used for `---` markers),
    /// content that cannot start the root node is flagged.
    ///
    /// The caller must ensure the current line is a marker (via
    /// [`Self::is_directives_end`] or [`Self::is_document_end`]) before
    /// calling this.
    pub fn consume_marker_line(&mut self, reject_all_inline: bool) -> (Pos, Pos) {
        // SAFETY: caller must verify via is_directives_end() or is_document_end()
        // before calling — the state machine enforces this precondition.
        let Some(line) = self.buf.consume_next() else {
            unreachable!("consume_marker_line called at EOF")
        };
        let marker_pos = line.pos;
        let after = pos_after_line(&line);
        self.current_pos = after;

        // Extract inline content: `--- <content>` — the 4th byte is space/tab,
        // so content starts at offset 4 in the line.
        let inline = line
            .content
            .get(4..)
            .unwrap_or("")
            .trim_start_matches([' ', '\t']);
        if inline.is_empty() {
            return (marker_pos, after);
        }

        // Compute the start position of the inline content.
        // marker_pos is at column 0 of the line; inline content starts at
        // byte_offset = marker_pos.byte_offset + (content.len() - inline.len()).
        let prefix_bytes = line.content.len() - inline.len();
        let prefix_chars = crate::pos::column_at(line.content, prefix_bytes);
        let inline_start = Pos {
            byte_offset: marker_pos.byte_offset + prefix_bytes,
            line: marker_pos.line,
            column: marker_pos.column + prefix_chars,
        };

        // If the inline content is a comment (`# ...`), store it as a
        // trailing comment on the marker line rather than as a scalar.
        if inline.starts_with('#') {
            match self.comment_in_suffix(inline, inline_start) {
                Ok(comment) => self.trailing_comment = comment,
                Err(e) => self.marker_inline_error = Some(e),
            }
        } else if reject_all_inline {
            // `...` markers must not have non-comment inline content.
            self.marker_inline_error = Some(Error::syntax(
                inline_start,
                "invalid content after document-end marker '...'".into(),
            ));
        } else {
            self.handle_marker_inline(inline, inline_start, &line);
        }

        (marker_pos, after)
    }

    /// Handle non-comment inline content on a `---` marker line.
    ///
    /// The content is the root node of the document (YAML 1.2.2 [207]
    /// `l-bare-document` through [197] `s-l+flow-in-block`).  Whatever its
    /// form (block scalar header, anchor, tag, quoted or plain scalar, flow
    /// collection, alias), the rest of the line is prepended as a synthetic
    /// line, so the dispatch of a later line reads it, and its continuation
    /// lines, as it reads any root node.  Content that cannot start a node
    /// here is an error:
    /// - a closing bracket (`]`, `}`) or a reserved indicator (`,`, `%`, `@`,
    ///   backtick), as on a later line;
    /// - `-`, `?` or `:` followed by a space, a tab or the end of the line
    ///   (`--- - a`, `--- ?`): the indicator of a block collection, which
    ///   cannot start on the marker line ([126] `ns-plain-first`);
    /// - a plain scalar, flow collection or alias, also after an anchor, followed
    ///   by a value indicator that makes the line an implicit mapping key
    ///   (`--- x: 1`, `--- [x]: v`, `--- *a : b`, `--- &a x: 1`): a block
    ///   mapping cannot start on the marker line;
    /// - after an anchor, a property glued to what follows it (`--- &a[x]`,
    ///   `--- &a !t"x"`): a node's content is separated from its properties
    ///   ([161]); the error stands at the first character after the property.
    ///
    /// Content after a complete alias or flow collection that is no value
    /// indicator (`--- *a b`, `--- [x] [y]`) is prepended too: the dispatch
    /// reports it at that content, as on any other line.
    ///
    /// Errors are stored in [`Self::marker_inline_error`]; the content of an
    /// invalid block-scalar header, an anchor before a block mapping entry and
    /// every other rejected form is not prepended.
    fn handle_marker_inline(
        &mut self,
        inline: &'input str,
        inline_start: Pos,
        line: &Line<'input>,
    ) {
        let first_byte = inline.as_bytes().first().copied();
        let prepend = if matches!(first_byte, Some(b'|' | b'>')) {
            // Block scalar (`|`/`>`) — validate header eagerly.
            let (_, _, header_err) = parse_block_header(&inline[1..], inline_start);
            let valid = header_err.is_none();
            if let Some(e) = header_err {
                self.marker_inline_error = Some(e);
            }
            valid
        } else if first_byte == Some(b'&') {
            // Anchor — reject a property glued to its content at the first
            // character after the property, and a line that is an implicit
            // key (CXX2) at its start: a block mapping cannot start on the
            // marker line.
            let error_pos = glued_property_end(inline).map_or_else(
                || opens_block_mapping(inline).then_some(inline_start),
                |end| {
                    Some(inline.get(..end).map_or(inline_start, |property| {
                        crate::pos::advance_within_line(inline_start, property)
                    }))
                },
            );
            if let Some(pos) = error_pos {
                self.marker_inline_error = Some(Error::syntax(
                    pos,
                    "invalid content after document-start marker '---'".into(),
                ));
            }
            error_pos.is_none()
        } else if matches!(first_byte, Some(b'[' | b'{' | b'*')) && opens_block_mapping(inline) {
            // A flow collection or alias that is an implicit key (`--- [x]: v`,
            // `--- *a : b`): a block mapping cannot start on the `---` line.
            self.marker_inline_error = Some(Error::syntax(
                inline_start,
                "invalid content after document-start marker '---'".into(),
            ));
            false
        } else if matches!(first_byte, Some(b']' | b'}'))
            || inline
                .chars()
                .next()
                .is_some_and(plain::is_reserved_plain_start)
        {
            // These indicators cannot start a plain scalar (YAML 1.2.2 [126]
            // `ns-plain-first`).  A closing bracket has nothing open to close,
            // and the line below rejects all of them too.
            self.marker_inline_error = Some(Error::syntax(
                inline_start,
                "invalid content after document-start marker '---'".into(),
            ));
            false
        } else if matches!(first_byte, Some(b'!' | b'"' | b'\'' | b'[' | b'{' | b'*')) {
            // Tag, quoted scalar, flow collection, or alias.
            true
        } else {
            // Plain scalar.  `-`, `?` and `:` start one only when a safe
            // character follows, and a line that is an implicit key opens a
            // block mapping, which cannot start on the marker line.
            let starts_plain = inline
                .chars()
                .next()
                .is_some_and(|ch| plain::ns_plain_first_block(ch, inline));
            let valid = starts_plain && !is_implicit_key_line(inline);
            if !valid {
                self.marker_inline_error = Some(Error::syntax(
                    inline_start,
                    "invalid content after document-start marker '---'".into(),
                ));
            }
            valid
        };
        if prepend {
            // Prepend the rest of the marker line as a synthetic line so the
            // dispatch of a later line handles it.
            self.buf.prepend_line(Line::rest_of_line(
                inline,
                inline_start,
                inline_start.column,
                line.break_type,
            ));
        }
    }

    /// Peek at the next line without consuming it.
    ///
    /// Returns the prepended synthetic line first (if any), then the normally
    /// buffered next line.  The returned reference is valid until the next
    /// call to any method that consumes or modifies the buffer.
    #[must_use]
    pub fn peek_next_line(&self) -> Option<&Line<'input>> {
        self.buf.peek_next()
    }

    /// Peek at the second upcoming line without consuming either.
    ///
    /// Returns `None` if fewer than two lines remain.
    #[must_use]
    pub fn peek_second_line(&self) -> Option<Line<'input>> {
        self.buf.peek_second()
    }

    /// Peek at the first line with content (not just spaces and tabs) after
    /// the next line, without consuming anything.
    ///
    /// Returns `None` if no such line remains.
    #[must_use]
    pub fn peek_first_content_line_after_next(&self) -> Option<Line<'input>> {
        self.buf.peek_first_content_line_after_next()
    }

    /// True when the next line starts with a BOM that stands before the
    /// `---` of the next document: on the BOM's line, or after blank and
    /// comment lines only.
    ///
    /// [211] `l-yaml-stream` takes, after a document and without a `...`, a
    /// `c-byte-order-mark`, `l-comment` lines, and an `l-explicit-document`.
    /// The lines are judged as the document step judges them once the BOM is
    /// stripped ([`is_blank_or_comment`], [`is_marker`]), so a `true` here
    /// means those lines are consumed as blank and comment lines and the
    /// marker line ends the document.  The rest of a physical line is no line
    /// start and gives `false`, as does a second BOM, any other content, and
    /// the end of the input.  Nothing is consumed; the scan stops at the
    /// first line that is neither blank nor a comment.
    #[must_use]
    pub fn bom_line_leads_to_directives_end(&self) -> bool {
        if self.buf.is_next_synthetic() {
            return false;
        }
        let Some(line) = self.buf.peek_next() else {
            return false;
        };
        let Some(after_bom) = line.content.strip_prefix('\u{FEFF}') else {
            return false;
        };
        let first = Line {
            content: after_bom,
            ..line.clone()
        };
        let first_node_line = if is_blank_or_comment(&first) {
            self.buf
                .peek_first_line_after_next_where(|line| !is_blank_or_comment(line))
        } else {
            Some(first)
        };
        first_node_line.is_some_and(|line| is_marker(line.content, b'-'))
    }

    /// Strip the BOM from the start of the next line, which
    /// [`Self::bom_line_leads_to_directives_end`] found to start the prefix
    /// of the next document.
    pub fn strip_bom_before_directives_end(&mut self) {
        self.buf.signal_document_boundary();
    }

    /// Peek at the first line that is neither blank nor a comment, the next
    /// line included, without consuming anything.
    ///
    /// Blank means only spaces and tabs; a comment line starts with `#` after
    /// spaces and tabs (YAML 1.2.2 [78], [79]).  Directive and document-marker
    /// lines are not skipped.  Returns `None` if no such line remains.
    #[must_use]
    pub fn peek_first_node_line(&self) -> Option<Line<'input>> {
        self.buf
            .peek_first_line_where(|line| !is_blank_or_comment(line))
    }

    /// Prepend a synthetic line to the front of the buffer.
    ///
    /// Used to re-present inline content extracted from a sequence-entry line
    /// (e.g. `- item` from `- - item\n`) as if it were a separate next line.
    pub fn prepend_inline_line(&mut self, line: Line<'input>) {
        self.buf.prepend_line(line);
    }

    /// Consume the currently-primed line (any content) and advance position.
    pub fn consume_line(&mut self) {
        if let Some(line) = self.buf.consume_next() {
            self.set_current_pos_after(&line);
        }
    }

    /// Set `current_pos` to the position after `line`, as [`pos_after_line`]
    /// gives it, for a line that may be the rest of a long line the lexer has
    /// seen before.
    pub(super) fn set_current_pos_after(&mut self, line: &Line<'input>) {
        self.current_pos = match line.break_type {
            BreakType::Eof => Pos {
                byte_offset: line.offset + line.content.len(),
                line: line.pos.line,
                column: line.pos.column + self.count_chars(line.content),
            },
            BreakType::Lf | BreakType::Cr | BreakType::CrLf => pos_after_line(line),
        };
    }

    /// The number of characters in `content`.  When `content` is a suffix of the
    /// string counted last and the part before it is not longer than `content`
    /// itself, the count is that of the string less the characters before the
    /// suffix.
    fn count_chars(&mut self, content: &'input str) -> usize {
        let from_before = self.counted_content.and_then(|(counted, chars)| {
            let skipped = content
                .as_ptr()
                .addr()
                .checked_sub(counted.as_ptr().addr())?;
            let before = counted.get(..skipped)?;
            (skipped + content.len() == counted.len() && skipped <= content.len())
                .then(|| chars - crate::pos::column_at(before, before.len()))
        });
        let chars = from_before.unwrap_or_else(|| crate::pos::column_at(content, content.len()));
        self.counted_content = Some((content, chars));
        chars
    }

    /// True when no more lines remain.
    #[must_use]
    pub fn at_eof(&self) -> bool {
        self.buf.at_eof()
    }

    /// True when the next line in the buffer is a synthetic line prepended by
    /// the parser (e.g. inline key content from `? key` or `- item`), rather
    /// than a raw line from the original input stream.
    #[must_use]
    pub fn is_next_line_synthetic(&self) -> bool {
        self.buf.is_next_synthetic()
    }

    /// Position after the last consumed line.
    ///
    /// Before any lines are consumed this is `Pos::ORIGIN`.  At EOF this is
    /// the position after the last byte of input.
    #[must_use]
    pub const fn current_pos(&self) -> Pos {
        self.current_pos
    }

    /// Drain all remaining lines and return the position after the last byte.
    pub fn drain_to_end(&mut self) -> Pos {
        while let Some(line) = self.buf.consume_next() {
            self.set_current_pos_after(&line);
        }
        self.current_pos
    }
}

// ---------------------------------------------------------------------------
// Private helpers
// ---------------------------------------------------------------------------

/// True when `inline`, the content on the line of a `---`, is the implicit
/// key of a block mapping (`x: 1`, `[x]: v`, `&a x: 1`).  An alias or a flow
/// collection followed by content that is no value indicator (`*a b`,
/// `[x] [y]`) is no key: it is a complete node with content after it.
fn opens_block_mapping(inline: &str) -> bool {
    is_implicit_key_line(inline) && !has_content_after_complete_node(inline)
}

/// True when `line` is blank (empty or whitespace-only) but NOT a comment.
///
/// Used by [`Lexer::skip_empty_lines`] which stops at comment lines so the
/// state machine can emit `Event::Comment` for them.
fn is_blank_not_comment(line: &Line<'_>) -> bool {
    line.content.trim_start_matches([' ', '\t']).is_empty()
}

/// True when `line` is blank (empty or whitespace-only) or comment-only.
///
/// Does **not** treat `%`-prefixed lines as skippable: a directive is valid only
/// before `---` ([82], [209]), and a `%` line inside a document body is not
/// content either ([126]), so the caller must report it as an error.
///
/// Used by [`Lexer::has_content`] which must return `false` for both blank
/// and comment-only lines.
pub fn is_blank_or_comment(line: &Line<'_>) -> bool {
    let trimmed = line.content.trim_start_matches([' ', '\t']);
    trimmed.is_empty() || trimmed.starts_with('#')
}

/// True when `content` is a YAML document marker for the given byte `ch`
/// (`b'-'` for `---`, `b'.'` for `...`).
///
/// Rules (YAML 1.2 §9.1 / c-forbidden):
/// - Must start with exactly three occurrences of `ch`
/// - The 4th byte, if present, must be space (0x20) or tab (0x09)
/// - `"---word"` is NOT a marker; `"--- word"` IS a marker
pub fn is_marker(content: &str, ch: u8) -> bool {
    let bytes = content.as_bytes();
    // Need at least three bytes for the marker.
    if bytes.len() < 3 {
        return false;
    }
    // All three bytes must match `ch`.  Length is checked above so .get() is
    // used to satisfy the indexing_slicing lint.
    let Some((&b0, &b1, &b2)) = bytes
        .first()
        .zip(bytes.get(1))
        .zip(bytes.get(2))
        .map(|((a, b), c)| (a, b, c))
    else {
        return false;
    };
    if b0 != ch || b1 != ch || b2 != ch {
        return false;
    }
    // The 4th byte, if present, must be space or tab.
    matches!(bytes.get(3), None | Some(&b' ' | &b'\t'))
}

/// Return `true` if `content` is a document-start (`---`) or document-end
/// (`...`) marker at column 0.
///
/// Used to detect forbidden markers inside multi-line quoted scalars.
pub fn is_doc_marker_line(content: &str) -> bool {
    is_marker(content, b'-') || is_marker(content, b'.')
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::lines::BreakType;

    /// True when `line` is blank, comment-only, or a directive (`%`-prefixed).
    ///
    /// Directive lines (`%YAML`, `%TAG`, and unknown `%` directives) are
    /// stream-level metadata that precede `---`.  This predicate is only correct
    /// to use in the between-documents context; inside a document body a `%`-prefixed
    /// line is not skippable and must be handled by [`is_blank_or_comment`] instead.
    fn is_directive_or_blank_or_comment(line: &Line<'_>) -> bool {
        if is_blank_or_comment(line) {
            return true;
        }
        let trimmed = line.content.trim_start_matches([' ', '\t']);
        trimmed.starts_with('%')
    }

    fn make_lexer(input: &str) -> Lexer<'_> {
        Lexer::new(input)
    }

    // -----------------------------------------------------------------------
    // scan_plain_line / plain_line_len
    // -----------------------------------------------------------------------

    #[test]
    fn plain_line_len_answers_only_for_the_slice_that_was_scanned() {
        let input = "k: abc #x\nabc #x\n";
        let text = &input[3..9];
        let mut lexer = make_lexer(input);

        assert!(lexer.scan_plain_line(text));

        assert_eq!(lexer.plain_line_len(text), Some(3));
        assert_eq!(lexer.plain_line_len(&input[3..9]), Some(3));
        assert_eq!(lexer.plain_line_len(&text[..3]), None, "a shorter slice");
        assert_eq!(lexer.plain_line_len(&text[1..]), None, "a later slice");
        assert_eq!(
            lexer.plain_line_len(&input[10..16]),
            None,
            "the same text elsewhere"
        );
        assert_eq!(&input[10..16], text);
    }

    #[rstest]
    #[case::empty("")]
    #[case::leading_space(" a")]
    #[case::leading_tab("\ta")]
    #[case::bom("\u{FEFF}a")]
    #[case::c0_control("\u{1}a")]
    #[case::c1_control("\u{80}a")]
    #[case::value_indicator("a: b")]
    #[case::colon_at_the_end("a:")]
    #[case::colon_before_a_bom("a:\u{FEFF}")]
    #[case::control_inside("a\u{1}b")]
    fn scan_plain_line_remembers_no_text_that_is_not_one_plain_line(#[case] text: &str) {
        let earlier = "abc";
        let mut lexer = make_lexer("");
        assert!(lexer.scan_plain_line(earlier));

        assert!(!lexer.scan_plain_line(text));

        assert_eq!(lexer.plain_line_len(text), None);
        assert_eq!(
            lexer.plain_line_len(earlier),
            Some(3),
            "the earlier entry stays"
        );
    }

    #[test]
    fn scan_plain_line_remembers_no_text_that_starts_with_an_indicator() {
        for indicator in "-?:,[]{}#&*!|>'\"%@`".chars() {
            let text = format!("{indicator}a");
            let mut lexer = make_lexer(&text);
            assert!(!lexer.scan_plain_line(&text), "{text:?}");
            assert_eq!(lexer.plain_line_len(&text), None, "{text:?}");
        }
    }

    #[rstest]
    #[case::word("abc", 3)]
    #[case::trailing_space("abc  ", 3)]
    #[case::comment("ab #c", 2)]
    #[case::colon_and_hash_inside("a:b#c", 5)]
    #[case::dots("...", 3)]
    fn scan_plain_line_remembers_the_length_of_the_scalar_text(
        #[case] text: &str,
        #[case] len: usize,
    ) {
        let mut lexer = make_lexer(text);
        assert!(lexer.scan_plain_line(text));
        assert_eq!(lexer.plain_line_len(text), Some(len));
    }

    #[test]
    fn lexer_that_remembers_nothing_scans_no_plain_line() {
        let mut lexer = make_lexer("abc");
        lexer.remember_nothing();
        assert!(!lexer.scan_plain_line("abc"));
        assert_eq!(lexer.plain_line_len("abc"), None);
    }

    /// The rest of `input` that starts at byte `start`, as a line of its own
    /// that ends with `break_type`, as the flow reader gives the lexer after a
    /// token.
    fn rest_line_from(input: &str, start: usize, break_type: BreakType) -> Line<'_> {
        let pos = Pos {
            byte_offset: start,
            line: 1,
            column: input[..start].chars().count(),
        };
        Line::rest_of_line(&input[start..], pos, 0, break_type)
    }

    #[rstest]
    #[case::ascii_eof("[a, bb, ccc, d]", BreakType::Eof)]
    #[case::ascii_lf("[a, bb, ccc, d]", BreakType::Lf)]
    #[case::ascii_crlf("[a, bb, ccc, d]", BreakType::CrLf)]
    #[case::ascii_cr("[a, bb, ccc, d]", BreakType::Cr)]
    #[case::multi_byte_eof("[\"é\", 日本語, b, \u{1F600}x]", BreakType::Eof)]
    #[case::multi_byte_lf("[\"é\", 日本語, b, \u{1F600}x]", BreakType::Lf)]
    fn current_pos_after_the_rest_of_a_line_is_the_same_whichever_rest_came_before(
        #[case] input: &str,
        #[case] break_type: BreakType,
    ) {
        let starts: Vec<usize> = (0..=input.len())
            .filter(|&i| input.is_char_boundary(i))
            .collect();
        for &before in &starts {
            for &start in &starts {
                let mut lexer = make_lexer(input);
                lexer.set_current_pos_after(&rest_line_from(input, before, break_type));
                let line = rest_line_from(input, start, break_type);
                lexer.set_current_pos_after(&line);
                assert_eq!(
                    lexer.current_pos,
                    pos_after_line(&line),
                    "rest from {start} after rest from {before}"
                );
            }
        }
    }

    // -----------------------------------------------------------------------
    // Group A — is_directives_end
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::exact_three_dashes("---")]
    #[case::followed_by_space("--- ")]
    #[case::followed_by_tab("---\t")]
    fn directives_end_true(#[case] input: &str) {
        assert!(make_lexer(input).is_directives_end());
    }

    #[rstest]
    #[case::word_attached("---word")]
    #[case::partial_dashes("--")]
    #[case::empty_line("")]
    fn directives_end_false(#[case] input: &str) {
        assert!(!make_lexer(input).is_directives_end());
    }

    // -----------------------------------------------------------------------
    // Group B — is_document_end
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::exact_three_dots("...")]
    #[case::followed_by_space("... ")]
    fn document_end_true(#[case] input: &str) {
        assert!(make_lexer(input).is_document_end());
    }

    #[rstest]
    #[case::word_attached("...word")]
    #[case::partial_dots("..")]
    fn document_end_false(#[case] input: &str) {
        assert!(!make_lexer(input).is_document_end());
    }

    // -----------------------------------------------------------------------
    // Group C — skip_empty_lines
    // -----------------------------------------------------------------------

    #[test]
    fn skip_empty_lines_advances_past_blank_line() {
        let mut lex = make_lexer("\n---");
        lex.skip_empty_lines();
        assert!(lex.is_directives_end());
    }

    #[test]
    fn skip_empty_lines_returns_pos_after_consumed_lines() {
        let mut lex = make_lexer("\n\n---");
        let pos = lex.skip_empty_lines();
        assert_eq!(pos.byte_offset, 2);
    }

    #[test]
    fn skip_empty_lines_stops_at_comment_lines() {
        // skip_empty_lines now stops at comment lines so the state machine can
        // emit Event::Comment for them.  A comment line is NOT consumed.
        let mut lex = make_lexer("# comment\n---");
        lex.skip_empty_lines();
        assert!(lex.is_comment_line(), "expected to stop at comment line");
        assert!(!lex.is_directives_end());
    }

    #[test]
    fn skip_empty_lines_on_empty_input_returns_origin_pos() {
        let mut lex = make_lexer("");
        let pos = lex.skip_empty_lines();
        assert_eq!(pos, Pos::ORIGIN);
    }

    #[test]
    fn skip_empty_lines_leaves_content_line_untouched() {
        let mut lex = make_lexer("content");
        lex.skip_empty_lines();
        assert!(lex.has_content());
    }

    // -----------------------------------------------------------------------
    // Group D — consume_marker_line
    // -----------------------------------------------------------------------

    #[test]
    fn consume_marker_line_returns_marker_pos_and_after_pos() {
        let mut lex = make_lexer("---\n");
        let (marker_pos, after_pos) = lex.consume_marker_line(false);
        assert_eq!(marker_pos.byte_offset, 0);
        assert_eq!(after_pos.byte_offset, 4);
    }

    #[test]
    fn consume_marker_line_advances_lexer_past_line() {
        let mut lex = make_lexer("---\nnext");
        lex.consume_marker_line(false);
        assert!(lex.buf.peek_next().is_some_and(|l| l.content == "next"));
    }

    // A BOM at the very start is the stream's prefix and reaches no text
    // check; any later one, and any non-printable character, clears the flag.
    #[rstest]
    #[case::plain_text("a: b", true)]
    #[case::bom_at_the_start_only("\u{FEFF}a: b", true)]
    #[case::bom_alone("\u{FEFF}", true)]
    #[case::empty("", true)]
    #[case::bom_after_the_first_character("a\u{FEFF}: b", false)]
    #[case::second_bom_after_the_first("\u{FEFF}\u{FEFF}a", false)]
    #[case::bom_at_the_end("\u{FEFF}a\u{FEFF}", false)]
    #[case::non_printable("a\x01", false)]
    #[case::non_printable_after_a_start_bom("\u{FEFF}a\x01", false)]
    fn input_all_nb_char_holds_without_a_bom_after_the_start(
        #[case] input: &'static str,
        #[case] expected: bool,
    ) {
        assert_eq!(Lexer::new(input).input_all_nb_char, expected);
    }

    // [211]: the BOM that may start a line of an open document is the one
    // before the `---` of the next document, on its line or after blank and
    // comment lines.
    #[rstest]
    #[case::marker_on_the_bom_line("\u{FEFF}---\nb\n", true)]
    #[case::marker_with_content_on_the_bom_line("\u{FEFF}--- b\n", true)]
    #[case::blank_line_then_marker("\u{FEFF}\n---\n", true)]
    #[case::blanks_then_marker("\u{FEFF} \t\n\n---\n", true)]
    #[case::comment_then_marker("\u{FEFF}# c\n---\n", true)]
    #[case::comment_lines_then_marker("\u{FEFF}\n# c\n  # d\n\n---\n", true)]
    #[case::content_on_the_bom_line("\u{FEFF}b\n---\n", false)]
    #[case::content_before_the_marker("\u{FEFF}\nb\n---\n", false)]
    #[case::end_of_input("\u{FEFF}", false)]
    #[case::blank_lines_then_end_of_input("\u{FEFF}\n\n", false)]
    #[case::comment_then_end_of_input("\u{FEFF}# c\n", false)]
    #[case::second_bom_on_the_line("\u{FEFF}\u{FEFF}---\n", false)]
    #[case::second_bom_on_the_marker_line("\u{FEFF}\n\u{FEFF}---\n", false)]
    #[case::document_end_marker("\u{FEFF}...\n", false)]
    #[case::indented_marker("\u{FEFF} ---\n", false)]
    #[case::dashes_that_are_no_marker("\u{FEFF}---x\n", false)]
    #[case::directive("\u{FEFF}%YAML 1.2\n---\n", false)]
    #[case::no_bom("---\n", false)]
    #[case::no_line("", false)]
    fn bom_line_leads_to_directives_end_judges_the_lines_after_the_bom(
        #[case] input: &'static str,
        #[case] expected: bool,
    ) {
        let lexer = Lexer::new(input);

        assert_eq!(lexer.bom_line_leads_to_directives_end(), expected);
    }

    #[test]
    fn bom_line_leads_to_directives_end_consumes_nothing() {
        let input = "\u{FEFF}\n# c\n---\nb\n";
        let mut lexer = Lexer::new(input);
        let mut untouched = Lexer::new(input);

        assert!(lexer.bom_line_leads_to_directives_end());

        while let Some(expected) = untouched.peek_next_line().cloned() {
            assert_eq!(lexer.peek_next_line(), Some(&expected));
            lexer.consume_line();
            untouched.consume_line();
        }
        assert!(lexer.at_eof());
    }

    // The rest of a physical line is no start of a line, whatever line
    // follows it.
    #[test]
    fn bom_line_leads_to_directives_end_is_false_behind_a_rest_of_line() {
        let mut lexer = Lexer::new("\u{FEFF}---\n");
        assert!(lexer.bom_line_leads_to_directives_end());

        lexer.prepend_inline_line(Line::rest_of_line(
            "\u{FEFF}---",
            Pos::ORIGIN,
            0,
            BreakType::Lf,
        ));

        assert!(!lexer.bom_line_leads_to_directives_end());
    }

    #[test]
    fn strip_bom_before_directives_end_leaves_the_marker_line() {
        let mut lexer = Lexer::new("\u{FEFF}---\nb\n");

        lexer.strip_bom_before_directives_end();

        assert!(lexer.is_directives_end());
        assert_eq!(
            lexer.peek_next_line().map(|line| line.pos.byte_offset),
            Some(3)
        );
    }

    #[rstest]
    #[case::plain("--- x", "x", 4)]
    #[case::two_words("--- x y", "x y", 4)]
    #[case::extra_spaces("---   x", "x", 6)]
    #[case::tab_separator("---\tx", "x", 4)]
    #[case::comment_stays_in_the_line("--- x # c", "x # c", 4)]
    #[case::comment_with_colon("--- x # y: z", "x # y: z", 4)]
    #[case::colon_start_with_safe_char("--- :x", ":x", 4)]
    #[case::dash_start_with_safe_char("--- -x", "-x", 4)]
    #[case::question_start_with_safe_char("--- ?x", "?x", 4)]
    #[case::colon_inside("--- x:y", "x:y", 4)]
    #[case::url("--- http://x", "http://x", 4)]
    #[case::document_end_text("--- ...", "...", 4)]
    #[case::directives_end_text("--- ---", "---", 4)]
    #[case::multibyte("--- 日本", "日本", 4)]
    fn consume_marker_line_prepends_plain_rest_as_synthetic_line(
        #[case] input: &str,
        #[case] content: &str,
        #[case] column: usize,
    ) {
        let mut lex = make_lexer(input);
        lex.consume_marker_line(false);
        assert!(lex.marker_inline_error.is_none());
        assert!(lex.trailing_comment.is_none());
        let line = lex
            .peek_next_line()
            .unwrap_or_else(|| unreachable!("the rest of the marker line is prepended"));
        assert_eq!(line.content, content);
        assert_eq!(line.indent, column);
        assert_eq!(line.pos.column, column);
        assert_eq!(line.pos.line, 1);
        assert_eq!(line.pos.byte_offset, line.offset);
        assert_eq!(line.offset, input.len() - content.len());
    }

    #[rstest]
    #[case::key("--- x: 1")]
    #[case::key_with_empty_value("--- x :")]
    #[case::hash_inside_key("--- x#y: z")]
    #[case::multi_word_key("--- x y: 1")]
    #[case::key_with_colon_inside("--- a:b: c")]
    #[case::double_colon("--- x::")]
    #[case::tab_before_colon("--- x\t: 1")]
    #[case::multibyte_key("--- é: 1")]
    #[case::sequence_entry("--- - a")]
    #[case::bare_dash("--- -")]
    #[case::dash_tab("--- -\tx")]
    #[case::explicit_key("--- ? a")]
    #[case::bare_question_mark("--- ?")]
    #[case::question_mark_tab("--- ?\tx")]
    #[case::value_indicator("--- : a")]
    #[case::bare_colon("--- :")]
    #[case::colon_tab("--- :\tx")]
    fn consume_marker_line_rejects_invalid_plain_rest(#[case] input: &str) {
        let mut lex = make_lexer(input);
        lex.consume_marker_line(false);
        let error = lex
            .marker_inline_error
            .take()
            .unwrap_or_else(|| unreachable!("the marker line must be rejected"));
        assert_eq!((error.pos.line, error.pos.column), (1, 4));
        assert!(lex.peek_next_line().is_none());
    }

    // -----------------------------------------------------------------------
    // Group E — has_content / drain_to_end
    // -----------------------------------------------------------------------

    #[rstest]
    #[case::empty_input("")]
    #[case::blank_and_comment_lines("\n# comment\n   \n")]
    fn has_content_false(#[case] input: &str) {
        assert!(!make_lexer(input).has_content());
    }

    #[test]
    fn has_content_true_when_non_blank_line_present() {
        let lex = make_lexer("foo");
        assert!(lex.has_content());
    }

    #[test]
    fn drain_to_end_returns_pos_after_last_byte() {
        let mut lex = make_lexer("abc\n");
        let pos = lex.drain_to_end();
        assert_eq!(pos.byte_offset, 4);
    }

    // -----------------------------------------------------------------------
    // peek_first_node_line
    // -----------------------------------------------------------------------

    fn first_node_line(input: &str) -> Option<(String, usize)> {
        make_lexer(input)
            .peek_first_node_line()
            .map(|line| (line.content.to_owned(), line.indent))
    }

    // The next line is the first candidate; blank and comment lines of any
    // indent are skipped, and the indent is the node line's own.
    #[rstest]
    #[case::next_line_itself("b\n", Some(("b", 0)))]
    #[case::indented_next_line("  b\n", Some(("  b", 2)))]
    #[case::comment_then_node("# c\nb\n", Some(("b", 0)))]
    #[case::indented_comment_then_node("  # c\n  b\n", Some(("  b", 2)))]
    #[case::deep_comment_then_shallow_node("    # c\nb\n", Some(("b", 0)))]
    #[case::shallow_comment_then_deep_node("# c\n    b\n", Some(("    b", 4)))]
    #[case::blank_blank_comment_mix("\n  \n\t\n# c\n\n#d\n  b\n", Some(("  b", 2)))]
    #[case::tab_before_hash_is_a_comment("\t# c\n  b\n", Some(("  b", 2)))]
    #[case::tab_after_spaces_is_content(" \tb\n", Some((" \tb", 1)))]
    #[case::crlf("# c\r\n  b\r\n", Some(("  b", 2)))]
    #[case::cr_only("# c\r  b\r", Some(("  b", 2)))]
    #[case::document_marker_is_a_node_line("# c\n---\nb\n", Some(("---", 0)))]
    #[case::document_end_is_a_node_line("# c\n...\n", Some(("...", 0)))]
    #[case::directive_is_a_node_line("# c\n%a\n", Some(("%a", 0)))]
    #[case::nbsp_line_is_content("# c\n\u{a0}\n", Some(("\u{a0}", 0)))]
    #[case::only_comments_and_blanks("# c\n\n  \n", None)]
    #[case::comment_without_line_break("# c", None)]
    #[case::empty_input("", None)]
    fn first_node_line_skips_blank_and_comment_lines(
        #[case] input: &str,
        #[case] expected: Option<(&str, usize)>,
    ) {
        assert_eq!(
            first_node_line(input),
            expected.map(|(content, indent)| (content.to_owned(), indent))
        );
    }

    // Prepended lines come first, then the primed line, then the rest.
    #[test]
    fn first_node_line_walks_prepended_lines_before_the_buffer() {
        let synthetic = |content| Line {
            content,
            offset: 0,
            indent: content.len() - content.trim_start_matches(' ').len(),
            break_type: BreakType::Lf,
            pos: Pos::ORIGIN,
        };
        let mut lex = make_lexer("# c\nb\n");
        lex.prepend_inline_line(synthetic("# s"));
        assert_eq!(lex.peek_first_node_line().map(|l| l.content), Some("b"));
        lex.prepend_inline_line(synthetic("  s"));
        assert_eq!(lex.peek_first_node_line().map(|l| l.content), Some("  s"));
    }

    #[test]
    fn first_node_line_consumes_nothing() {
        let mut lex = make_lexer("# c\n\n  b\nd\n");
        let pos = lex.current_pos();
        assert_eq!(lex.peek_first_node_line().map(|l| l.content), Some("  b"));
        assert_eq!(lex.peek_first_node_line().map(|l| l.content), Some("  b"));
        assert_eq!(lex.current_pos(), pos);
        assert_eq!(lex.peek_next_line().map(|l| l.content), Some("# c"));
        let mut contents = Vec::new();
        while let Some(line) = lex.peek_next_line() {
            contents.push(line.content);
            lex.consume_line();
        }
        assert_eq!(contents, ["# c", "", "  b", "d"]);
    }

    // -----------------------------------------------------------------------
    // Group F — predicate unit tests (UT-22, UT-23)
    // -----------------------------------------------------------------------
    // Lock in the directive-context split: is_blank_or_comment must NOT skip
    // `%`-prefixed lines (inside a document body they are an error), while
    // is_directive_or_blank_or_comment must skip them (BetweenDocs context).

    #[test]
    fn is_blank_or_comment_does_not_skip_directive_lines() {
        // UT-22: Regression — `%`-prefixed lines are not skippable in InDocument.
        // If this predicate ever starts returning true for `%`-lines, the
        // `%foo: bar` error inside a document will turn back into a silent drop.
        let Some(line) = LineBuffer::new("%foo: bar").consume_next() else {
            unreachable!("LineBuffer produced no line for non-empty input")
        };
        assert!(!is_blank_or_comment(&line));
    }

    #[test]
    fn is_directive_or_blank_or_comment_skips_directive_lines() {
        // UT-23: The BetweenDocs predicate must skip `%`-prefixed lines.
        // Full directive grammar (Task 18) will distinguish valid directives
        // from bare-doc content; until then, all `%`-lines are skipped here.
        let Some(line) = LineBuffer::new("%YAML 1.2").consume_next() else {
            unreachable!("LineBuffer produced no line for non-empty input")
        };
        assert!(is_directive_or_blank_or_comment(&line));
    }
}
