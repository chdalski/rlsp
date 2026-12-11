**Repository:** root
**Status:** Completed (2026-12-11)
**Created:** 2026-12-11

# Recover the Parser's Performance

## Goal

Since release rlsp-yaml 0.14.0 / rlsp-yaml-parser 0.11.3 (commit `31d752ca`)
loading a document and every feature that resolves positions got slower:
completion about four times, semantic tokens about twice, loading by about
60 %. Bring every benchmark of `rlsp-yaml/benches`, outside the groups Context
excludes, back to at most 10 % above its time at `31d752ca`, measured on the
existing inputs and on one that looks like a real file; the loading cases
Decisions names stay within 20 %. This plan prepares the plan that derives the formatter's blank
lines from the AST, and the plan that guards against new regressions.

## Context

- **Inputs of the benchmarks:** `rlsp-yaml/benches/fixtures/mod.rs` generates
  flat `key: value` lines only. The **realistic input** of this plan is one
  new benchmark input that holds all of: comments, blank lines, block scalars,
  non-ASCII text, nesting, and one line longer than 1024 bytes.
- **Reference and target:** the reference of a benchmark case is its time at
  `31d752ca`; the target is at most 1.10 times the reference, and at most
  1.20 times for the cases the Decisions entry "Target of the loading cases"
  names. Both sides are
  measured in the same session on the same machine with Criterion, each as the
  lowest median of three runs: the timing of the agents' container varies by
  up to about 10 % between runs. A case above its target after
  three runs per side is measured in a second series of three, and the lowest
  median of all six runs of a side counts. A case that the benchmarks of `31d752ca` lack is
  measured there by building today's case against an export of that commit;
  the bench code differs from today's only where the API it calls differs.
- **Benchmarks outside the target:**
  - the `formatter` group: it loads each document three times; the plan that
    derives blank lines from the AST carries its target;
  - the `schema_glob_matching` group: see Decisions;
  - the `code_actions_unused_anchors` group: it has no reference, see
    Decisions.
- **Risk categories:** the changes in `rlsp-yaml-parser` are in code that
  processes untrusted input; the column lookup carries an availability
  guarantee against attacker-shaped input (a megabyte-long line); the comment
  spans the loader records add memory per loaded document. The changes in
  `rlsp-yaml` (Tasks 4 to 7 and 12) read positions and spans of an AST that is
  already loaded.
- **Specifications:** the YAML 1.2.2 specification
  (`.ai/references/yaml-1.2.2-spec.md`) defines what the parser tasks keep:
  line breaks (§5.4, [24]–[28] `b-break`, a lone `\r` included), comments
  (§6.6, [75] `c-nb-comment-text`: from `#` to the end of the line's
  content), node properties ([96]), the empty node of a document without one
  ([106] `e-node`, [208]), the implicit key of at most 1024 characters
  ([154]), the first line of a plain scalar ([126] `ns-plain-first`, [130]
  `ns-plain-char`, [132] `nb-ns-plain-in-line`, [133] `ns-plain-one-line`),
  the comment that ends it ([75], [77]) and the value of an implicit block
  mapping entry ([194] `c-l-block-map-implicit-value`, [200]). The Language Server Protocol 3.17 defines what the
  server tasks keep: section Semantic Tokens the token list (positions
  relative to the previous token, no token across lines), and section
  Selection Range Request the chain of ranges (`positions[i]` must be
  contained in `result[i].range`, and `parent.range` must contain
  `this.range`).
- **What is left after Task 3**, measured as above (lowest median of three
  runs): every case on the realistic input is at most 1.08 times its
  reference. Above 1.10 are, on the generated inputs, `completion` at depth,
  `selection_ranges`, `semantic_tokens`, `document_store_change` and
  `parse_and_validate`. A design-advisor report built each fix of Tasks 4, 6
  to 9, 11 and 12 in a copy outside the repository and measured it there; those
  numbers are single runs and are not criteria.
- **Semantic tokens parse twice:** `collect_comment_tokens`
  (`rlsp-yaml/src/analysis/semantic_tokens.rs`) runs `parse_events` over the
  whole text on every request to find the comments, at `31d752ca` as well.
  The loader consumes every comment event of a stream that loads; a text that
  does not load, or holds no document, leaves the server without documents
  (`rlsp-yaml/src/document_store.rs`).
- The benchmarks of `rlsp-yaml-parser/benches` link libfyaml, which the
  agents' environment lacks; this plan measures through `rlsp-yaml/benches`.

## Steps

- [x] Add the realistic benchmark input and measure the reference
- [x] Restore the loader's check order
- [x] Shorten the column lookup on short lines
- [x] Resolve each position once in completion, selection ranges and
      semantic tokens
- [x] Shorten the event iterator's paths and the line index's construction
- [x] Let semantic tokens read the comment positions from the loaded documents
- [x] Try classifying each block line once in the lexer, in a copy outside
      the repository, and put the result to the user
- [x] Scan the value of a block mapping entry once
- [x] Find a key line's value indicator once, if that measures a gain
- [x] Measure every case against its target

## Tasks

### Task 1: Benchmarks run on the realistic input

The benchmark groups named in the first criterion get a case on the realistic
input, so that the target of this plan and of the two plans it
prepares is measured on what users' files look like. The existing cases stay
comparable with earlier runs.

Review path: Reviewer-only

- [x] The groups `parse_and_validate`, `document_store_change`,
      `schema_validation`, `validators_individual`, `semantic_tokens`,
      `completion`, `hover_and_references`, `selection_ranges` and `formatter`
      each have a case on the realistic input
- [x] The realistic input holds every feature Context lists
- [x] Every existing case keeps its name and its input
- [x] The review request reports, for every case of `rlsp-yaml/benches`, the
      time at the task's baseline and, outside the group
      `code_actions_unused_anchors`, the time at `31d752ca`, measured as
      Context describes
- [x] No file outside `rlsp-yaml/benches/` changes
- [x] `cargo fmt --check`, `cargo clippy --all-targets` and `cargo test` pass

### Task 2: The loader resolves a node's line only when a comment follows

`attach_line_comment` and `attach_key_line_comment` return before they resolve
a line when the next event is no comment, as the loader did at `31d752ca`. A
document without comments then costs no line lookup per key, value and item.
The loaded tree is the same for every input: `attach_comment_on_line` already
returns without using the line in that case. The tests that pin the behavior
are `rlsp-yaml-parser/tests/loader_comments.rs`, `tests/loader.rs`,
`tests/loader_spans.rs`, `tests/conformance/` and
`rlsp-yaml/tests/formatter_keeps_text.rs`.

Review path: Security-Hybrid

- [x] Loading a document in which no comment event follows a key, value or
      item calls neither `node_end_line` nor `node_start_line` for it
- [x] The tests named above pass with their assertions unchanged
- [x] The review request reports the `document_store_change` and
      `parse_and_validate` cases before and after the change
- [x] `cargo fmt --check`, `cargo clippy --all-targets` and `cargo test` pass

### Task 3: A column lookup on a short line counts from the line start

Since commit `a3fea6bb` `LineIndex::line_column` (`src/pos.rs`) counts from a
checkpoint twice per call, which bounds the lookup on a very long line but
costs three to five times as much on a short one. It now counts the characters
from the line start when the offset lies within a fixed distance of it, and
uses the checkpoints beyond that distance. The distance is a constant multiple of the index's checkpoint step,
so the work per call stays bounded by a constant however long the line is, and
the tests that build an index with a small step reach both paths.

Review path: Security-Hybrid

- [x] `line_column` returns the same result as before the change at every
      offset; the comparison tests against `old_line_column` in `src/pos.rs`
      and the `line_column_*` tests in `tests/robustness.rs` pass with their
      assertions unchanged
- [x] Tests cover offsets one below, at and one above the distance, with one-,
      two-, three- and four-byte characters across it, and the edge offsets
      (between `\r` and `\n`, inside a character, past the end) on a line
      shorter than the distance
- [x] Every doc comment in `src/pos.rs` that states the work of a column
      lookup (`CHECKPOINT_STEP`, `LineIndex`, `line_column`) describes both
      paths and the bound per call as it now is
- [x] The long line of the realistic input is longer than the distance, so the
      benchmarks reach the checkpoint path
- [x] The review request reports reference, measured time and ratio for
      every case of `rlsp-yaml/benches` that has a reference, and the measured
      time of the `code_actions_unused_anchors` cases, measured as Context
      describes
- [x] `cargo fmt --check`, `cargo clippy --all-targets` and `cargo test` pass

### Task 4: Completion, hover and navigation share one containment check

The question "does this span contain the cursor?" is written three times:
`span_contains_cursor` (`rlsp-yaml/src/completion/cursor_location.rs`) and
`span_contains` in `rlsp-yaml/src/navigation.rs` and `rlsp-yaml/src/hover.rs`.
All three compare `start <= cursor < end` on (line, column); two of them
resolve each offset twice. One function in `rlsp-yaml/src/lsp_util.rs`
replaces the three and resolves each offset once, as the copy in `hover.rs`
does today. The tests that pin the behavior are the cursor tests in
`cursor_location.rs`, the tests of `completion.rs`, `hover.rs` and
`navigation.rs`, and the server tests in `rlsp-yaml/tests/lsp_lifecycle/`.

Review path: Reviewer-only

- [x] One function decides whether a span contains a cursor position; the
      three copies are gone and their callers use it
- [x] The function calls `LineIndex::line_column` once for the span's start
      and once for its end
- [x] The tests named above pass with their assertions unchanged
- [x] The review request reports the `completion` and `hover_and_references`
      cases before and after the change
- [x] `cargo fmt --check`, `cargo clippy --all-targets` and `cargo test` pass

### Task 5: Tests pin the selection in small and wide collections

Task 6 changes how the selection walk finds the sibling that holds the
position, and promises the same ranges. This task adds the tests that hold
that promise, before the walk changes. Each expected chain comes from the
two rules of the protocol's section Selection Range Request that Context
names, and from the node the position stands in.

Review path: Reviewer-only

- [x] Tests assert the selection chain in block mappings, block sequences,
      flow mappings and flow sequences of every width from one to sixteen
      siblings, with the position in the first, a middle and the last sibling
- [x] A test asserts the selection chain in a mapping that has an entry with
      an empty key, with the position in the entry before it, in it and after
      it
- [x] No file outside test code changes
- [x] `cargo fmt --check`, `cargo clippy --all-targets` and `cargo test` pass

### Task 6: The selection walk finds the containing sibling without a search on small collections

`containing_sibling` (`rlsp-yaml/src/analysis/selection.rs`) finds the sibling
that holds the position with a binary search, which on the usual small
mapping costs more than a scan. It scans a collection of at most a fixed
number of siblings and keeps the binary search beyond it. The walk reuses the
positions it has resolved: the found sibling's start and end, the key's start
line and column from one lookup, and the document root's range. Every
selection range stays the same, and with it what the protocol's section
Selection Range Request requires of the chain. The tests that pin the behavior are the tests
of Task 5, the tests module of `selection.rs` and the selection tests in
`rlsp-yaml/tests/lsp_lifecycle/`.

Review path: Reviewer-only

- [x] The sibling limit is below sixteen, so the tests of Task 5 reach the
      scan, the limit and the binary search
- [x] The tests of Task 5 and the tests named above pass with their
      assertions unchanged
- [x] The doc comment of `containing_sibling` describes the scan up to the
      sibling limit, the binary search beyond it, and why the limit bounds the
      cost of the scan on a wide flow collection on one line
- [x] The walk resolves the start of a key once for its line and column, and
      does not resolve the containing sibling's start and end a second time
- [x] The review request reports the `selection_ranges` cases before and after
      the change
- [x] `cargo fmt --check`, `cargo clippy --all-targets` and `cargo test` pass

### Task 7: The key token of semantic tokens resolves each offset once

`key_token` (`rlsp-yaml/src/analysis/semantic_tokens.rs`) resolves the start
and the end of a key and then calls `span_to_raw`, which resolves both again.
The property token is built from the two positions `key_token` has. The
tokens stay the same, and with them the list the protocol's section Semantic
Tokens defines; the tests module of `semantic_tokens.rs` and
`rlsp-yaml/tests/lsp_lifecycle/semantic_tokens.rs` pin them.

Review path: Reviewer-only

- [x] `key_token` calls `LineIndex::line_column` at most once for the key's
      start and once for its end
- [x] The tests named above pass with their assertions unchanged
- [x] The review request reports the `semantic_tokens` cases before and after
      the change
- [x] `cargo fmt --check`, `cargo clippy --all-targets` and `cargo test` pass

### Task 8: The event iterator takes three short paths

Three steps of the event iterator do work whose result is known. Each short
path leaves the events of every input as they are; the productions they
touch are [106] and [208] (the empty node), [96] (node properties) and [154]
(the implicit key).

- `with_empty_root` (`rlsp-yaml-parser/src/event_iter/base.rs`) returns the
  event at once when the document has a node and the event is no
  `DocumentStart`: in that state no arm changes anything.
- `take_node_meta` (same file) returns `None` at once when no pending
  property and no displaced slot is set: `make_meta` returns `None` then.
- The implicit-key check in
  `rlsp-yaml-parser/src/event_iter/block/mapping.rs` counts the characters of
  the key once and uses the count for the length limit, the error column and
  the value column.

The tests that pin the events are `rlsp-yaml-parser/tests/conformance/`,
`tests/loader.rs`, `tests/implicit_key_length.rs`, `tests/robustness.rs`, the
tests of `event_iter/base.rs` on documents without a node, and the property
tests in `event_iter/properties.rs`.

Review path: Security-Hybrid

- [x] `parse_events` yields the same events and errors as before for every
      input; the tests named above pass with their assertions unchanged
- [x] The condition of the short path stands in `take_node_meta` and names
      every field the function takes; tests load a node that carries each of
      them — an anchor, a tag, a displaced collection anchor and a displaced
      collection tag — and assert that the node keeps it
- [x] The implicit-key limit of [154] rejects the same keys at the same
      column as before; `tests/implicit_key_length.rs` passes unchanged
- [x] The review request reports the `document_store_change` and
      `parse_and_validate` cases before and after the change
- [x] `cargo fmt --check`, `cargo clippy --all-targets` and `cargo test` pass

### Task 9: The line index finds line breaks by byte

`LineIndex::with_step` (`rlsp-yaml-parser/src/pos.rs`) walks the source
character by character to find `\r` and `\n`. It searches the bytes with
`memchr2`: both are ASCII and never part of a longer UTF-8 sequence, so the
recorded offsets are the same: the line breaks of [24]–[28], a lone `\r`
included. `memchr` is a dependency of the crate already.
The comparison tests against `old_line_column` in `src/pos.rs` and the
`line_column_*` tests in `tests/robustness.rs` pin the index.

Review path: Security-Hybrid

- [x] The index records the same line breaks as before for every input; tests
      compare it with the construction before the change on a bare `\r`,
      `\r\n`, `\r\r\n`, a `\r` at the end of input, a multi-byte character
      directly before and after a break, and the empty input
- [x] The tests named above pass with their assertions unchanged
- [x] The review request reports the `document_store_change` and
      `parse_and_validate` cases before and after the change
- [x] `cargo fmt --check`, `cargo clippy --all-targets` and `cargo test` pass

### Task 10: Tests pin the comment tokens of every input state

Tasks 11 and 12 change where semantic tokens take the comments from, and
promise the same tokens. This task adds the tests that hold that promise,
before any production code changes. The rule each expected result comes
from: one comment token at each comment the parser reads before its first
error, from its `#` to the end of the line's content ([75]), whether the
text loads or not. A comment after the first error gets no token, as
`rlsp-yaml/docs/feature-log.md` ("Comments Before a Parse Error Keep Their
Highlighting") records. The token list follows the protocol's rules named in
Context.

Review path: Reviewer-only

- [x] Tests assert the full, ordered token list of a multi-document stream
      with a comment in each of: before the first `---`, on a directive line,
      on the `---` line, in the body of the second and of the third document,
      between `...` and the next `---`, after the last `...`, and after the
      last document without `...`
- [x] Tests assert the comment tokens of a stream that holds only comments,
      of a text that fails to load on the nesting limit, of a text with a
      comment before and a comment after a syntax error (the first has a
      token, the second none), and of `? # c\n: v`
- [x] One of the multi-document cases runs over the server in
      `rlsp-yaml/tests/lsp_lifecycle/semantic_tokens.rs`
- [x] A test over every yaml-test-suite case and every file of
      `rlsp-yaml/tests/corpus` asserts that the comment tokens are at the
      spans of the `Event::Comment` events of `parse_events`
- [x] No file outside test code changes
- [x] `cargo fmt --check`, `cargo clippy --all-targets` and `cargo test` pass

### Task 11: The loader records where each comment stands

The loader keeps the text of every comment but not its position. Its event
stream becomes a small type in `rlsp-yaml-parser/src/loader/stream.rs` that
holds the peekable iterator and records the span of every comment event it
hands out through `next`; the alias `EventStream`, defined in `stream.rs` and
again in `loader.rs`, goes. When the loader pushes a document it moves the
spans recorded so far into it, and the spans recorded after the last document
go to that document — the partition the doc comment of `Document` already
defines for the comment texts. `Document<Span>` exposes them through a new
method `comment_spans()`. A span is that of the comment event: `#` to the end
of the line's content ([75]). Events and every existing field of the AST stay
as they are. This task adds the API; Task 12 is its first caller in the server.

Review path: Security-Hybrid

- [x] For every yaml-test-suite case that loads, in lossless and in resolved
      mode, the spans of all documents of the stream, in order, equal the
      spans of the `Event::Comment` events of `parse_events`, and each
      document holds as many spans as comment texts
      (`rlsp-yaml-parser/tests/conformance/comment_storage.rs`)
- [x] Tests place a comment in each region the first criterion of Task 10
      lists and assert which document holds its span
- [x] A test loads a stream of many documents with several comments each and
      asserts the number of spans per document and in total: each span is
      stored once
- [x] `Document::with_root` yields no spans, and two documents that differ
      only in their spans compare equal, as with `line_index`
- [x] The field is not public; `comment_spans()` returns the spans in source
      order and is documented in `rlsp-yaml-parser/docs/architecture.md` and
      `docs/feature-log.md`
- [x] The tests in `tests/loader_comments.rs`, `tests/loader.rs`,
      `tests/loader_spans.rs`, `tests/conformance/` and the tests of
      `loader/stream.rs` pass with their assertions unchanged
- [x] No case of `document_store_change` or `parse_and_validate` is more than
      1.05 times its time before the change, measured as Context describes
      with the task's baseline as the other side; the review request reports
      both
- [x] `cargo fmt --check`, `cargo clippy --all-targets` and `cargo test` pass

### Task 12: Semantic tokens read the comment positions from the loaded documents

`absolute_tokens` (`rlsp-yaml/src/analysis/semantic_tokens.rs`) collects the
node tokens of all documents and then the comment tokens. With documents it
takes the comment tokens from `comment_spans()` of each document in order and
no longer parses the text; without documents it runs today's scan of the
events, which stays as it is. The collection order, and with the stable sort
the result, is the same as today, so the list the protocol defines does not
change.

Review path: Reviewer-only

- [x] With at least one document `absolute_tokens` does not call
      `parse_events` and builds no second `LineIndex`
- [x] The tests Task 10 added and the existing tests of `semantic_tokens.rs`
      and `rlsp-yaml/tests/lsp_lifecycle/semantic_tokens.rs` pass with their
      assertions unchanged
- [x] The doc comment of `absolute_tokens` says when the text is read
- [x] The review request reports the `semantic_tokens` cases before and after
      the change
- [x] `cargo fmt --check`, `cargo clippy --all-targets` and `cargo test` pass

### Task 13: The block plain scanner reports why it ended

`scan_plain_line_block` (`rlsp-yaml-parser/src/lexer/plain.rs`) returns where
the first line of a plain scalar ends ([133]). Task 14 needs to know whether
it ended at the end of the text or at a comment ([75], [77]), or at anything
else. One scanner core returns the length and that reason;
`scan_plain_line_block` returns the same slice as before. Tests pin, before
anything depends on them, the three claims Task 14 rests on. The existing
tests that pin the scanner are the `scan_plain_line_block_*` and
`try_consume_plain_scalar` tests of `plain.rs` and `tests/conformance/`.

Review path: Security-Hybrid

- [x] `scan_plain_line_block` returns the same slice as before for every
      input; the tests named above pass with their assertions unchanged
- [x] A test compares the block scanner with an oracle written from [130]
      and [132], applied from the first character as the scanner's doc comment
      says, over all short strings of an alphabet that holds
      a letter, space, tab, `:`, `#`, `-`, `?`, both quotes, `&`, a two- and a
      three-byte character, a C0 and a C1 control, DEL, NEL, U+00A0, the BOM,
      U+2028 and U+FFFE
- [x] A test asserts for every such string whose first character is an
      `ns-char` and no `c-indicator` and whose scan ends at the end of the
      text or at a comment: `find_value_indicator_offset` finds no value
      indicator in it, `starts_block_collection` is false for it, and
      `peek_plain_scalar_first_line` on a buffer of that one line yields the
      scanned length
- [x] `cargo fmt --check`, `cargo clippy --all-targets` and `cargo test` pass

### Task 14: The value of a block mapping entry is scanned once

`consume_mapping_entry` (`rlsp-yaml-parser/src/event_iter/block/mapping.rs`)
scans the value text of `key: value` for a block collection on the key's line
([194], [200]); the next step scans it again for a value indicator
(`peek_mapping_entry`) and a third time for the end of the plain scalar
(`peek_plain_scalar_first_line`). The lexer scans it once. When the value's
first character is an `ns-char` and no `c-indicator` ([126]) and the scan ends
at the end of the text or at a comment, the lexer remembers the length for
that text, in a private field keyed by the identity of the slice, as
`counted_content` in `src/lexer.rs` is. `consume_mapping_entry` then skips
the block-collection scan, `peek_mapping_entry` answers "no entry" for that
text, and `peek_plain_scalar_first_line` takes the length. For every other
value, and for every text the field does not hold, today's code runs. Every
check of `step_in_document` still runs on the value line. Events and errors
of every input stay the same.

Review path: Security-Hybrid

- [x] `parse_events` yields the same events and errors as before for every
      input; `tests/conformance/`, `tests/robustness.rs`,
      `tests/error_reporting.rs`, `tests/unicode_positions.rs`,
      `tests/implicit_key_length.rs` and the tests of
      `event_iter/line_mapping.rs` and `lexer/plain.rs` pass with their
      assertions unchanged
- [x] The remembered length is set in one method of the lexer, which scans
      the text itself, and is read only for a slice that is identical in
      address and length; nothing clears it, and its doc comment says why a
      stale entry is still true
- [x] A test-only way builds the event iterator with a lexer that remembers
      nothing; a property test with a fixed seed over generated block YAML,
      and a test over `k: {s}` for all short strings `s` of the alphabet of
      Task 13, assert equal events and errors with and without it
- [x] Tests cover, with and without the remembered length: a value followed
      by continuation lines, a value after `- `, `? `, `: ` and `--- `, a
      value with a comment after a space and after a tab, a value that starts
      with each `c-indicator`, a value that holds `: `, a BOM, a C1 control
      or NEL, and a key line inside a flow collection
- [x] The review request reports the `document_store_change` and
      `parse_and_validate` cases before and after the change
- [x] `cargo fmt --check`, `cargo clippy --all-targets` and `cargo test` pass

### Task 15: The value indicator of a key line is found once, if that measures a gain

`peek_mapping_entry` finds the `:` of a key line and `consume_mapping_entry`
finds it again. `peek_mapping_entry` returns the key text and the offset with
its result, `handle_mapping_entry` passes them on, and
`consume_mapping_entry` uses the offset only for the identical slice and
otherwise searches as today; no state is stored between the two. The
implicit-key limit ([154]) is checked as before. The change stays only if it
measures a gain (see Decisions).

Review path: Security-Hybrid

- [x] The `document_store_change` and `parse_and_validate` cases are measured
      before and after the change as Context describes, in three alternating
      runs, with the task's baseline as the other side
- [x] If `document_store_change/medium` and `document_store_change/large` are
      both at most 0.97 times their time before: the change is committed,
      `parse_events` yields the same events and errors as before for every
      input, the tests Task 14 names and its property test pass with their
      assertions unchanged, and `cargo fmt --check`,
      `cargo clippy --all-targets` and `cargo test` pass
- [x] Otherwise the change is discarded, and a Decisions entry records both
      numbers and that the lever was dropped

### Task 16: Every case meets its target

The closing measurement of the plan.

Review path: Reviewer-only

- [x] Every case of `rlsp-yaml/benches` outside the groups `formatter`,
      `schema_glob_matching` and `code_actions_unused_anchors` is at most 1.10
      times its reference — the cases of `document_store_change` and
      `parse_and_validate/tiny` at most 1.20 times — measured as Context
      describes; the review request reports reference, measured time and
      ratio for every case, and both series for a case measured twice
- [x] The review request reports the `formatter` and
      `code_actions_unused_anchors` cases as well, as the starting point of
      the plans this one prepares

## Task Notes

- **Task 6:** Where one sibling ends at the position at which the next
  starts (`a:\n  b: 1\nc: 2\n` at line 2, column 0), the walk selects the
  sibling that starts there, as today; a row of `selection_chain_exact` pins
  such a boundary inside a nested block mapping before the walk changes
- **Task 16:** `parse_and_validate/huge` runs in one of two modes between
  process starts on the measuring machine, about 6.5 ms or about 13 ms, on
  every code state; its two sides are compared only from runs in the same
  mode, with more than three runs per side where three do not show both
- **Task 14:** the check that lets the lexer remember a length is the one
  the claim test of Task 13 filters with
  (`text_scanned_to_its_end_or_a_comment_is_one_plain_scalar_line` in
  `rlsp-yaml-parser/src/lexer/plain.rs`): the first character is an `ns-char`
  and no `c-indicator`, by the functions of `src/chars.rs`, and the scan ends
  `PlainEnd::EndOrComment`. That end says nothing about the text of the
  comment: every check the lexer runs on a comment still runs when the
  length is remembered (security review of Task 13).

## Decisions

- **Target:** every benchmark case outside the groups Context excludes at
  most 10 % above its time at `31d752ca`, on the realistic input too — 10 % is the run-to-run variation of the
  environment the agents measure in. The entry "Target of the loading cases"
  raises it to 1.20 for those cases.
- **Target of the loading cases: at most 1.20** (the user's decision after
  the closing measurement) — the cases of `document_store_change` and
  `parse_and_validate/tiny` measured 1.10 to 1.20 times their reference in
  two series of three alternating runs. A profile found no single cause, only
  many small checks the conformance fixes since `31d752ca` added; the entry
  in `.ai/backlog.md` lists them. The user lowered the target for these cases
  instead of a further round of small levers.
- **A second series for a case above its target** (the user's decision) —
  three runs per side do not separate a miss from the variation between
  runs: `composition_validation/one_of_100_branches`, whose code this plan
  does not change, measured 0.93 after Task 3, 1.16 in the first closing
  series and 1.04 in the second. With the lowest median of all six runs per
  side it is at 1.08.
- **The cases that miss the target after Task 3** are no reason to lower it:
  Tasks 4 to 12 close the gap, except for the loading cases on the generated
  inputs, which the entry "Loading the generated inputs" covers — the small
  fixes (Tasks 4 and 6 to 9), with one shared containment check (Task 4), and
  comment positions from the loader (Tasks 10 to 12).
- **Candidates named before the causes were measured:** a lookup that returns
  only the line is not built — after Task 3 a lookup costs about what it cost
  at `31d752ca`, and what remained was callers resolving one offset twice
  (Tasks 4, 6 and 7). Letting the lexer's whole-input fast path accept line
  breaks was not examined; it stays in `.ai/backlog.md`.
- **Loading the generated inputs:** `document_store_change` and
  `parse_and_validate` on the generated inputs are expected at 1.06 to 1.19
  times their reference after Tasks 8 and 9. What is left is spread over about
  ten conformance fixes of the parser, each costing 0.4 to 2 µs per 500 lines.
  A trial in a copy outside the repository measured the one lever found, on
  the events of 500 flat lines (reference 75.2 µs, with Tasks 8 and 9
  88.7 µs): scanning a value once 82.9 µs, with the key's value indicator
  found once 78.6 µs, and with the value read directly after its key, without
  a second pass through `step_in_document`, 64.3 µs. The user chose the first
  two (Tasks 13 to 15). **The direct read is not built:** it is correct only
  while every check of `step_in_document` does nothing for such a line, so a
  check added there later would be bypassed without a failing test. If Task 16
  misses the target, it goes back to the user.
- **The remembered length lives in the lexer, not in `Line`** — `Line` is
  public with public fields, so a new field would break the published API;
  the private field keyed by slice identity follows the pattern of
  `counted_content` in `src/lexer.rs`. It is recorded only when the scan ends
  at the end of the text or at a comment; a value indicator found by the scan
  takes today's path like every other end (design-advisor's judgment: it
  shortens only the error path).
- **The key's value indicator is passed on as a value** — not stored from the
  peek through interior mutability as in the trial, which would be the first
  in the crate and a side effect in a function that peeks (design-advisor's
  judgment). **It is its own task and stays only on a measured gain** (the
  user's choice): 3 % on two cases, in three alternating runs.
- **The key's value indicator is searched twice: the lever was dropped**
  (Task 15) — passing the offset from `peek_mapping_entry` to
  `consume_mapping_entry` measured `document_store_change/medium` at 0.98
  (177.1 µs before, 173.1 µs after) and `document_store_change/large` at
  0.99 (699.1 µs before, 693.6 µs after) of the time before, in three
  alternating runs against the task's baseline. Both are above the 0.97 the
  user set for keeping it, so the change was discarded and no code of it is
  in the repository.
- **The new API on `Document` is built as Security-Hybrid in this plan** —
  `comment_spans()` is behavior no existing test covers, which
  `risk-assessment.md` escalates; the user chose to proceed. Tasks 10 and 11
  add the tests.
- **What recording costs:** one check per event in the loader's stream and
  eight bytes per comment in its document, copied with the document. Paired
  runs in the copy showed no change of the load time; Task 11 bounds it at
  5 %. That is below the variation between single runs, so a miss is not
  measured again until it passes: it goes to the user with both numbers.
- **Semantic tokens stay the same** — every input state was checked against
  today's event scan in a copy: multi-document streams, comments before
  `---`, after `...` and after the last document, directive lines, a stream
  of comments only, a load that fails on the nesting limit or on a later
  syntax error (both leave the server without documents, so today's scan
  runs), and both loader modes. A load cannot succeed without consuming every
  event: `LoadState::run` returns `Ok` only at the end of the stream.
- **One recording place in the loader** — the stream type records in `next`,
  not at the five sites that consume a comment, and not in an adapter under
  the `Peekable`, which would record on `peek` and need shared mutable state
  (design-advisor's judgment). **`comment_spans` is a non-public field behind
  a method and takes no part in `PartialEq`** — follows the pattern of
  `line_index` in `rlsp-yaml-parser/src/node.rs`.
- **The containment check goes into `lsp_util.rs` with one lookup per
  offset** — follows the pattern of `span_contains` in `rlsp-yaml/src/hover.rs`.
- **The sibling limit of the selection walk** is a new constant, chosen by
  measurement in Task 6 and below sixteen, so that the tests of Task 5 reach
  both paths (design-advisor's judgment); the binary search stays
  for wide collections.
- **Tried in the copy and dropped, no measurable gain:** `with_empty_root`
  taking the event by reference. Passing the value indicator's offset from
  `peek_mapping_entry` to `consume_mapping_entry` measured none alone either;
  Task 15 measures it again on top of Task 14. Declined: skipping the
  comment scan when the text holds no `#` — Task 12 removes the scan for
  every text that loads.
- **`composition_validation` gets no case on the realistic input:** it
  measures branch probing of a schema on one fixed two-line document; the
  input is not what it measures. Its existing cases are inside the target.
- **`code_actions_unused_anchors` is outside the target and gets no case on
  the realistic input:** at `31d752ca` the call its cases time returns no
  action where today it returns one per anchor, so no time there compares.
  The group measures how the time grows with the number of anchors.
- **Formatter target moves to its own plan:** the formatter keeps the load of
  its final text that checks no value changed — correct data goes before
  speed. With that check a file with blank lines cannot reach the time of
  `31d752ca`; its target is about 1.7 times that time and is fixed in the
  plan that derives blank lines from the AST.
- **Glob matching stays as it is:** matching file globs over characters
  (commit `4fc47b5b`) costs about 20–30 % per schema match and is accepted as
  the price of `?` matching one character. Its cases are outside the target.
- **The realistic input before any fix:** on the flat inputs alone a shortcut can make a benchmark look recovered
  while real files are not.
- **Check order in the loader** — follows the pattern at
  `31d752ca:rlsp-yaml-parser/src/loader.rs:595-600` (check the next event,
  then resolve the line) and the early return in `attach_comment_on_line`.
- **Short-line path in `line_column`** — follows the pattern of `column_at`
  in `src/pos.rs` (ASCII check, else count characters) and the code of
  `31d752ca`; the distance is a multiple of the checkpoint step.
- **The checkpoint table is still built on every load** — building it lazily
  was declined: it costs 1–3 µs per 8 KB load and would need hand-written
  `PartialEq` and `Clone` for `LineIndex`. Building it only when a line is
  longer than the direct-count distance was declined as well: about 2 µs per
  8 KB load, less than the
  variation between runs, against a second state in the index that the
  availability guarantee would depend on.
- **Measured with Criterion locally, not in CI** — follows from rule
  `acceptance-criteria.md`: a criterion is a number the implementor can
  measure.

## Non-Goals

- Deriving the formatter's blank lines from the AST and removing its load of
  the formatted output (separate plan after this one)
- A guard against new regressions: instruction counts in CI and a test of the
  formatter's work relative to one load (separate plan after this one)
- Making the benchmarks of `rlsp-yaml-parser/benches` build without libfyaml;
  the guard plan decides whether it needs them
- Any change to schema glob matching
