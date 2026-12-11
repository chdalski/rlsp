**Repository:** root
**Status:** InProgress
**Created:** 2026-12-11

# Recover the Parser's Performance

## Goal

Since release rlsp-yaml 0.14.0 / rlsp-yaml-parser 0.11.3 (commit `31d752ca`)
loading a document and every feature that resolves positions got slower:
completion about four times, semantic tokens about twice, loading by about
60 %. Bring every benchmark of `rlsp-yaml/benches`, outside the groups Context
excludes, back to at most 10 % above its time at `31d752ca`, measured on the
existing inputs and on one that looks like a real file. This plan prepares the plan that derives the formatter's blank
lines from the AST, and the plan that guards against new regressions.

## Context

- **Inputs of the benchmarks:** `rlsp-yaml/benches/fixtures/mod.rs` generates
  flat `key: value` lines only. The **realistic input** of this plan is one
  new benchmark input that holds all of: comments, blank lines, block scalars,
  non-ASCII text, nesting, and one line longer than 1024 bytes.
- **Reference and target:** the reference of a benchmark case is its time at
  `31d752ca`; the target is at most 1.10 times the reference. Both sides are
  measured in the same session on the same machine with Criterion, each as the
  lowest median of three runs: the timing of the agents' container varies by
  up to about 10 % between runs. A case that the benchmarks of `31d752ca` lack is
  measured there by building today's case against an export of that commit;
  the bench code differs from today's only where the API it calls differs.
- **Benchmarks outside the target:**
  - the `formatter` group: it loads each document three times; the plan that
    derives blank lines from the AST carries its target;
  - the `schema_glob_matching` group: see Decisions;
  - the `code_actions_unused_anchors` group: it has no reference, see
    Decisions.
- **Risk categories:** both changes are in code that processes untrusted
  input; the column lookup carries an availability guarantee against
  attacker-shaped input (a megabyte-long line).
- The benchmarks of `rlsp-yaml-parser/benches` link libfyaml, which the
  agents' environment lacks; this plan measures through `rlsp-yaml/benches`.

## Steps

- [x] Add the realistic benchmark input and measure the reference
- [x] Restore the loader's check order
- [ ] Shorten the column lookup on short lines
- [ ] Measure every case against its target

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

- [ ] `line_column` returns the same result as before the change at every
      offset; the comparison tests against `old_line_column` in `src/pos.rs`
      and the `line_column_*` tests in `tests/robustness.rs` pass with their
      assertions unchanged
- [ ] Tests cover offsets one below, at and one above the distance, with one-,
      two-, three- and four-byte characters across it, and the edge offsets
      (between `\r` and `\n`, inside a character, past the end) on a line
      shorter than the distance
- [ ] Every doc comment in `src/pos.rs` that states the work of a column
      lookup (`CHECKPOINT_STEP`, `LineIndex`, `line_column`) describes both
      paths and the bound per call as it now is
- [ ] The long line of the realistic input is longer than the distance, so the
      benchmarks reach the checkpoint path
- [ ] The review request reports reference, measured time and ratio for
      every case of `rlsp-yaml/benches` that has a reference, and the measured
      time of the `code_actions_unused_anchors` cases, measured as Context
      describes
- [ ] `cargo fmt --check`, `cargo clippy --all-targets` and `cargo test` pass

### Task 4: Every case meets its target

The closing measurement of the plan. After Task 3 the cases on the realistic
input are within the target; cases on the generated flat and nested inputs
are 12 to 51 % above their reference. The tasks that close this gap are added
ahead of this one by a revision, once the causes are measured.

Review path: Reviewer-only

- [ ] Every case of `rlsp-yaml/benches` outside the groups `formatter`,
      `schema_glob_matching` and `code_actions_unused_anchors` is at most 1.10
      times its reference, measured as Context describes; the review request
      reports reference, measured time and ratio for every case
- [ ] The review request reports the `formatter` and
      `code_actions_unused_anchors` cases as well, as the starting point of
      the plans this one prepares

## Decisions

- **Target:** every benchmark case outside the groups Context excludes at
  most 10 % above its time at `31d752ca`, on the realistic input too — 10 % is the run-to-run variation of the
  environment the agents measure in.
- **The cases that miss the target after Task 3** are no reason to lower it:
  the plan is revised with the tasks that close the gap, ahead of Task 4.
  Candidates known today: a lookup that returns only the line for callers that need no column
  (a new public method), and letting the lexer's whole-input fast path accept
  line breaks (`.ai/backlog.md`).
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
  `PartialEq` and `Clone` for `LineIndex`.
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
