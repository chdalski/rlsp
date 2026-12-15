**Repository:** root
**Status:** Completed (2026-12-15)
**Created:** 2026-12-15

## Goal

The test that checks the memory of the largest accepted
schema takes about a third of the workspace's test run,
because it searches for the largest accepted document
length of every schema shape again on each run. Give the
test the lengths as a table that it verifies on both sides
on every run, so that it still shows that the largest
accepted schema of each shape stays within the memory
target while it probes each shape only twice.

## Context

- The test is
  `largest_accepted_documents_of_each_shape_stay_within_the_memory_target`
  in `rlsp-yaml/tests/schema_memory.rs`. Its helper
  `largest_accepted` runs a binary search over document
  lengths for each shape of `shapes()` and stops when the
  gap between the largest accepted and the smallest
  rejected length is at most one fortieth of the accepted
  length.
- **Boundary** — for one shape, the pair of the largest
  accepted and the smallest rejected document length that
  this search ends with.
- The boundaries move when the budgets in
  `rlsp-yaml/src/schema/budget.rs`, the estimator, the
  sizes of the types the estimator charges
  (`rlsp-yaml/src/schema.rs`, the constants built from
  `size_of`), or the documents the test builds for a shape
  change.
- Only `rlsp-yaml/tests/schema_memory.rs` changes. No
  production code changes.
- `shapes()` and `Shape` are shared with `padding_shapes()`
  and with the test
  `full_size_documents_of_each_shape_are_rejected_within_the_memory_target`,
  which need no boundary.
- Risk categories: none. The change is test code that calls
  existing entry points with the inputs it builds today.

## Steps

- [x] Replace the search in the test with the table
- [x] Keep the search as an ignored helper

## Tasks

### Task 1: Check the largest accepted schema at fixed boundaries

The test takes each shape's boundary from a table and
probes the shape at both lengths. The search stays as an
ignored test that prints the table's rows. If a probe at a
rejected length peaks above `PEAK_TARGET`, that is a defect
of the server that the search never looked for: stop and
put it to the user before changing the check.

Review path: Reviewer-only

- [x] The test probes every shape of `shapes()` at exactly
      two lengths, the two of its boundary, and runs no
      search
- [x] The table holds, for every shape of `shapes()`, the
      boundary that the search finds at the task's baseline
      commit, and names the shape in each row
- [x] The test fails when the probe at the accepted length
      is rejected, when the probe at the rejected length is
      accepted, when a shape of `shapes()` has no row, when
      a row names no shape of `shapes()`, and when two rows
      name the same shape; each of these messages names the
      shape or the row and the ignored test that prints the
      rows
- [x] The test fails when the peak of the accepted probe
      or of the rejected probe is above `PEAK_TARGET`; this
      message names the shape and the peak and does not
      point to the ignored test
- [x] The peak of the probe at the accepted length is
      checked only when that probe was accepted
- [x] An ignored test runs the search for every shape and
      prints one line per shape that can replace the
      shape's row in the table as it is, and its `#[ignore]`
      reason gives the full command that runs it and shows
      its output
- [x] Pasting the printed lines over the table's rows
      leaves `cargo fmt --check` and
      `cargo clippy --all-targets` clean
- [x] A reader of the table can tell from its comment what
      a row holds and what change makes the rows stale
- [x] No doc comment in the file describes a return value
      or behavior the code no longer has
- [x] `cargo fmt --check`, `cargo clippy --all-targets`,
      `cargo build` and `cargo test` pass

## Decisions

- **Fixed boundaries, not the search:** the search repeats
  on every run what changes only with the budgets, the
  estimator or the charged types.
- **Both lengths are probed:** the probe at the rejected
  length shows that the accepted length is still the
  largest one within the search's tolerance, so a stale row
  fails the test.
- **Tolerance unchanged:** the table holds the pair the
  search ends with, so the test keeps the tolerance of one
  fortieth.
- **The search stays as an ignored test:** it is the way to
  find the rows again after a change that moves a boundary.
- **The peak of the rejected probe is checked too:** this
  goes beyond what the search checked. Just above the
  boundary a parse reads all its documents before it is
  rejected, and the file's header promises that a parse is
  rejected before it exhausts memory.
- **Rows name their shape (settled):** a table matched to
  `shapes()` by position leaves a new shape unprobed and
  gives a reordered shape another shape's row. Follows the
  pattern at `rlsp-yaml/tests/schema_memory.rs`,
  `padding_shapes()`, which declares its shapes as a table
  of name and value. The boundary is not a field of
  `Shape`, because `padding_shapes()` and the full-size
  test have none. A row that names no shape and a second
  row for a shape fail the test as well, so that no row
  stays in the file unchecked.
- **The ignored test prints rows ready to paste and names
  its command (settled):** follows the pattern at
  `rlsp-yaml/tests/lsp_lifecycle/stack_depth.rs`, whose
  ignored tests give their command in the reason, and the
  decision to keep the search as an ignored test.
- **Failure messages tell a moved boundary from a missed
  memory target (settled):** follows from the decision
  that a stale row fails the test: the message has to say
  that the row is stale, and a peak above the target is
  not a stale row.
- **The table against the rule on concrete values in
  tests:** the rule in `.claude/rules/simplicity.md` is
  about values nobody maintains. Every run checks both
  lengths of every row, so a stale value fails the test.

## Non-Goals

- Lowering the budgets for the test through a hook in
  production code
- Moving the test behind `--ignored` or a release build
- Changing the fake proxy or how documents are generated
- Changing the other tests of the file
