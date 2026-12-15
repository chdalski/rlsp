# BNF Conformance — §9 Document Stream Productions

Source: `.ai/audit/2026-04-30-phase1-bnf/reconciliation-§9.md` (10 entries)

**Verdict tally:** Strict-conformant: 10, Stricter-than-spec: 0, Not-applicable: 0

§9 is the smallest chapter audited (10 productions) and the only chapter with zero inter-auditor disagreements. Document and stream productions have well-defined boundaries and the parser's stream/document handling is consistent across both auditor interpretations.

---

### [202] l-document-prefix

BNF: `l-document-prefix ::= c-byte-order-mark? l-comment*`

- **Verdict:** Strict-conformant
- **Spec (§9.1.1):** "A document may be preceded by a prefix specifying the character encoding and optional comment lines. Note that all documents in a stream must use the same character encoding. However it is valid to re-specify the encoding using a byte order mark for each document in the stream."
- **Implementation:** `signal_document_boundary()` in `lines.rs` — strips a leading BOM from the primed next line at document-prefix positions, implementing the optional `c-byte-order-mark?`, and counts the indent of the rest of the line again: the BOM belongs to the prefix, so it does not change the indentation of its line ([63]); `skip_blank_lines_between_docs()` in `lexer.rs` calls `signal_document_boundary()` at the top of every pass of its blank-line loop, before the blank test, so a line that holds only a BOM (with or without blanks) is a blank prefix line and is skipped — except after a directive of the document, where [209] allows no prefix before `---` and no BOM is stripped; `consume_preamble_between_docs()` in `event_iter/directives.rs` processes the `l-comment*` portion of the prefix
- **Tests:** `tests/encoding.rs` (`parse_events_skips_a_line_that_holds_only_a_bom`; `load_returns_no_document_for_bom_only_lines`; `load_places_the_document_after_a_bom_only_line`; `parse_events_accepts_bom_immediately_after_document_end_marker`; `parse_events_accepts_bom_after_doc_end_then_blank_lines`; `parse_events_accepts_bom_after_doc_end_then_comment`; `parse_events_accepts_multiple_docs_each_with_bom`; `load_multidoc_with_bom_between_docs_produces_correct_ast`); `tests/conformance/bom_prefix.rs` (a BOM before a line, and before every yaml-test-suite input, leaves events, errors and values as without it); `src/lines.rs` unit tests (`indent_after_boundary_signal`; `signal_document_boundary_strips_bom_from_primed_next_line`)

### [203] c-directives-end

BNF: `c-directives-end ::= "---"`

- **Verdict:** Strict-conformant
- **Spec (§9.1.2):** "The solution is the use of two special marker lines to control the processing of directives, one at the start of a document and one at the end. At the start of a document, lines beginning with a '%' character are assumed to be directives. The (possibly empty) list of directives is terminated by a directives end marker line."
- **Implementation:** `step_between_docs()` in `event_iter/directives.rs` — `lexer.is_directives_end()` detects `---` at column 0; `lexer.consume_marker_line(false)` consumes the line and leaves any content after the marker as a line of its own for the dispatch of `step_in_document()` (see [208]); a comment after `---` is stored and follows the `DocumentStart` event, and one after a scalar on the `---` line (`--- v # c`) follows the scalar's event, as it does on any line
- **Tests:** `tests/yaml-test-suite/src/FTA2.yaml` (single block sequence with anchor and explicit document start); `tests/yaml-test-suite/src/2LFX.yaml` (directive + `---` marker); `tests/smoke/directives.rs` (`explicit_document_start_span_covers_dashes`)

### [204] c-document-end

BNF: `c-document-end ::= "..."    # (not followed by non-ws char)`

- **Verdict:** Strict-conformant
- **Spec (§9.1.2):** "At the end of a document, a document end marker line is used to signal the parser to begin scanning for directives again. The existence of this optional document suffix does not necessarily indicate the existence of an actual following document."
- **Implementation:** `step_in_document()` in `event_iter/step.rs` — `lexer.is_document_end()` detects `...` at column 0; `consume_marker_line(true)` enforces that `...` is not followed by non-whitespace content (sets `marker_inline_error` for inline content after `...`)
- **Tests:** `tests/yaml-test-suite/src/3HFZ.yaml` (error: bad footer); `tests/smoke/directives.rs` (`yaml_directive_followed_by_document_end_returns_error`)

### [205] l-document-suffix

BNF: `l-document-suffix ::= c-document-end s-l-comments`

- **Verdict:** Strict-conformant
- **Spec (§9.1.2):** "At the end of a document, a document end marker line is used to signal the parser to begin scanning for directives again. The existence of this optional document suffix does not necessarily indicate the existence of an actual following document."
- **Implementation:** `step_in_document()` in `event_iter/step.rs` — `...` marker detected and consumed via `consume_marker_line(true)`; the comment after `...` is read by `consume_marker_line()` with `comment_in_suffix()` and drained by `drain_trailing_comment()` after the `DocumentEnd { explicit: true }` event
- **Tests:** `tests/yaml-test-suite/src/2LFX.yaml` (document with suffix); `tests/smoke/directives.rs` (multi-doc stream tests)

### [206] c-forbidden

BNF: `c-forbidden ::= <start-of-line> ( c-directives-end | c-document-end ) ( b-char | s-white | <end-of-input> )`

- **Verdict:** Strict-conformant
- **Spec (§9.1.2):** "Obviously, the actual content lines are therefore forbidden to begin with either of these markers."
- **Implementation:** `step_in_document()` in `event_iter/step.rs` — both marker checks require `peeked_indent == 0`; `is_directives_end()` and `is_document_end()` in `lexer.rs` check for column-0 `---`/`...` not followed by non-whitespace content; a line with indent > 0 cannot be a marker
- **Tests:** `tests/yaml-test-suite/src/N782.yaml` (invalid document markers in flow style — `---` inside flow collection is not at start-of-line); `tests/smoke/directives.rs`

### [207] l-bare-document

BNF: `l-bare-document ::= s-l+block-node(-1,BLOCK-IN)  /* Excluding c-forbidden content */`

- **Verdict:** Strict-conformant
- **Spec (§9.1.3):** "A bare document does not begin with any directives or marker lines. Such documents are very 'clean' as they contain nothing other than the content. In this case, the first non-comment line may not start with a '%' first character."
- **Implementation:** `step_between_docs()` in `event_iter/directives.rs` — when no directives were accumulated and the next token is not `---` or `...`, a `DocumentStart { explicit: false }` event is emitted and state transitions to `InDocument`; `step_in_document()` then parses the block node content. A document holds one root node: `close_collections_at_or_above()` in `event_iter/base.rs` marks the root complete when it closes the last open collection (whatever column the root started at, so an indented root counts), and the alias arm of `step_in_document()` marks an alias that is the whole root complete (`*a`), and the root-node guard at the top of `step_in_document()` rejects any further node (`  a: 1` followed by `b: 2`, `*a` followed by `b: 1`). After the `---` of an explicit document the root may start on the marker line (see [208]); `handle_marker_inline()` in `lexer.rs` hands a plain scalar, a flow collection or an alias there (`--- x`, `--- [a, b]`, `--- {a: 1}`, `--- *a`) to the same dispatch as on a later line, and rejects a line that is an implicit key with `is_implicit_key_line()` (`--- [x]: 1`, `--- x: 1`): a block mapping cannot start on the marker line. Content after a complete alias or flow collection (`--- [x] [y]`, `--- *a b`) is the error of any other line, at that content: a document holds one node. The root scalar is read with no parent indent (`None` in `try_consume_plain_scalar()`), so it continues over lines at any column (`--- x` followed by `  y`, or by `y` at column 0, or by `%y`, is the scalar `x y`), and a comment line ends it: text below the comment is a second root node, an error (`--- v`, `# d`, `w`). `LoadState::run()` in `loader.rs` is the backstop for a second root node in an event stream: `misplaced_node()` ends `load()` with an error for a scalar, alias or collection start after the root or outside any document, where it would have dropped the node. An anchor on a line of its own followed by an alias (`&k` then `*a`) is such a stream today: `parse_events` yields the alias and then an empty scalar with the anchor, and only `load()` reports the error (libfyaml reports it at the alias)
- **Tests:** `tests/yaml-test-suite/src/9KBC.yaml` (bare document, error); `tests/smoke/directives.rs` (`bare_document_sets_explicit_false`); `rlsp-yaml-parser/tests/error_reporting.rs` (Group H); `tests/smoke/mappings.rs` (`mapping_ends_on_dedent`); `tests/smoke/sequences.rs` (`sequence_ends_on_dedent`)

### [208] l-explicit-document

BNF: `l-explicit-document ::= c-directives-end ( l-bare-document | ( e-node s-l-comments ) )`

- **Verdict:** Strict-conformant
- **Spec (§9.1.4):** "An explicit document begins with an explicit directives end marker line but no directives. Since the existence of the document is indicated by this marker, the document itself may be completely empty."
- **Implementation:** `step_between_docs()` in `event_iter/directives.rs` — when `lexer.is_directives_end()`, emits `DocumentStart { explicit: true, version, tag_directives }` and transitions to `InDocument`; a document that reaches its end without a node event has the empty node (`e-node`): `with_empty_root()` in `event_iter/base.rs`, which every event passes on its way out of the iterator, yields an empty plain scalar with a zero-width span at the start of the `DocumentEnd` event before that event (`---` then `---`, `---` then `...`, a `---` at the end of the input, with or without comments in between). The loader reads it as the root like any other node and has no root of its own making: a stream whose document has no node event is an error ("document without a root node"). Content on the marker line is the root node: `consume_marker_line()` in `lexer.rs` hands it to the dispatch of `step_in_document()` through `handle_marker_inline()`, which prepends it as a line of its own, whatever its form (plain scalar, block scalar header, anchor, tag, quoted scalar, flow collection or alias). It rejects what cannot start a root node there: `-`, `?` or `:` followed by a space or the end of the line (`--- - a`, `--- ?`), and a line that is an implicit key (`--- x: 1`)
- **Deviations that stay:** a `:` on the marker line (`--- :`, `--- : a`) is an error here and a mapping with an empty key in libfyaml 1.0.0-rc2 (`design-decisions.md`, "Deviations from libfyaml"). Open for the user's decision (`.ai/backlog.md`, "Open decisions"): a block mapping still starts on the marker line after a tag or with a quoted key (`--- !t &a a: b`, `--- "a": 1` load)
- **Tests:** `tests/yaml-test-suite/src/FTA2.yaml` (explicit document start); `tests/smoke/documents.rs` (Group O: flow collection and alias on the marker line; Group Q: plain scalar on the marker line); `tests/loader.rs` (`flow_sequence_after_the_marker_loads_as_a_sequence`); `tests/conformance/marker_line_anchor.rs` (a node with an anchor on the marker line: flow collections and quoted scalars load; an implicit key, and a property glued to the content after it such as `--- &a[x]`, is an error — `handle_marker_inline()` in `lexer.rs` with `glued_property_end()`, `is_implicit_key_line()` and `has_content_after_complete_node()` in `event_iter/line_mapping.rs`; content after a complete alias or flow collection, such as `--- *a b`, is the error of any other line at that content); `tests/smoke/directives.rs` (`explicit_document_marker_sets_explicit_true`); `src/loader.rs` unit tests (UT-D2, UT-D6); `rlsp-yaml-parser/tests/conformance/empty_document.rs`; `rlsp-yaml-parser/tests/conformance/event_tree.rs` (the events of every valid yaml-test-suite case against its `tree` field)

### [209] l-directive-document

BNF: `l-directive-document ::= l-directive+ l-explicit-document`

- **Verdict:** Strict-conformant
- **Spec (§9.1.5):** "A directives document begins with some directives followed by an explicit directives end marker line."
- **Implementation:** `consume_preamble_between_docs()` in `event_iter/directives.rs` — accumulates `%YAML`/`%TAG` directives into `self.directive_scope`; if directives were accumulated but no `---` follows (EOF, `...`, or bare content), returns an error ("directives must be followed by a '---' document-start marker"); when `---` follows, `DocumentStart` includes the accumulated `version` and `tag_directives`; between a directive and `---` stand comment and blank lines only, so a BOM there is not stripped and its line is that error, at the BOM (`%YAML 1.2` then a BOM before `---`, before a comment, before a second directive, or alone on a line); the directives of a document stand before its `---`, so a `%` line below the marker is a syntax error and never changes `directive_scope` (`---` then `%TAG !e! tag:e,2000:` and a tag `!e!x` fails; libfyaml skips the line with a warning, see `design-decisions.md`)
- **Tests:** `tests/yaml-test-suite/src/B63P.yaml` (directive without document — error); `tests/yaml-test-suite/src/2LFX.yaml` (directive + document); `tests/smoke/directives.rs` (directive scope per-document); `tests/encoding.rs` (`bom_between_a_directive_and_the_directives_end_marker_is_an_error_at_the_bom`; `bom_after_the_end_of_a_directive_document_starts_a_new_prefix`)

### [210] l-any-document

BNF: `l-any-document ::= l-directive-document | l-explicit-document | l-bare-document`

- **Verdict:** Strict-conformant
- **Spec (§9.2):** "A YAML stream consists of zero or more documents. Subsequent documents require some sort of separation marker line. If a document is not terminated by a document end marker line, then the following document must begin with a directives end marker line."
- **Implementation:** `step_between_docs()` in `event_iter/directives.rs` — implements the three-way dispatch: if directives were seen, require `---` (directive document); if `---` is next without directives, emit explicit document; otherwise emit bare document start. The ordering of checks implements the priority `l-directive-document` > `l-explicit-document` > `l-bare-document`
- **Tests:** `tests/smoke/directives.rs` (multi-doc stream, bare and explicit document variants)

### [211] l-yaml-stream

BNF: `l-yaml-stream ::= l-document-prefix* l-any-document? ( ( l-document-suffix+ l-document-prefix* l-any-document? ) | c-byte-order-mark | l-comment | l-explicit-document )*`

- **Verdict:** Strict-conformant
- **Spec (§9.2):** "A YAML stream consists of zero or more documents. Subsequent documents require some sort of separation marker line. If a document is not terminated by a document end marker line, then the following document must begin with a directives end marker line. […] A sequence of bytes is a well-formed stream if, taken as a whole, it complies with the above l-yaml-stream production."
- **Implementation:** state machine in `event_iter/base.rs` — `BeforeStream` → emits `StreamStart`; `BetweenDocs` → `step_between_docs()`; `InDocument` → `step_in_document()`; `Done` → emits nothing. The `c-byte-order-mark` alternative in the outer loop of `l-yaml-stream` is handled via `signal_document_boundary()` in `lines.rs`, called at the top of every pass of the blank-line loop of `skip_blank_lines_between_docs()` in `lexer.rs` — a BOM at a document-prefix position, also on a line of its own, is stripped before the stream parser sees it. Inside an open document, `step_in_document()` in `event_iter/step.rs` takes the BOM that stands before the `---` of the next document, on its line or after blank and comment lines (`a: 1`, then a BOM before `---`): `bom_line_leads_to_directives_end()` in `lexer.rs` looks ahead, the BOM is stripped, and the marker line ends the document. A BOM at the start of any other line of an open document is an error, also before `...` and before the end of the input
- **Deviations that stay:** open for the user's decision (`.ai/backlog.md`, "Open decisions"): the number of byte order marks one document prefix may hold ([202]: a comment line and then two BOMs before `k: v` load; two BOMs on a first line of their own, before `---`, are an error), and a BOM before a `...` marker inside an open document (`a`, then a BOM before `...`), which is an error
- **Tests:** `tests/conformance/bom_before_marker.rs`; `tests/smoke/stream.rs` (full stream lifecycle: empty, whitespace, multi-doc, comment-only); `tests/conformance/stream.rs` (yaml-test-suite parameterised suite); `tests/encoding.rs` (`parse_events_accepts_bom_immediately_after_document_end_marker`; `parse_events_accepts_multiple_docs_each_with_bom`; `parse_events_bom_after_directives_end_marker_is_error`; `parse_events_skips_a_line_that_holds_only_a_bom`)
