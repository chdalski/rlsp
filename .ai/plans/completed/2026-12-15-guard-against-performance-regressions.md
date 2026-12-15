**Repository:** root
**Status:** Completed (2026-12-15)
**Created:** 2026-12-15

# Guard Against Performance Regressions

## Goal

A series of small fixes made loading a document about 60 % slower and
completion about four times slower before anyone measured it. Speed may get
worse only by a decision of the user: after every plan that changes source code
of the crates, a loss above the agreed limit against the last release reaches
the user before anything is pushed.

## Context

- **The guard** is the measurement this plan adds: a shell script in the
  repository that prints, per guard case, the instruction count at the
  reference, the count of the current state, their ratio and the case's limit,
  and fails when a ratio is above its limit.
- **Guard case:** an existing Criterion case, named by its package, its bench
  target and its Criterion name. The guard runs the bench binary in Criterion's
  test mode, in which a case runs its routine once, with that one case
  selected, under valgrind's callgrind tool, and counts only the instructions
  inside Criterion's `Bencher::iter`. A guard case therefore measures through
  `Bencher::iter`; a case that measures through another method of `Bencher`
  counts its setup too or counts nothing.
- **Reference:** the newest commit reachable from `HEAD` that carries a
  release tag `rlsp-yaml-v<version>` or `rlsp-yaml-parser-v<version>`. One
  release commit can carry a tag of each crate. Both sides are built and run
  in the same session: the reference from an export of that commit with its
  own toolchain and lockfile, the current state from the working tree.
- **Limit and allowance:** a case's limit is the highest ratio of its current
  count to its count at the reference that passes: 1.01. An allowance is a
  line in a file next to the script that names a release tag, a guard case,
  the ratio the user accepted for it, and the plan that recorded it. It
  applies when its tag points at the reference commit; the case's limit is
  then the accepted ratio times 1.01. An allowance whose tag points elsewhere
  is stale. At most one allowance applies to a case: a new one replaces it.
- **Environment:** the guard needs `valgrind` and, to link the parser's bench
  binary, libfyaml. The dev container installs `libfyaml-dev`
  (`.devcontainer/Dockerfile`); the user adds valgrind to it outside this
  plan. Until then valgrind runs from an unpacked copy that the environment
  variables `PATH`, `VALGRIND_LIB` and `VALGRIND_OPTS` point to. CI has no
  valgrind.
- **Risk categories:** the script exports a commit of this repository, builds
  it and runs its bench binaries; it reads the allowance file and the output
  of valgrind. It takes no input from outside the repository.

## Steps

- [x] Settle the design and the open questions with the user
- [x] Add a realistic input to the parser's benchmarks
- [x] Make completion yield the keys of the document in document order
- [x] Add the guard script, its allowance file and the tests of its comparison
- [x] Wire the guard into the project's conventions and the Completion procedure
- [x] Record the loss the guard reported at the end of this plan

## Tasks

### Task 1: The parser's benchmarks get a realistic input

The parser's `throughput` bench gets one case for `load` and one for
`parse_events` on a document like the server's realistic input, so that the
guard measures the parser's comment and position paths directly.
`generate_realistic_yaml` in `rlsp-yaml/benches/fixtures/mod.rs` builds the
server's input; the parser's inputs (`rlsp-yaml-parser/benches/fixtures.rs`)
are generated documents and a Kubernetes manifest, which holds no comment, no
non-ASCII text and no long line. The new input is a copy in the parser's own
fixtures: the two crates package their bench fixtures separately.

Review path: Reviewer-only

- [x] The groups `throughput/rlsp` and `throughput/rlsp_events` each have a
      case on an input that holds comments, blank lines, block scalars,
      non-ASCII text, nesting, and one line longer than 1024 bytes
- [x] Both new cases measure through `Bencher::iter`, and the bench fails at
      setup when the input does not load without error
- [x] Every existing case of `rlsp-yaml-parser/benches` keeps its name and its
      input
- [x] A reader of `rlsp-yaml-parser/docs/benchmarks.md` finds what the new
      input contains and which groups measure it; the page gets no result
      numbers for it
- [x] The module documentation of the `throughput` bench says correctly which
      groups have a libfyaml counterpart
- [x] `cargo bench -p rlsp-yaml-parser --bench throughput -- --test` passes,
      and so do `cargo fmt --check` and `cargo clippy --all-targets`

### Task 2: Completion yields the keys of the document in document order

Key completion without a schema match offers the keys of the sibling entries.
On a key and in an item of a sequence it collects them in a hash set and
iterates it, so the order of the answer, and which keys survive the cap on the
number of items, follow the random hash seed of the server process. The guard's
completion case counts differently from run to run for that reason. The keys
now come in the order of their first occurrence in the document, each once.
`complete_on_key` in `rlsp-yaml/src/completion/completion_drivers.rs` also
builds its set of present keys only where a schema uses it. Keys that a schema
contributes keep their order.

Review path: Security-Hybrid

- [x] On a key of a mapping, in an item of a sequence, and on a blank line of
      a sequence, completion without a schema returns the sibling keys in the
      order of their first occurrence in the document, each once, without the
      key under the cursor where it left that key out before
- [x] With more distinct sibling keys than the cap allows, completion returns
      the first ones in document order
- [x] Tests through `complete_at` assert both, with the order of the returned
      items compared as returned, not sorted first
- [x] On a key, completion builds no set of present keys when no schema
      applies there
- [x] Every existing completion test passes; the comment of the test helper
      that sorts labels says correctly why it sorts
- [x] `rlsp-yaml/docs/feature-log.md` tells a user the order of key
      suggestions from the document and which ones a long list keeps
- [x] Ten runs of the guard case `completion/realistic` under the guard's
      valgrind call give counts within 0.4 % of each other, and the review
      request reports them and the count before the task
- [x] `cargo test -p rlsp-yaml`, `cargo fmt --check` and
      `cargo clippy --all-targets` pass

### Task 3: The guard script compares instruction counts with the last release

Add the guard: the shell script that measures the guard cases at the reference
and at the current state and fails on a case above its limit, the allowance
file it reads, and tests of its comparison that run without valgrind as a step
of the `Test` job in `.github/workflows/ci.yml`. The comparison is the part a
silent error would hide in: a guard that prints 1.00 for a case that lost 3 %
reports nothing.

The guard cases are:

- from `rlsp-yaml/benches`, the cases on the realistic input of the groups
  `parse_and_validate`, `document_store_change`, `schema_validation`,
  `semantic_tokens`, `completion`, `hover_and_references`, `selection_ranges`,
  `validators_individual` and `formatter`, and the `medium` case of
  `parse_and_validate` and of `document_store_change`;
- from `rlsp-yaml-parser/benches/throughput.rs`, the `load` and the
  `parse_events` case of the Kubernetes manifest, of `medium_10KB`, and of the
  realistic input.

Review path: Security-Hybrid

- [x] Run without arguments, the script measures every guard case at the
      reference and at the current state and prints the reference it used,
      as commit and tags, and one row per case: name, count at the reference,
      current count, ratio, limit
- [x] The script exits non-zero and names the cases when a ratio is above its
      limit; it exits zero when none is
- [x] An allowance that applies sets the limit of its case to its accepted
      ratio times 1.01; a stale allowance changes no limit and is reported as
      stale; two allowances that apply to one case fail the run
- [x] A guard case that the reference lacks is reported as without reference
      and does not fail the run; a guard case that the current state lacks
      fails it
- [x] The script fails, with a message that names the cause, when valgrind is
      not found, when a build fails, when a bench binary reports an error, and
      when a case counts zero instructions; it never skips a case silently
- [x] Given a commit as argument, the script uses that commit as the reference
- [x] The build of a reference is reused by a later run against the same
      reference; nothing the script writes appears in `git status`
- [x] Tests feed the comparison with fixed counts, without valgrind, and
      cover: a ratio above the limit, a ratio at the limit, an allowance that
      applies, an allowance that names the other of two tags on the reference
      commit, a stale allowance, two allowances that apply to one case, a case
      without reference, a case missing in the current state, and a zero count
- [x] CI runs these tests
- [x] The review request reports a run with `HEAD` as the reference, in which
      every ratio is between 0.995 and 1.005, and a run against a copy of the
      repository with a deliberately added cost in the parser, which exits
      non-zero and names a parser case and a server case
- [x] The review request reports the duration of a run with a reference that
      was not built before and of a run with one that was

### Task 4: The guard is part of the conventions and of Completion

The guard runs only if the procedure the lead follows at the end of a plan
names it. The root `CLAUDE.md` holds the project's commands and conventions:
it says what the guard is and when it applies. `.claude/CLAUDE.md` holds the
lead's Completion procedure: it says when to run what the project names and
what follows from the result. `.claude/rules/introduced-defects.md` already
counts a measured runtime cost that the plan does not accept as a defect that
goes to the user, and stays as it is.

Review path: Reviewer-only

- [x] The root `CLAUDE.md` gives the guard's command under Build and Test and
      in its Conventions
- [x] From the Conventions an agent can tell: whether its plan triggers the
      guard — its commits change a file under the `src/` directory of
      `rlsp-yaml-parser`, `rlsp-yaml` or `rlsp-fmt`; what to install before
      running it; which changes to a benchmark case break the guard; and how
      a loss is recorded — only after the user accepted it, as an allowance
      that names the plan and replaces an allowance that applies to the same
      case, added by a task that also removes the stale allowances
- [x] The Conventions give no value of the limit
- [x] The Completion procedure in `.claude/CLAUDE.md` tells the lead to run
      the performance measurement that the project's `CLAUDE.md` names, with
      its default reference, when the plan meets the trigger named there,
      before the user review, and to show its result in the user review
- [x] It tells the lead that a case above its limit goes to the user with two
      answers: optimize, as new tasks of the plan, or accept, as a new task
      of the plan that adds the allowance and passes the Reviewer; a case
      within its limit needs no decision
- [x] It tells the lead that a measurement that fails for another reason goes
      to the user with its cause, and that nothing is pushed on a missing
      measurement without the user's answer
- [x] The procedure names no script, path, tag pattern or number of this
      project
- [x] Every other step of `.claude/CLAUDE.md` that describes what happens
      between the last task and the push agrees with the new text

### Task 5: The loss the guard reported for this plan is recorded

The guard, run at the end of this plan against the last release, reports the
case `rlsp-yaml-parser:throughput:throughput/rlsp_events/parse_events/medium_10KB`
at a ratio of 1.0111. The user accepted it. The allowance file gets its first
allowance, and the Conventions say what caused the report, so that the next
agent who changes a bench file expects it.

Review path: Reviewer-only

- [x] `scripts/perf-guard-allowances` holds one allowance: for that case, with
      a release tag of the reference commit, the ratio the guard printed, and
      this plan's name
- [x] The Conventions in the root `CLAUDE.md` say that a change to the bench
      file of a guard case can shift the counts of its cases without any
      change to the crate's code
- [x] The review request reports a run of the guard with its default
      reference that exits zero and reports no allowance as stale

## Decisions

- **What is measured:** instructions counted by valgrind's callgrind tool, not
  time — time varies by about 10 % between runs in the agents' container.
- **When:** at the end of a plan, before the user's review — the machine is
  quiet then, the user decides on the push in that review, and the plan can
  still take tasks that optimize. Declined: inside `cargo test`, which runs in
  parallel and often and would need two builds; a push hook, which holds up
  every push by minutes and can be bypassed; CI only, which reports after the
  push.
- **Trigger:** mechanical — every plan whose commits change source code of the
  crates. A plan does not declare itself relevant: each of the fixes that
  caused the loss looked harmless alone. A plan that changes only
  dependencies, the Rust toolchain or a build profile does not trigger the
  guard, because the trigger covers the crates' own source code only. A loss
  such a plan causes shows at the next plan that triggers the guard — unless a
  release is merged first: then the loss is part of the new reference and is
  never measured.
- **Reference:** the last release — merging a release is the user's own act.
  Declined: a fixed commit written in the script, which moves only by a
  commit of its own. The newest release commit of either crate counts,
  because the two crates can be released separately (follows from this
  decision).
- **Limit:** 1 % per case. Between two releases at most that much stays
  unseen per case; three runs of the formatter's realistic case differed by
  0.16 %, which leaves no room for a lower limit.
- **How it is built:** the existing Criterion cases run under callgrind,
  counted inside `Bencher::iter`; no new dependency and no second set of
  benchmark cases. Declined: gungraun — its runner must match the library's
  version exactly, so the reference and the current state would often need
  two installs, and it needs bench files of its own.
- **The parser is measured directly:** it is a published library of its own,
  and a loss in it is diluted below the limit when measured through the
  server. Its cases come from the `throughput` bench, which links libfyaml;
  the guard therefore needs libfyaml. Declined: a bench binary without the
  FFI — it would duplicate the cases.
- **Counts are not committed:** they depend on valgrind, the C library and
  the toolchain; both sides are measured in the same session.
- **An accepted loss is an allowance line, added by a reviewed task of the
  plan that caused it.** Without it, every later plan before the next release
  would fire on the same loss. A release ends an allowance, because the
  allowance names its tag.
- **An allowance holds the accepted ratio, and its case's limit is that ratio
  times 1.01** — a later plan may add up to the limit on top, as for every
  other case (follows from the decision on the limit).
- **One allowance per case:** a further accepted loss on the same case
  replaces the line, and the script rejects two that apply — which of two
  ratios counts is then never a question.
- **An allowance applies by the commit its tag points at,** so that either tag
  of a joint release works (follows from the decision on the reference).
- **A missing valgrind fails the guard** (follows from the mechanical
  trigger: a skipped measurement is an unnoticed one).
- **The script task runs as Security-Hybrid with tests of its comparison** —
  the script is new behavior that no existing test covers
  (`risk-assessment.md`, escalation trigger 2).
- **The realistic parser cases are added although they have no reference
  until the next release** — the release that is the first reference was cut
  before this plan; the guard reports the cases until then.
- **The Completion procedure changes in `.claude/CLAUDE.md` and stays
  generic;** the project's facts stand in the root `CLAUDE.md` — a step that
  the Completion procedure does not name is one the lead can miss, and the
  files under `.claude/` serve more than this project.
- **The measured process runs without the C library's per-thread allocator
  cache** (`GLIBC_TUNABLES=glibc.malloc.tcache_count=0`; gate demand taken in
  Task 3): with the cache the allocator took a different number of
  instructions from run to run for the same calls, up to 8 % on a small case,
  so two measurements of one commit left the band Task 3 requires. Without it
  ten runs of each guard case stay within 0.12 %, except the completion case
  (see the next entry). Allocations therefore weigh more in the guard than in
  production; both sides are measured alike.
- **Completion yields the keys of the document in document order:** the
  completion case counted up to 0.67 % differently from run to run, because
  completion iterated a hash set of keys, whose order follows the random hash
  seed of the process, and the order of allocations followed it. Declined:
  dropping the case, which leaves completion, a path the Goal names,
  unguarded; and measuring every case several times, which multiplies the
  guard's duration and still leaves a chance of a deviating count.
- **Until a release contains Task 2, the reference count of the completion
  case keeps that spread:** the guard measures the reference from the
  release's code, which still iterates the hash set. Until then the ratio of
  that case can read up to 0.67 % too high or too low, so a loss on it
  between about 0.3 % and 1.7 % may or may not exceed the limit. A run that
  fails on this case alone in that time goes to the user like any case above
  its limit. The next release ends the window.
- **The completion case may still spread by up to 0.4 % between runs**
  (lowered by the user from 0.2 %): forty runs after the change spread by
  0.28 %. What remains comes from lookups in the schema's hash map of
  properties, whose probing follows the random hash seed; a fixed seed would
  remove it and open the map to chosen collisions. It stays below the band
  Task 3 requires.
- **The order is that of first occurrence in the document** (follows the
  pattern at `rlsp-yaml/src/completion/navigation.rs`, where
  `collect_sibling_keys_ast` already returns declaration order), **built from
  a list and a set of seen keys** (follows the pattern in `merge_completions`
  in `rlsp-yaml/src/completion/completion_items.rs`); no new dependency.
- **Keys that come from a schema keep their unspecified order** (the user
  declined the design-advisor's proposal to sort them): it costs a sort on
  every schema completion, and no guard case needs it. It goes to
  `.ai/backlog.md`.
- **The set of present keys is built only where a schema uses it:**
  `complete_on_key` built it on every call.
- **The completion task runs as Security-Hybrid with tests of the order** —
  the user's choice at the escalation for a behavior change that no existing
  test covers (`risk-assessment.md`).
- **A guard bench that the reference does not have is no failure** (follows
  from Task 3's criterion on cases without a reference): its cases are
  reported as cases without a reference, like a case that an existing bench
  does not have yet.
- **The builds of other references are removed before a new reference is
  built:** each takes several hundred
  megabytes.
- **The loss on `parse_events/medium_10KB` at the end of this plan is
  accepted:** the parser's code is unchanged since the release, and every
  function of the parser counts the same in both profiles. The difference
  lies in the bench binary's own loop that counts and drops the events, which
  the compiler lays out differently since Task 1 changed the bench file.
  Declined: hardening the bench first, which changes the file again and still
  needs the allowance until the next release; and taking the realistic parser
  input out again, which leaves the parser's comment and position paths
  unmeasured.

## Non-Goals

- Installing valgrind in the dev container — the user does this
- Guarding memory use: the guard counts instructions only; the memory tests
  and the parser's `memory` bench stay as they are
- A benchmark run in CI, and a timed run before a release
- Guarding the commits that reach `main` without a plan, such as merged
  Dependabot pull requests (see the Decisions entry on the trigger)
- Recovering the loading time that is still above release 0.14.0
  (`.ai/backlog.md`)

## Task Notes

- **Task 2:** The files of Task 3 lie uncommitted in the working tree while
  this task runs (`scripts/`, `.github/workflows/ci.yml`). The valgrind call
  of the criterion is the one in `scripts/perf-guard.sh` there. The commit of
  this task leaves those files out.
- **Task 3:** In the agents' container libfyaml lies in `/usr/local/lib`,
  which the linker does not search: the parser's bench binary links only with
  `LIBRARY_PATH=/usr/local/lib` in the environment. The script does not set
  the variable; it leaves the environment of the build as it finds it.
- **Task 4:** CI runs the guard's tests with `bash scripts/perf-guard-test.sh`,
  and `cargo test` does not run them. Name that command under Build and Test
  next to the guard's own command, so that an agent who changes the script
  finds its tests.
