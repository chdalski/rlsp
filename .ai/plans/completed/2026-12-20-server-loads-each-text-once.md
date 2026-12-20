**Repository:** root
**Status:** Completed (2026-12-20)
**Created:** 2026-12-20

# The server loads each text once

## Goal

On every open and every change of a document, `rlsp-yaml`
loads the text twice — once for the document store, which
the requests read, and once for the diagnostics — and the
formatting requests load it a third time, with a loader
definition of their own. After this plan the server loads
a text once: the store keeps the whole load, the
diagnostics, the requests and the formatter all work on
that one load, and requests share it instead of copying
it. Diagnostics, answers and formatted text can then no
longer come from different loads, and the server's
function names say what the code then does.

## Context

- **Load** — the result of loading one text with the
  server's loader: `ParseResult` in
  `rlsp-yaml/src/parser.rs` (the documents and the load's
  diagnostics). **Stored load** — the load the document
  store holds for an open document, together with its
  text, behind a shared pointer. **Pending limit change** —
  the window in which the settings already hold a new
  `maxNestingDepth` and the store still holds the loads
  made with the old one.
- Today's flow, all in `rlsp-yaml/src/`:
  `DocumentStore::open`/`change`/`reparse_all`
  (`document_store.rs`) load and keep only the documents;
  `Backend::parse_and_publish` (`server.rs`) loads the same
  text again and runs the validators;
  `did_change_watched_files` loads every open document
  again without storing; `read_document` deep-copies the
  stored documents for every request; `formatting` and
  `range_formatting` call `format_yaml`, which loads the
  text with `YamlFormatOptions::loader()`
  (`editing/formatter/options.rs`), a second definition of
  the loader in `parser::parse_yaml_with_limit`. Code
  actions and on-type formatting already format from the
  stored documents.
- tower-lsp runs the server's handlers in one task
  (`buffer_unordered` in its `transport.rs`), so two
  handlers interleave only at an `await`.
- Specification: Language Server Protocol 3.17, Text
  Document Synchronization (`textDocument/didOpen`,
  `didChange`, `didClose`) and `publishDiagnostics`. It
  requires a client to open a document before it sends
  changes for it.
- Risk categories: untrusted input (the path on which text
  from the client is loaded and validated changes), and the
  `maxNestingDepth` limit, a stack guard, whose value must
  keep reaching every load.
- The local branch `plan/load-signature` changes
  the `LoadError::Parse` match arms in `parser.rs`
  (`parse_yaml_with_limit`, `message_without_position`)
  and is rebased onto `main` after
  this plan. No task changes those match arms.
- Apart from the behavior changes that Decisions names,
  every task keeps what a client observes: published diagnostics
  and every request's answer.
- Criteria for every task: `cargo fmt --all --check`,
  `cargo clippy --workspace --all-targets` and
  `cargo test --workspace` pass.

## Steps

- [x] Clarify the design and the behavior changes with the
      user
- [x] Pin today's agreement of diagnostics and stored load
- [x] Make the duplicate-key check count the same from run to run
- [x] Add the bench case through the server
- [x] The store keeps the load; validation reads it
- [x] Requests share the stored load
- [x] One loader definition
- [x] The formatter works on the stored load
- [x] Performance measurement and user review of Tasks 1
      to 7
- [x] Name two server functions after what they do
- [x] Performance measurement and user review of Task 8

## Tasks

### Task 1: Pin that diagnostics and answers agree

Tests through the server pin, before any change, that the
published diagnostics and the request answers describe the
same load. They cover the cases the later tasks touch and
that no lifecycle test asserts today.

Review path: Reviewer-only

- [x] A lifecycle test opens a text with a syntax error and
      asserts the published syntax diagnostic and that a
      request on the document answers as for a text that
      did not load
- [x] A lifecycle test changes a valid document into one
      with a syntax error, and back, and asserts
      diagnostics and a request's answer after each change
- [x] A lifecycle test changes `maxNestingDepth` so that an
      open document goes over the limit, and back, and
      asserts diagnostics and a request's answer after each
      change
- [x] A lifecycle test sends a watched-file event and
      asserts that every open document gets its
      diagnostics again, unchanged
- [x] All new tests pass against the code as it is, with no
      change to production code

### Task 2: The duplicate-key check counts the same from run to run

`validate_duplicate_keys` collects the keys of each mapping
in a hash set with a random seed, so the same document
takes a different number of instructions in every process.
The guard case `validators_individual/validate_duplicate_keys/realistic`
therefore does not repeat its count today, and neither
would any case that runs the validators through the
server, such as the one Task 3 adds. The check gets a
collection whose work does not depend on a per-process
seed. Behavior-preserving: the tests in
`validation/validators/duplicate_keys.rs` and the
duplicate-key lifecycle tests pin the diagnostics.

Review path: Security-Hybrid

- [x] Three measurements of
      `validators_individual/validate_duplicate_keys/realistic`
      under the guard's callgrind setup give the same
      count; the handoff states them
- [x] The duplicate-key diagnostics are unchanged: the
      named tests pass with their assertions unchanged
- [x] `scripts/perf-guard.sh` reports no case above its
      limit; the handoff states the ratio of the
      duplicate-key case and of `parse_and_validate/realistic`

### Task 3: A bench case measures a change through the server

A durable benchmark case sends one `didChange` through
`Backend` — store, load, validators, publish — so that
later plans see a loss on this path. It is added before
the store changes, so that the gain of Task 4 can be
measured once with it. The case has no reference at the
last release; the guard reports that and compares it from
the next release on.

Review path: Reviewer-only

- [x] `rlsp-yaml/benches/latency.rs` has a case that
      measures one `didChange` of the `realistic` fixture
      through `Backend`, inside `Bencher::iter`
- [x] The case runs on an initialized server whose client
      side is read, so that publishing the diagnostics is
      part of the measured work
- [x] The case's settings keep the measured path free of
      network access and of schema validation: no schema
      is associated and no schema source is consulted
- [x] The case is in the guard's case list in
      `scripts/perf-guard.sh`, and
      `bash scripts/perf-guard-test.sh` passes
- [x] Two measurements of the case under the guard's
      callgrind setup give the same count; the handoff
      states both counts
- [x] The handoff states the case's instruction count on
      the code before Task 4

### Task 4: The store keeps the load, and validation reads it

The store keeps text and load as one stored load and
hands it to the caller that stored it. `parse_and_publish`
validates that stored load and loads nothing. A watched-file
event validates the stored loads. This removes the second
load per open, change and limit change, and every load per
watched-file event. The unopened-document criterion rests
on LSP 3.17, "Did Change Text Document": a client must
open a document before it changes it.

Review path: Security-Hybrid

- [x] Outside tests, no code in `server.rs` calls
      `parse_yaml`, `parse_yaml_with_limit` or a loader;
      the two formatting handlers still call `format_yaml`,
      which Task 7 changes
- [x] `open`, `change` and the reparse after a limit change
      return the stored load they wrote; validation
      receives that stored load, not a text to load
- [x] The syntax diagnostics a client sees come from the
      stored load; the tests of Task 1 and the lifecycle
      tests in `validators_integration.rs`,
      `nesting_depth.rs` and `watched_files.rs` pass with
      their assertions unchanged
- [x] A `didChange` for a document that was never opened
      publishes no diagnostics; a lifecycle test asserts it
- [x] A watched-file event during a pending limit change
      publishes the diagnostics of the stored load; a test
      asserts it at the level where the window can be
      produced deterministically
- [x] The check that drops a stale validation result
      (`load_is_current`) still compares the text
- [x] The handoff states the instruction count of the
      Task 3 case after this task, next to the count before,
      and the count after is lower
- [x] The comments that describe the load flow describe the
      new one, including the comment on the
      `parse_and_validate` case in `benches/hot_path.rs`,
      which calls its work the path of every keystroke

### Task 5: Requests share the stored load

Every request that needs the documents takes the stored
load from the store and no longer copies text and tree.
The helper type that exists only to avoid that copy
(`LoadedDocuments`) goes away. Behavior-preserving: the
lifecycle tests in `rlsp-yaml/tests/lsp_lifecycle/` pin
every request's answer.

Review path: Reviewer-only

- [x] No request handler in `server.rs` clones the stored
      documents or the stored text to read them
- [x] `LoadedDocuments` and its variants are removed
- [x] `cargo test -p rlsp-yaml` passes with the assertions
      of the lifecycle tests unchanged

### Task 6: One loader definition

The loader configuration (lossless, with the nesting
limit) exists once, in `parser.rs`; the store and the
formatter both use it. Behavior-preserving: the formatter
fixtures (`tests/fixtures/formatter/`), the Prettier
comparison (`tests/formatter_prettier.rs`) and the
nesting-depth lifecycle tests pin it.

Review path: Reviewer-only

- [x] One function in `parser.rs` builds the loader from a
      nesting limit; `parse_yaml_with_limit` and
      `YamlFormatOptions::loader()` both use it, and no
      other `LoaderBuilder` call configures a loader for
      document text in `rlsp-yaml/src/` outside tests
- [x] The match arms of `parse_yaml_with_limit` are
      unchanged
- [x] The comments that say where the loader is defined and
      who loads with it describe the new state
- [x] The named tests pass with their assertions unchanged

### Task 7: The formatter works on the stored load

`textDocument/formatting` and `rangeFormatting` format a
copy of the stored documents and load nothing. The
formatter gets an entry that takes loaded documents;
`format_yaml` becomes "load, then that entry", so every
existing formatter test runs the code the server runs.
The formatter still loads its own output to place blank
lines and to check the data; that is a different text.

A text that loads to zero documents — only comments, only
blank lines, `...` — is still formatted (`"  # c\n"`
becomes `"# c\n"`), and a text that does not load still
gets no edit. The store therefore tells "loaded, zero
documents" from "did not load", and keeps the nesting
limit each stored load was made with.

Review path: Security-Hybrid

- [x] The formatter has a public entry that takes the text
      and its loaded documents; `format_yaml` loads and
      calls it
- [x] For every formatter fixture and every input of the
      Prettier comparison, the entry called with the load
      the store makes for that text returns the same text
      as `format_yaml`; a test asserts it over the whole
      set
- [x] `formatting` and `range_formatting` call neither
      `format_yaml` nor a loader; both go through one
      shared helper. With that, the store is the only code
      that loads the text of an open document
- [x] The stored documents are unchanged after a formatting
      request that removes a duplicate key; a test asserts
      it
- [x] Lifecycle tests: a comment-only document, a
      blank-line-only document and `...` each get the edit
      `format_yaml` gives; a document with a syntax error
      gets no edit
- [x] A formatting request during a pending limit change
      formats with the limit of the stored load; a test
      asserts it at the level where the window can be
      produced deterministically
- [x] The code actions that check their own output use the
      limit of the stored load as well; a test asserts it
      at the level where the pending limit change can be
      produced deterministically
- [x] The other readers of the store still see "no
      documents" for a text that loads to zero documents
- [x] The lifecycle tests in `formatting_integration.rs`
      and `format_options.rs` and the formatting tests in
      `server.rs` pass with their assertions unchanged
- [x] The comments on the store and on the formatter's
      loader that say which limit a load uses and who
      loads the input describe the new state

### Task 8: Name two server functions after what they do

Since Tasks 4 and 7, two names in `rlsp-yaml/src/server.rs`
say something else than the code does.
`OpenDocument::loaded()` gives the documents only when
there is at least one, next to
`StoredDocument::loaded_documents()`, which says that the
loader accepted the text. `parse_and_publish` loads
nothing. Behavior-preserving: the existing tests of the
handlers pin it.

Review path: Reviewer-only

- [x] `OpenDocument::loaded` is renamed to
      `non_empty_documents` and `Backend::parse_and_publish`
      to `validate_and_publish`, at every reference in the
      code
- [x] The new names also stand in the code comments that
      name either function in any spelling, prose forms
      such as "parse-and-publish" included
      (`rlsp-yaml/src/validation/settings.rs`), in the
      crate's docs, and in the `.ai/backlog.md` entries
      that give either function as the place of an open
      finding
- [x] The old names stay in the generated
      `rlsp-yaml/CHANGELOG.md`, in backlog text that
      records a past report or cites a baseline
      (`git show <sha>:…`), and in this plan's checked
      tasks, Context and Decisions
- [x] No other code changes; `cargo test --workspace`
      passes with every assertion unchanged

## Decisions

- **The store returns the stored value to its writer** —
  validation gets the value from the call that stored it
  and does not look it up afterwards, so nothing can
  happen between storing and validating.
- **`ParseResult` is reused** for the stored load; no new
  type. Follows the pattern at `parser.rs` (`ParseResult`).
- **Behavior change: no diagnostics for an unopened
  document.** Today a `didChange` for a document without
  `didOpen` stores nothing but still publishes diagnostics.
  After Task 4 it publishes none. LSP 3.17 requires the
  open first; every other request already answers nothing
  there.
- **Behavior change: no diagnostics after a poisoned store
  lock.** When a panic left the store's lock poisoned,
  requests already answer nothing; diagnostics now stop
  too. No special path loads without the store.
- **Behavior change: a watched-file event during a pending
  limit change** publishes diagnostics of the stored load
  (old limit) and not of a fresh load (new limit). The
  reparse that follows the limit change publishes the new
  state.
- **Behavior change: formatting during a pending limit
  change** uses the limit the stored load was made with,
  not the new setting, so the formatter's check of its own
  output uses the limit its tree was loaded with.
- **Behavior change: code actions use the stored load's
  limit too.** They
  already work on the stored documents and check their
  output with the limit from the settings; during a pending
  limit change they would otherwise use another limit than
  formatting on the same tree, and a client could be
  offered other code actions than the formatter's limit
  allows. Follows from the decision on formatting during a
  pending limit change and from the pattern that both
  handlers take their limit from `format_options` in
  `server.rs`.
- **`load_is_current` keeps comparing the text.** A pointer
  comparison would be cheaper but changes how many results
  are published in a race. Follows the pattern at
  `server.rs` (`load_is_current`).
- **The formatter gets a full copy of the stored
  documents**, no copy-on-write: it mutates its tree, and a
  second code path for the rare mutation costs more than
  the copy. Follows from the project rule "choose the
  simplest solution that works".
- **No typed "loaded tree" value** that carries its limit
  through the formatter (design-advisor proposal, declined
  for now): the stored entry keeps the limit, which is
  enough for this plan.
- **The duplicate-key check becomes deterministic first**
  (added after approval, while the bench case was built):
  the new case's count differed between two runs, and the
  difference lay in the hash set of
  `validate_duplicate_keys`. The root `AGENTS.md` requires
  a guard case to count the same from run to run, so the
  cause is fixed and the criterion of the bench task is
  not loosened.
- **Evidence for the goal:** the structural criterion of
  Task 4 (no load in `server.rs` apart from formatting)
  with that of Task 7 (formatting loads nothing) and the durable
  bench case of Task 3. The bench case has no reference at
  the last release and cannot show this plan's gain in the
  guard; Tasks 3 and 4 state the counts before and after in
  their handoffs.
- **No bench case for "format from the stored load"** —
  `formatter/realistic` stays as it is and keeps measuring
  load plus format; the case of Task 3 guards the server
  path.
- **The release-only stack tests run with Task 4 (gate
  demand).** The Security Engineer's pre-implementation
  assessment asked for the ignored 512-level cases of
  `tests/lsp_lifecycle/stack_depth.rs` on a release build,
  one process per case, because the task moves the load and
  the validators into other call frames and CI does not run
  ignored tests. All nine passed
- **One existing test opens its document (Task 4).**
  `should_warn_and_apply_valid_fields_when_a_configuration_change_has_a_wrong_typed_field`
  in `tests/lsp_lifecycle/configuration.rs` changed a
  document it had never opened and read its diagnostics.
  Under the decision on never-opened documents there are
  none, so the test opens the document; its assertions are
  unchanged
- **`reparse_all` copies each text (Task 4).** The stored
  value is shared and never changed, so the reload after a
  limit change copies the text where the old code moved it.
  The Reviewer named it as a finding that is no defect and
  left it to the lead; it stays, since a limit change is
  rare and moving the text needs a fallback path
- **`DocumentStore::get_documents` is removed (Task 5, gate
  demand).** Task 5 took away its last caller outside
  tests; the Reviewer asked for its removal, and its tests
  read through `stored()`
- **The store records whether a text loaded (Task 7, gate
  demand).** The Security Engineer's pre-implementation
  assessment found a case the planned syntax-error test
  does not cover: a text the events read but the loader
  refuses — nested deeper than the limit — has comments and
  no documents, and formatted as "loaded, zero documents"
  it would be replaced by its comments. `ParseResult`
  therefore carries `loaded`, set from the loader's result,
  the formatting helper gives no edit for a text that did
  not load, and tests through the server pin that case. The
  release-only stack tests ran again, since the formatter
  now copies the stored tree in the handler; all nine
  passed
- **Two tests on `format_options` are replaced (Task 7).**
  `format_options_carries_the_nesting_limit` and
  `format_options_defaults_the_nesting_limit` in
  `server.rs` asserted that the options carry the
  setting's limit. Under the decision that formatting uses
  the stored load's limit they no longer hold;
  `format_options_carries_the_nesting_limit_of_the_stored_load`
  replaces them
- **Task 8 is added after the user review of Tasks 1 to
  7**, which brought up the renames; the other follow-up
  work of that review goes to the next plan (Non-Goals)

## Non-Goals

- The formatter's loads of its own output
  (`editing/formatter/blank_lines.rs`) and the code
  actions' loads of the text they produce
  (`editing/code_actions/same_data.rs`) stay: these are
  other texts than the open document.
- `parser::parse_yaml` stays for benches and tests.
- Making the server survive a panic in a handler, so that
  the store's lock is never poisoned (backlog entry).
- Diagnostics published for a document closed in the
  meantime, and code actions that briefly pair a new load
  with old diagnostics: both exist today, this plan does
  not change them (backlog entries).
- The YAML 1.1 warning on keys the schema names (GitHub
  issue 125) — the next plan, on top of this one. That plan
  also takes a CI job for the release-only stack tests, a
  second Neovim example in the README and `serverInfo` in
  the answer to `initialize` (backlog entries).

## Task Notes

- **Task 4:** The count of `server_did_change/realistic`
  before this task is 11,471,818 instructions (guard
  callgrind setup, repeated five times with the same
  result)
