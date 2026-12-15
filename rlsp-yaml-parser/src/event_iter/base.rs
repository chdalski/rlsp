// SPDX-License-Identifier: MIT

use std::collections::VecDeque;

use super::directive_scope::DirectiveScope;
use super::state::{
    CollectionEntry, IterState, MappingPhase, PendingAnchor, PendingTag, StepResult,
};
use crate::error::Error;
use crate::event::{Event, EventMeta, ScalarStyle, make_meta};
use crate::lexer::Lexer;
use crate::lexer::plain::is_reserved_plain_start;
use crate::lines::Line;
use crate::pos::{Pos, Span, line_column_at};
use crate::{EventIter, zero_span};

/// Whether an empty node, or a node, takes the pending Inline properties (see
/// `take_node_meta`).
#[derive(Clone, Copy)]
pub enum InlineProperties {
    Taken,
    Left,
}

impl<'input> EventIter<'input> {
    /// True when a node property is waiting for its node: pending, or displaced
    /// into a collection slot by a property that followed it (`&y !!str`).
    pub(crate) const fn has_pending_properties(&self) -> bool {
        self.pending_anchor.is_some()
            || self.pending_tag.is_some()
            || self.pending_collection_anchor.is_some()
            || self.pending_collection_tag.is_some()
    }

    /// True when the open document has something that the next line could
    /// end: its `---` marker, a node, or the properties of one.  A bare
    /// document without any of them was opened by the very line the step is
    /// looking at, so that line cannot end it.
    pub(crate) const fn open_document_can_end(&self) -> bool {
        self.document_is_explicit || self.document_has_node || self.has_pending_properties()
    }

    /// Take the properties of the node that is about to be emitted (YAML 1.2.2
    /// §6.9, production [96]).
    ///
    /// Every node takes the ones displaced into the collection slots by a
    /// property that followed them (`a: &y !!str` followed by a value) as well
    /// as the pending ones, or they would stay behind and land on a later,
    /// unrelated node.  `inline` says whether it also takes the pending Inline
    /// ones: a node that is not followed by a key takes all; an empty node
    /// before a key leaves them to that key (`&anchor c: 3`).
    pub(crate) fn take_node_meta(
        &mut self,
        inline: InlineProperties,
    ) -> Option<Box<EventMeta<'input>>> {
        // Most nodes have no property: nothing is pending and no slot is set,
        // so there is nothing to take and no meta to build.
        if self.pending_collection_anchor.is_none()
            && self.pending_collection_anchor_loc.is_none()
            && self.pending_anchor.is_none()
            && self.pending_collection_tag.is_none()
            && self.pending_collection_tag_loc.is_none()
            && self.pending_tag.is_none()
        {
            return None;
        }
        let takes_inline = matches!(inline, InlineProperties::Taken);
        // Both sources are always emptied, so a node given two anchors (invalid
        // input that earlier checks let through) cannot leave one behind for the
        // next node; the displaced one, which came first, wins.
        let slot_anchor = self.pending_collection_anchor.take();
        let slot_anchor_loc = self.pending_collection_anchor_loc.take();
        let own_anchor = (takes_inline
            || matches!(self.pending_anchor, Some(PendingAnchor::Standalone(..))))
        .then(|| self.pending_anchor.take())
        .flatten();
        let anchor = slot_anchor.or_else(|| own_anchor.map(PendingAnchor::name));
        let anchor_loc = slot_anchor_loc.or_else(|| own_anchor.map(PendingAnchor::loc));
        let slot_tag = self.pending_collection_tag.take();
        let slot_tag_loc = self.pending_collection_tag_loc.take();
        let own_tag = (takes_inline
            || matches!(self.pending_tag, Some(PendingTag::Standalone(..))))
        .then(|| self.pending_tag.take())
        .flatten();
        let tag_loc = slot_tag_loc.or_else(|| own_tag.as_ref().map(PendingTag::loc));
        let tag = slot_tag.or_else(|| own_tag.map(PendingTag::into_cow));
        make_meta(anchor, anchor_loc, tag, tag_loc)
    }

    /// Take the properties of the block mapping that a key line opens: the ones
    /// displaced into the collection slots and a standalone property line above
    /// the key (`&node\n&k key: v`, `!t &a\n!zz [y]: v`).  The inline properties
    /// of the key line stay pending, for the key.
    pub(crate) fn take_block_mapping_meta(&mut self) -> Option<Box<EventMeta<'input>>> {
        let (anchor, anchor_loc) = if let Some(name) = self.pending_collection_anchor.take() {
            (Some(name), self.pending_collection_anchor_loc.take())
        } else if matches!(self.pending_anchor, Some(PendingAnchor::Standalone(..))) {
            let loc = self.pending_anchor.map(PendingAnchor::loc);
            let name = self.pending_anchor.take().map(PendingAnchor::name);
            (name, loc)
        } else {
            (None, None)
        };
        let (tag, tag_loc) = if let Some(tag) = self.pending_collection_tag.take() {
            (Some(tag), self.pending_collection_tag_loc.take())
        } else if matches!(self.pending_tag, Some(PendingTag::Standalone(..))) {
            let pending = self.pending_tag.take();
            let loc = pending.as_ref().map(PendingTag::loc);
            (pending.map(PendingTag::into_cow), loc)
        } else {
            (None, None)
        };
        make_meta(anchor, anchor_loc, tag, tag_loc)
    }

    /// Emit an empty plain scalar at `pos` that takes the pending properties
    /// (see `take_node_meta`).
    pub(crate) fn emit_empty_scalar(&mut self, pos: Pos, inline: InlineProperties) {
        let meta = self.take_node_meta(inline);
        self.queue.push_back((
            Event::Scalar {
                value: std::borrow::Cow::Borrowed(""),
                style: ScalarStyle::Plain,
                meta,
            },
            zero_span(pos),
        ));
    }
}

impl<'input> EventIter<'input> {
    pub(crate) fn new(input: &'input str) -> Self {
        Self {
            lexer: Lexer::new(input),
            input,
            state: IterState::BeforeStream,
            queue: VecDeque::new(),
            pending_error: None,
            coll_stack: Vec::new(),
            pending_anchor: None,
            pending_tag: None,
            pending_collection_anchor: None,
            pending_collection_anchor_loc: None,
            pending_collection_tag: None,
            pending_collection_tag_loc: None,
            directive_scope: DirectiveScope::default(),
            root_node_emitted: false,
            document_has_node: true,
            document_is_explicit: false,
            property_origin_indent: None,
        }
    }

    /// An iterator whose lexer remembers no plain scalar line, to compare its
    /// events with those of [`Self::new`].
    #[cfg(test)]
    pub(crate) fn new_without_remembered_lines(input: &'input str) -> Self {
        let mut iter = Self::new(input);
        iter.lexer.remember_nothing();
        iter
    }

    /// Push close events for all collections whose indent is `>= threshold`,
    /// from innermost to outermost.
    ///
    /// After each close, if the new top of the stack is a mapping in Value
    /// phase, flips it to Key phase — the closed collection was that
    /// mapping's value.
    pub(crate) fn close_collections_at_or_above(&mut self, threshold: usize, pos: Pos) {
        let had_collections = !self.coll_stack.is_empty();
        while let Some(&top) = self.coll_stack.last() {
            if top.indent() >= threshold {
                self.coll_stack.pop();
                let ev = match top {
                    CollectionEntry::Sequence(_, _) => {
                        // If a standalone tag or anchor was set for a sequence item but
                        // no scalar followed before the sequence closed, emit a null
                        // scalar now (e.g. `- !!str` at end of document).
                        if self.has_pending_properties() {
                            self.emit_empty_scalar(pos, InlineProperties::Taken);
                        }
                        Event::SequenceEnd
                    }
                    CollectionEntry::Mapping(
                        _,
                        MappingPhase::Value | MappingPhase::AfterExplicitKey,
                        _,
                    ) => {
                        // Mapping closed (dedent or document boundary) while
                        // waiting for a value — emit empty value scalar first
                        // (consumes any pending anchor/tag that was on a
                        // standalone property line).
                        self.emit_empty_scalar(pos, InlineProperties::Taken);
                        Event::MappingEnd
                    }
                    CollectionEntry::Mapping(_, MappingPhase::ExplicitKey, _) => {
                        // An explicit key (`? anchor`, `? inline-scalar`) was
                        // consumed but neither its key scalar nor its value scalar
                        // was emitted before the mapping closed (dedent or
                        // document boundary), emit both empty scalars now so the
                        // mapping is well-formed.
                        self.emit_empty_scalar(pos, InlineProperties::Taken);
                        self.emit_empty_scalar(pos, InlineProperties::Taken);
                        Event::MappingEnd
                    }
                    CollectionEntry::Mapping(_, MappingPhase::Key, _) => Event::MappingEnd,
                };
                self.queue.push_back((ev, zero_span(pos)));
                // After closing a collection, update the parent:
                // - Mapping in Value phase: transition to Key (closed collection
                //   was the value).
                // - Mapping in ExplicitKey phase: transition to AfterExplicitKey
                //   (closed collection was the key).
                // - Sequence: mark current item as completed.
                match self.coll_stack.last_mut() {
                    Some(CollectionEntry::Mapping(_, phase, has_had_value)) => {
                        if phase.awaits_value() {
                            *phase = MappingPhase::Key;
                        } else if *phase == MappingPhase::ExplicitKey {
                            // The closed collection was the key of this mapping
                            // (e.g. `? {a: b}\n: val` or `?\n- a\n: val`).
                            *phase = MappingPhase::AfterExplicitKey;
                            *has_had_value = true;
                        }
                    }
                    Some(CollectionEntry::Sequence(_, has_had_item)) => {
                        *has_had_item = true;
                    }
                    None => {}
                }
            } else {
                break;
            }
        }
        // Closing the last open collection completes the root node, whatever
        // column it started at: an indented root collection ends where a line
        // dedents out of it, and further content is a second root node.
        if had_collections && self.coll_stack.is_empty() {
            self.root_node_emitted = true;
        }
    }

    /// Give the node properties that are still pending at a document boundary
    /// to an empty root node: a property line before `---` or `...` is the
    /// whole root node of the document it ends (YAML 1.2.2 [96]
    /// `c-ns-properties` on an empty node, [105] `e-scalar`), and belongs to
    /// that document, never to the next one.
    pub(crate) fn emit_root_properties_as_empty_scalar(&mut self, pos: Pos) {
        if self.has_pending_properties() {
            self.emit_empty_scalar(pos, InlineProperties::Taken);
        }
        self.clear_pending_properties();
    }

    /// Forget the node properties that are still pending at a document
    /// boundary: they belong to the document it ends and never to the next one.
    pub(crate) fn clear_pending_properties(&mut self) {
        self.pending_anchor = None;
        self.pending_tag = None;
        self.pending_collection_anchor = None;
        self.pending_collection_anchor_loc = None;
        self.pending_collection_tag = None;
        self.pending_collection_tag_loc = None;
        self.property_origin_indent = None;
    }

    /// Push close events for all open collections (document-end).
    ///
    /// Every collection has an indent `>= 0`, so this is the dedent close with
    /// the lowest threshold: the same empty-value and parent-phase handling
    /// applies at a document boundary and at a dedent.
    pub(crate) fn close_all_collections(&mut self, pos: Pos) {
        self.close_collections_at_or_above(0, pos);
    }

    /// Try to consume a scalar from the current lexer position.
    ///
    /// `parent_indent` — the indent of the innermost open block collection, or
    /// `None` at the document root.  A plain or quoted scalar continues over
    /// lines indented past it; a block scalar collects the lines indented past
    /// it (any line at the root).
    ///
    /// Consumes `self.pending_anchor` and attaches it to the emitted scalar.
    pub(crate) fn try_consume_scalar(
        &mut self,
        parent_indent: Option<usize>,
    ) -> Result<Option<(Event<'input>, Span)>, Error> {
        // A line that starts with a reserved indicator (`k: ,`, `- @a`) is an
        // error: no plain scalar starts with it, and no other node either.
        let first_byte = if let Some(line) = self.lexer.peek_next_line() {
            let trimmed = line.content.trim_start_matches([' ', '\t']);
            if let Some(ch) = trimmed.chars().next()
                && is_reserved_plain_start(ch)
            {
                let leading = &line.content[..line.content.len() - trimmed.len()];
                return Err(Error::syntax(
                    crate::pos::advance_within_line(line.pos, leading),
                    format!("'{ch}' cannot start a plain scalar (YAML 1.2 §7.3.3 [126])"),
                ));
            }
            trimmed.as_bytes().first().copied()
        } else {
            None
        };

        match first_byte {
            Some(b'|') => {
                let Some(result) = self.lexer.try_consume_literal_block_scalar(parent_indent)
                else {
                    return Ok(None);
                };
                let (value, chomp, span) = result?;
                let meta = self.take_node_meta(InlineProperties::Taken);
                Ok(Some((
                    Event::Scalar {
                        value,
                        style: ScalarStyle::Literal(chomp),
                        meta,
                    },
                    span,
                )))
            }
            Some(b'>') => {
                let Some(result) = self.lexer.try_consume_folded_block_scalar(parent_indent) else {
                    return Ok(None);
                };
                let (value, chomp, span) = result?;
                let meta = self.take_node_meta(InlineProperties::Taken);
                Ok(Some((
                    Event::Scalar {
                        value,
                        style: ScalarStyle::Folded(chomp),
                        meta,
                    },
                    span,
                )))
            }
            Some(b'\'') => {
                let Some((value, span)) = self.lexer.try_consume_single_quoted(parent_indent)?
                else {
                    return Ok(None);
                };
                self.take_block_quoted_tail()?;
                let meta = self.take_node_meta(InlineProperties::Taken);
                Ok(Some((
                    Event::Scalar {
                        value,
                        style: ScalarStyle::SingleQuoted,
                        meta,
                    },
                    span,
                )))
            }
            Some(b'"') => {
                // Inside a block collection the continuation-line indentation is
                // validated (YAML 1.2 §7.3.1); the root has no enclosing block.
                let Some((value, span)) = self.lexer.try_consume_double_quoted(parent_indent)?
                else {
                    return Ok(None);
                };
                self.take_block_quoted_tail()?;
                let meta = self.take_node_meta(InlineProperties::Taken);
                Ok(Some((
                    Event::Scalar {
                        value,
                        style: ScalarStyle::DoubleQuoted,
                        meta,
                    },
                    span,
                )))
            }
            // EOF, blank line, or any byte that is not a block/quoted indicator
            // — attempt plain scalar.
            _ => {
                let Some((value, span)) = self.lexer.try_consume_plain_scalar(parent_indent) else {
                    return Ok(None);
                };
                // Check for invalid content in the suffix (e.g. NUL or mid-stream
                // BOM that stopped the scanner but is not valid at this position).
                if let Some(e) = self.lexer.plain_scalar_suffix_error.take() {
                    return Err(e);
                }
                let meta = self.take_node_meta(InlineProperties::Taken);
                Ok(Some((
                    Event::Scalar {
                        value,
                        style: ScalarStyle::Plain,
                        meta,
                    },
                    span,
                )))
            }
        }
    }

    /// Drain any pending trailing comment from the lexer into the event queue.
    ///
    /// Called after emitting the node an end-of-line comment belongs to
    /// (e.g. `foo # comment`): it pushes the comment to `self.queue` as
    /// `Event::Comment`.  The lexer validated the comment and applied
    /// `MAX_COMMENT_LEN` when it stored it, as it does for standalone comment
    /// lines.
    pub(crate) fn drain_trailing_comment(&mut self) {
        if let Some((text, span)) = self.lexer.trailing_comment.take() {
            self.queue.push_back((Event::Comment { text }, span));
        }
    }

    /// Queue the comment, if any, in the rest of a line that follows a node
    /// or an indicator whose node is not on this line (`k: # c`, `- # c`,
    /// `&a # c`).
    ///
    /// `suffix` is the text after the node or indicator and `suffix_start` is
    /// the position of its first character.  Returns the error for a comment
    /// that is too long or holds a non-printable character.
    pub(crate) fn queue_suffix_comment(
        &mut self,
        suffix: &'input str,
        suffix_start: Pos,
    ) -> Result<(), Error> {
        if let Some((text, span)) = self.lexer.comment_in_suffix(suffix, suffix_start)? {
            self.queue.push_back((Event::Comment { text }, span));
        }
        Ok(())
    }

    /// Check the content after the closing quote of a quoted scalar in block
    /// context and keep its comment for [`Self::drain_trailing_comment`].
    ///
    /// The only valid trailing content is optional whitespace followed by an
    /// optional comment, with mandatory whitespace before the `#`.
    fn take_block_quoted_tail(&mut self) -> Result<(), Error> {
        let Some(Line {
            content: tail,
            pos: tail_pos,
            ..
        }) = self.lexer.pending_multiline_tail.take()
        else {
            return Ok(());
        };
        let first_non_ws = tail.trim_start_matches([' ', '\t']);
        if first_non_ws.is_empty() {
            return Ok(());
        }
        if !first_non_ws.starts_with('#') {
            // The error stands at the first character of the content, past
            // the white space after the closing quote.
            let white_space = tail.strip_suffix(first_non_ws).unwrap_or_default();
            return Err(Error::syntax(
                crate::pos::advance_within_line(tail_pos, white_space),
                "unexpected content after quoted scalar".into(),
            ));
        }
        if first_non_ws.len() == tail.len() {
            // `#` immediately after the closing quote is not a comment.
            return Err(Error::syntax(
                tail_pos,
                "comment requires at least one space before '#'".into(),
            ));
        }
        self.lexer.trailing_comment = self.lexer.comment_in_suffix(tail, tail_pos)?;
        Ok(())
    }

    /// Returns the indent above which a line can no longer belong to the
    /// innermost open block collection because its current node is complete.
    ///
    /// - Sequence whose current item is complete: content indented past the
    ///   `-` can only be a new node, and an item holds exactly one.
    /// - Mapping in `Key` phase that already had a value: the previous value is
    ///   complete.  Deeper content is valid only as explicit-key content.
    /// - Mapping in `AfterExplicitKey` phase: an explicit key's value starts at
    ///   its `:` indicator, never on a more indented line.
    /// - Mapping in `ExplicitKey` phase: none.  The key's node is still ahead,
    ///   and it may sit on a more indented line.
    ///
    /// Plain-scalar continuation lines are consumed with the scalar, so a line
    /// that reaches the dispatcher past this indent is stray content.
    pub(crate) fn finished_node_indent(&self) -> Option<usize> {
        match self.coll_stack.last() {
            Some(
                &(CollectionEntry::Sequence(col, true)
                | CollectionEntry::Mapping(col, MappingPhase::Key, true)
                | CollectionEntry::Mapping(col, MappingPhase::AfterExplicitKey, _)),
            ) => Some(col),
            _ => None,
        }
    }

    /// The byte column of `byte_offset` within its line of the input: the
    /// bytes between the previous line break (LF or a bare CR) and the offset.
    pub(in crate::event_iter) fn column_at(&self, byte_offset: usize) -> usize {
        let before = self.input.get(..byte_offset).unwrap_or("");
        before.len()
            - before
                .rfind(['\n', '\r'])
                .map_or(0, |line_break| line_break + 1)
    }

    /// Returns the minimum column at which a standalone block-node property
    /// (anchor or tag on its own line) is valid in the current context.
    ///
    /// - Mapping in Value phase at indent `n`: the value node must be at col > n.
    /// - Sequence at indent `n`: item content must be at col > n.
    /// - Mapping in Key or `ExplicitKey` phase at indent `n`: a key, or the
    ///   content of a bare `?`, at col `n` is valid.
    /// - Root (empty stack): any column is valid.
    pub(crate) fn min_standalone_property_indent(&self) -> usize {
        match self.coll_stack.last() {
            Some(
                CollectionEntry::Mapping(
                    n,
                    MappingPhase::Value | MappingPhase::AfterExplicitKey,
                    _,
                )
                | CollectionEntry::Sequence(n, _),
            ) => n + 1,
            Some(CollectionEntry::Mapping(n, MappingPhase::Key | MappingPhase::ExplicitKey, _)) => {
                *n
            }
            None => 0,
        }
    }
}

impl<'input> EventIter<'input> {
    /// Give a document without a node its empty node.
    ///
    /// Every event passes here on its way out.  A document that ends without
    /// a node event is completed by the empty node (YAML 1.2.2 [208]
    /// `l-explicit-document`, [106] `e-node`): the `DocumentEnd` goes back to
    /// the front of the queue, and an empty plain scalar at its start comes
    /// out first.
    fn with_empty_root(&mut self, event: (Event<'input>, Span)) -> (Event<'input>, Span) {
        // Once the document has its node, only the start of the next document
        // changes anything here.
        if self.document_has_node && !matches!(event.0, Event::DocumentStart { .. }) {
            return event;
        }
        match event.0 {
            Event::DocumentStart { explicit, .. } => {
                self.document_has_node = false;
                self.document_is_explicit = explicit;
            }
            Event::Scalar { .. }
            | Event::Alias { .. }
            | Event::SequenceStart { .. }
            | Event::MappingStart { .. } => self.document_has_node = true,
            Event::DocumentEnd { .. } if !self.document_has_node => {
                self.document_has_node = true;
                let at = event.1.start;
                self.queue.push_front(event);
                return (
                    Event::Scalar {
                        value: std::borrow::Cow::Borrowed(""),
                        style: ScalarStyle::Plain,
                        meta: None,
                    },
                    Span { start: at, end: at },
                );
            }
            Event::DocumentEnd { .. }
            | Event::StreamStart
            | Event::StreamEnd
            | Event::SequenceEnd
            | Event::MappingEnd
            | Event::Comment { .. } => {}
        }
        event
    }
}

impl<'input> Iterator for EventIter<'input> {
    type Item = Result<(Event<'input>, Span), Error>;

    fn next(&mut self) -> Option<Self::Item> {
        // Iterative dispatch — avoids unbounded recursion on large bare docs.
        loop {
            // Drain the event queue first.
            if let Some(event) = self.queue.pop_front() {
                return Some(Ok(self.with_empty_root(event)));
            }
            // The queue is empty: the held error comes next, and ends the stream.
            if let Some(mut error) = self.pending_error.take() {
                // The one exit of every error.  Its line and column are the
                // ones of its byte offset in the text, so they count a byte
                // order mark, which the columns the parser works with do not.
                // An offset that is no position in the text keeps the line
                // and column its site gave.
                if let Some((line, column)) = line_column_at(self.input, error.pos.byte_offset) {
                    error.pos.line = line;
                    error.pos.column = column;
                }
                return Some(Err(error));
            }

            let step = match self.state {
                IterState::BeforeStream => {
                    self.state = IterState::BetweenDocs;
                    return Some(Ok((Event::StreamStart, zero_span(Pos::ORIGIN))));
                }
                IterState::BetweenDocs => self.step_between_docs(),
                IterState::InDocument => self.step_in_document(),
                IterState::Done => return None,
            };

            match step {
                StepResult::Continue => {}
                StepResult::Yield(Ok(event)) => return Some(Ok(self.with_empty_root(event))),
                // An error ends the stream, but the events queued before it
                // come first: it is held until the queue is drained.
                StepResult::Yield(Err(error)) => {
                    self.pending_error = Some(error);
                    self.state = IterState::Done;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::EventIter;

    fn scalar_style(input: &'static str) -> Option<ScalarStyle> {
        let mut iter = EventIter::new(input);
        // Skip StreamStart, DocumentStart
        loop {
            match iter.next()? {
                Ok((Event::Scalar { style, .. }, _)) => return Some(style),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    }

    // -----------------------------------------------------------------------
    // Group A — First-byte dispatch (core pin)
    // -----------------------------------------------------------------------

    #[test]
    fn dispatch_pipe_literal_block() {
        assert!(matches!(
            scalar_style("|\n  a\n"),
            Some(ScalarStyle::Literal(_))
        ));
    }

    #[test]
    fn dispatch_gt_folded_block() {
        assert!(matches!(
            scalar_style(">\n  a\n"),
            Some(ScalarStyle::Folded(_))
        ));
    }

    #[test]
    fn dispatch_single_quote() {
        assert!(matches!(
            scalar_style("'a'\n"),
            Some(ScalarStyle::SingleQuoted)
        ));
    }

    #[test]
    fn dispatch_double_quote() {
        assert!(matches!(
            scalar_style("\"a\"\n"),
            Some(ScalarStyle::DoubleQuoted)
        ));
    }

    #[test]
    fn dispatch_plain_word() {
        assert!(matches!(scalar_style("a\n"), Some(ScalarStyle::Plain)));
    }

    #[test]
    fn dispatch_at_eof_returns_none() {
        let mut iter = EventIter::new("");
        // At bare EOF, try_consume_scalar must not error and must return None.
        let result = iter.try_consume_scalar(None);
        assert!(matches!(result, Ok(None)));
    }

    #[test]
    fn dispatch_blank_line_returns_none() {
        let mut iter = EventIter::new("\n");
        iter.state = IterState::InDocument;
        let result = iter.try_consume_scalar(None);
        assert!(matches!(result, Ok(None)));
    }

    // -----------------------------------------------------------------------
    // Group C — Leading-whitespace handling (trim before dispatch)
    // -----------------------------------------------------------------------

    #[test]
    fn leading_spaces_before_pipe_dispatches_literal() {
        assert!(matches!(
            scalar_style("  |\n    a\n"),
            Some(ScalarStyle::Literal(_))
        ));
    }

    #[test]
    fn leading_spaces_before_gt_dispatches_folded() {
        assert!(matches!(
            scalar_style("  >\n    a\n"),
            Some(ScalarStyle::Folded(_))
        ));
    }

    #[test]
    fn leading_tab_before_word_is_rejected_by_yaml_spec() {
        // YAML 1.2 §6.1 forbids tabs as indentation.  The parser returns an
        // error before reaching the scalar dispatcher — confirmed behaviour.
        let events: Vec<_> = EventIter::new("\ta\n").collect();
        assert!(
            events.iter().any(Result::is_err),
            "tab-indented input must produce a parse error per YAML 1.2 §6.1"
        );
    }

    // -----------------------------------------------------------------------
    // Group D — Malformed indicator falls through to Ok(None), not retry
    // -----------------------------------------------------------------------

    #[test]
    fn malformed_literal_indicator_no_retry_as_plain() {
        // `|` with no body at parent_indent=0; the literal scanner may return
        // None or Err. Either way the result must NOT be a Plain scalar — the
        // dispatcher must not retry.
        let mut iter = EventIter::new("|\n");
        iter.state = IterState::InDocument;
        let result = iter.try_consume_scalar(None);
        if let Ok(Some((Event::Scalar { style, .. }, _))) = result {
            assert!(
                !matches!(style, ScalarStyle::Plain),
                "dispatcher must not fall back to plain after dispatching to literal"
            );
        }
    }
}
