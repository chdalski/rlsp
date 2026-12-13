// SPDX-License-Identifier: MIT

//! Document-mode stepper.
//!
//! Contains `step_in_document`, the main dispatcher called by `Iterator::next`
//! when the parser is in `IterState::InDocument`.

use super::base::InlineProperties;
use super::directive_scope::DirectiveScope;
use super::line_mapping::{
    inline_contains_mapping_key, is_implicit_key_line, is_tab_indented_block_indicator,
    skip_properties, starts_with_block_sequence_indicator, starts_with_value_indicator,
};
use super::properties::{PropertyContext, scan_anchor_name, scan_tag, separates_property};
use super::state::{
    CollectionEntry, IterState, MappingPhase, PendingAnchor, PendingTag, StepResult,
};
use crate::error::Error;
use crate::event::{CollectionStyle, Event, make_meta};
use crate::pos::{Pos, Span};
use crate::{EventIter, marker_span, zero_span};

impl<'input> EventIter<'input> {
    /// Handle one iteration step in the `InDocument` state.
    #[expect(
        clippy::too_many_lines,
        reason = "match-on-event-type; splitting would obscure flow"
    )]
    pub(in crate::event_iter) fn step_in_document(&mut self) -> StepResult<'input> {
        match self.skip_and_collect_comments_in_doc() {
            Ok(()) => {}
            Err(e) => {
                self.state = IterState::Done;
                return StepResult::Yield(Err(e));
            }
        }
        // If comments were queued, drain them before checking document state.
        if !self.queue.is_empty() {
            return StepResult::Continue;
        }

        // ---- Tab indentation check ----
        //
        // YAML 1.2 §6.1: tabs cannot be used for indentation in block context.
        // Only lines whose VERY FIRST character is `\t` (no leading spaces) are
        // using a tab as the indentation character and must be rejected.
        //
        // Exceptions: `\t[`, `\t{`, `\t]`, `\t}` are allowed because flow
        // collection delimiters can follow tabs (YAML test suite 6CA3, Q5MG).
        // Lines like `  \tx` have SPACES as indentation; the tab is content.
        //
        // The rest of a physical line that the parser handed back after a
        // token (`[x]\t: 2`) is not the start of a line: a tab there is
        // `s-separate-in-line` ([66]) before the `:` or `#` that follows, so
        // the check skips it.
        if let Some(line) = self.lexer.peek_next_line()
            && line.content.starts_with('\t')
            && !self.lexer.is_next_line_synthetic()
        {
            // First char is a tab — check what the first non-tab character
            // is.  Flow collection delimiters are allowed after leading tabs.
            let first_non_tab = line.content.trim_start_matches('\t').chars().next();
            if !matches!(first_non_tab, Some('[' | '{' | ']' | '}')) {
                let err_pos = line.pos;
                self.state = IterState::Done;
                self.lexer.consume_line();
                return StepResult::Yield(Err(Error::syntax(
                    err_pos,
                    "tabs are not allowed as indentation (YAML 1.2 §6.1)".into(),
                )));
            }
        }

        // ---- BOM-in-document-body check ----
        //
        // U+FEFF is valid only at document-prefix positions (YAML 1.2 §5.2 /
        // production [202]).  Inside a document body it is not a printable
        // character (excluded from c-printable [1]) and must be rejected.
        // This check runs before mapping/sequence/flow detection so that a
        // BOM-prefixed line (e.g. `\u{FEFF}key: val`) is not mistakenly parsed
        // as a valid mapping entry.
        //
        // The one BOM that may stand at the start of a line while a document
        // is open is the one before the `---` of the next document ([211]
        // `l-yaml-stream`: a `c-byte-order-mark`, comment lines, and an
        // `l-explicit-document` follow a document without a `...`).  It is
        // stripped, and the step runs again on the line without it.  A bare
        // document that this very line opened is no document to end: the BOM
        // is then a second one in the prefix, which stays an error.
        if self.open_document_can_end() && self.lexer.bom_line_leads_to_directives_end() {
            self.lexer.strip_bom_before_directives_end();
            return StepResult::Continue;
        }
        if let Some(line) = self.lexer.peek_next_line()
            && line.content.starts_with('\u{FEFF}')
        {
            let err_pos = line.pos;
            self.state = IterState::Done;
            self.lexer.consume_line();
            return StepResult::Yield(Err(Error::syntax(
                err_pos,
                "invalid character U+FEFF in document".into(),
            )));
        }

        // ---- Document / stream boundaries ----

        if self.lexer.at_eof() {
            let end = self.lexer.drain_to_end();
            self.close_all_collections(end);
            // If a standalone tag or anchor remains after closing all collections
            // (e.g. a bare `!` tag on its own line with no following node), emit
            // a null scalar so the property is properly attached.
            if self.has_pending_properties() {
                self.emit_empty_scalar(end, InlineProperties::Taken);
            }
            self.queue
                .push_back((Event::DocumentEnd { explicit: false }, zero_span(end)));
            self.queue.push_back((Event::StreamEnd, zero_span(end)));
            self.state = IterState::Done;
            return StepResult::Continue;
        }

        // Cache the trimmed content and first byte of the next line once, so
        // the alias/tag/anchor/flow probes below don't each re-trim.
        // `trimmed` borrows from the original input (`'input` lifetime), so it
        // stays valid across `&mut self` calls that follow.
        let (peeked_indent, trimmed, first_byte, tab_after_indent): (
            usize,
            &'input str,
            Option<u8>,
            bool,
        ) = self
            .lexer
            .peek_next_line()
            .map_or((0, "", None, false), |line| {
                // The tabs after the indentation are white space that separates the
                // node from it (YAML 1.2.2 [69] `s-flow-line-prefix`, [66]
                // `s-separate-in-line`), not part of the node.  A line like `\t[...]`
                // is a tab-indented flow collection (YAML test suite 6CA3, Q5MG),
                // and `  \t!t x` a tagged node; the probes below read the property
                // or alias from `trimmed` and its offset from the length cut off.
                let t: &'input str = line.content.trim_start_matches([' ', '\t']);
                let tab = line.content.trim_start_matches(' ').starts_with('\t');
                (line.indent, t, t.as_bytes().first().copied(), tab)
            });

        // A block collection entry (`- `, `? `, a mapping key) needs its
        // indentation to be spaces: the tab that separates a node from the
        // indentation does not move the collection to its column (YAML 1.2.2
        // [183] `l+block-sequence`, [187] `l+block-mapping`: `s-indent(n+m)`
        // then the entry; §6.1).  Reading the entry as if the tab were not there
        // gave it the wrong column and lost the lines under it.
        if tab_after_indent
            && !self.lexer.is_next_line_synthetic()
            && (is_tab_indented_block_indicator(trimmed)
                || (is_implicit_key_line(trimmed)
                    && !skip_properties(trimmed).starts_with(['[', '{'])))
            && let Some(line) = self.lexer.peek_next_line()
        {
            let err_pos = line.pos;
            self.state = IterState::Done;
            self.lexer.consume_line();
            return StepResult::Yield(Err(Error::syntax(
                err_pos,
                "tabs are not allowed as indentation (YAML 1.2 §6.1)".into(),
            )));
        }

        // Document markers (`---`/`...`) must be at column 0 (YAML 1.2 §9.1).
        // Any line with indent > 0 cannot be a marker — skip the function call.
        if peeked_indent == 0 && self.lexer.is_document_end() {
            let pos = self.lexer.current_pos();
            self.close_all_collections(pos);
            self.emit_root_properties_as_empty_scalar(pos);
            let (marker_pos, _) = self.lexer.consume_marker_line(true);
            if let Some(e) = self.lexer.marker_inline_error.take() {
                self.state = IterState::Done;
                return StepResult::Yield(Err(e));
            }
            // Reset directive scope at the document boundary so directives from
            // this document do not leak into the next one.
            self.directive_scope = DirectiveScope::default();
            self.state = IterState::BetweenDocs;
            self.queue.push_back((
                Event::DocumentEnd { explicit: true },
                marker_span(marker_pos),
            ));
            self.drain_trailing_comment();
            return StepResult::Continue;
        }
        if peeked_indent == 0 && self.lexer.is_directives_end() {
            let pos = self.lexer.current_pos();
            self.close_all_collections(pos);
            self.emit_root_properties_as_empty_scalar(pos);
            let (marker_pos, _) = self.lexer.consume_marker_line(false);
            if let Some(e) = self.lexer.marker_inline_error.take() {
                self.state = IterState::Done;
                return StepResult::Yield(Err(e));
            }
            // A bare `---` inside a document implicitly ends the current document
            // and starts a new one without a preamble.  Reset the directive scope
            // here since consume_preamble_between_docs will not be called for this
            // transition.
            self.directive_scope = DirectiveScope::default();
            self.state = IterState::InDocument;
            self.root_node_emitted = false;
            self.queue.push_back((
                Event::DocumentEnd { explicit: false },
                zero_span(marker_pos),
            ));
            self.queue.push_back((
                Event::DocumentStart {
                    explicit: true,
                    version: None,
                    tag_directives: Vec::new(),
                },
                marker_span(marker_pos),
            ));
            self.drain_trailing_comment();
            return StepResult::Continue;
        }

        // ---- Directive lines (`%YAML`/`%TAG`) inside document body ----
        //
        // YAML 1.2 §9.2: directives can only appear in the preamble (before
        // `---`).  A `%YAML` or `%TAG` line inside a document body, followed
        // by `---`, indicates the author forgot to close the previous document
        // with `...` before writing the next document's preamble.
        //
        // We only fire the error when:
        //   1. The current line starts with `%YAML ` or `%TAG ` (a genuine
        //      YAML directive keyword, not arbitrary content like `%!PS-Adobe`).
        //   2. The following line is a `---` document-start marker.
        //
        // This avoids false positives when `%` appears as content in plain
        // scalars (XLQ9) or inside block scalar bodies (M7A3, W4TN).
        if let Some(line) = self.lexer.peek_next_line() {
            let is_yaml_directive =
                line.content.starts_with("%YAML ") || line.content.starts_with("%TAG ");
            if is_yaml_directive {
                let next_is_doc_start = self.lexer.peek_second_line().is_some_and(|l| {
                    l.content == "---"
                        || l.content.starts_with("--- ")
                        || l.content.starts_with("---\t")
                });
                if next_is_doc_start {
                    let err_pos = line.pos;
                    self.state = IterState::Done;
                    self.lexer.consume_line();
                    return StepResult::Yield(Err(Error::syntax(
                        err_pos,
                        "directive '%' is only valid before the document-start marker '---'".into(),
                    )));
                }
            }
        }

        // ---- Root-node guard ----
        //
        // A YAML document contains exactly one root node.  Once the root has
        // been fully emitted (`root_node_emitted = true`) and the collection
        // stack is empty, any further non-comment, non-blank content is invalid.
        if self.root_node_emitted
            && self.coll_stack.is_empty()
            && let Some(line) = self.lexer.peek_next_line()
        {
            let err_pos = line.pos;
            self.state = IterState::Done;
            self.lexer.consume_line();
            return StepResult::Yield(Err(Error::syntax(
                err_pos,
                "unexpected content after document root node".into(),
            )));
        }

        // ---- Content after a complete node ----
        //
        // A sequence item, mapping value or explicit key holds exactly one
        // node.  Once it is complete, a line indented past its collection can
        // only start a second node, which YAML 1.2 §8.2 does not allow.  This
        // runs before the dispatch so that flow, alias, property and key lines
        // are covered, not just scalars.  Synthetic lines (inline content split
        // off a physical line) belong to the node that line started.
        //
        // A tab is never block indentation, so a tab-led line (only flow
        // delimiters get past the tab check above) has `indent == 0` however
        // far right its content sits; it cannot continue the collection either.
        if let Some(finished_indent) = self.finished_node_indent()
            && let Some(line) = self.lexer.peek_next_line()
            && (line.indent > finished_indent || line.content.starts_with('\t'))
            && !self.lexer.is_next_line_synthetic()
        {
            return self.stray_content_error("unexpected indented content after a complete node");
        }

        // The flow, alias and property arms below return before the dedent and
        // validity code further down runs for scalars.  A line they start at a
        // position where no node may begin gets the same checks first.
        if matches!(first_byte, Some(b'[' | b'{' | b'*' | b'&' | b'!'))
            && !self.coll_stack.is_empty()
            && !self.lexer.is_next_line_synthetic()
            && let Some(step) = self.check_node_line_position(
                // A line with only properties counts as a node: the properties
                // of an implicit key belong on the key's own line.
                is_implicit_key_line(trimmed.trim_start_matches('\t')),
            )
        {
            return step;
        }

        // ---- Byte-prefix dispatch ----
        //
        // Each YAML structural indicator has a unique first non-whitespace byte.
        // Match once on `first_byte` to route directly to the right handler,
        // replacing 10–15 sequential probes per step with a single comparison.
        //
        // Order-sensitive top checks (comment skip, blank-line skip, tab/BOM/
        // EOF/marker, root-node guard) stay above this dispatch unchanged.
        //
        // Arms that resolve the line early-return via `return`.  The `_` arm and
        // any arm whose handler didn't match (e.g. `-x` for dash) fall through
        // to the dedent + block-validity + scalar code below, which handles
        // mapping keys and plain scalars via `find_value_indicator_offset` /
        // `try_consume_scalar`.
        //
        // Invariant: the post-match fallthrough ends in `stray_content_error`
        // when no handler claimed the line.  It sets `Done`, so unrecognised
        // content cannot loop and is never consumed without an event or an error.

        match first_byte {
            // ---- Sequence entry: `- `, `-\t`, or `-\n` (bare dash) ----
            //
            // Delegate to peek_sequence_entry() — it checks the second byte
            // correctly and returns None for `-x` (plain scalar, falls to `_`).
            Some(b'-') => {
                if let Some((dash_indent, dash_pos)) = self.peek_sequence_entry() {
                    return self.handle_sequence_entry(dash_indent, dash_pos);
                }
                // `-x` or `--` (not `---`, already handled above) — not a
                // sequence entry; fall through to dedent + scalar.
            }

            // ---- Flow collection: `[` or `{` starts a flow collection ----
            // Stray closing flow indicators (`]`, `}`) in block context are errors.
            Some(b'[' | b'{') => {
                return self.handle_flow_collection();
            }
            Some(b']' | b'}') => {
                if let Some(line) = self.lexer.peek_next_line() {
                    let err_pos = line.pos;
                    let ch = trimmed.chars().next().unwrap_or(']');
                    self.state = IterState::Done;
                    self.lexer.consume_line();
                    return StepResult::Yield(Err(Error::syntax(
                        err_pos,
                        format!("unexpected '{ch}' outside flow collection"),
                    )));
                }
            }

            // ---- Alias node: `*name` is a complete node ----
            Some(b'*') => {
                if let Some(peek) = self.lexer.peek_next_line() {
                    let content: &'input str = peek.content;
                    let line_pos = peek.pos;
                    let line_indent = peek.indent;
                    let line_break_type = peek.break_type;
                    if let Some(after_star) = trimmed.strip_prefix('*') {
                        let leading = content.len() - trimmed.len();
                        let star_pos = Pos {
                            byte_offset: line_pos.byte_offset + leading,
                            line: line_pos.line,
                            column: line_pos.column + leading,
                        };
                        // YAML 1.2 §7.1: alias nodes cannot have properties (anchor or tag).
                        // An Inline anchor preceding `*alias` is an error — it would annotate
                        // the alias node, which is illegal.  A Standalone anchor can belong
                        // to another node; the check after `settle_before_key` below
                        // reports one that no other node takes.
                        if matches!(self.pending_anchor, Some(PendingAnchor::Inline(..))) {
                            self.state = IterState::Done;
                            return StepResult::Yield(Err(Error::syntax(
                                star_pos,
                                "alias node cannot have an anchor property".into(),
                            )));
                        }
                        match scan_anchor_name(after_star, star_pos) {
                            Err(e) => {
                                self.state = IterState::Done;
                                return StepResult::Yield(Err(e));
                            }
                            Ok(name) => {
                                let name_char_count = name.chars().count();
                                // Build alias span: from `*` through end of name.
                                let alias_end = Pos {
                                    byte_offset: star_pos.byte_offset + 1 + name.len(),
                                    line: star_pos.line,
                                    column: star_pos.column + 1 + name_char_count,
                                };
                                let alias_span = Span::from_pos(star_pos, alias_end);
                                // Compute remaining content after the alias name, before
                                // consuming the line (which would invalidate the borrow).
                                let after_name = &after_star[name.len()..];
                                let remaining: &'input str =
                                    after_name.trim_start_matches([' ', '\t']);
                                let spaces = after_name.len() - remaining.len();
                                let had_remaining = !remaining.is_empty();
                                let rem_byte_offset =
                                    star_pos.byte_offset + 1 + name.len() + spaces;
                                let rem_col = star_pos.column + 1 + name_char_count + spaces;

                                // When the alias is followed by a value indicator (`: ` or `:`
                                // at EOL), it is acting as an implicit mapping key.
                                // This handles `*alias : value` where the alias is the first
                                // key of a block mapping (e.g. 26DV) and where it follows an
                                // entry of one.
                                let is_value_indicator = starts_with_value_indicator(remaining);
                                // After an alias only a comment or the `:` of an implicit
                                // key may follow on the line; anything else would be a
                                // second node.
                                if had_remaining
                                    && !is_value_indicator
                                    && !remaining.starts_with('#')
                                {
                                    self.state = IterState::Done;
                                    return StepResult::Yield(Err(Error::syntax(
                                        Pos {
                                            byte_offset: rem_byte_offset,
                                            line: star_pos.line,
                                            column: rem_col,
                                        },
                                        "unexpected content after alias".into(),
                                    )));
                                }
                                // Settle the preceding entry, then — if no block mapping is
                                // open at this indent yet — open one (consuming any pending
                                // Standalone anchor as the mapping anchor) and let the next
                                // iteration emit the alias as the key.
                                // A tag line at the column of a bare `?` is not inside
                                // the `?` content (YAML 1.2.2 [190]/[185]: the content is
                                // indented past the `?`), so the empty key cannot take it.
                                let tags_empty_explicit_key = is_value_indicator
                                    && self.explicit_key_open_at(line_indent)
                                    && matches!(&self.pending_tag, Some(PendingTag::Standalone(_, span))
                                        if self.column_at(span.start as usize) <= line_indent);
                                let opens_mapping = is_value_indicator
                                    && !tags_empty_explicit_key
                                    && self.settle_before_key(line_indent, star_pos);
                                if !self.queue.is_empty() {
                                    return StepResult::Continue;
                                }
                                // A Standalone tag before a key is taken by the empty
                                // value it follows (`a: !!str\n*y : 1`) or by the mapping
                                // the key opens (`!!map\n*y : 1`); any other tag would
                                // annotate the alias.
                                if matches!(self.pending_tag, Some(PendingTag::Inline(..)))
                                    || (self.pending_tag.is_some() && !opens_mapping)
                                    || tags_empty_explicit_key
                                {
                                    self.state = IterState::Done;
                                    return StepResult::Yield(Err(Error::syntax(
                                        star_pos,
                                        "alias node cannot have a tag property".into(),
                                    )));
                                }
                                // The same holds for an anchor on an earlier line
                                // (YAML 1.2.2 §7.1, [104], [161]): the empty value it
                                // follows has taken it above, or the mapping the key
                                // opens takes it below; one that is still pending would
                                // annotate the alias.
                                if !opens_mapping
                                    && (self.pending_anchor.is_some()
                                        || self.pending_collection_anchor.is_some())
                                {
                                    self.state = IterState::Done;
                                    return StepResult::Yield(Err(Error::syntax(
                                        star_pos,
                                        "alias node cannot have an anchor property".into(),
                                    )));
                                }
                                if opens_mapping {
                                    let (map_anchor, map_anchor_loc) = if matches!(
                                        self.pending_anchor,
                                        Some(PendingAnchor::Standalone(_, _))
                                    ) {
                                        let loc = self.pending_anchor.map(PendingAnchor::loc);
                                        let name =
                                            self.pending_anchor.take().map(PendingAnchor::name);
                                        (name, loc)
                                    } else {
                                        (
                                            self.pending_collection_anchor.take(),
                                            self.pending_collection_anchor_loc.take(),
                                        )
                                    };
                                    let (map_tag, map_tag_loc) = if matches!(
                                        self.pending_tag,
                                        Some(PendingTag::Standalone(..))
                                    ) {
                                        let pt = self.pending_tag.take();
                                        let loc = pt.as_ref().map(PendingTag::loc);
                                        (pt.map(PendingTag::into_cow), loc)
                                    } else {
                                        (
                                            self.pending_collection_tag.take(),
                                            self.pending_collection_tag_loc.take(),
                                        )
                                    };
                                    self.queue.push_back((
                                        Event::MappingStart {
                                            style: CollectionStyle::Block,
                                            meta: make_meta(
                                                map_anchor,
                                                map_anchor_loc,
                                                map_tag,
                                                map_tag_loc,
                                            ),
                                        },
                                        zero_span(star_pos),
                                    ));
                                    self.coll_stack.push(CollectionEntry::Mapping(
                                        line_indent,
                                        MappingPhase::Key,
                                        false,
                                    ));
                                    return StepResult::Continue;
                                }

                                self.lexer.consume_line();
                                if had_remaining {
                                    let rem_pos = Pos {
                                        byte_offset: rem_byte_offset,
                                        line: star_pos.line,
                                        column: rem_col,
                                    };
                                    self.lexer.prepend_inline_line(
                                        crate::lines::Line::rest_of_line(
                                            remaining,
                                            rem_pos,
                                            rem_col,
                                            line_break_type,
                                        ),
                                    );
                                }
                                self.tick_mapping_phase_after_scalar();
                                // An alias outside every collection is the whole root node
                                // (an alias key has opened its mapping above).
                                if self.coll_stack.is_empty() {
                                    self.root_node_emitted = true;
                                }
                                if is_value_indicator {
                                    // The alias is an implicit key: its own `:` follows.
                                    self.queue.push_back((Event::Alias { name }, alias_span));
                                    return self.consume_own_key_indicator();
                                }
                                return StepResult::Yield(Ok((Event::Alias { name }, alias_span)));
                            }
                        }
                    }
                } // end if let Some(peek)
            } // end Some(b'*') arm

            // ---- Tag: `!tag`, `!!tag`, `!<uri>`, or `!` — attach to next node ----
            Some(b'!') => {
                if let Some(peek) = self.lexer.peek_next_line() {
                    let content: &'input str = peek.content;
                    let line_pos = peek.pos;
                    let line_indent = peek.indent;
                    let line_break_type = peek.break_type;
                    {
                        let leading = content.len() - trimmed.len();
                        let bang_pos = Pos {
                            byte_offset: line_pos.byte_offset + leading,
                            line: line_pos.line,
                            column: line_pos.column + leading,
                        };
                        // `tag_start` starts at the `!`; `after_bang` is everything after it.
                        let tag_start: &'input str = &content[leading..];
                        let after_bang: &'input str = &content[leading + 1..];
                        match scan_tag(after_bang, tag_start, bang_pos) {
                            Err(e) => {
                                self.state = IterState::Done;
                                return StepResult::Yield(Err(e));
                            }
                            Ok((tag_slice, advance_past_bang)) => {
                                // Total bytes consumed for the tag token: 1 (`!`) + advance.
                                let tag_token_bytes = 1 + advance_past_bang;
                                let after_tag = &trimmed[tag_token_bytes..];
                                let inline: &'input str = after_tag.trim_start_matches([' ', '\t']);
                                let spaces = after_tag.len() - inline.len();
                                // A trailing comment (`# …`) is not node content.  Treat
                                // the tag as standalone when the only thing following it
                                // is a comment.
                                let had_inline = !inline.is_empty() && !inline.starts_with('#');
                                // A tag is separated from the node's content ([96],
                                // [161]); the scanner ends it at the first character
                                // that cannot be part of it (`!t"x"`, `!foo<bar`).
                                if !separates_property(after_tag, PropertyContext::Block) {
                                    self.state = IterState::Done;
                                    return StepResult::Yield(Err(Error::syntax(
                                        bang_pos,
                                        "tag must be separated from node content by whitespace"
                                            .into(),
                                    )));
                                }
                                let inline_offset =
                                    line_pos.byte_offset + leading + tag_token_bytes + spaces;
                                let inline_col =
                                    line_pos.column + leading + tag_token_bytes + spaces;
                                // Duplicate tags on the same node are an error.
                                // Exception: if the existing tag is collection-level
                                // (Standalone variant, or displaced into the collection
                                // slot by an anchor that followed it: `!t &a`) and the new
                                // tag has inline content that is (or contains) a mapping
                                // key line, they apply to different nodes (collection vs.
                                // key scalar).
                                if self.pending_tag.is_some()
                                    || self.pending_collection_tag.is_some()
                                {
                                    let existing_is_collection_level =
                                        !matches!(self.pending_tag, Some(PendingTag::Inline(..)));
                                    let is_different_node = existing_is_collection_level
                                        && had_inline
                                        && is_implicit_key_line(inline);
                                    if !is_different_node {
                                        self.state = IterState::Done;
                                        return StepResult::Yield(Err(Error::syntax(
                                            bang_pos,
                                            "a node may not have more than one tag".into(),
                                        )));
                                    }
                                }
                                // Resolve tag handle against directive scope at scan time.
                                let resolved_tag =
                                    match self.directive_scope.resolve_tag(tag_slice, bang_pos) {
                                        Ok(t) => t,
                                        Err(e) => {
                                            self.state = IterState::Done;
                                            return StepResult::Yield(Err(e));
                                        }
                                    };
                                // Build the tag span: from `!` through the last byte of the tag token.
                                // All YAML tag characters are ASCII, so column == byte count.
                                #[expect(
                                    clippy::cast_possible_truncation,
                                    reason = "YAML files <= 4 GB; u32 offset is sufficient"
                                )]
                                let tag_span = Span {
                                    start: bang_pos.byte_offset as u32,
                                    end: (bang_pos.byte_offset + tag_token_bytes) as u32,
                                };
                                self.lexer.consume_line();
                                if had_inline {
                                    // `!tag - item` is invalid like `&anchor - item`.
                                    if starts_with_block_sequence_indicator(inline) {
                                        return self.sequence_after_property_error(Pos {
                                            byte_offset: inline_offset,
                                            line: line_pos.line,
                                            column: inline_col,
                                        });
                                    }
                                    // If a standalone tag is already pending (for the
                                    // upcoming collection), save it to the collection slot
                                    // so both properties can be delivered simultaneously.
                                    if matches!(self.pending_tag, Some(PendingTag::Standalone(..)))
                                    {
                                        let displaced = self.pending_tag.take();
                                        self.pending_collection_tag_loc =
                                            displaced.as_ref().map(PendingTag::loc);
                                        self.pending_collection_tag =
                                            displaced.map(PendingTag::into_cow);
                                    }
                                    // A standalone anchor above (`&a` below `!t`) is the
                                    // collection's as well: the inline tag is the key's.
                                    if matches!(
                                        self.pending_anchor,
                                        Some(PendingAnchor::Standalone(..))
                                    ) {
                                        let displaced = self.pending_anchor.take();
                                        self.pending_collection_anchor =
                                            displaced.map(PendingAnchor::name);
                                        self.pending_collection_anchor_loc =
                                            displaced.map(PendingAnchor::loc);
                                    }
                                    self.pending_tag =
                                        Some(PendingTag::Inline(resolved_tag, tag_span));
                                    // Record the original physical line's indent so that
                                    // handle_mapping_entry can open the mapping at the correct
                                    // indent when the key is on a synthetic (offset) line.
                                    // Also set when inline starts a flow collection that may
                                    // be a complex key (e.g. `!!tag [a, b]: value`).
                                    // Cleared by `handle_flow_collection` if not a key.
                                    if self.property_origin_indent.is_none()
                                        && (inline_contains_mapping_key(inline)
                                            || skip_properties(inline).starts_with(['[', '{']))
                                    {
                                        self.property_origin_indent = Some(line_indent);
                                    }
                                    let inline_pos = Pos {
                                        byte_offset: inline_offset,
                                        line: line_pos.line,
                                        column: inline_col,
                                    };
                                    self.lexer.prepend_inline_line(
                                        crate::lines::Line::rest_of_line(
                                            inline,
                                            inline_pos,
                                            inline_col,
                                            line_break_type,
                                        ),
                                    );
                                } else {
                                    // Standalone tag line — applies to whatever node comes next.
                                    // Validate: the tag must be indented enough for this context.
                                    let min = self.min_standalone_property_indent();
                                    if line_indent < min {
                                        self.state = IterState::Done;
                                        return StepResult::Yield(Err(Error::syntax(
                                            bang_pos,
                                            "node property is not indented enough for this context"
                                                .into(),
                                        )));
                                    }
                                    let comment_pos = Pos {
                                        byte_offset: inline_offset,
                                        line: line_pos.line,
                                        column: inline_col,
                                    };
                                    if let Err(e) = self.queue_suffix_comment(inline, comment_pos) {
                                        self.state = IterState::Done;
                                        return StepResult::Yield(Err(e));
                                    }
                                    self.pending_tag =
                                        Some(PendingTag::Standalone(resolved_tag, tag_span));
                                    // Displacement promotion: if an inline anchor is already
                                    // pending (it was `Inline` because this tag followed it on
                                    // the same line), that anchor was for the collection, not for
                                    // a key scalar.  Move it to the collection slot so that the
                                    // mapping/sequence handler can pick up both properties.
                                    //
                                    // Take-and-restore pattern: take the value, match on it,
                                    // and put it back if it does not match the Inline variant —
                                    // avoids a double-borrow while preventing accidental drops.
                                    match self.pending_anchor.take() {
                                        Some(PendingAnchor::Inline(name, loc)) => {
                                            self.pending_collection_anchor = Some(name);
                                            self.pending_collection_anchor_loc = Some(loc);
                                        }
                                        other => self.pending_anchor = other,
                                    }
                                }
                                return StepResult::Continue;
                            }
                        }
                    } // end block
                } // end if let Some(peek)
            } // end Some(b'!') arm

            // ---- Anchor: `&name` — attach to the next node ----
            Some(b'&') => {
                if let Some(peek) = self.lexer.peek_next_line() {
                    let content: &'input str = peek.content;
                    let line_pos = peek.pos;
                    let line_indent = peek.indent;
                    let line_break_type = peek.break_type;
                    {
                        // We only look for `&` at the start of the trimmed line.
                        // Tags (`!`) before `&` are handled in Task 17.
                        //
                        // IMPORTANT for Task 17: when implementing tag-skip, the skip
                        // logic must consume the *full* tag token (all `ns-anchor-char`
                        // bytes after `!`), not just the `!` character alone.  The `!`
                        // character is itself a valid `ns-anchor-char`, so skipping
                        // only `!` and then re-entering anchor detection would silently
                        // include the tag body in the anchor name.  Example: `!tag &a`
                        // — skip must advance past `tag` before looking for `&a`.
                        let after_amp = &trimmed[1..]; // we know first byte is b'&'
                        let leading = content.len() - trimmed.len();
                        let amp_pos = Pos {
                            byte_offset: line_pos.byte_offset + leading,
                            line: line_pos.line,
                            column: line_pos.column + leading,
                        };
                        match scan_anchor_name(after_amp, amp_pos) {
                            Err(e) => {
                                self.state = IterState::Done;
                                return StepResult::Yield(Err(e));
                            }
                            Ok(name) => {
                                // Determine what follows the anchor name on this line,
                                // before consuming the line (borrow ends here).
                                let after_name = &after_amp[name.len()..];
                                // An anchor is separated from the node's content
                                // ([96], [161]): `&a[x]` and `&a\x01 x` are errors.
                                if !separates_property(after_name, PropertyContext::Block) {
                                    self.state = IterState::Done;
                                    return StepResult::Yield(Err(Error::syntax(
                                        amp_pos,
                                        "anchor must be separated from node content by whitespace"
                                            .into(),
                                    )));
                                }
                                let inline: &'input str =
                                    after_name.trim_start_matches([' ', '\t']);
                                let spaces = after_name.len() - inline.len();
                                // A trailing comment (`# …`) is not node content.  Treat
                                // the anchor as standalone when the only thing following it
                                // is a comment — the anchor annotates the next node on the
                                // following line, not the comment.
                                let had_inline = !inline.is_empty() && !inline.starts_with('#');
                                let name_char_count = name.chars().count();
                                // Compute the anchor span: from `&` through the last byte of the name.
                                let anchor_end = Pos {
                                    byte_offset: amp_pos.byte_offset + 1 + name.len(),
                                    line: amp_pos.line,
                                    column: amp_pos.column + 1 + name_char_count,
                                };
                                let anchor_span = Span::from_pos(amp_pos, anchor_end);
                                let inline_offset =
                                    line_pos.byte_offset + leading + 1 + name.len() + spaces;
                                let inline_col =
                                    line_pos.column + leading + 1 + name_char_count + spaces;
                                // Duplicate anchors on the same node are an error.
                                //
                                // Case 1: existing anchor is inline (Inline variant) and no
                                // collection tag is pending — both this and the existing anchor
                                // are for the same item-level node.
                                //
                                // Case 2: existing anchor is standalone (Standalone variant) or
                                // sits in the collection slot (`&a !t`, whose tag is standalone)
                                // and the new anchor has inline content that is NOT a collection
                                // opener ([, {) or a mapping key — both anchors apply to the
                                // same node.
                                let amp_pos2 = amp_pos;
                                let has_standalone_tag =
                                    matches!(self.pending_tag, Some(PendingTag::Standalone(..)));
                                let is_duplicate = if matches!(
                                    self.pending_anchor,
                                    Some(PendingAnchor::Inline(..))
                                ) && !has_standalone_tag
                                {
                                    true
                                } else if (matches!(
                                    self.pending_anchor,
                                    Some(PendingAnchor::Standalone(..))
                                ) || self.pending_collection_anchor.is_some())
                                    && had_inline
                                {
                                    // The existing anchor is collection-level, but the new anchor
                                    // has inline content.  If that content is a key line (a plain,
                                    // quoted, alias or flow-collection key, with or without
                                    // properties of its own), the new anchor is for the key and the
                                    // existing anchor is for the mapping — different nodes, no error.
                                    // Anything else (a plain scalar, a flow collection or an alias
                                    // that is no key, a block scalar header, properties alone) is
                                    // the node of the older anchor too, and one anchor would be lost.
                                    !is_implicit_key_line(inline)
                                } else {
                                    // Two anchor lines in a row (`&y` then `&k`, also with a
                                    // tag line between) annotate the same node: the next
                                    // node's content has not come yet to separate them.
                                    !had_inline
                                        && (matches!(
                                            self.pending_anchor,
                                            Some(PendingAnchor::Standalone(..))
                                        ) || self.pending_collection_anchor.is_some())
                                };
                                if is_duplicate {
                                    self.state = IterState::Done;
                                    return StepResult::Yield(Err(Error::syntax(
                                        amp_pos2,
                                        "a node may not have more than one anchor".into(),
                                    )));
                                }
                                self.lexer.consume_line();
                                if had_inline {
                                    // `&anchor - item` is invalid: [200] ends the
                                    // properties at a line break before a block
                                    // collection.
                                    if starts_with_block_sequence_indicator(inline) {
                                        return self.sequence_after_property_error(Pos {
                                            byte_offset: inline_offset,
                                            line: line_pos.line,
                                            column: inline_col,
                                        });
                                    }
                                    // Inline content after anchor — anchor applies to the
                                    // inline node (scalar or key), not to any enclosing
                                    // collection opened on this same line.
                                    //
                                    // If a standalone anchor is already pending (for the
                                    // upcoming collection), save it to the collection slot
                                    // so both properties can be delivered: the standalone
                                    // anchor goes to MappingStart/SequenceStart and the
                                    // new inline anchor goes to the key/value scalar.
                                    //
                                    // Similarly, if an inline anchor is pending alongside a
                                    // standalone tag (`&a4 !!map` + `&a5 key: v`), the
                                    // inline anchor was paired with the collection tag — save
                                    // it to the collection slot so it reaches MappingStart.
                                    if matches!(
                                        self.pending_anchor,
                                        Some(PendingAnchor::Standalone(..))
                                    ) || (matches!(
                                        self.pending_anchor,
                                        Some(PendingAnchor::Inline(..))
                                    ) && has_standalone_tag)
                                    {
                                        let displaced = self.pending_anchor.take();
                                        self.pending_collection_anchor =
                                            displaced.map(PendingAnchor::name);
                                        self.pending_collection_anchor_loc =
                                            displaced.map(PendingAnchor::loc);
                                    }
                                    // A standalone tag above (`!t` below `&a`) is the
                                    // collection's as well: the inline anchor is the key's.
                                    if matches!(self.pending_tag, Some(PendingTag::Standalone(..)))
                                    {
                                        let displaced = self.pending_tag.take();
                                        self.pending_collection_tag_loc =
                                            displaced.as_ref().map(PendingTag::loc);
                                        self.pending_collection_tag =
                                            displaced.map(PendingTag::into_cow);
                                    }
                                    self.pending_anchor =
                                        Some(PendingAnchor::Inline(name, anchor_span));
                                    // Record the original physical line's indent so that
                                    // handle_mapping_entry can open the mapping at the correct
                                    // indent when the key is on a synthetic (offset) line.
                                    // Only set when the inline content leads to a mapping key
                                    // or starts a flow collection (which may be a complex key
                                    // on the same line — e.g. `&key [a, b]: value`).
                                    // In the flow-collection case the indent is cleared by
                                    // `handle_flow_collection` once it knows if it is a key.
                                    if self.property_origin_indent.is_none()
                                        && (inline_contains_mapping_key(inline)
                                            || skip_properties(inline).starts_with(['[', '{']))
                                    {
                                        self.property_origin_indent = Some(line_indent);
                                    }
                                    let inline_pos = Pos {
                                        byte_offset: inline_offset,
                                        line: line_pos.line,
                                        column: inline_col,
                                    };
                                    self.lexer.prepend_inline_line(
                                        crate::lines::Line::rest_of_line(
                                            inline,
                                            inline_pos,
                                            inline_col,
                                            line_break_type,
                                        ),
                                    );
                                } else {
                                    // Standalone anchor line — anchor applies to whatever
                                    // node comes next (collection or scalar).
                                    // Validate: the anchor must be indented enough for this context.
                                    let min = self.min_standalone_property_indent();
                                    if line_indent < min {
                                        self.state = IterState::Done;
                                        let err_pos = amp_pos;
                                        return StepResult::Yield(Err(Error::syntax(
                                            err_pos,
                                            "node property is not indented enough for this context"
                                                .into(),
                                        )));
                                    }
                                    let comment_pos = Pos {
                                        byte_offset: inline_offset,
                                        line: line_pos.line,
                                        column: inline_col,
                                    };
                                    if let Err(e) = self.queue_suffix_comment(inline, comment_pos) {
                                        self.state = IterState::Done;
                                        return StepResult::Yield(Err(e));
                                    }
                                    self.pending_anchor =
                                        Some(PendingAnchor::Standalone(name, anchor_span));
                                    // Displacement promotion: if an inline tag is already
                                    // pending (it was `Inline` because this anchor followed it on
                                    // the same line), that tag was for the collection, not for a
                                    // key scalar.  Move it to the collection slot so that the
                                    // mapping/sequence handler can pick up both properties.
                                    //
                                    // Take-and-restore pattern: take the value, match on it,
                                    // and put it back if it does not match the Inline variant.
                                    match self.pending_tag.take() {
                                        Some(PendingTag::Inline(cow, loc)) => {
                                            self.pending_collection_tag = Some(cow);
                                            self.pending_collection_tag_loc = Some(loc);
                                        }
                                        other => self.pending_tag = other,
                                    }
                                }
                                // Let the next iteration handle whatever follows.
                                return StepResult::Continue;
                            }
                        }
                    } // end block
                } // end if let Some(peek)
            } // end Some(b'&') arm

            // ---- All other bytes: mapping keys, plain/block/quoted scalars ----
            //
            // `|`, `>`, `'`, `"` have unique first-byte signatures but fall here
            // because `try_consume_scalar` handles them — no separate arm needed.
            //
            // Implicit mapping keys with any first byte (including non-matching
            // `Some(b'-')` or `Some(b'?')` that didn't early-return) are caught
            // by the `peek_mapping_entry` call in the post-match block below.
            _ => {}
        } // end match first_byte

        // ---- Implicit mapping key detection (post-match) ----
        //
        // Mapping keys can start with ANY first byte — `key: value`, `-foo: val`,
        // `?foo: val`, `:foo: val` are all valid implicit mapping keys.  Arms above
        // may not early-return for those bytes (e.g. `-` not followed by space),
        // so this check runs unconditionally after the dispatch match.
        if let Some((key_indent, key_pos)) = self.peek_mapping_entry() {
            return self.handle_mapping_entry(key_indent, key_pos);
        }

        // ---- Dedent: close collections more deeply nested than the current line ----

        if self.close_deeper_collections() {
            return StepResult::Continue;
        }

        // ---- Block structure validity checks ----
        //
        // After closing deeper collections and before consuming a scalar, the
        // line must not sit at the column of the innermost open block
        // collection: `peek_sequence_entry` and `peek_mapping_entry` above did
        // not claim it, so it is neither an entry nor a key.
        if let Some(step) = self.check_collection_column(ColumnLine::Scalar) {
            return step;
        }

        // ---- Scalars ----

        // `parent_indent` — the indent of the innermost open block collection,
        // or `None` for the root node, which has no parent collection (a
        // parent indent of -1 in the YAML spec).  Plain and quoted scalars
        // continue over lines indented past it, and block scalars (`|`, `>`)
        // need content lines more indented than it.  For a block scalar
        // embedded as inline content after `? ` or `- `, the enclosing block's
        // indent is the *collection's* indent, not the column of the inline
        // `|`/`>` token.
        let parent_indent = self.coll_stack.last().map(|e| e.indent());
        match self.try_consume_scalar(parent_indent) {
            Ok(Some(event)) => {
                self.tick_mapping_phase_after_scalar();
                // Drain any trailing comment detected on the scalar's line.
                self.drain_trailing_comment();
                // A scalar emitted at the document root (no open collection)
                // is the complete root node.
                if self.coll_stack.is_empty() {
                    self.root_node_emitted = true;
                }
                return StepResult::Yield(Ok(event));
            }
            Err(e) => {
                self.state = IterState::Done;
                return StepResult::Yield(Err(e));
            }
            Ok(None) => {}
        }

        // No construct above claimed the line, so it is an error: consuming it
        // without an event would delete its text from the document.  A first
        // character that is neither whitespace nor a valid YAML ns-char (e.g.
        // NUL U+0000 or mid-stream BOM U+FEFF) gets a message of its own.
        // Enforcement site for a non-printable first character of a line ([1]);
        // see `docs/conformance/design-decisions.md`.
        let first_ch = self
            .lexer
            .peek_next_line()
            .and_then(|line| line.content.trim_start_matches([' ', '\t']).chars().next());
        match first_ch {
            Some(ch) if !crate::lexer::is_ns_char(ch) => self.stray_content_error(&format!(
                "invalid character U+{:04X} in document",
                ch as u32
            )),
            // Defensive: the constructs above claim every line seen so far, so this
            // keeps the invariant if a later change leaves a line unclaimed.
            _ => self.stray_content_error("unexpected content in document"),
        }
    }

    /// Close the collections that are more deeply nested than the next line.
    ///
    /// Returns `true` when closing queued events, in which case the caller
    /// returns `Continue` so they are drained before the line is handled.
    fn close_deeper_collections(&mut self) -> bool {
        let Some(line) = self.lexer.peek_next_line() else {
            return false;
        };
        let line_indent = line.indent;
        let close_pos = self.lexer.current_pos();
        self.close_collections_at_or_above(line_indent.saturating_add(1), close_pos);
        !self.queue.is_empty()
    }

    /// End the stream with the error for a block sequence indicator that stands
    /// on the line of a node property, `pos` being the `-`.
    ///
    /// [200] `s-l+block-collection` takes `s-l-comments` between the properties
    /// and the collection, so the `-` of `&a - b` or `!t - b` is not a sequence
    /// entry and not a scalar either: the anchor and the tag branch both end here.
    ///
    /// The caller returns the result as it is: an error left unreturned would
    /// end the stream without one.
    #[must_use = "the caller returns the error; dropping it ends the stream silently"]
    fn sequence_after_property_error(&mut self, pos: Pos) -> StepResult<'input> {
        self.state = IterState::Done;
        StepResult::Yield(Err(Error::syntax(
            pos,
            "block sequence indicator cannot appear inline after a node property".into(),
        )))
    }

    /// Fail on the next line, which is stray content: report `message` at its
    /// first content byte and end the stream.
    fn stray_content_error(&mut self, message: &str) -> StepResult<'input> {
        let err_pos = self.lexer.peek_next_line().map_or_else(
            || self.lexer.current_pos(),
            |line| {
                let leading =
                    line.content.len() - line.content.trim_start_matches([' ', '\t']).len();
                Pos {
                    byte_offset: line.pos.byte_offset + leading,
                    line: line.pos.line,
                    column: line.pos.column + leading,
                }
            },
        );
        self.state = IterState::Done;
        self.lexer.consume_line();
        StepResult::Yield(Err(Error::syntax(err_pos, message.into())))
    }

    /// Validate where the next line, a flow collection, alias or property line,
    /// sits relative to the open block collections.
    ///
    /// Closes the collections the line dedents out of (returning `Continue`
    /// to drain their events), then fails when no node may start there: in a
    /// sequence or mapping whose current node is complete, at a sequence's
    /// column, or — for a line that is not an implicit key — at a mapping's
    /// column or after a complete explicit key.  Returns `None` when the line
    /// is acceptable.
    fn check_node_line_position(&mut self, is_key: bool) -> Option<StepResult<'input>> {
        if self.close_deeper_collections() {
            return Some(StepResult::Continue);
        }
        let line = if is_key {
            ColumnLine::Key
        } else {
            ColumnLine::Node
        };
        if let Some(step) = self.check_collection_column(line) {
            return Some(step);
        }
        let line_indent = self.lexer.peek_next_line()?.indent;
        let finished_indent = self.finished_node_indent()?;
        (line_indent > finished_indent)
            .then(|| self.stray_content_error("unexpected indented content after a complete node"))
    }

    /// The one rule for a line at the column of the innermost open block
    /// collection: at a sequence's column only an entry may start, at a
    /// mapping's column only a key — also while the mapping waits for the
    /// value of a key.  Returns the error for a line that breaks
    /// the rule and `None` for every other line.
    ///
    /// The callers have closed the collections the line dedents out of, and
    /// sequence entries and the keys of scalar lines never get here.
    ///
    /// A scalar line differs from a node line in three places, each kept as
    /// it was when the two had a copy of the rule each (see `ColumnLine`).
    fn check_collection_column(&mut self, line: ColumnLine) -> Option<StepResult<'input>> {
        let line_indent = self.lexer.peek_next_line()?.indent;
        let message = match self.coll_stack.last() {
            Some(&CollectionEntry::Sequence(col, _)) if line_indent == col => {
                // A key at the column of a sequence that is the value of a
                // mapping at the same column (`k:\n- a\nb: 1`) closes the
                // sequence; `handle_mapping_entry` does that.
                let closes_into_mapping = match line {
                    ColumnLine::Key => self.coll_stack.iter().rev().nth(1).is_some_and(
                        |parent| matches!(parent, CollectionEntry::Mapping(c, _, _) if *c == col),
                    ),
                    ColumnLine::Node | ColumnLine::Scalar => false,
                };
                if closes_into_mapping {
                    return None;
                }
                "invalid content at block sequence indent level: expected '- '"
            }
            Some(&CollectionEntry::Mapping(col, MappingPhase::Key, _)) if line_indent == col => {
                match line {
                    ColumnLine::Key => return None,
                    ColumnLine::Node | ColumnLine::Scalar => MAPPING_COLUMN_ERROR,
                }
            }
            Some(&CollectionEntry::Mapping(col, MappingPhase::AfterExplicitKey, _))
                if line_indent == col =>
            {
                match line {
                    ColumnLine::Key => return None,
                    ColumnLine::Node => MAPPING_COLUMN_ERROR,
                    // Exception: a scalar line has a message of its own here.
                    ColumnLine::Scalar => {
                        return Some(self.stray_content_error(
                            "invalid content after explicit key: expected ':' or a mapping key",
                        ));
                    }
                }
            }
            Some(&CollectionEntry::Mapping(col, MappingPhase::ExplicitKey, _))
                if line_indent == col =>
            {
                match line {
                    // After `?` the line is the key's content, not an entry
                    // of the mapping.
                    ColumnLine::Key | ColumnLine::Node => return None,
                    // Exception: a scalar line is no key content here.
                    ColumnLine::Scalar => MAPPING_COLUMN_ERROR,
                }
            }
            Some(&CollectionEntry::Mapping(col, MappingPhase::Value, _)) if line_indent == col => {
                match line {
                    // The key has no value; the line is the next entry.
                    ColumnLine::Key => return None,
                    // A value on a line of its own is indented more than
                    // its mapping ([197] `s-l+flow-in-block` and [199] with
                    // `s-separate(n+1,c)`); only a block sequence may sit at
                    // the mapping's column ([201] `seq-space`), and its
                    // entries never get here.
                    ColumnLine::Node | ColumnLine::Scalar => {
                        return Some(self.stray_content_error(VALUE_AT_MAPPING_COLUMN_ERROR));
                    }
                }
            }
            _ => return None,
        };
        Some(match line {
            ColumnLine::Key | ColumnLine::Node => self.stray_content_error(message),
            // Exception: the error of a scalar line sits at the start of the
            // line, not at its first content byte.
            ColumnLine::Scalar => self.stray_line_error(message),
        })
    }

    /// Fail on the next line like [`Self::stray_content_error`], but report
    /// `message` at the start of the line.
    fn stray_line_error(&mut self, message: &str) -> StepResult<'input> {
        let err_pos = self
            .lexer
            .peek_next_line()
            .map_or_else(|| self.lexer.current_pos(), |line| line.pos);
        self.state = IterState::Done;
        self.lexer.consume_line();
        StepResult::Yield(Err(Error::syntax(err_pos, message.into())))
    }
}

const MAPPING_COLUMN_ERROR: &str =
    "invalid content at block mapping indent level: expected mapping key";

const VALUE_AT_MAPPING_COLUMN_ERROR: &str =
    "a mapping value on a line of its own must be indented more than its key";

/// What a line at the column of an open block collection holds, for
/// [`EventIter::check_collection_column`].
#[derive(Clone, Copy)]
enum ColumnLine {
    /// A line that starts with a flow collection, an alias or a property and
    /// is an implicit key.
    Key,
    /// A line that starts with a flow collection, an alias or a property and
    /// is no implicit key.
    Node,
    /// A line that starts with anything else and is no key: a plain, quoted
    /// or block scalar.  Three results differ from those of a `Node` line,
    /// and `.ai/backlog.md` holds the open decision on each: the error sits
    /// at the start of the line; after a complete explicit key the message
    /// names the explicit key; and after a bare `?` the line is an error,
    /// where a `Node` line is the key's content.
    Scalar,
}
