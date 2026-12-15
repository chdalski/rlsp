// SPDX-License-Identifier: MIT

//! Block-mapping handlers.
//!
//! Contains `peek_mapping_entry`, `consume_mapping_entry`,
//! `handle_mapping_entry`, `advance_mapping_to_value`, `advance_mapping_to_key`,
//! `tick_mapping_phase_after_scalar`, `is_value_indicator_line`, and
//! `consume_explicit_value_line`.

use crate::error::Error;
use crate::event::{CollectionStyle, Event, ScalarStyle};
use crate::event_iter::base::InlineProperties;
use crate::event_iter::line_mapping::{
    find_value_indicator_offset, is_implicit_mapping_line, is_tab_indented_block_indicator,
    starts_block_collection, starts_with_explicit_key_indicator, starts_with_value_indicator,
};
use crate::event_iter::state::{
    CollectionEntry, ConsumedMapping, IterState, MappingPhase, PendingAnchor, PendingTag,
    StepResult,
};
use crate::limits::MAX_COLLECTION_DEPTH;
use crate::lines::Line;
use crate::pos::{Pos, Span};
use crate::{EventIter, zero_span};

/// Whether `c` may stand before the `:` of a value-indicator line without
/// being part of the node.
///
/// Spaces always may.  A tab may only on the rest of a physical line: after
/// the key before it, the tab is separation (YAML 1.2.2 [66]
/// `s-separate-in-line`, which [154] and [155] allow after an implicit key
/// before the `:` of [194] `c-l-block-map-implicit-value`), as in `[x]\t: 2`.
/// At the start of a physical line a tab is never indentation (§6.1), so
/// there it is not.
const fn indicator_indent_char(c: char, synthetic: bool) -> bool {
    c == ' ' || (synthetic && c == '\t')
}

/// Whose `:` a value-indicator line starts with.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::event_iter) enum ColonOwner {
    /// The `:` of an implicit key that is an alias or a flow collection: its
    /// value cannot start a block collection on the `:` line ([194]).
    ImplicitKey,
    /// The `:` of a `?` key (or one without a key): its value is
    /// `s-l+block-indented` ([191]), which allows a compact collection.
    ExplicitKey,
}

/// The error for a block collection that starts on the line of a `:` of an
/// implicit key, reported at the start of the value.
fn inline_block_collection_error(pos: Pos) -> Error {
    Error::syntax(
        pos,
        "block node cannot appear as inline value; use a new line or a flow node".into(),
    )
}

impl<'input> EventIter<'input> {
    /// Check whether the next available line looks like an implicit mapping
    /// key: a non-empty line whose plain-scalar content is followed by `: `
    /// (colon + space) or `:\n` (colon at end-of-line) or `:\t`.
    ///
    /// Also recognises the explicit key indicator `? ` at the start of a line.
    ///
    /// Returns `(key_indent, key_pos)` on success, where `key_indent` is the
    /// document column of the first character of the key (or `?` indicator),
    /// and `key_pos` is its absolute [`Pos`].
    pub(in crate::event_iter) fn peek_mapping_entry(&self) -> Option<(usize, Pos)> {
        let line = self.lexer.peek_next_line()?;
        // A value the lexer scanned as one plain scalar line holds no value
        // indicator and starts with no `?`.
        if self.lexer.plain_line_len(line.content).is_some() {
            return None;
        }
        let key_indent = line.indent;

        let leading_spaces = line.content.len() - line.content.trim_start_matches(' ').len();
        let trimmed = &line.content[leading_spaces..];

        if trimmed.is_empty() {
            return None;
        }

        let key_pos = Pos {
            byte_offset: line.pos.byte_offset + leading_spaces,
            line: line.pos.line,
            column: line.pos.column + leading_spaces,
        };

        // Explicit key indicator: `? ` or `?` at EOL.
        if starts_with_explicit_key_indicator(trimmed) {
            return Some((key_indent, key_pos));
        }

        // Implicit key: line contains `: ` or ends with `:`.
        // We scan the plain-scalar portion of the line for the value indicator.
        if is_implicit_mapping_line(trimmed) {
            return Some((key_indent, key_pos));
        }

        None
    }

    /// Consume the current mapping-entry line.
    ///
    /// Handles both forms:
    /// - **Explicit key** (`? key`): consume the `?` indicator line, extract
    ///   any inline key content and prepend a synthetic line for it.
    /// - **Implicit key** (`key: value`): split the line at the `: ` / `:\n`
    ///   boundary.  Return the key as a pre-extracted slice so the caller can
    ///   emit it as a `Scalar` event directly (bypassing the plain-scalar
    ///   continuation logic).  Prepend the value portion (if non-empty) as a
    ///   synthetic line.
    ///
    /// A comment that takes the place of the content after `?` or `key:` is
    /// read with `Lexer::comment_in_suffix()` (YAML 1.2.2 [77] `s-b-comment`)
    /// and left in `trailing_comment` for the caller to drain after the key's
    /// event; one that is too long or non-printable is
    /// `ConsumedMapping::CommentError` after a bare `?`, and the `value_error`
    /// of `ConsumedMapping::ImplicitKey` after `key:`, so the key's event
    /// comes first.
    ///
    /// Returns a `ConsumedMapping` describing what was found.
    #[expect(
        clippy::too_many_lines,
        reason = "match-on-event-type; splitting would obscure flow"
    )]
    pub(in crate::event_iter) fn consume_mapping_entry(
        &mut self,
        key_indent: usize,
    ) -> ConsumedMapping<'input> {
        // SAFETY: caller verified via peek_mapping_entry — the line exists.
        let Some(line) = self.lexer.peek_next_line() else {
            unreachable!("consume_mapping_entry called without a pending line")
        };

        // Extract all data from the borrowed line before any mutable lexer calls.
        // `content` is `'input`-lived (borrows the original input string, not
        // the lexer's internal buffer), so it remains valid after consume_line().
        let content: &'input str = line.content;
        let line_pos = line.pos;
        let line_break_type = line.break_type;

        let leading_spaces = content.len() - content.trim_start_matches(' ').len();
        let trimmed = &content[leading_spaces..];

        // --- Explicit key: `? ` or `?` at EOL ---
        //
        // The explicit key indicator is `?` followed by whitespace or end of
        // line (YAML 1.2 §8.2.2).  A `?` followed by a non-whitespace character
        // (e.g. `?foo: val`) is NOT an explicit key — `?foo` is an implicit key
        // that starts with `?`, just like `?foo: val` being a mapping entry where
        // the key is the plain scalar `?foo`.  This check must mirror the
        // predicate peek_mapping_entry uses, to keep consume and peek consistent.
        if let Some(after_q) = trimmed.strip_prefix('?') {
            let is_explicit_key = starts_with_explicit_key_indicator(trimmed);
            if is_explicit_key {
                let inline = after_q.trim_start_matches([' ', '\t']);
                // A trailing comment (`# ...`) is not key content — treat as
                // if nothing followed the `?` indicator.
                let has_inline_content = !inline.is_empty() && !inline.starts_with('#');

                // Offset from line start to inline key content.
                let spaces_after_q = after_q.len() - inline.len();
                let total_offset = leading_spaces + 1 + spaces_after_q;
                let inline_pos = Pos {
                    byte_offset: line_pos.byte_offset + total_offset,
                    line: line_pos.line,
                    column: line_pos.column + total_offset,
                };

                self.lexer.consume_line();
                if has_inline_content {
                    self.lexer.prepend_inline_line(Line::rest_of_line(
                        inline,
                        inline_pos,
                        key_indent + 1 + spaces_after_q,
                        line_break_type,
                    ));
                } else {
                    match self.lexer.comment_in_suffix(inline, inline_pos) {
                        Ok(comment) => self.lexer.trailing_comment = comment,
                        Err(e) => return ConsumedMapping::CommentError(e),
                    }
                }
                return ConsumedMapping::ExplicitKey;
            }
        }

        // --- Implicit key: `key: value` or `key:` ---
        // Find the `: ` (or `:\t` or `:\n` or `:` at EOL) boundary.
        // SAFETY: peek_mapping_entry already confirmed this line is a mapping
        // entry, so find_value_indicator_offset will return Some.
        let Some(colon_offset) = find_value_indicator_offset(trimmed) else {
            unreachable!("consume_mapping_entry: implicit key line has no value indicator")
        };

        // Key span: starts at the first non-space character.
        let key_start_pos = Pos {
            byte_offset: line_pos.byte_offset + leading_spaces,
            line: line_pos.line,
            column: line_pos.column + leading_spaces,
        };

        // YAML 1.2 §8.2.2: implicit block keys are limited to 1024 Unicode
        // characters. Count chars in trimmed[..colon_offset] (includes quotes
        // for quoted keys). The key is wrong as a whole: the error stands at
        // its first character.
        let key_chars = trimmed[..colon_offset].chars().count();
        if key_chars > 1024 {
            self.lexer.consume_line();
            return ConsumedMapping::ImplicitKeyTooLongError { pos: key_start_pos };
        }

        let key_content = trimmed[..colon_offset].trim_end_matches([' ', '\t']);
        let after_colon = &trimmed[colon_offset + 1..]; // skip ':'
        let value_content = after_colon.trim_start_matches([' ', '\t']);

        let key_end_pos = crate::pos::advance_within_line(key_start_pos, key_content);
        let key_span = Span::from_pos(key_start_pos, key_end_pos);

        // Compute position of value content (after `: ` / `:\t`).
        let spaces_after_colon = after_colon.len() - value_content.len();
        let value_byte_offset_in_trimmed = colon_offset + 1 + spaces_after_colon;
        // `colon_offset` is a byte offset into `trimmed`; key text can contain
        // multi-byte UTF-8, so the column counts `key_chars`, not bytes.
        let value_col_in_trimmed = key_chars + 1 + spaces_after_colon;
        let value_col = key_indent + value_col_in_trimmed;
        let value_pos = Pos {
            byte_offset: line_pos.byte_offset + leading_spaces + value_byte_offset_in_trimmed,
            line: line_pos.line,
            column: line_pos.column + leading_spaces + value_col_in_trimmed,
        };

        // Detect whether the key is a quoted scalar.  `key_content` already
        // has its outer whitespace stripped; if it starts with `'` or `"` the
        // key is quoted and must be decoded rather than emitted as Plain.
        let key_is_quoted = matches!(key_content.as_bytes().first(), Some(b'"' | b'\''));

        // Consume the physical line, then (if inline value content exists)
        // prepend one synthetic line for the value.  The key is returned
        // directly in the ConsumedMapping variant — not via a synthetic line —
        // so that the caller can push a Scalar event without routing through
        // try_consume_plain_scalar (which would incorrectly treat the value
        // synthetic line as a plain-scalar continuation).
        self.lexer.consume_line();

        // If the key is quoted, decode it now using the lexer's existing
        // quoted-scalar methods.  We prepend a synthetic line containing only
        // the key text (including the surrounding quote characters) so the
        // method can parse it normally, then discard the synthetic line.
        //
        // libfyaml (fy-parse.c, fy_attach_comments_if_any / token scanner):
        // all scalar tokens — quoted or plain — flow through the same token
        // queue; the *scanner* decodes the scalar at the token level before
        // the parser ever sees it.  We replicate that by decoding quoted keys
        // here, at the point where we know the key is quoted.
        let (decoded_key, key_style) = if key_is_quoted {
            self.lexer.prepend_inline_line(Line::rest_of_line(
                key_content,
                key_start_pos,
                leading_spaces,
                line_break_type,
            ));

            if key_content.starts_with('\'') {
                match self.lexer.try_consume_single_quoted(None) {
                    Ok(Some((value, _))) => (value, ScalarStyle::SingleQuoted),
                    Ok(None) => {
                        return ConsumedMapping::QuotedKeyError(
                            key_start_pos,
                            "single-quoted key could not be parsed".into(),
                        );
                    }
                    Err(e) => {
                        return ConsumedMapping::QuotedKeyError(e.pos, e.message);
                    }
                }
            } else {
                match self.lexer.try_consume_double_quoted(None) {
                    Ok(Some((value, _))) => (value, ScalarStyle::DoubleQuoted),
                    Ok(None) => {
                        return ConsumedMapping::QuotedKeyError(
                            key_start_pos,
                            "double-quoted key could not be parsed".into(),
                        );
                    }
                    Err(e) => {
                        return ConsumedMapping::QuotedKeyError(e.pos, e.message);
                    }
                }
            }
        } else {
            (std::borrow::Cow::Borrowed(key_content), ScalarStyle::Plain)
        };
        // Content between the closing quote and the `:` (`'k' x: v`) is a second
        // node in the key.
        if key_is_quoted && let Some(tail) = self.lexer.pending_multiline_tail.take() {
            // The error stands at the first character of that content, past
            // the white space after the closing quote.
            let content = tail.content.trim_start_matches([' ', '\t']);
            let white_space = tail.content.strip_suffix(content).unwrap_or_default();
            return ConsumedMapping::QuotedKeyError(
                crate::pos::advance_within_line(tail.pos, white_space),
                "unexpected content after quoted scalar".into(),
            );
        }

        if !value_content.is_empty() && !value_content.starts_with('#') {
            // A block collection cannot start on the line of the `:`: its first
            // line follows a line break ([200]).  Where the text is a mapping
            // entry (`a: b: c`, `a: [x]: 2`), a sequence entry (`a: - b`) or an
            // explicit key (`a: ? b`), report it at the start of the value.
            // A value the lexer scans as one plain scalar line is none of
            // these, and the lexer remembers its length for the next steps.
            if !self.lexer.scan_plain_line(value_content) && starts_block_collection(value_content)
            {
                return ConsumedMapping::ImplicitKey {
                    key_value: decoded_key,
                    key_style,
                    key_span,
                    value_error: Some(inline_block_collection_error(value_pos)),
                };
            }

            self.lexer.prepend_inline_line(Line::rest_of_line(
                value_content,
                value_pos,
                value_col,
                line_break_type,
            ));
        } else {
            match self.lexer.comment_in_suffix(value_content, value_pos) {
                Ok(comment) => self.lexer.trailing_comment = comment,
                Err(e) => {
                    return ConsumedMapping::ImplicitKey {
                        key_value: decoded_key,
                        key_style,
                        key_span,
                        value_error: Some(e),
                    };
                }
            }
        }

        ConsumedMapping::ImplicitKey {
            key_value: decoded_key,
            key_style,
            key_span,
            value_error: None,
        }
    }

    /// After emitting a key scalar, flip the innermost mapping to `Value` phase
    /// (`AfterExplicitKey` when the mapping was in `ExplicitKey` phase: the key
    /// is the content of a `?`).
    ///
    /// **Call-site invariant:** the top of `coll_stack` must be a
    /// `CollectionEntry::Mapping`.  This function is only called from
    /// mapping-emission paths (`handle_mapping_entry`, explicit-key handling)
    /// where the caller has already verified that a mapping is the active
    /// collection.  Do **not** call this after emitting a scalar that may be a
    /// sequence item — use `tick_mapping_phase_after_scalar` instead, which
    /// stops at a Sequence entry and handles the ambiguity correctly.
    pub(in crate::event_iter) fn advance_mapping_to_value(&mut self) {
        debug_assert!(
            matches!(self.coll_stack.last(), Some(CollectionEntry::Mapping(..))),
            "advance_mapping_to_value called but top of coll_stack is not a Mapping"
        );
        if let Some(CollectionEntry::Mapping(_, phase, has_had_value)) = self.coll_stack.last_mut()
        {
            *phase = if *phase == MappingPhase::ExplicitKey {
                MappingPhase::AfterExplicitKey
            } else {
                MappingPhase::Value
            };
            *has_had_value = true;
        }
    }

    /// After emitting a value scalar/collection, flip the innermost mapping
    /// back to `Key` phase.
    ///
    /// **Call-site invariant:** the top of `coll_stack` must be a
    /// `CollectionEntry::Mapping`.  This function is only called from
    /// mapping-emission paths where the caller has already verified that a
    /// mapping is the active collection.  Do **not** call this after emitting a
    /// scalar that may be a sequence item — use `tick_mapping_phase_after_scalar`
    /// instead.
    pub(in crate::event_iter) fn advance_mapping_to_key(&mut self) {
        debug_assert!(
            matches!(self.coll_stack.last(), Some(CollectionEntry::Mapping(..))),
            "advance_mapping_to_key called but top of coll_stack is not a Mapping"
        );
        if let Some(CollectionEntry::Mapping(_, phase, _)) = self.coll_stack.last_mut() {
            *phase = MappingPhase::Key;
        }
    }

    /// YAML §8.2.1 seq-spaces close: a block sequence opened as a mapping
    /// value in `block-out` context may reside at the *same* column as its
    /// parent key (seq-spaces(n, block-out) = n).  When a new mapping key
    /// appears at column `n`, such a same-indent sequence must be closed —
    /// the standard `close_collections_at_or_above(n+1)` does not reach it
    /// because its indent is exactly `n`, not `>= n+1`.
    ///
    /// Closes the sequence only when the collection immediately beneath it
    /// (the next item down the stack) is a Mapping at the same indent —
    /// either as a value (seq-spaces rule) or as an explicit key's content
    /// (bare `?` with a block sequence key).  Returns `true` when it queued
    /// the `SequenceEnd`.
    fn close_seq_spaces_sequence(&mut self, key_indent: usize, pos: Pos) -> bool {
        let Some(&CollectionEntry::Sequence(seq_col, _)) = self.coll_stack.last() else {
            return false;
        };
        let parent_is_seq_spaces_mapping = seq_col == key_indent
            && self.coll_stack.iter().rev().nth(1).is_some_and(
                |e| matches!(e, CollectionEntry::Mapping(col, _, _) if *col == key_indent),
            );
        if !parent_is_seq_spaces_mapping {
            return false;
        }
        // A property line of the last item (`- !!str`) with nothing after it is
        // that item's empty node (YAML 1.2.2 [96] `c-ns-properties` before an
        // empty `s-l+block-node`), not the key that closes the sequence.  Those
        // are the standalone ones and the ones a property of the key displaced
        // into the collection slots (`- !` followed by `&a :`); the inline
        // properties wait for that key.
        if matches!(self.pending_tag, Some(PendingTag::Standalone(..)))
            || matches!(self.pending_anchor, Some(PendingAnchor::Standalone(..)))
            || self.pending_collection_tag.is_some()
            || self.pending_collection_anchor.is_some()
        {
            self.emit_empty_scalar(pos, InlineProperties::Left);
        }
        self.coll_stack.pop();
        self.queue.push_back((Event::SequenceEnd, zero_span(pos)));
        // If the parent mapping is in ExplicitKey phase, the sequence was the
        // KEY (e.g. `?\n- a\n: value`).  Advance to AfterExplicitKey phase.
        // Otherwise the sequence was the VALUE (seq-spaces rule) — advance
        // from Value to Key phase.
        if let Some(CollectionEntry::Mapping(_, phase, has_had_value)) = self.coll_stack.last_mut()
        {
            if *phase == MappingPhase::ExplicitKey {
                *phase = MappingPhase::AfterExplicitKey;
                *has_had_value = true;
            } else {
                *phase = MappingPhase::Key;
            }
        }
        true
    }

    /// True when the mapping open at `key_indent` still lacks a node that the
    /// next key at that indent ends: the value of its last key, or the content
    /// of a bare `?`.
    pub(in crate::event_iter) fn mapping_lacks_node_before_key(&self, key_indent: usize) -> bool {
        matches!(
            self.coll_stack.last(),
            Some(&CollectionEntry::Mapping(col, phase, _))
                if col == key_indent && phase != MappingPhase::Key
        )
    }

    /// True when the innermost open collection is the mapping at `col` and a
    /// `?` of it is open: its node is not complete yet.
    pub(in crate::event_iter) fn explicit_key_open_at(&self, col: usize) -> bool {
        matches!(
            self.coll_stack.last(),
            Some(&CollectionEntry::Mapping(map_col, MappingPhase::ExplicitKey, _)) if map_col == col
        )
    }

    /// Settle the open collections for an implicit key at `key_indent` that
    /// starts with an alias or a flow collection, the way `handle_mapping_entry`
    /// does for a plain key: close a seq-spaces sequence, and give a key that
    /// is still missing its content or its value an empty scalar.
    ///
    /// Queues the events this needs.  Returns `true` when no block mapping is
    /// open at `key_indent`, so the caller opens one; `false` when the key is
    /// the next entry of the mapping that is.  Repeating the call after it
    /// queued events changes nothing, so a caller may return `Continue` and
    /// call it again.
    pub(in crate::event_iter) fn settle_before_key(&mut self, key_indent: usize, pos: Pos) -> bool {
        self.close_seq_spaces_sequence(key_indent, pos);
        let mapping_phase = match self.coll_stack.last() {
            Some(&CollectionEntry::Mapping(col, phase, _)) if col == key_indent => phase,
            _ => return true,
        };
        if mapping_phase == MappingPhase::ExplicitKey {
            self.emit_empty_scalar(self.lexer.current_pos(), InlineProperties::Left);
            self.advance_mapping_to_value();
        }
        if matches!(
            self.coll_stack.last(),
            Some(CollectionEntry::Mapping(
                _,
                MappingPhase::Value | MappingPhase::AfterExplicitKey,
                _
            ))
        ) {
            self.emit_empty_scalar(self.lexer.current_pos(), InlineProperties::Left);
            self.advance_mapping_to_key();
        }
        false
    }

    /// Handle a block-mapping key entry.
    ///
    /// A `?` puts the mapping that holds it into [`MappingPhase::ExplicitKey`]
    /// (YAML 1.2.2 [190]); the key's node completes the key
    /// ([`MappingPhase::AfterExplicitKey`]), and a `:` line at the column of the
    /// mapping is then the value of that key ([189], [191]), also when the key
    /// is a mapping with `:` entries of its own.  A key line, or a dedent, that
    /// comes first gives the key an empty node.
    #[expect(
        clippy::too_many_lines,
        reason = "match-on-event-type; splitting would obscure flow"
    )]
    pub(in crate::event_iter) fn handle_mapping_entry(
        &mut self,
        key_indent: usize,
        key_pos: Pos,
    ) -> StepResult<'input> {
        let cur_pos = self.lexer.current_pos();

        // When an anchor or tag appeared inline on the physical line before
        // the key content (e.g. `&anchor key: value`), the key is prepended
        // as a synthetic line at the property's column (e.g. column 8).
        // All indent-relative decisions below must use the PHYSICAL line's
        // indent (column 0 in that example), not the synthetic line's column.
        let effective_key_indent = self.property_origin_indent.unwrap_or(key_indent);

        self.close_collections_at_or_above(effective_key_indent.saturating_add(1), cur_pos);
        if !self.queue.is_empty() {
            return StepResult::Continue;
        }

        if self.close_seq_spaces_sequence(effective_key_indent, cur_pos) {
            return StepResult::Continue;
        }

        let is_in_mapping_at_this_indent = self.coll_stack.last().is_some_and(
            |top| matches!(top, CollectionEntry::Mapping(col, _, _) if *col == effective_key_indent),
        );

        if !is_in_mapping_at_this_indent {
            // A mapping entry at `effective_key_indent` cannot be opened when:
            //
            // 1. The top of the stack is a block sequence at the same indent —
            //    this would nest a mapping inside the sequence without a `- `
            //    prefix (BD7L pattern).
            //
            // 2. The top of the stack is a block mapping in Key phase at a
            //    lesser indent that has already had at least one entry — this
            //    would open a nested mapping when no current key exists for it
            //    to be the value of (EW3V, DMG6, N4JP, U44R patterns: wrong
            //    indentation).  A mapping in `ExplicitKey` phase is not in Key
            //    phase: its key's node is still ahead, so a mapping nested
            //    deeper is that key (`a: 1`, `?`, `  b: 2`, V9D5 explicit-key
            //    content).  The `has_had_value` flag also suppresses the check
            //    for fresh mappings.
            //    Also skip when a value-indicator line (`: value`) is next
            //    because it is the content of an explicit key that opens a
            //    mapping with an empty key (`? : v`), or when a pending tag
            //    or anchor is present (tags prepend synthetic inlines at
            //    their column — 74H7).
            match self.coll_stack.last() {
                Some(&CollectionEntry::Sequence(seq_col, _)) if seq_col == effective_key_indent => {
                    self.state = IterState::Done;
                    return StepResult::Yield(Err(Error::syntax(
                        key_pos,
                        "invalid mapping entry at block sequence indent level: expected '- '"
                            .into(),
                    )));
                }
                Some(&CollectionEntry::Mapping(map_col, MappingPhase::Key, true))
                    if map_col < effective_key_indent
                        && self.pending_tag.is_none()
                        && self.pending_anchor.is_none()
                        && !self.is_value_indicator_line() =>
                {
                    self.state = IterState::Done;
                    return StepResult::Yield(Err(Error::syntax(
                        key_pos,
                        "wrong indentation: mapping key is more indented than the enclosing mapping".into(),
                    )));
                }
                _ => {}
            }
            // When the next line is a value indicator (`: value`) and an
            // enclosing mapping waits for the `:` of its explicit key, the
            // line is the value for THAT mapping — not the start of a new
            // nested mapping.  Under `Value` the `:` is consumed, so such a
            // line is an entry of its own (`x:\n  : v`).
            if self.is_value_indicator_line()
                && let Some(&CollectionEntry::Mapping(val_col, MappingPhase::AfterExplicitKey, _)) =
                    self.coll_stack.last()
                && val_col <= effective_key_indent
            {
                return self.explicit_value_step(val_col, ColonOwner::ExplicitKey);
            }
            if self.collection_depth() >= MAX_COLLECTION_DEPTH {
                self.state = IterState::Done;
                return StepResult::Yield(Err(Error::syntax(
                    key_pos,
                    "collection nesting depth exceeds limit".into(),
                )));
            }
            // Mark the parent sequence (if any) as having started an item.
            if let Some(CollectionEntry::Sequence(_, current_item_started)) =
                self.coll_stack.last_mut()
            {
                *current_item_started = true;
            }
            // Note: property_origin_indent is NOT consumed here.  It remains set
            // so the next call (which processes the synthetic key line at the
            // synthetic column) can again compute effective_key_indent = origin
            // indent and recognize the already-open mapping.  It will be cleared
            // in the "continuing existing mapping" branch below.
            self.coll_stack.push(CollectionEntry::Mapping(
                effective_key_indent,
                MappingPhase::Key,
                false,
            ));
            // Consume pending anchor/tag for the mapping.
            //
            // Two cases:
            // 1. Standalone property on its own line (`&a\nkey: v`) — stored in
            //    `pending_anchor`/`pending_tag` as `Standalone`.
            // 2. Standalone collection property displaced by an inline key
            //    property (`&node\n&k key: v`) — the standalone is saved to
            //    `pending_collection_anchor`/`pending_collection_tag` while the
            //    inline property is stored in `pending_anchor`/`pending_tag`.
            //
            // Inline properties (`&a key: v`) annotate the key scalar, not the
            // mapping (YAML test suite 9KAX).  The pending anchor/tag stays on
            // `self.pending_anchor`/`self.pending_tag` and is consumed by
            // `consume_mapping_entry` when it emits the key scalar.
            let meta = self.take_block_mapping_meta();
            self.queue.push_back((
                Event::MappingStart {
                    style: CollectionStyle::Block,
                    meta,
                },
                zero_span(key_pos),
            ));
            return StepResult::Continue;
        }

        // Continuing an existing mapping.
        // Only treat a bare `:` line as an explicit value indicator when the
        // mapping is waiting for the `:` of an explicit `?` key (its node is
        // complete, possibly a collection that was closed) OR when a `?` is open
        // and its node has not started (`?\n: value`, the key is empty).
        // In Key phase without a preceding explicit key, a leading `:` belongs to
        // an implicit empty-key entry (e.g. `: value`) and must fall through to
        // `consume_mapping_entry`.
        let is_in_value_phase = self.coll_stack.last().is_some_and(|top| {
            matches!(top, CollectionEntry::Mapping(col, MappingPhase::AfterExplicitKey, _) if *col == effective_key_indent)
        });
        let has_explicit_key_open = self.explicit_key_open_at(effective_key_indent);
        // A `:` after properties on the same physical line (`&zz : v`) is the
        // `:` of an entry of its own, whose key is empty and has those
        // properties; only a line that starts with the `:` is the value
        // indicator of the explicit key.
        let value_line_follows_properties = self.property_origin_indent.is_some();
        if (is_in_value_phase || has_explicit_key_open)
            && !value_line_follows_properties
            && self.is_value_indicator_line()
        {
            // When a `?` is open, the `:` arrives after a bare `?` with no inline
            // key content and no block collection key (e.g. `?\n: value`).  Emit
            // an empty key scalar and advance to AfterExplicitKey phase before
            // processing the value indicator.
            //
            // Also handle the case where a pending inline tag/anchor (not
            // standalone) appeared before the `:` indicator — those properties
            // belong to the empty key scalar.
            if has_explicit_key_open {
                self.emit_empty_scalar(self.lexer.current_pos(), InlineProperties::Taken);
                self.advance_mapping_to_value();
                return StepResult::Continue;
            }
            // Check for tab-indented block structure after explicit value marker.
            // `: TAB -`, `: TAB ?`, or `: TAB key:` are invalid because the tab
            // makes the following block-structure-forming content block-indented
            // via a tab, which is forbidden (YAML 1.2 §6.1).
            if let Some(line) = self.lexer.peek_next_line() {
                let after_spaces = line.content.trim_start_matches(' ');
                if let Some(after_colon) = after_spaces.strip_prefix(':')
                    && !after_colon.is_empty()
                {
                    let value = after_colon.trim_start_matches([' ', '\t']);
                    let separator = &after_colon[..after_colon.len() - value.len()];
                    if let Some(tab) = separator.find('\t')
                        && is_tab_indented_block_indicator(value)
                    {
                        // The first tab between the `:` and the value.
                        let err_pos = line.pos_at(line.content.len() - after_colon.len() + tab);
                        self.state = IterState::Done;
                        self.lexer.consume_line();
                        return StepResult::Yield(Err(Error::syntax(
                            err_pos,
                            "tab character is not valid block indentation".into(),
                        )));
                    }
                }
            }
            return self.explicit_value_step(key_indent, ColonOwner::ExplicitKey);
        }

        // When a `?` is open (no node of its key arrived), a new key entry means
        // the explicit key had no value.  Emit the empty key scalar (consuming any
        // pending anchor/tag from the inline property that was part of the key
        // content) and advance to AfterExplicitKey phase.  The next iteration will
        // detect that phase + new key and emit the empty value scalar.
        if has_explicit_key_open {
            self.emit_empty_scalar(self.lexer.current_pos(), InlineProperties::Left);
            self.advance_mapping_to_value();
            return StepResult::Continue;
        }

        // If the mapping is in Value phase and the next line is another key
        // (not a `: value` line), the previous key had no value — emit empty.
        if self.coll_stack.last().is_some_and(|top| {
            matches!(top, CollectionEntry::Mapping(col, MappingPhase::Value | MappingPhase::AfterExplicitKey, _) if *col == effective_key_indent)
        }) {
            self.emit_empty_scalar(self.lexer.current_pos(), InlineProperties::Left);
            self.advance_mapping_to_key();
            return StepResult::Continue;
        }

        // Check for tab-indented block structure after explicit key marker.
        // `? TAB -`, `? TAB ?`, or `? TAB key:` are invalid because the tab
        // makes the following block-structure-forming content block-indented
        // via a tab, which is forbidden (YAML 1.2 §6.1).
        if let Some(line) = self.lexer.peek_next_line() {
            let after_spaces = line.content.trim_start_matches(' ');
            if let Some(after_q) = after_spaces.strip_prefix('?')
                && !after_q.is_empty()
            {
                let inline = after_q.trim_start_matches([' ', '\t']);
                let separator = &after_q[..after_q.len() - inline.len()];
                if let Some(tab) = separator.find('\t')
                    && is_tab_indented_block_indicator(inline)
                {
                    // The first tab between the `?` and the key.
                    let err_pos = line.pos_at(line.content.len() - after_q.len() + tab);
                    self.state = IterState::Done;
                    self.lexer.consume_line();
                    return StepResult::Yield(Err(Error::syntax(
                        err_pos,
                        "tab character is not valid block indentation".into(),
                    )));
                }
            }
        }
        // Normal key line: consume and emit key scalar.
        // property_origin_indent has served its purpose (selecting effective
        // indent for the mapping-open and for subsequent continues).  Clear it
        // so it does not affect unrelated subsequent entries.
        self.property_origin_indent = None;
        let consumed = self.consume_mapping_entry(key_indent);
        match consumed {
            ConsumedMapping::ExplicitKey => {
                // The mapping at `effective_key_indent` is the top of the stack
                // and in Key phase here: the branches above gave every other
                // phase its turn.  The phase also lets the sequence handler
                // allow a block sequence key at the same indent as the mapping
                // (`?\n- a`, `? - a`).
                if let Some(CollectionEntry::Mapping(_, phase, _)) = self.coll_stack.last_mut() {
                    *phase = MappingPhase::ExplicitKey;
                }
                // A comment after a bare `?` (`? # c`).
                self.drain_trailing_comment();
            }
            ConsumedMapping::ImplicitKey {
                key_value,
                key_style,
                key_span,
                value_error,
            } => {
                let meta = self.take_node_meta(InlineProperties::Taken);
                self.queue.push_back((
                    Event::Scalar {
                        value: key_value,
                        style: key_style,
                        meta,
                    },
                    key_span,
                ));
                self.advance_mapping_to_value();
                // The key is complete: its event stands before an error in
                // the rest of its line.
                if let Some(error) = value_error {
                    self.state = IterState::Done;
                    return StepResult::Yield(Err(error));
                }
                // A comment after a key without a value on its line (`k: # c`).
                self.drain_trailing_comment();
            }
            ConsumedMapping::CommentError(e) => {
                self.state = IterState::Done;
                return StepResult::Yield(Err(e));
            }
            ConsumedMapping::QuotedKeyError(pos, message) => {
                self.state = IterState::Done;
                return StepResult::Yield(Err(Error::syntax(pos, message)));
            }
            ConsumedMapping::ImplicitKeyTooLongError { pos } => {
                self.state = IterState::Done;
                return StepResult::Yield(Err(Error::syntax(
                    pos,
                    "implicit block key exceeds 1024 Unicode characters (YAML 1.2 §8.2.2)".into(),
                )));
            }
        }
        StepResult::Continue
    }

    /// True when the next line is a bare value indicator (`: ` or `:`
    /// followed by space/EOL), used for the explicit-key form.
    pub(in crate::event_iter) fn is_value_indicator_line(&self) -> bool {
        let Some(line) = self.lexer.peek_next_line() else {
            return false;
        };
        let synthetic = self.lexer.is_next_line_synthetic();
        let trimmed = line
            .content
            .trim_start_matches(|c| indicator_indent_char(c, synthetic));
        starts_with_value_indicator(trimmed)
    }

    /// Consume the `:` of the key just emitted when it stands on the key's own
    /// line.  An alias or flow-collection key leaves its mapping in `Value`
    /// phase with that `:` still ahead, as the synthetic tail line; consuming
    /// it now keeps `Value` meaning "the `:` is consumed", so a later `:` line
    /// is an entry of its own.  The caller guarantees the tail is on the key's
    /// own line (an alias or flow key that had no `:` after it does not call
    /// this); the flow handler reports a tail that is no indicator (`[x]:2`)
    /// before it, so none reaches this function.
    pub(in crate::event_iter) fn consume_own_key_indicator(&mut self) -> StepResult<'input> {
        let Some(&CollectionEntry::Mapping(map_col, MappingPhase::Value, _)) =
            self.coll_stack.last()
        else {
            return StepResult::Continue;
        };
        if self.is_value_indicator_line() {
            self.explicit_value_step(map_col, ColonOwner::ImplicitKey)
        } else {
            StepResult::Continue
        }
    }

    /// Consume a `: value` line and turn a failure into the step's result.
    fn explicit_value_step(&mut self, key_indent: usize, owner: ColonOwner) -> StepResult<'input> {
        match self.consume_explicit_value_line(key_indent, owner) {
            Ok(()) => StepResult::Continue,
            Err(e) => {
                self.state = IterState::Done;
                StepResult::Yield(Err(e))
            }
        }
    }

    /// Consume a `: value` line (explicit value indicator).
    ///
    /// If there is inline content after `: `, prepend a synthetic line for it
    /// so the next iteration emits it as the value scalar.
    ///
    /// A comment after a bare `:` is queued as an `Event::Comment`; it is an
    /// error when it is too long or holds a non-printable character.
    ///
    /// The inline text after the `:` of an implicit key may not start a block
    /// collection (`[a]: - b`, `*a : k: v`); it is an error at the start of
    /// the value, found before the line is consumed.
    pub(in crate::event_iter) fn consume_explicit_value_line(
        &mut self,
        key_indent: usize,
        owner: ColonOwner,
    ) -> Result<(), Error> {
        // SAFETY: caller checked is_value_indicator_line() — the line exists.
        let Some(line) = self.lexer.peek_next_line() else {
            unreachable!("consume_explicit_value_line called without a pending line")
        };

        // Extract all data from the borrowed line before any mutable lexer calls.
        let content: &'input str = line.content;
        let line_pos = line.pos;
        let line_break_type = line.break_type;

        let synthetic = self.lexer.is_next_line_synthetic();
        let leading_spaces = content.len()
            - content
                .trim_start_matches(|c| indicator_indent_char(c, synthetic))
                .len();
        let trimmed = &content[leading_spaces..];

        // Advance past `:` and any whitespace.
        let after_colon = &trimmed[1..]; // skip ':'
        let value_content = after_colon.trim_start_matches([' ', '\t']);
        let spaces_after_colon = after_colon.len() - value_content.len();
        let total_offset = leading_spaces + 1 + spaces_after_colon;
        let value_pos = Pos {
            byte_offset: line_pos.byte_offset + total_offset,
            line: line_pos.line,
            column: line_pos.column + total_offset,
        };
        // A comment-only value (e.g. `: # lala`) is not a real inline value.
        let had_value_inline = !value_content.is_empty() && !value_content.starts_with('#');

        if had_value_inline
            && owner == ColonOwner::ImplicitKey
            && starts_block_collection(value_content)
        {
            return Err(inline_block_collection_error(value_pos));
        }

        // The `:` indicator arrived: the explicit key's value may now follow.
        if let Some(CollectionEntry::Mapping(_, phase @ MappingPhase::AfterExplicitKey, _)) =
            self.coll_stack.last_mut()
        {
            *phase = MappingPhase::Value;
        }

        self.lexer.consume_line();
        if had_value_inline {
            self.lexer.prepend_inline_line(Line::rest_of_line(
                value_content,
                value_pos,
                key_indent + 1 + spaces_after_colon,
                line_break_type,
            ));
        } else {
            // `:` with no real value content (either bare or comment-only):
            // advance to Value phase — the next line may be a block node (the
            // actual value), or if the next line is another key at the same
            // indent, the main loop emits an empty scalar at that point (see
            // the Value-phase empty-scalar guard).
            self.advance_mapping_to_value();
            self.queue_suffix_comment(value_content, value_pos)?;
        }
        Ok(())
    }

    /// Tick the key/value phase of the innermost open mapping after emitting a
    /// scalar event.
    ///
    /// - If the mapping was in `Key` phase, it flips to `Value`.
    /// - If the mapping was in `ExplicitKey` phase, the scalar IS the explicit
    ///   key and the mapping flips to `AfterExplicitKey`.
    /// - If the mapping was in `Value` phase (or there is no open mapping), it
    ///   flips back to `Key`.
    pub(in crate::event_iter) fn tick_mapping_phase_after_scalar(&mut self) {
        // Find the innermost mapping entry on the stack.
        for entry in self.coll_stack.iter_mut().rev() {
            if let CollectionEntry::Mapping(_, phase, has_had_value) = entry {
                *phase = match *phase {
                    MappingPhase::Key => {
                        *has_had_value = true;
                        MappingPhase::Value
                    }
                    MappingPhase::ExplicitKey => {
                        *has_had_value = true;
                        MappingPhase::AfterExplicitKey
                    }
                    MappingPhase::Value | MappingPhase::AfterExplicitKey => MappingPhase::Key,
                };
                return;
            }
            // Sequences between this mapping and the top don't count.
            if let CollectionEntry::Sequence(_, has_had_item) = entry {
                // A scalar here is an item in a sequence, not a mapping value.
                // Mark the sequence as having a completed item.
                *has_had_item = true;
                return;
            }
        }
    }
}
