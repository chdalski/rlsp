**Repository:** root
**Status:** Completed (2026-12-10)
**Created:** 2026-12-10

# Loader Conformance Gaps

## Goal

`rlsp-yaml` reads every document through `load()`, and the root `CLAUDE.md` asks that the loader
is conformance-tested with the same rigour as the event stream; today the tests of
`rlsp-yaml-parser` check the events of an input more strictly than its loaded tree. The tests
then also check on the loaded tree what they skip today: the invalid cases of the
yaml-test-suite, the document markers, the tags of nodes without a tag, the load mode that
expands aliases, and the tables of inputs with expected events. A later change to the parser
or the loader that breaks the tree then fails a test, and in `LoadMode::Resolved` an alias
refers to the node YAML 1.2.2 names, where an alias inside its own node is an error that names
the recursion.

## Context

- Paths are under `rlsp-yaml-parser/tests/conformance/` unless a task says otherwise. Every task
  ends with the build, `cargo clippy --all-targets`, `cargo fmt`, and `cargo test` of the
  workspace passing.
- In the inputs of this plan, `\n` stands for a line break.
- The **expected tree** of a case is its text in the notation of the yaml-test-suite (`+STR`,
  `+DOC ---`, `+MAP {}`, `=VAL :a`, `=ALI *a`, `-DOC ...`): the `tree` field of a suite case
  (`tests/yaml-test-suite/src/` at the repository root), or the expected events of a table row.
  The **expected model** is what `loader.rs` builds from it (`ExpectedDocument`, `ExpectedNode`)
  and compares with the loaded tree (`assert_documents`, `assert_node`).
- The **suite sweep** is `loader::yaml_test_suite` in `loader.rs`, which runs every case of every
  suite file through `load()`.
- The two **load modes** are `LoadMode::Lossless`, which keeps an alias as a node and is what
  `load()` and `rlsp-yaml` use, and `LoadMode::Resolved` (`LoaderBuilder::new().resolved()`),
  which puts a copy of the anchored node in the place of each alias.
- The YAML 1.2.2 specification (root `CLAUDE.md` References) defines the tags of Task 2 and
  what an alias refers to in Tasks 3 and 6; the yaml-test-suite (same place) defines the notation of
  the expected tree and which cases are invalid (`fail: true`).
- Risk categories of Task 6: it changes how the loader reads untrusted input, and it touches
  the state that the loader's resource limits count (`max_anchors`, `max_expanded_nodes`).

## Steps

- [x] Clarify scope with the user
- [x] Design review of the approach
- [x] Task 1: The expected tree is read strictly and carries the document markers
- [x] Task 2: The tag of a node without a tag is checked
- [x] Task 3: The suite sweep runs in both load modes and checks the invalid cases
- [x] Task 4: The inputs compared with libfyaml are checked on the loaded tree
- [x] Task 5: The other tables of expected events are checked on the loaded tree
- [x] Task 6: An alias in `LoadMode::Resolved` refers to the node the specification names

## Tasks

### Task 1: The expected tree is read strictly and carries the document markers

When the expected tree of a valid suite case cannot be read, the suite sweep passes the case
without comparing its tree: `parse_expected_documents` returns `None`, a line it does not know
is dropped, a token between two documents is skipped, and a missing `-DOC` is accepted. The
`---` of `+DOC ---` and the `...` of `-DOC ...` are dropped too, so `Document::explicit_start`
and `Document::explicit_end` are compared with nothing. Reading an expected tree accepts exactly
`+STR`, then documents of the form `+DOC` or `+DOC ---`, one node, `-DOC` or `-DOC ...`, then
`-STR`, and reports everything else as an error. The expected model records both markers, and
the comparison checks them.

Review path: Reviewer-only

- [x] A valid suite case without a `tree`, or with one that cannot be read, fails the suite
      sweep with the name of the case; the sweep has no path that passes a valid case without
      comparing its loaded tree
- [x] Reading an expected tree is an error that names the offending line for each of: a line
      that is no event of the notation (`+FOO`), a `+DOC` with a suffix other than ` ---`, a
      `-DOC` with a suffix other than ` ...` (`+DOC ...` and `-DOC ---` among them), a document
      without its `-DOC`, a document without a node, a node
      between two documents, a missing `+STR`, a missing `-STR`, and a line after `-STR`; one
      table test holds a row per kind
- [x] For every valid suite case, each loaded document has `explicit_start` true exactly when
      its `+DOC` line carries `---`, and `explicit_end` true exactly when its `-DOC` line
      carries `...`; the suite sweep asserts it
- [x] A test shows that the comparison fails on a wrong marker: the document loaded from
      `--- a\n` against an expected tree with `+DOC`, and the document loaded from `a\n...\n`
      against one with `-DOC`

### Task 2: The tag of a node without a tag is checked

This task runs after Task 1. The loader gives every node a tag, and `assert_node` compares it
only when the expected tree records one; where the tree records `!`, it accepts the resolved
tag for a scalar only. YAML 1.2.2 gives a node without a tag property the non-specific tag `!`
when it is a scalar that is not plain, and `?` otherwise (§6.9.1 "Node Tags"). The tag
resolution of the core schema (§10.3.2, which extends §10.2.2 and §10.1.2) resolves `!` to
`tag:yaml.org,2002:seq`, `tag:yaml.org,2002:map`, or `tag:yaml.org,2002:str` by the kind of
the node, and a collection with `?` to `seq` or `map` by its kind. The comparison expects these
tags. A plain scalar without a tag gets no tag check (see Decisions, "Plain scalars").

Review path: Reviewer-only

- [x] The comparison fails when a mapping or a sequence whose expected tree records no tag is
      loaded with another tag than `tag:yaml.org,2002:map` or `tag:yaml.org,2002:seq`, and when
      a single-quoted, double-quoted, literal, or folded scalar whose expected tree records no
      tag is loaded with another tag than `tag:yaml.org,2002:str`
- [x] Where the expected tree records `!`, the comparison expects the tag of the node's kind
      for a mapping, a sequence, and a scalar alike
- [x] Where the expected tree records another tag, the comparison expects that tag, as before
      the task
- [x] A table test names, for each row, the tag the comparison expects and asserts that it
      expects it: block mapping, flow mapping, block sequence, flow sequence, single-quoted,
      double-quoted, literal, and folded scalar whose expected tree records no tag; a mapping, a
      sequence, a quoted scalar, and a plain scalar with `!`; and a scalar with `!!str`
- [x] A test shows that the new check fails where it must: a mapping, a sequence, and a
      single-quoted scalar whose expected tree records no tag, each loaded from an input that
      gives the node another tag (`!t {a: b}\n` against `+MAP {}`, `!t [a]\n`, `!t 'a'\n`)
- [x] `.ai/backlog.md` no longer says that the `!` tag check of `tests/conformance/loader.rs`
      accepts two outcomes

### Task 3: The suite sweep runs in both load modes and checks the invalid cases

This task runs after Task 2. The suite sweep returns for a case with `fail: true` without
calling the loader, and it loads the valid cases in `LoadMode::Lossless` only. The sweep runs
every suite file once per load mode. In both modes an invalid case must be an error. In
`LoadMode::Resolved`, the loaded tree of a valid case is compared with the expected model after
a function of the test has expanded its aliases. YAML 1.2.2 §7.1 "Alias Nodes" and §3.2.2.2
"Anchors and Aliases" decide what an alias refers to: the node of its document that has the
anchor and started most recently before the alias, so a later anchor of the same name replaces
the earlier one. Each
alias becomes a copy of that node, and the copy keeps the anchor and the tag of its node (see
Decisions, "Anchor names in the loaded tree"). An alias that stands inside the node it refers to
(`&a [*a]`) has no expansion as a tree; the function reports it as an error (see Decisions,
"Alias inside its own node"). The expected model comes from the suite's tree alone, not from the
loader.

Review path: Reviewer-only

- [x] For every suite case with `fail: true`, loading it is an error in `LoadMode::Lossless` and
      in `LoadMode::Resolved`; the suite sweep asserts it, and the comment that names the stream
      test as the authority on these cases is gone
- [x] For every valid suite case, the tree loaded in `LoadMode::Resolved` equals the expected
      model with its aliases expanded, under the comparison of Tasks 1 and 2, and holds no alias
      node
- [x] The suite sweep reports each pair of suite file and load mode as a test of its own
- [x] A table test pins the expansion on hand-written expected trees: an alias of a scalar, of a
      mapping, and of a sequence; an alias as a mapping key; an alias inside a node that a later
      alias copies; an anchor defined twice with an alias after each definition (as in suite case
      3GZX); an anchor name on a sequence and on an item inside it, with an alias after the
      sequence (`[&a [&a x], *a]`, where the alias is `x`); and the same anchor name in two
      documents, each with its own alias
- [x] Expanding an expected tree is an error that names the alias when the alias has no anchor
      before it in its document, and when the alias stands inside the node it refers to
      (`&a [*a]`, and `&a [*a]` after an earlier `&a x`); a test pins both, and the function
      never leaves an alias in the model
- [x] A reader of the header comment of `loader.rs` and of the entry for `loader` in the module
      list of `main.rs` finds that the sweep runs in both load modes and checks the invalid
      cases, the document markers, and the tags
- [x] A reader of `rlsp-yaml-parser/docs/conformance/design-decisions.md` finds that the loaded
      tree keeps anchor names, on the copies of `LoadMode::Resolved` too, and the clause of
      §3.2.2.2 it departs from

### Task 4: The inputs compared with libfyaml are checked on the loaded tree

This task runs after Task 2. `parse_events_matches_the_events_of_libfyaml`
(`libfyaml_events.rs`) compares the events of its rows with the events libfyaml yields and never
loads them. Its expected events are an expected tree, so the test also loads each input in
`LoadMode::Lossless` and compares the tree with that text, through the functions of `loader.rs`
that the suite sweep uses. `LoadMode::Resolved` stays out of this table and of the tables of
Task 5: rows hold an alias without an anchor on purpose, which that mode reports as an error.

Review path: Reviewer-only

- [x] For every row of the table, the tree that `load()` returns equals the row's expected
      events under the comparison of Tasks 1 and 2, in the same test that compares the events
- [x] A row whose expected events cannot be read as an expected tree fails the test
- [x] The name of the test, the header comment of `libfyaml_events.rs`, and the entry for
      `libfyaml_events` in the module list of `main.rs` say that the test checks the events and
      the loaded tree
- [x] `libfyaml_events.rs` holds no copy of the code that reads or compares an expected tree
- [x] The two error tables of `libfyaml_events.rs` pass with their assertions unchanged

### Task 5: The other tables of expected events are checked on the loaded tree

This task runs after Task 4. Four more files compare the events of an input with an expected
tree and ask of the loader only that it returns no error: `adjacent_value.rs` and
`continuation_line_key.rs` (each with its own copy of the helper `assert_events`),
`plain_continuation_colon.rs`, and `property_separation.rs`. Each of these places compares the
tree loaded in `LoadMode::Lossless` with its expected text, as Task 4 does, through one shared
helper.

Review path: Reviewer-only

- [x] In the four files, every test that compares the events of an input with an expected tree
      also compares the tree that `load()` returns with that text, under the comparison of
      Tasks 1 and 2
- [x] One helper compares the events and the loaded tree of an input with an expected tree; the
      four files and the test of Task 4 call it, and no file holds a copy of it
- [x] The error assertions of the four files pass unchanged
- [x] `.ai/backlog.md` no longer holds the entry "Loader conformance gaps" under Tests

### Task 6: An alias in `LoadMode::Resolved` refers to the node the specification names

This task is independent of the others. By YAML 1.2.2 §7.1 "Alias Nodes" and §3.2.2.2 "Anchors
and Aliases", an alias refers to the node that has its anchor and started most recently before
it, a collection that is still open included. The loader binds an anchor name only when its
node is complete, so in `LoadMode::Resolved` it reads four inputs wrongly today: `&a [*a]\n`
and `&a {k: *a}\n` are the error `UndefinedAlias`; `- &a x\n- &a [*a]\n` loads the second
item as `[x]` without an error; and `[&a [&a x], *a]\n` loads the alias as `[x]`, where the
specification names `x`. The loader binds the name when the node starts. By §3.2.1
"Representation Graph" a collection that contains itself is valid YAML, but a tree cannot hold
a node inside itself, so an alias to a collection that is still open is the error
`LoadError::CircularAlias` at the alias (see Decisions, "Alias inside its own node"). Only `rlsp-yaml-parser/src/loader.rs` changes among
the production files; `LoadMode::Lossless` keeps every result.

Review path: Security-Hybrid

- [x] In `LoadMode::Resolved`, each of `&a [*a]\n`, `&a {k: *a}\n`, `- &a x\n- &a [*a]\n`, and
      `- &a x\n- &a {k: *a}\n- *a\n` is `LoadError::CircularAlias` with the name `a` and the
      position of the first alias that stands inside its own node; tests through the public
      loader pin each
- [x] In `LoadMode::Resolved`, `[&a [&a x], *a]\n` and `- &a [&a x]\n- *a\n` load the alias as
      the scalar `x`, `- &a [&a x, *a]\n` loads as `[[x, x]]`, and `- &a 1\n- &a 2\n- *a\n`
      loads the alias as `2`; tests pin each value
- [x] In `LoadMode::Lossless`, `&a [*a]\n` loads as a sequence that holds the alias node `a`,
      pinned by a test
- [x] An alias whose anchor name no node before it carries stays `LoadError::UndefinedAlias`
- [x] The cases of `the_steps_that_complete_a_node_fail_in_their_order` in
      `rlsp-yaml-parser/tests/robustness.rs` pass with their expected results unchanged, except
      the two cases that expect `UndefinedAlias` for `&a [ *a ]` and `&a {1: *a}`: they expect
      `CircularAlias`, under names that say so
- [x] No test asserts only `is_err()` for an input whose error is now `CircularAlias`, and no
      test builds `LoadError::CircularAlias` by hand to check its fields
- [x] The doc comment of `LoadError::CircularAlias`, the module header of `loader.rs`, the
      Resolved-mode entry of `rlsp-yaml-parser/docs/feature-log.md`, and
      `rlsp-yaml-parser/docs/architecture.md` describe when an anchor name is bound and when
      `CircularAlias` is returned as the code does it; no comment in `loader.rs` or in the
      crate's tests says that `CircularAlias` cannot be reached, that an indirect cycle is an
      accepted risk, or that an anchor name is bound only when its node is complete
- [x] A reader of `rlsp-yaml-parser/docs/conformance/design-decisions.md` finds that
      `LoadMode::Resolved` rejects a collection that contains itself, and the clause of §3.2.1
      it departs from; a reader of the entry for `c-ns-alias-node` in
      `rlsp-yaml-parser/docs/conformance/bnf-§7.md` finds where the loader binds an anchor name
      and which tests pin the node an alias refers to
- [x] A new entry at the top of `rlsp-yaml-parser/docs/feature-log.md` tells a user of
      `LoadMode::Resolved` which inputs load differently than before
- [x] `.ai/backlog.md` no longer holds the bug entry on an alias inside the node its anchor
      stands on

## Decisions

- **Production change in Task 6 only:** Tasks 1 to 5 change no file under
  `rlsp-yaml-parser/src/`. A check of those tasks that the loader fails is not weakened and not
  fixed inside its task: the task stops, and the failure goes to the user as a plan revision.
- **Plain scalars:** an untagged plain scalar gets no tag check in the comparison. Its tag
  depends on the schema and its text (§10.3.2), and `tests/schema_resolution.rs` pins that
  resolution through `load()`; checking it here would rebuild the schema rules inside the test.
- **Anchor names in the loaded tree:** YAML 1.2.2 §3.2.2.2 says that anchor names are a
  serialization detail and are discarded once composing is completed. The loaded tree keeps
  them in both load modes, on the anchored node and, in `LoadMode::Resolved`, on each copy that
  stands for an alias: `a: &x 1\nb: *x\n` loads `b` as `1` with the anchor `x`. The tree
  keeps presentation details, as it keeps styles and comments, and `docs/architecture.md`
  describes the mode as deep-cloning the anchor's subtree. This departure stays, and Task 3
  pins it for the copies, so that a change of it is a decision.
- **Alias inside its own node:** YAML 1.2.2 §3.2.1 says that the graph may include cycles and
  that a collection could even contain itself, so `&a [*a]` is valid YAML. `LoadMode::Resolved`
  returns a tree without alias nodes, which cannot hold a node inside itself; it rejects such a
  document with `CircularAlias`, and this departure stays. `LoadMode::Lossless` loads the
  document with the alias as a node. The expansion of Task 3 reports such an alias as an error
  too; no valid suite case holds one, so Task 3 does not depend on Task 6.
- **Redefined name inside an open node:** `[&a [&a x], *a]` changes its result in
  `LoadMode::Resolved` from `[x]` to `x` with Task 6. It has the same cause as the alias inside
  its own node and is the reading of §3.2.2.2, so it is corrected with it.
- **One anchor table with two states:** an entry of the loader's anchor table is either a
  collection that has started and not ended, or a complete node; no second structure for open
  anchors stands next to it, since the table alone must answer which node a name refers to
  when a name is reused inside an open node.
- **`CircularAlias` is reused:** follows the pattern at `LoadError::CircularAlias` in
  `loader.rs`, which exists for this meaning and which `rlsp-yaml/src/parser.rs` already maps
  to a position; a new variant would change the public error type.
- **The limits count as before:** `max_anchors` counts a name when a node of that name
  completes for the first time, and `max_expanded_nodes` counts every anchored node; follows
  the order of errors that `the_steps_that_complete_a_node_fail_in_their_order` pins.
- **The cycle guard of `expand_node` stays:** removing the `in_progress` guard, which the
  public loader cannot reach, is declined as clean-up outside the Goal.
- **Inherited trees:** the part of the backlog entry that says `tree` is not inherited between
  the entries of a suite file no longer holds: `parse_test_metadata` in `main.rs` gives an entry
  without a `tree` the field of the entry before it, and `event_tree.rs` compares the events of
  those cases with the inherited tree. With Task 1 the sweep fails a valid case that has no
  tree. The README of the yaml-test-suite does not state the inheritance rule; no task checks
  it further.
- **Strict reading goes beyond the backlog entry:** Task 1 makes an unreadable expected tree an
  error. Task 4 feeds hand-written expected texts to the same reader, where a typing error in a
  row would otherwise switch off that row's check without a sign.
- **Shared code stays in `loader.rs`:** the expected model, its reader, and its comparison stay
  where they are and become visible to the sibling modules of the test crate; follows the
  pattern at `event_tree.rs`, which imports `render_events` from `libfyaml_events.rs`. Moving
  them to a module of their own is declined: the tasks do not need it.
- **One sweep with a mode parameter:** Task 3 extends the existing sweep by the load mode and
  adds no second sweep, since the comparison is the same in both modes; follows the pattern of
  `assert_case` in `loader.rs`, which already holds the verdict and the tree check of a case.
- **The tree check of a table stands in its events test:** Tasks 4 and 5 add no second table;
  follows the pattern of the two error tables of `libfyaml_events.rs`, which assert the loader
  inside the events test.
- **Rendering the loaded tree as text is declined:** comparing text, as `event_tree.rs` does for
  events, would replace the expected model, which Task 3 needs to expand aliases.

## Task Notes

- **Task 3:** `the_comparison_checks_no_tag_of_an_untagged_plain_scalar` also runs the
  comparison on a loaded plain scalar whose tag is not `str` (`12\n`), and the header comment
  of `loader.rs` says that an untagged plain scalar gets no tag check

## Non-Goals

- Removing or merging existing tests of the parser; the unfinished mutation test in
  `.ai/backlog.md` covers that question
- The comparison of spans, comments, and `Chomp` in the suite sweep
