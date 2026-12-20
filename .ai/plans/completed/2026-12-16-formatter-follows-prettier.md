**Repository:** root
**Status:** Completed (2026-12-19)
**Created:** 2026-12-16

# Formatter follows Prettier, first plan

## Goal

The formatter of `rlsp-yaml` writes YAML in a style of its own in many
places where nothing forces it to. Make its output match what Prettier
prints wherever the data and the comments allow it, apart from the
spellings the Non-Goals leave to the second formatter plan, and add a
test that keeps it so: every remaining difference is listed with its
kind, and each deviation that stays is documented with its reason. The
`Doc` of `rlsp-fmt`, which this plan already breaks, becomes
`#[non_exhaustive]`, so that later kinds of `Doc` break no caller.

## Context

- **Rules.** `rlsp-yaml/AGENTS.md`, "Text the Server Writes", rules 1
  to 4, decide the output; Decisions cite them by number. The code
  actions print through `format_subtree` and get every change of this
  plan.
- **Specifications.** The YAML 1.2.2 specification (local copy
  `.ai/references/yaml-1.2.2-spec.md`) says which spellings are
  content and which are presentation; each task names its sections.
  Prettier 3.10.1 is the reference for rule 3: its output for an
  input is the expected output, and its YAML printer
  (`plugins/yaml.js` of the npm package) is the reference for the
  rule behind an output.
- **Formatter.** `rlsp-yaml/src/editing/formatter.rs` and
  `formatter/*.rs` print a document from the AST of
  `rlsp-yaml-parser` into the `Doc` of `rlsp-fmt`, which lays out the
  lines (`rlsp-fmt/src/ir.rs`, `printer.rs`).
  `formatter/options.rs` holds `YamlFormatOptions`; root `AGENTS.md`,
  "Settings Sync", names what follows an option, and
  `rlsp-yaml/tests/fixtures/AGENTS.md` names the fixtures a new option
  needs.
- **Terms.**
  - The *comparison inputs* are the yaml-test-suite cases, read
    through `rlsp-yaml/tests/suite_cases/`, and the test documents of
    the formatter fixtures in `rlsp-yaml/tests/fixtures/formatter/`,
    each only when it loads with `rlsp-yaml-parser`.
  - The *comparison test* formats each comparison input with default
    options and compares the result with the Prettier output
    committed for it.
  - The *differences list* is the committed file that names every
    comparison input whose two outputs differ. An entry is one input
    with one or more causes, and each cause has its kind: `deviation`
    with the anchor of its section in
    `rlsp-yaml/docs/configuration.md`, `later` with a cause the second
    plan removes, or `open`, which stands for every difference of the
    input that no other cause of the entry names. An input Prettier
    does not format is an entry marked `rejected`, without causes.
    The formatter's output for each listed input is committed next to
    Prettier's, so a change of it shows in a task's diff. Tasks 2 to
    24 remove an entry when its outputs agree and need not edit the
    causes of an entry that still differs; Task 25 makes the causes
    complete. Since Task 25 the kind `open` is gone: Tasks 26 to 29
    remove an entry when its outputs agree, and correct the causes of
    each entry whose outputs they change.
  - A *written* tag, quote kind, escape or property order is the one
    in the source text, read through the spans the AST holds.
  - The *second plan* is the later formatter plan that prints the
    spellings the formatter does not keep today, comment positions
    first; it follows the rewrite of the parser's AST into one flat
    array, which also gives each comment its place in the tree
    (`.ai/backlog.md`, "Open decisions", order of the next plans).
- **Examples in criteria.** Where a criterion gives an output for an
  input, the output is what Prettier 3.10.1 prints for it, run on
  2026-12-16, unless the criterion says the output is ours by a
  Decisions entry, a rule of `rlsp-yaml/AGENTS.md` or a section of
  `rlsp-yaml/docs/configuration.md`.
- **Changed output readers observe.** Formatted text changes for most
  files that hold quotes, tags, directives, comments at the end of a
  line, or entries without a value. Readers besides the user: the
  code actions, whose replacement text changes with it; the corpus
  invariants in `rlsp-yaml/tests/corpus_invariants/`; the fixtures of
  `tests/formatter_fixtures.rs` and `tests/code_action_fixtures.rs`;
  the VS Code extension, which lists every formatter setting; and its
  integration test `src/test/integration/settings-sync.test.ts`, which
  asserts the default output for a quoted value.
- **Code actions change nodes and keep their spans.** Several code
  actions clone a node, change its style, value or tag, and print it
  with the span of the old text (`yaml11_bool.rs`, `yaml11_octal.rs`,
  `quoted_bool.rs`, `block_scalar.rs`, `flow_to_block.rs`,
  `block_to_flow.rs` under `src/editing/code_actions/`). For such a
  node the source text at its span is not its written form.
- **Risk categories.** Untrusted input: every task that changes
  behavior changes how the server writes back a document it parsed.
  Two tasks add a setting the client sends.
- **Shared criteria.** For every task:
  - `cargo fmt`, `cargo clippy --all-targets`, `cargo build` and
    `cargo test` pass for the workspace.
  - The comparison test passes. The task removes from the differences
    list each input whose outputs now agree. From Task 2 on, no entry
    is added for an input that was a comparison input before the
    task: an input that agreed with Prettier before the task agrees
    after it. Where the task changes the committed formatter output
    of a listed input, no changed line is a new difference from
    Prettier's output. A fixture the task renames keeps its entry. A
    comparison input the task adds, such as a new fixture, gets its
    committed Prettier output and agrees with it, or is listed as a
    case a Decisions entry keeps or as `later` with a cause of the
    Non-Goals.
  - A user-visible change has its entry in
    `rlsp-yaml/docs/feature-log.md`; an existing entry there that the
    task contradicts is marked as replaced and points to the new one,
    as the entry "The Formatter Prints a Flow Collection That Holds a
    Comment in Block Style" shows.
  - Every text in the repository outside `.ai/plans/` and the
    changelogs that describes behavior the task changes says what the
    code now does: docs, README files, setting descriptions of the VS
    Code extension, `AGENTS.md` files, doc comments, and the name,
    title and prose of each fixture whose expected output or settings
    the task changes.
  - Each `.ai/backlog.md` entry the task resolves is removed.

## Steps

- [x] Add the comparison test, the differences list and the docs
      section on deviations
- [x] Restore blank lines from node and comment positions
- [x] Merge the duplicated helpers of the formatter
- [x] Pass the source text to the print functions
- [x] Print one space before a comment at the end of a line
- [x] Make `rlsp-fmt` measure the rest of the line and leave trailing
      comments out of the width
- [x] Print entries without a value and nested sequences as Prettier
      does
- [x] Print explicit entries as Prettier does and keep the comment
      after a key
- [x] Remove the three guards whose reason is gone
- [x] Keep quotes by default, with the three quote settings
- [x] Keep tags as written and print the directives
- [x] Lay out a broken flow collection as Prettier does
- [x] Print a flow collection as an implicit key
- [x] Keep a single pair in a flow sequence without braces
- [x] Print document markers as Prettier does
- [x] Mark `Doc` of `rlsp-fmt` as `#[non_exhaustive]`
- [x] Print a flow-collection key below a blank or comment line
      without `?`
- [x] Print `[? &x]` for a pair whose key is only properties
- [x] Keep a plain key that ends in `:` plain
- [x] Print an explicit entry without a value as `? key` alone
- [x] Start the block collection value of an explicit entry on the
      `:` line
- [x] Move properties and a block scalar header below a key that
      leaves them no room
- [x] Keep the comment of a key before properties or a block scalar
      as Prettier does
- [x] Keep a plain key that is an indicator alone plain
- [x] Give every remaining difference its kind
- [x] Print a flow-collection key with properties of its own without
      `?` below properties of its mapping
- [x] Keep a plain scalar that starts with `---` or `...` plain where
      it cannot start a line
- [x] Print the first comment above the block collection value of an
      explicit entry on the `:` line
- [x] Give the comment on the `:` line of an empty value to that value
- [x] Let the in-process server of the stack tests announce support
      for disabled code actions

## Tasks

### Task 1: A test compares the formatter's output with Prettier's

Nothing checks today whether the output follows Prettier. Commit
Prettier's output for every comparison input, a test that compares,
and the differences list. The docs get a section that holds the
deviations that stay; it starts with the cases of the Decisions entry
"Where Prettier's output is wrong, ours stays". No formatter code
changes.

Review path: Reviewer-only

- [x] `cargo test` runs the comparison test without Node or Prettier
      installed
- [x] The comparison test fails when a comparison input differs and
      is not in the differences list, when a listed input no longer
      differs, when the formatter's output for a listed input is not
      the one committed, when a `deviation` cause names an anchor that
      `rlsp-yaml/docs/configuration.md` does not have, when a
      comparison input has neither a committed Prettier output nor a
      `rejected` entry, and when a cause has a kind other than the
      three
- [x] One documented command regenerates the committed Prettier
      outputs with the pinned Prettier version and records each input
      Prettier does not format
- [x] `rlsp-yaml/docs/configuration.md` has a section on differences
      from Prettier; for each case of "Where Prettier's output is
      wrong, ours stays" a reader finds what Prettier prints, what the
      server prints, and why; the section says that an input Prettier
      does not format has no reference output
- [x] Each comparison input that shows one of those cases under
      default options has a `deviation` cause for it, each input
      Prettier does not format is `rejected`, and every other entry
      that differs has the cause `open`, next to a `deviation` cause
      where the input shows other differences too
- [x] The handoff names each case of that Decisions entry that no
      comparison input shows under default options

### Task 2: Blank lines come back from node and comment positions

`blank_lines.rs` puts the input's blank lines back after printing. It
pairs input and output lines by their text, so a line the formatter
rewrites costs the blank line before it and every one after it. Pair
by position instead: walk the source tree, as it is after duplicate
keys are removed, and the tree of the formatted output in step, and
pair comments by their text in order. A blank line goes before an
output line when the source line of the first node or comment printed
on it had one. Rests on the specification sections 6.6 "Comments" and
6.4 "Empty Lines": a blank line outside a scalar is presentation, one
inside a scalar is content.

Review path: Security-Hybrid

- [x] `a: "x"\n\nb: 1\n\nc: 2\n` and `? a\n: 1\n\nb: 1\n\nc: 2\n`
      keep both blank lines, with default options and with each quote
      setting
- [x] With `format_remove_duplicate_keys`, the blank lines after a
      removed entry stay
- [x] `a: x\n  y\n\nb: 1\n` keeps its blank line
- [x] A blank line above a comment on its own line stays above that
      comment, also inside a flow collection the formatter prints on
      more lines than the source
- [x] `g:\n\n  h: 1\nk: 2\n` prints `g:\n  h: 1\nk: 2\n`
- [x] `a: 1\n\n\n---\n\nb: 2\n\n...\n` prints
      `a: 1\n\n---\nb: 2\n\n...\n` (ours by the Decisions entry on the
      blank line above a document marker), and a reader finds in the
      section "Blank line above a document marker" of "Differences
      from Prettier" in `rlsp-yaml/docs/configuration.md` what Prettier
      prints, what the server prints, and why
- [x] `a: 1\n---\n# c\n\n---\nb: 2\n`, `# c\n\n---\nb: 2\n` and
      `a: 1\n---\n# c\n\n...\n` keep their blank line (ours by the same
      entry), and the blank-line restoration puts none between `---`
      and `---` for `---\n\n---\nb: 2\n`
- [x] `b:\n\n  2\n` prints no blank line above `b: 2`
- [x] A file that holds only comments keeps its blank lines, and
      several blank lines in a row print as one, as today
- [x] A blank line before a line that holds only the closing bracket
      of a flow collection is removed
- [x] No line of a block scalar changes, and no blank line is added
      directly after a block scalar with keep chomping
- [x] The output loads to the same data and comments as the
      formatter's output without blank lines; where it does not, that
      output is returned, as today
- [x] No code of the formatter finds a document marker, a node or a
      comment by reading line text
- [x] The backlog entries on blank lines lost after a rewritten line,
      after a removed duplicate key, after a value that gets fewer
      lines, and inside a flow collection with a comment are removed;
      the entry on directives keeps its half on the directives

### Task 3: One function each for the duplicated helpers

The properties of a collection are built in three places, the question
whether a scalar's tag prints stands twice in `node_to_doc.rs`, and
six places compare `effective_style` with `Block` where
`is_block_collection` answers the same. Later tasks change each of
these rules; make each one function first. Output is unchanged.

Review path: Reviewer-only

- [x] One function builds the properties of a collection, one answers
      whether a scalar's tag prints, and `is_block_collection` is the
      one test for a block collection
- [x] Every existing test passes with its assertions and fixture files
      unchanged; the behavior is pinned by
      `tests/formatter_fixtures.rs`, `tests/formatter_keeps_data.rs`,
      `tests/formatter_conformance.rs`, `tests/code_action_fixtures.rs`
      and the unit tests in `formatter.rs`
- [x] The differences list is unchanged

### Task 4: The print functions get the source text

Printing a tag or a quoted scalar as written needs the source text,
and the print functions get only the options. Replace the options
parameter of the print functions with one value that holds the options
and the source text; `format_subtree` takes the document text from its
callers. Output is unchanged.

Review path: Reviewer-only

- [x] Every print function of the formatter can read the source text
      of the document it prints, for `format_yaml` and for every code
      action that calls `format_subtree`
- [x] Every existing test passes with its assertions and fixture files
      unchanged, apart from the added argument in calls; the tests
      named in Task 3 pin the behavior
- [x] The differences list is unchanged

### Task 5: One space before a comment at the end of a line

The formatter prints two spaces before a trailing comment, Prettier
one. Specification section 6.6 "Comments": the white space before a
comment is presentation.

Review path: Security-Hybrid

- [x] `a: 1   # c\n` prints `a: 1 # c\n`
- [x] Every comment at the end of a line the formatter or a code
      action prints has one space before `#`
- [x] Each comment stays at the entry it was at

### Task 6: `rlsp-fmt` breaks a group where Prettier breaks it

`rlsp-fmt` decides whether a group fits from the group alone. Prettier
also counts the text that follows on the line (`,`, `]`, `:`) and does
not count a comment at the end of the line. Give `rlsp-fmt` both: the
fit test measures the rest of the line, and a new kind of `Doc` holds
text that prints at the end of the line and is left out of the width.
The formatter prints trailing comments with it. The new `Doc` variant
breaks the public API of `rlsp-fmt`; the commit is marked as breaking.

Review path: Security-Hybrid

- [x] A group whose own text fits but whose following text on the same
      line passes the width breaks; unit tests in `rlsp-fmt` show both
      sides of the limit
- [x] A flow collection that fits the width without its trailing
      comment stays on one line with the comment after it
- [x] `rlsp-fmt` stays free of YAML terms; its `README.md`, its
      `docs/feature-log.md` and the doc comments in `ir.rs` describe
      the new fit rule and the new kind of `Doc`
- [x] The commit message carries the breaking-change marker for
      `rlsp-fmt`

### Task 7: Entries without a value and nested sequences

The formatter leaves a space after `a:`, `-` and `?` when nothing
follows, breaks a nested sequence after its dash, and writes the empty
values of a flow mapping. Specification sections 7.4.2 "Flow Mappings"
(a key without `:` and value means the same as one with an empty
value) and 8.2.1 "Block Sequences" (the compact form).

Review path: Security-Hybrid

- [x] `a:\nb:\n- \n- - x\n  - y\n` prints
      `a:\nb:\n  -\n  - - x\n    - y\n`
- [x] `k: { a: , b: }\n` prints `k: { a, b }\n`, and `[? a, b]` prints
      no doubled space
- [x] No line of formatter output ends in a space or tab outside a
      scalar; a test checks this over the comparison inputs at print
      widths 80 and 20
- [x] The backlog entries on the trailing space after `a:`, `- `,
      `? b`, `a:` before a comment, and after an empty value in a flow
      mapping are removed

### Task 8: Explicit entries and the comment after a key

The formatter keeps `?` and `:` lines where Prettier writes `key:
value`, and it pulls a value up to its key when a comment follows the
key, which moves the comment. Specification sections 8.2.2 "Block
Mappings" (the `?` is presentation) and 6.6 "Comments". Keys that are
flow collections follow in Task 13.

Review path: Security-Hybrid

- [x] `? a\n: 1\n? b\n` prints `a: 1\nb:\n`
- [x] `? a\n:\n  - x\n` prints `a:\n  - x\n`
- [x] `!!set\n? a\n? b\n` and `? |\n  x\n: v\n` print unchanged
- [x] `k: # c\n  v\n` prints unchanged
- [x] An entry keeps `?` where the implicit form would not load to
      the same data or would move a comment; each such form has a test

### Task 9: Three guards whose reason is gone

Three rules protect against parser defects that are fixed: a plain
value that starts with `:` gets quotes; a block scalar with a line of
spaces becomes a quoted scalar; a block scalar whose first line is
only a tab gets an indentation digit. Prettier keeps the written form
in each. Specification sections 3.3.2 "Resolved Tags" (quoting a plain
scalar changes how a schema resolves it) and 8.1 "Block Scalar
Styles". `strip_blank_line_indent` in `formatter.rs` empties lines of
spaces today; inside a block scalar such a line is content.

Review path: Security-Hybrid

- [x] For each of the three forms, a test loads the form Prettier
      prints with `rlsp-yaml-parser` and compares the data with the
      input's, and passes before the guard is removed
- [x] `a: :x\n` prints unchanged
- [x] A block scalar with a line of spaces prints as a block scalar
      with the same value
- [x] A block scalar whose first line is only a tab prints without an
      indentation digit and with the same value
- [x] The fixture `block-scalar-spaces-only-content-uses-quoted` tests
      what the formatter now does, under a name that says so, and its
      backlog entry is removed
- [x] `rlsp-yaml/docs/feature-log.md` says that "Convert to block
      scalar" is offered for the values the guards excluded

### Task 10: Quotes stay; three settings say what happens to them

One function decides for every scalar whether it prints plain, single
quoted or double quoted, in this order:

1. A value only double quotes can write prints double.
2. The checks that keep the data stay as they are.
3. With `format_remove_unneeded_quotes`, a quoted scalar prints plain
   where the value reads the same.
4. With `preserve_quotes`, a quoted scalar keeps its written kind.
5. Prettier's rule, on the written text between the quotes: a
   double-quoted scalar whose text holds a `\` that is not part of
   `\"`, and a single-quoted scalar whose text holds `\`, keep their
   kind and their text; otherwise text that holds `"` prints single,
   and text that holds `'` prints double.
6. Otherwise `single_quote` chooses.

A quoted scalar written on one line prints the text rule 5 gives. One
that spans lines, and a node a code action changed, have no written
text to print: they take their kind by the same order applied to the
value and print from the value, as today. Specification sections
3.2.3.1 "Node Styles", 3.3.2 "Resolved Tags", 5.7 "Escaped Characters"
and 7.3 "Flow Scalar Styles".

Review path: Security-Hybrid

- [x] With default options, `a: "double"\nb: 'single'\n` prints
      `a: "double"\nb: "single"\n`, and
      `a: 'C:\p'\nb: "say \"hi\""\n'k': "it's"\n` prints
      `a: 'C:\p'\nb: 'say "hi"'\n"k": "it's"\n`
- [x] `a: "\u00e9 \"x\""\nb: "\x41"\n` prints unchanged with default
      options and with `single_quote`
- [x] With `single_quote`, `name: web\n"key": "value"\n` prints
      `name: web\n'key': 'value'\n`
- [x] With `preserve_quotes`, each quoted scalar keeps its written
      kind, and a plain scalar stays plain
- [x] With `format_remove_unneeded_quotes`, a quoted scalar prints
      plain exactly where the default options print it plain before
      this task, except where the plain form would not load (see
      Decisions); the setting is off by default and is named
      `formatRemoveUnneededQuotes` for the client
- [x] No plain scalar gains quotes and no quoted scalar loses them
      with default options, except where the output would not load to
      the same data
- [x] No code outside that one function decides the quote kind of a
      scalar
- [x] A scalar that a code action changed prints from the node: the
      actions that put a value in quotes print it in quotes, and the
      action that removes the quotes of a boolean prints it plain,
      each with every combination of the three settings; every other
      code action still does what its title says
- [x] The setting is in every place "Settings Sync" names, and both
      fixture harnesses read it and reject a key they do not know;
      fixtures cover each quote setting alone and each pair of them
      that interacts
- [x] A reader of `rlsp-yaml/docs/configuration.md` finds the new
      setting, what it does and its default, and each README file
      that lists the format settings lists it
- [x] `rlsp-yaml/docs/configuration.md` describes `formatSingleQuote`
      and `formatPreserveQuotes` as they now behave, and its table of
      Prettier equivalents holds for `formatSingleQuote`
- [x] `settings-sync.test.ts` of the VS Code extension asserts the new
      default, and `pnpm run test:integration` passes in a run that
      has the server binary in place and does not skip that test
      (`cargo test` does not run it, and it skips itself without the
      binary)
- [x] `rlsp-yaml/docs/feature-log.md` names the new default, the
      changed meaning of the two settings, and the new setting

### Task 11: Tags stay as written; directives are printed

The formatter drops a core tag that changes nothing, rewrites the tags
that stay, and drops `%YAML` and `%TAG`. Print each tag from its span
in the source, each node's tag and anchor in the order written, and
both directives. A shorthand loads only under its `%TAG` line, so tags
and directives change together. `format_remove_redundant_tags` drops
the tags the formatter drops today and leaves the others as written. A
tag a code action removed from a node prints nothing.
Specification sections 3.3.2 "Resolved Tags" (a written tag is
content), 6.8 "Directives" and 6.9 "Node Properties".

Review path: Security-Hybrid

- [x] With default options,
      `!!str a: b\nc: !!int 42\ne: !!str f\n!!str 23: !!bool false\n`
      prints unchanged
- [x] `%TAG !e! tag:example.com,2000:app/\n---\n!e!foo "bar"\n` and
      `%YAML 1.2\n---\na: 1\n` print unchanged
- [x] `a: &x !t v\nb: !t &y v\n` prints unchanged
- [x] A lone `!` and a tag on a block key, `!!map` included, stay
- [x] With `format_remove_redundant_tags`,
      `%TAG !e! tag:example.com,2000:\n---\na: !!int 1\nb: ! 123\nc: !e!foo x\n`
      prints
      `%TAG !e! tag:example.com,2000:\n---\na: 1\nb: ! 123\nc: !e!foo x\n`
      (ours; Prettier has no such setting); the setting is off by
      default and is named `formatRemoveRedundantTags` for the client;
      a core tag that a YAML 1.1 reader needs stays under
      `yaml_version` 1.1 and in a document that declares `%YAML 1.1`
      (see Decisions)
- [x] A code action prints the tags of the text it replaces as
      written, and its result loads to the same data in a document
      with a `%TAG` directive
- [x] No code outside one function decides whether a node's tag prints
      or how it is spelled, and no code rewrites a tag to another
      spelling
- [x] The setting is in every place "Settings Sync" names, and both
      fixture harnesses read it, with fixtures for it alone and for
      each setting it interacts with
- [x] A reader of `rlsp-yaml/docs/configuration.md` finds the new
      setting, what it does and its default, and each README file
      that lists the format settings lists it
- [x] `rlsp-yaml/tests/fixtures/AGENTS.md` no longer names tags and
      the order of tag and anchor as spellings the formatter cannot
      see
- [x] `rlsp-yaml/docs/feature-log.md` names the kept tags and
      directives and the new setting
- [x] The backlog entries on the dropped `!!map` and on the dropped
      directives are removed

### Task 12: A broken flow collection is laid out as Prettier lays it out

A flow collection that does not fit prints one element per line with a
layout of its own. Specification sections 6.1 "Indentation Spaces" and
7.4 "Flow Collection Styles" (the comma after the last entry is
optional).

Review path: Security-Hybrid

- [x] `k: [aaaaaaaaaaaaaaaaaaaa, bbbbbbbbbbbbbbbbbbbbbbbb, cccccccccccccccccccccc, dddddddddddddddddddd]\n`
      prints `k:`, then `[` one level in, one element per line two
      levels in, each with a comma after it, the last included, and
      `]` one level in
- [x] A flow mapping that does not fit is laid out the same way, with
      and without `bracket_spacing`
- [x] A comment inside a broken flow collection stays at its element

### Task 13: A flow collection as a key prints without `?`

`? [a]` with `: v` prints as written; Prettier prints `[a]: v` and
goes back to `?` only when the key does not fit the line. That choice
depends on whether the key broke, which `rlsp-fmt` cannot express:
give it a `Doc` that prints a head and then one of two continuations,
by whether the head broke. Specification section 7.4.2 "Flow Mappings"
(without `?`, the key stands on one line and its `:` at most 1024
characters after its start).

Review path: Security-Hybrid

- [x] `? [a]\n: v\n` prints `[a]: v\n`
- [x] `[aaaaaaaaaaaaaaaaaaaaaaaaa, bbbbbbbbbbbbbbbbbbbbbbbbbbbbb, cccccccccccccccccccccccc, ddddd]: v\n`
      prints `? [`, one element per line, `  ]`, then `: v`, as
      Prettier prints it
- [x] A mapping with a tag or anchor on the line above it whose first
      key is a flow collection keeps `?` on that key, and loads to the
      same data (ours by the Decisions entry on that form)
- [x] A key that passes the limit of 1024 characters keeps `?`, as
      today (ours by the Decisions entry on that limit)
- [x] `rlsp-fmt` stays free of YAML terms; its `README.md`, its
      `docs/feature-log.md` and the doc comments in `ir.rs` describe
      the new kind of `Doc`; the commit message carries the
      breaking-change marker for `rlsp-fmt`

### Task 14: A single pair in a flow sequence keeps its written form

`[a: b]` prints as `[{ a: b }]`; Prettier keeps it without braces. The
span of such a pair starts at its key or its `?`, and the span of a
flow mapping at its `{`, so the source text at the span shows which
was written. A pair a code action built or changed prints with braces,
as today. Specification section 7.4.2 "Flow Mappings" (a single pair
in a flow sequence may stand without braces).

Review path: Security-Hybrid

- [x] `c: [a: b]\nd: [? a: b, c]\ne: [a: b, x: y]\nf: [a: [p: q]]\n`
      prints `c: [a: b]\nd: [a: b, c]\ne: [a: b, x: y]\nf: [a: [p: q]]\n`
- [x] `d: [{a: b}]\n` prints `d: [{ a: b }]\n`
- [x] A pair keeps its braces where the form without them would not
      load to the same data or would move a comment; each such form
      has a test
- [x] A pair that a code action built or changed prints with braces,
      as today: "Convert block to flow style" on
      `k:\n  - a: 1\n  - b: 2\n` gives `k: [{ a: 1 }, { b: 2 }]`, and
      its result loads to the same data

### Task 15: Document markers

The formatter inserts `---` after `...`, prints a blank line for an
empty document, and one before `...` after a block scalar.
Specification sections 9.2 "Streams" (after `...` a document may start
without `---`) and 9.1.4 "Explicit Documents" (a document after `---`
may be empty).

Review path: Security-Hybrid

- [x] `a: 1\n...\nb: 2\n`, `a: 1\n---\n---\nb: 2\n` and
      `a: |\n  x\n...\n` print unchanged
- [x] The output holds as many documents as the input, each with the
      same data
- [x] The backlog entry on the blank line of an empty document is
      removed

### Task 16: `Doc` of `rlsp-fmt` is non-exhaustive

`pub enum Doc` in `rlsp-fmt/src/ir.rs` has no `#[non_exhaustive]`, so
every new kind of `Doc` breaks a caller that matches on it. Tasks 6 and
13 added two kinds and break `rlsp-fmt` already; the marker goes into
the same breaking release. No code outside `rlsp-fmt` matches on `Doc`.

Review path: Reviewer-only

- [x] `pub enum Doc` carries `#[non_exhaustive]`; nothing else in
      `rlsp-fmt/src/` changes
- [x] `rlsp-fmt/docs/feature-log.md` says that a caller matching on
      `Doc` needs a wildcard arm and that later kinds of `Doc` break no
      caller, and the entries on `LineSuffix` and `HeadThen` no longer
      say that a new kind breaks every exhaustive match
- [x] The commit message carries the breaking-change marker for
      `rlsp-fmt`

### Task 17: A flow-collection key below a blank or comment line prints without `?`

Since Task 13, a flow-collection key with entries keeps `?` below a
blank line or a comment line, only because Prettier cannot read its own
output there. The output without `?` is valid YAML and loads to the
same data, and that is what counts (Decisions). Specification section
7.4.2 "Flow Mappings".

Review path: Security-Hybrid

- [x] `x: 1\n\n? [a]\n: v\n` prints `x: 1\n\n[a]: v\n`, and
      `x: 1\n# c\n? [a]\n: v\n` prints `x: 1\n# c\n[a]: v\n`
- [x] No code keeps `?` on a flow-collection key because of a blank
      or comment line above it; the rule for a first key below
      properties of the mapping stays
- [x] For each form, a test loads the output and compares data and
      comments with the input's: below a blank line, below a comment
      line, in a nested mapping, in a sequence item, with an anchor on
      the key, after a block scalar, after an empty value, a
      flow-mapping key, and a comment that the removal of a duplicate
      key moved above the key, with `format_remove_duplicate_keys` on
- [x] The docs section "Blank or comment line above a flow-collection
      key" is gone, and no differences entry or link in the repository
      points to it
- [x] The `.ai/backlog.md` entry on an empty `[]` or `{}` key below a
      blank line is removed

### Task 18: A single pair whose key is only properties prints with `?`

A pair in a flow sequence whose key is only an anchor or a tag and
whose value is empty prints `[&x :]`; Prettier prints `[? &x ]`. The
key-alone form covers every key that renders text, properties
included; only a fully empty key keeps `[:]`, since `[?]` does not
load. The blank Prettier prints before `]` after properties stays out,
as before a comma (Decisions). Specification section 7.4.2 "Flow
Mappings".

Review path: Security-Hybrid

- [x] `[&x : ]\n` prints `[? &x]\n` and `[!t : , b]\n` prints
      `[? !t, b]\n` (ours; Prettier prints `[? &x ]` and `[? !t , b]`);
      `[: ]\n` prints `[:]\n` (ours; Prettier prints `[: ]`)
- [x] Each changed form, also with anchor and tag together and with
      `!!str`, loads to the same data; a test checks it
- [x] A reader of "Differences from Prettier" in
      `rlsp-yaml/docs/configuration.md` finds that Prettier prints a
      blank after properties that end a node, and after an empty pair,
      before `,`, before `]` and before a comment (`[a: &v ]`,
      `{ foo: !!str , … }`, `[: ]`, `k: !t  # c`), that the server
      prints none or one, and why; every differences entry that points
      to the section uses its anchor

### Task 19: A plain key that ends in `:` stays plain

The formatter quotes a plain scalar that ends in `:` (`"version:": 2`);
Prettier keeps it plain where it is a key that a `:` follows
(`version:: 2`). Since Task 14, a single pair in a flow sequence reads
its key as plain from the written style while the key prints quoted,
so `[a:: :b]` prints `["a:": :b]`, which does not load: a defect this
plan introduced. The quote decision stays in the one function of
Task 10; it learns whether the scalar is a key that a `:` follows.
Specification sections 7.3.3 "Plain Style" and 7.4.2 "Flow Mappings".

Review path: Security-Hybrid

- [x] `version:: 2\nurls:\n  http:: frei\n`, `[a:: :b]\n` and
      `x: [a:: :b, c]\n` print unchanged
- [x] A key ending in `:` keeps its quotes where the plain form would
      load to other data: `{a:: }`, `k: {a:: , b: 1}`, `[a::]` and
      `!!set\na::` (ours; Prettier's output for each loads to other
      data); each has a test and a section in
      `rlsp-yaml/docs/configuration.md`
- [x] For each form in which the key prints plain, a test loads the
      output and compares data and comments with the input's: after
      `-`, as `::` alone, before `:b`, before a comment, a block
      collection and a block scalar, in a flow mapping and as a single
      pair
- [x] With `format_remove_unneeded_quotes`, a quoted key ending in
      `:` prints plain where the plain form loads to the same data
      (`"version:": 2` prints `version:: 2`), and keeps its quotes in
      the forms above; a test checks both
- [x] The handoff carries the Cause and Same cause lines

### Task 20: An explicit entry without a value prints `? key` alone

The formatter prints `:` on its own line after an explicit key whose
value is empty (`? - a`, `:`), and prints `? a # c` as `a: # c`.
Prettier drops the `:` line and keeps `?` where the key does not print
on one line, or where `?` stands before a key with a comment. The rule
of the set member (`!!set`) becomes the rule of every entry whose key
stands alone; a flow-collection key without a value prints `? [a]`
too (Decisions). Specification section 8.2.2 "Block Mappings".

Review path: Security-Hybrid

- [x] `? - a\n:\n? - b\n` prints `? - a\n? - b\n`; `? a # c\n` and
      `a: # c\n` print unchanged; `[a]:\nb: 1\n` prints
      `? [a]\nb: 1\n`
- [x] An entry keeps its `:` line where the next entry's key renders
      empty, where its value has a comment, or where the key alone
      would not load to the same data; each such form has a test, and
      each one in which Prettier's output loads to other data
      (`? - a\n:\n: x\n`, which Prettier prints as `? - a\n: : x\n`)
      has a section in `rlsp-yaml/docs/configuration.md`
- [x] `!!set\n? a\n? b\n` prints unchanged
- [x] The fixtures `explicit-key-*` that show such an entry test the
      new form, and their names and prose say so

### Task 21: The block collection value of an explicit entry starts on the `:` line

After `?` and its key, the formatter prints `:` and its block
collection value one line down; Prettier writes the value on the `:`
line (`: - b`, `: b: 1`), as both already print the first entry after
`-` and `?`. A flow-collection key that does not fit the line gets the
same form (Decisions). A value with properties keeps today's form, as
in Prettier; a comment after `:` stays below it, as the Non-Goals say
(comments after `:`). Specification section 8.2.1 "Block Sequences"
(the compact form).

Review path: Security-Hybrid

- [x] `? - a\n: - b\n` prints unchanged, and `? - a\n:\n  - b\n` prints
      it
- [x] `? [alpha_service_name, beta_service_name, gamma_service_name, delta_service_name, epsilon]\n: x: 1\n  y: 2\n`
      prints `? [`, one element per line, `  ]`, then `: x: 1` and
      `  y: 2`, as Prettier prints it
- [x] `? - a\n:\n  &x\n  b: 1\n` prints `? - a\n: &x\n  b: 1\n`, and a
      value with a comment after `:` or above its first entry keeps
      today's form
- [x] For each kind of first entry of the value (a flow-collection key,
      an anchored key, an empty key, an explicit key, a nested
      sequence, an alias key, a tagged key, a quoted key, a block
      scalar value), a test loads the output and compares data and
      comments with the input's, also with an indentation of 4 and
      with `format_indent_sequences` off
- [x] The value is built once for both forms of a flow-collection key,
      as the Decisions entry of Task 13 requires

### Task 22: Properties and a block scalar header move below a key that leaves them no room

The formatter keeps the tag or anchor of a block collection value, and
the header of a block scalar, on the key's line even when the line
grows past the width. Prettier moves them to the next line, one level
in, when they do not fit (`k:` above `  !tag` above `  a: b`; `k:`
above `  |` above `  text`), and after a flow-collection key that fits
only without them, the key stays without `?`. The content of a block
scalar stays at its column, so an indentation digit keeps its meaning
(Decisions). Specification sections
6.9 "Node Properties" and 8.1.1 "Block Scalar Headers".

Review path: Security-Hybrid

- [x] `description_of_the_service_for_the_operations_team_and_for_the_end_users_xyz: !long_tag\n  a: b\n`
      prints the key with `:`, then `  !long_tag`, then `  a: b`, and
      `description_of_the_service_for_the_operations_team_and_for_the_end_users_of_it: |\n  text\n`
      prints the key with `:`, then `  |`, then `  text`
- [x] `[alpha_service_name, beta_service_name, gamma_service_name, delta_servic_xy]: !long_tag\n  a: b\n`
      prints the key with `:` and no `?`, then `  !long_tag`, then
      `  a: b`
- [x] With the long key of the first criterion,
      `…_xyz: !long_tag # c\n  a: b\n` prints the key with `: # c`,
      then `  !long_tag`, then `  a: b` (ours; Prettier prints the
      comment after `!long_tag`, where this parser attaches it to `a`);
      the deviation has a docs section and a test
- [x] For each form (tag, anchor, both, block sequence, indentless
      sequence, block mapping whose first key is a flow collection,
      `|`, `|2`, `>-`, `|+`, a tagged block scalar, nested under a key
      and under `-`, after a flow-collection key), a test loads the
      output and compares data and comments with the input's, at the
      width one below, at and one above the point where the line no
      longer fits
- [x] The new parts are built outside the recursive frames of
      `entry_to_parts`, and
      `flow_collections_nested_as_deep_as_the_parser_accepts_break_and_keep_their_comments`
      and
      `flow_collection_keys_of_block_mappings_nested_as_deep_as_the_parser_accepts_keep_their_data`
      pass unchanged

### Task 23: The comment of a key before properties or a block scalar

Two forms with a comment after a key still differ from Prettier.
After `k: # c`, a value of properties alone written below the comment
prints on the key's line (`k: !t # c`); Prettier keeps `k: # c` above
`  !t`. A flow-collection key with a comment before a block scalar
keeps `?`; Prettier prints `[a]: | # c`. Specification section 6.6
"Comments".

Review path: Security-Hybrid

- [x] `k: # c\n  !t\n` and `k: # c\n  &a\nb: 1\n` print unchanged;
      `k: !t # c\n` and `k: &a # c\nb: 1\n` print unchanged (ours;
      Prettier prints two spaces before `# c`, a case of the docs
      section of Task 18)
- [x] `? [a] # c\n: |\n  t\n` prints `[a]: | # c\n  t\n`, and
      `[a]: # c\n  !t\n` prints unchanged
- [x] `? [a] # c\n: | # d\n  t\n` prints unchanged (ours; Prettier
      joins the two comments into `# d # c`); the deviation has a docs
      section and a test
- [x] A flow-collection key wider than the line with a comment, before
      a block scalar, keeps the comment after its closing bracket; a
      test checks it
- [x] Each changed form loads to the same data and keeps each comment
      at its node; a test checks it

### Task 24: A plain key that is an indicator alone stays plain

The formatter quotes a plain key that is only `-`, `?`, `:`, `---` or
`...` (`-: 1` prints `"-": 1`, `::` prints `":":`); Prettier keeps it
plain, and the plain form loads to the same data: the `:` printed
directly after the key is the character that lets the indicator start
a plain scalar. The comparison input `suite-UKK6-1` shows it. The
check stays in the predicate that decides whether a plain scalar
reads as another node (`reads_as_another_node_on_its_own_line` in
`rlsp-yaml/src/editing/formatter/scalar_render.rs`), which learns
whether a `:` follows, as Task 19's check did. Specification sections
7.3.3 "Plain Style" ([126] `ns-plain-first`), 7.4.1 "Flow Sequences",
7.4.2 "Flow Mappings" and 9.1.4 "Explicit Documents" ([206]
`c-forbidden`).

Review path: Security-Hybrid

- [x] `-: 1\n`, `?: 1\n`, `:: 1\n`, `::\n`, `-:\n`, `- -: 1\n`,
      `&a -: 1\n`, `!t -: 1\n`, `-: 1 # c\n`,
      `{ -: 1, ?: 2, :: 3 }\n`, `[-: 1]\n`, `---: 1\n` and
      `...: 1\n` print unchanged, and `[-: :b]\n` prints unchanged
      instead of `[{ "-": :b }]`
- [x] The key keeps its quotes where no `:` follows it directly:
      `{-: }\n`, `{-:, b}\n`, `[-:]\n`, `{::}\n`, `[::]\n` and
      `!!set\n-:\n` print as today; Prettier's output for each loads
      to other data or does not load. A value and an explicit key stay
      quoted: `a: "-"\n` and `? "-"\n: 1\n`
      print as today
- [x] With `format_remove_unneeded_quotes`, `"-": 1\n` keeps its
      quotes, as today
- [x] For each form in the first three criteria, a test loads the
      output and compares data and comments with the input's under
      every option set; the case that pins `::\n` as `":":\n` is
      gone, and a unit test checks the predicate for an indicator
      alone, with and without a `:` after it, and that `--- a` and
      `- a` still read as another node with a `:` after them
- [x] The docs section "Key that ends in `:` without a `:` after it"
      in `rlsp-yaml/docs/configuration.md` also covers a key that is
      an indicator alone, with the first six forms of the second
      criterion and what Prettier prints for them; a section there
      names the plain scalar that starts with `---` or `...` and a
      blank, which keeps its quotes (Decisions); the feature log names
      the change
- [x] `suite-UKK6-1` leaves the differences list
- [x] The handoff carries the Cause and Same cause lines

### Task 25: Every remaining difference has its kind

The differences list still holds `open` causes. Replace each by the
causes it stands for. A `later` cause is one of the Non-Goals. A
`deviation` cause is a case a Decisions entry keeps, or a case in which Prettier's output
does not load to the same data with `rlsp-yaml-parser` or moves a
comment (rules 1 and 2). A difference that is neither is not a
deviation: the lead puts it to the user as a revision of this plan,
and the task stays open until none is left. No formatter code changes.

Review path: Reviewer-only

- [x] No entry of the differences list has the cause `open`, and the
      comparison test rejects that kind (`parse_cause` in
      `rlsp-yaml/tests/formatter_prettier.rs`), and no code there
      writes or holds that kind
- [x] `RLSP_PRETTIER=add` lists a new difference without a cause, and
      the comparison test fails for an entry without a cause and names
      the kinds it can take; the head of that file and of the
      differences list describe this
- [x] For each entry, every place where its two committed outputs
      differ comes from a cause the entry names, and the entry names
      no cause its outputs do not show
- [x] Each `deviation` cause points to a section of
      `rlsp-yaml/docs/configuration.md` that says what Prettier
      prints, what the server prints, and why; the section names the
      Decisions case, or a test shows that Prettier's output for the
      input loads to other data or moves a comment
- [x] The handoff lists each `deviation` cause that rests on such a test
      and not on a Decisions entry
- [x] Each `later` cause is one the Non-Goals list as work of the
      second plan
- [x] `suite-6BFJ-0` points to a docs section that rests on the
      Decisions entry on a first key below properties of the mapping;
      `suite-6HB6-0` (`k: [ # c\n  a]`, where Prettier moves the
      comment before the collection) and `suite-XW4D-0`
      (`e:\n &node # lala\n - x: y`, where Prettier moves `&node # lala`
      up to the key's line) point to
      docs sections, each with a test that shows where this parser
      attaches the comment in Prettier's output
- [x] The docs section "Blank line before a lone document end marker"
      says what the server prints: for a file of only `...`, an empty
      file
- [x] `.ai/backlog.md` holds the pre-existing finding that a comment
      below a root tag moves above it (`!t\n# c\n- a\n` prints
      `# c\n!t\n- a\n`, and the comment then belongs to the start of
      the document; same output at `805d8996`), and its entry on
      properties above a block mapping whose first key is a flow
      collection notes that `&m\n[a]: v` and `&m [a]: v` load the same
      with this parser while libfyaml gives the anchor to the mapping
      in the first and to the key in the second
- [x] The two entries of `.ai/backlog.md` on this work ("The formatter
      of `rlsp-yaml` follows Prettier" and step 1 of the order of the
      next plans) say what is done and list the causes the second
      plan still owns

### Task 26: A flow-collection key with properties of its own prints without `?` below properties of its mapping

The formatter keeps `?` on the first key of a block mapping when an
anchor or a tag stands above the mapping and the key is a flow
collection (`&mapping\n? &key [a, b]\n: value\n`, comparison input
`suite-6BFJ-0`). The `?` keeps the data only for a key without
properties of its own: this parser gives `&m` above `[a]: v` to the
key. When the key prints an anchor or a tag of its own, the parser
gives the properties above to the mapping in both forms, and the
formatter prints the key without `?`, as Prettier does (Decisions).
The check is in `forced_explicit_key` in
`rlsp-yaml/src/editing/formatter/mapping_render.rs` and reads the
properties the key prints, not the ones written. Specification
sections 6.9 "Node Properties" and 8.2.2 "Block Mappings".

Review path: Security-Hybrid

- [x] `&mapping\n? &key [a, b]\n: value\n` prints
      `&mapping\n&key [a, b]: value\n`; the same holds for a tag on the
      key (`&m\n? !t [a]\n: v\n`), for a tag above the mapping
      (`!m\n? &k [a]\n: v\n`), and for a `{ }` key
- [x] `&m\n? [a]\n: v\n` and `!m\n? [a]\n: v\n` print as today, and
      with `format_remove_redundant_tags` a key whose only tag the
      setting removes (`&m\n? !!seq [a]\n: v\n`) keeps `?` (ours, by
      the Decisions entry narrowed by this task; Prettier prints the
      key without `?`)
- [x] For each form of the first two criteria, a test loads the output
      and compares data and comments with the input's under every
      option set
- [x] The docs section "Flow-collection key below properties of its
      mapping" in `rlsp-yaml/docs/configuration.md` covers only a key
      without properties of its own; the feature log names the change
- [x] `suite-6BFJ-0` leaves the differences list

### Task 27: A plain scalar that starts with `---` or `...` stays plain where it cannot start a line

The formatter quotes a plain scalar that is `---` or `...`, or starts
with one of them and a blank, wherever it stands (`a: --- b` prints
`a: "--- b"`). Only at column 0 does the plain form read as a
document marker; Prettier keeps it plain everywhere else. The printer
learns whether a scalar can print at column 0, as it learned whether
a `:` follows it in Tasks 19 and 24: that holds for the root scalar
and for an implicit key of a root block mapping, each without
properties. The document-marker check applies only there, both in
the predicate that decides the quotes
(`reads_as_another_node_on_its_own_line` in
`rlsp-yaml/src/editing/formatter/scalar_render.rs`) and in the check
of `format_remove_unneeded_quotes`. Specification sections 7.3.3
"Plain Style" and 9.1.4 "Explicit Documents" ([206] `c-forbidden`).

Review path: Security-Hybrid

- [x] `a: --- b\n`, `- --- b\n`, `[--- a, ... b]\n`, `{--- a: 1}\n`,
      `k:\n  --- a: 1\n`, `&a --- b: 1\n`, `!t --- b: 1\n`,
      `---\n!t --- b\n`, `a: ...\n` and `- ---\n` print as Prettier
      prints them, with the scalar plain
- [x] The root scalar (`"--- b"\n`) and a key of a root block mapping
      (`"--- a": 1\n`) print with quotes, and `? --- a\n: 1\n` prints
      `"--- a": 1\n` (ours, by rule 1: Prettier prints `--- a: 1`,
      which reads as a document marker); with
      `format_remove_unneeded_quotes`, `a: "--- b"\n` prints
      `a: --- b\n` and `"--- a": 1\n` keeps its quotes
- [x] For each form of the first two criteria, a test loads the output
      and compares data and comments with the input's under every
      option set, also with an indentation of 4 and with
      `format_indent_sequences` off; a code action that prints a
      subtree keeps the quotes of its keys
- [x] A unit test checks the predicate with and without the column-0
      flag, for `---`, `...`, `--- a`, `... a` and `- a`
- [x] The docs section "Plain scalar that starts with `---` or `...`
      and a blank" in `rlsp-yaml/docs/configuration.md` names only the
      root scalar and the root key, where Prettier's plain form reads
      as a document marker; the feature log names the change; the
      entry of `.ai/backlog.md` on this form is gone

### Task 28: The first comment above the block collection value of an explicit entry prints on the `:` line

After `?` and its key, the formatter prints a comment above the first
entry of a block collection value below `:` (`? - a\n:\n  # c\n  - b\n`).
Prettier prints the first such comment on the `:` line
(`? - a\n: # c\n  - b\n`), whether it was written there or below, and
leaves the others below it. This parser gives the comment to the
first entry of the value in both forms, so the data and the comments
stay. The change is in `explicit_block_value` in
`rlsp-yaml/src/editing/formatter/mapping_render.rs`. An implicit entry
(`a:\n  # c\n  - b\n`) prints as today, as in Prettier. Specification
section 8.2.2 "Block Mappings".

Review path: Security-Hybrid

- [x] `? - a\n: # c\n  - b\n`, `? - a\n:\n  # c\n  # d\n  - b\n`
      (which prints `? - a\n: # c\n  # d\n  - b\n`),
      `? - a\n: # c\n  x: 1\n`, `? - a\n: &x # c\n  - b\n` and
      `- ? - a\n  : # c\n    - b\n` print as Prettier prints them; a
      blank line between the comment and the first entry stays
- [x] `a:\n  # c\n  - b\n` prints unchanged
- [x] For each form of the first two criteria, a test loads the output
      and compares data and comments with the input's under every
      option set, also with an indentation of 4 and with
      `format_indent_sequences` off

### Task 29: The comment on the `:` line of an empty value belongs to that value

`? - a\n: # c\nb: 1\n` prints `? - a\n# c\nb: 1\n`: the loader of
`rlsp-yaml-parser` gives `# c` to the next key as a comment above it,
and the formatter prints it there. Prettier keeps `: # c`. The loader
gives a comment that stands after other text on its line, at the
value position of a mapping entry whose value is an empty scalar,
with or without properties, to that value as its trailing comment
(`load()` in `rlsp-yaml-parser/src/loader.rs`; Decisions). The event
stream does not change. The formatter already prints a value's
comment on the `:` line. An entry whose key has a comment at the end
of its line and whose value prints nothing but has a comment, or is
a block scalar with a comment on its header, keeps `?`
(`? a # c\n: # d\n`), so each comment keeps its line (Decisions).
Specification sections 6.6 "Comments" and 8.2.2 "Block Mappings".

Review path: Security-Hybrid

- [x] The loader gives `# c` in `? - a\n: # c\nb: 1\n`,
      `{ ? a\n : # c\n}\n`, `a:\n  !t # c\nb: 1\n` and
      `k: # c\n  !t # d\n` (`# d`) to the empty value as its trailing
      comment; a test in `rlsp-yaml-parser/tests/` checks each, and
      that non-empty values, sequence items and keys keep today's
      comments; the docs of `trailing_comment` say it
- [x] `? - a\n: # c\nb: 1\n`, `? - a\n: # c\n`, `? - a\n: # c\n? - b\n`,
      `- ? - a\n  : # c\n- b\n`, `!!set\n? a\n: # c\n`,
      `? |\n  t\n: # c\n`, `? a\n: # c\n` (which prints `a: # c\n`) print as Prettier
      prints them, and `a:\n  !t # c\nb: 1\n` prints
      `a: !t # c\nb: 1\n` (ours, by the docs section "Blank after
      properties that end a node"; Prettier prints two blanks before
      `# c`)
- [x] `? a # c\n: # d\n`, `? [a] # c\n: # d\n` and
      `? a # c\n: | # d\n  t\n` print with `?`, each comment on its
      line (ours, by the Decisions entry on an entry whose key and
      value each have a comment); `k: # c\n  !t # d\n` keeps `# d` on the value's line
- [x] For each form of the last two criteria and the flow forms of the
      first, a test loads the output and compares data and comments
      with the input's under every option set
- [x] The parser's feature log names the change, and
      `rlsp-yaml-parser/docs/architecture.md` (the sections on comments
      on a node's line and on the run between key and value) says it;
      a docs section in `rlsp-yaml/docs/configuration.md` names the
      forms of the third criterion, what Prettier prints for them and
      why; the entries of
      `.ai/backlog.md` on the empty value (the comment on its `:` line,
      `k: # c\n  !t # d`) are gone
- [x] The handoff carries the Cause and Same cause lines

### Task 30: The in-process server of the stack tests announces support for disabled code actions

`stack_depth::every_ast_request_survives_512_levels::case_3_flow_mappings`
fails in a release build since Task 12. The block form of 512 nested
flow mappings exceeds the size of one edit, so the server offers the
conversion disabled, which `assert_conversion_on_offer` in
`rlsp-yaml/tests/lsp_lifecycle/stack_depth.rs` accepts. Task 12 let
the stdio harness of that file announce `disabledSupport`, but not
the in-process server that `start_server` in `helpers.rs` starts with
empty capabilities. The server therefore drops the disabled action
and answers `null`. Because the case stops at that check, its run
with enforced block style and its later requests never run. The
in-process servers of `stack_depth.rs` announce `disabledSupport` as
the stdio harness does. The other tests of `lsp_lifecycle` keep their
capabilities. No production code changes.

Review path: Reviewer-only

- [x] Every 512-level release case of `stack_depth.rs` passes, each
      run on its own as its `#[ignore]` text says, `case_3_flow_mappings`
      included
- [x] The tests of `lsp_lifecycle` that check the answer for a client
      without `disabledSupport` pass unchanged
- [x] The handoff carries the Cause and Same cause lines

## Task Notes

- **Task 2:** In `rlsp-yaml/docs/configuration.md`, section "Blank
  line that the input does not have", the sentence "it keeps the
  blank lines of the input and adds no other" says what the server
  does with blank lines once this task is done: several blank lines
  in a row still print as one
- **Task 12 and Task 15:** the cases `in_a_flow_sequence`,
  `in_a_flow_mapping` and `after_the_root_of_a_marked_document` of
  `one_space_stands_before_a_comment_at_the_end_of_a_line` in
  `rlsp-yaml/src/editing/formatter.rs` assert the whole output and so
  hold today's layout of a flow collection with a comment and of a
  root on the line below `---`; the task that changes that layout
  changes these expectations with it
- **Task 13:** `suite-M5DY-0` shows the Decisions case in which
  Prettier prints a key in brackets after an explicit entry and
  cannot read its own output; the entry keeps `?` there, as the docs
  section "Blank or comment line above a flow-collection key" says
- **Task 14:** a pair in a flow sequence prints in braces today, and
  with an empty value as its key alone (`[{ a }]`). When pairs print
  without braces, a pair with an empty value keeps `a:` or `? a`: the
  key alone (`[a]`) would be a scalar. Security Engineer, Task 7
- **Task 14, pairs with a colon-first value:** the parser rejects a
  pair in a flow sequence whose key is quoted or a flow collection,
  also after `?`, when its plain value starts with `:` (`["a": :b]`,
  `[[x]: :b]`, `[? "a" : :b]`: "missing comma in flow sequence");
  `[{ "a": :b }]` and `[a: :b]` load. A pair printed without braces
  keeps its braces, or the quotes of its value, in that case.
  Security Engineer, Task 9
- **Task 8 to Task 25:** the test
  `no_line_of_formatter_output_ends_in_a_blank_outside_a_scalar` in
  `rlsp-yaml/tests/formatter_prettier.rs` holds for every later
  layout change
- **Task 11:** a value below a key's comment prints its anchor and
  tag on the key's line through `value_to_parts` in
  `rlsp-yaml/src/editing/formatter/node_to_doc.rs`; the order of tag
  and anchor has to change there too
- **Task 15:** a document with a directive needs `...` at the end of
  the previous document and `---` after its directives;
  `render_documents` in `rlsp-yaml/src/editing/formatter.rs` prints
  both. Security Engineer, Task 11
- **Task 20 and Task 21:** `suite-KK5P-0`, `suite-5WE3-0`,
  `suite-6PBE-0`, `suite-V9D5-0`, `suite-M2N8-0`, `suite-M2N8-1`,
  `suite-M5DY-0` and the fixtures `explicit-key-*` show the two forms
  of an explicit entry these tasks change; an input that needs both
  tasks, or Task 17 too (`suite-M5DY-0`), leaves the differences list
  with the last of them. Reviewer, Task 8
- **Task 18, from Task 14:** no comparison input shows
  these except `suite-CT4Q-0`. A single pair in a flow sequence with
  a comment on its key or value keeps its braces (Decisions); Prettier
  prints it without, as `[? a # c` above `: b]`. A pair whose value
  prints only properties, or with empty key and value, prints
  `[a: &v]` and `[:]`; Prettier adds a blank before the bracket
  (`[a: &v ]`, `[: ]`). A key written over two lines prints on one
  (`[a b: c]`); Prettier keeps the lines after `?` (`suite-CT4Q-0`).
  Task 14
- **Task 25, from Task 15:** no comparison input shows
  this. Two `...` in a row print as one (`a: 1`, `...`, `b: 2`);
  Prettier prints the second after a blank line. The data and the
  number of documents are the same. Task 15
- **Task 25, what stays after Tasks 17 to 24:** a key written over
  two lines in a single pair (`suite-CT4Q-0`, `later`) and two `...`
  in a row (`later`); the other remaining forms have their docs
  sections from Tasks 18, 19, 20, 22 and 23
- **Task 17:** `suite-M5DY-0` agrees with Prettier only after Tasks 17,
  20 and 21; it leaves the differences list with the last of them
- **Task 19:** `exceeds_implicit_key_limit` and the width check of a
  single pair measure the key as it prints
- **Task 22:** the comment after moved properties goes before the
  line break, inside the group, so that the flat form prints
  `k: !t # c` as today. The body of a block scalar stays outside the
  group; only properties and header move
- **Task 23:** when the key's comment travels with the block scalar's
  header, the broken form of a flow-collection key has no line-end
  comment of its own and must print the key's comment after `]`

## Decisions

- **Quotes stay by default; removing them is an option.** The default
  follows Prettier: a quoted scalar keeps quotes, and only the kind is
  normalized. `format_remove_unneeded_quotes` removes quotes where the
  value reads the same without them, which is today's behavior.
  Removing quotes changes how a reader's schema resolves the node
  (specification 3.3.2), so it is never the default.
- **`single_quote` means what Prettier's `singleQuote` means;
  `preserve_quotes` keeps the written kind.** `single_quote` chooses
  the preferred kind for scalars that are quoted, keys included, and
  no longer quotes plain scalars. `preserve_quotes` narrows to: leave
  the kind as written. No existing setting becomes unknown.
- **The kind of quotes follows the written text, as in Prettier.**
  Follows from the decision on `single_quote`; the rule is the one in
  Prettier's printer, which reads the text between the quotes.
- **Escapes stay as written.** Follows from rule 3 and from Prettier's
  rule above; the specification calls the escape sequence a
  presentation detail (5.7).
- **A value with a character no plain scalar can hold keeps its
  quotes, also with `format_remove_unneeded_quotes`.** Demand of the
  Security Engineer's pre-implementation gate for Task 10; it tightens
  the task's criterion on that setting. Before the task the formatter
  printed such a value plain (`a: "\u{7F}"` with the character itself
  between the quotes), and the output did not load, against rule 1.
  The characters are U+007F to U+0084, U+0086 to U+009F, U+FEFF,
  U+FFFE and U+FFFF (specification, "Character Set" and "Line Break
  Characters").
- **A quoted scalar that spans lines prints from its value, as
  today.** Prettier keeps its line breaks; printing them as written is
  the same work as for plain scalars and stays with it in the second
  plan.
- **Written tags stay by default; removing redundant core tags is an
  option.** The default follows Prettier (rule 3), and a written tag
  is content (specification 3.3.2). `format_remove_redundant_tags`
  removes a core-schema tag that does not change how the value
  resolves.
- **With that option on, the tags that stay print as written.** Today
  the formatter also rewrites them (`!` to `!!str`, a shorthand to its
  full form) because its output held no `%TAG` line. That reason ends
  with the directives; the rewriting code goes.
- **The directives `%YAML` and `%TAG` are printed.** Prettier keeps
  them; the specification calls them a presentation detail (6.8), so
  rule 3 decides.
- **Tags are cut from the source text at the span the parser gives.**
  Root `AGENTS.md` allows byte-range arithmetic on parser-provided
  spans under "One parser, one AST".
- **Setting names.** `format_remove_unneeded_quotes` and
  `format_remove_redundant_tags`, both off by default. Follows the
  pattern of `format_remove_duplicate_keys` in `options.rs`.
- **The code actions keep quotes and tags too.** Follows from
  `rlsp-yaml/AGENTS.md`: the code actions print through the formatter.
  A node a code action changed prints from the node.
- **The indentation digit of block scalars is not touched in this
  plan.** Prettier keeps the source digit and the content lines as
  written, which breaks the data when the indentation around the
  scalar changes. A differing digit under default options is a
  `later` cause.
- **Where Prettier's output is wrong, ours stays,** each case with its
  reason in the docs and, where a comparison input shows it, in the
  differences list: an escaped tab at the end of a line changes the
  data; a comment moved before the last `...`; a
  missing final newline after `|+`; a space before `,` after a tag
  without a value; an added blank line, a comment moved out of an
  inner list, a blank line before a lone `...`; block scalars with an
  indentation digit that are not re-indented when the indentation
  around them changes, which default options do not show.
- **Narrowed by Task 26 to a key without properties of its own: `?`
  stays on a first key that is a flow collection when a tag or
  anchor stands on the line above the mapping.** Without `?` our
  parser reads the property at the key, not at the mapping, and the
  data changes; rule 1 decides. Which reading the specification
  prescribes is a question for the parser that `.ai/backlog.md` holds.
- **`?` stays on a key that passes 1024 characters.** The
  specification requires it (7.4.2); rule 1 decides.
- **A flow-collection key wider than the line breaks as Prettier
  breaks it, and `rlsp-fmt` is extended for it.** The extension breaks
  the public API of `rlsp-fmt`, which gets a breaking release. A loss
  the performance guard reports for it is decided after the last task.
- **All flow collections break where Prettier breaks.** Text that
  follows a group on its line counts toward the width; a comment at
  the end of the line does not. Follows from rule 3 and from the
  decision on the wide key.
- **`rlsp-fmt` gets a `Doc` for "head, then one of two continuations"
  and no general group identifiers.** Prettier's YAML printer uses a
  group identifier in one place, the mapping key. The narrower `Doc`
  covers it; a second use elsewhere would bring the general form.
- **Agreement with Prettier is tested from committed Prettier outputs
  and a differences list tied to the docs.** `cargo test` needs
  neither Node nor Prettier. The comparison runs with default options
  only: the two removal settings have no counterpart in Prettier, and
  the other settings follow once the default agrees.
- **An input Prettier does not format is listed as `rejected` and not
  compared.** There is no reference output for it.
- **Blank lines are restored from node and comment positions, not from
  line text, ahead of the style changes.** A rewritten line then no
  longer costs the blank lines around and after it. The two trees are
  compared after printing; placing blank lines while printing needs
  comment positions and belongs to the second plan.
- **A blank line between a key and its indented content is removed,
  and so are the blank lines below `---` and `...`.** Prettier removes
  them. A document without content and without comments therefore
  takes no blank line from the input.
- **A blank line above a `---` or `...` stays when content or a
  comment of a document stands above it; this is a deviation from
  Prettier with a docs entry.** Prettier has no rule of its own for
  this line: whether it stays depends on details of its printing.
  Four examples, not the whole
  behavior: above a `---` it removes the blank line below `a: 1` and
  keeps it below `a: 1\nb: 2`; above the `...` that ends the file it
  removes it below `a: 1\nb: 2` and keeps it below `a: 1 # c` (read
  in `plugins/yaml.js` of Prettier 3.10.1 and run on 2026-12-16). The
  formatter keeps it in every case, so that the result does not
  depend on such details: below a document with content, below a
  document of comments only, below the comments before a `---`, and
  above the `...` that ends the file. No option removes it. The rule
  reads the root node and the comments of the document, so it needs
  no second parser run. The comparison inputs `suite-753E-0`,
  `suite-M29M-0` and `suite-MYW6-0` have such a blank line above
  their last `...` and are listed with this deviation; for
  `suite-753E-0`, which agreed with Prettier before Task 2, this
  entry is the exception to the shared criterion on comparison
  inputs.
- **A blank line between a key and its value on the next line is not
  moved above the entry, and a file of only comments keeps its blank
  lines.** The first has no position to return to once the value
  joins its key; the second is today's behavior and Prettier's.
- **A blank line before a line that holds only a closing bracket is
  removed.** Prettier removes it.
- **The duplicated helper functions of the formatter are merged, and
  the source text is passed to the print functions, each in a task of
  its own** before the style changes build on them. The parser keeps
  the source text private, and opening it would change the parser's
  API, which this plan does not.
- **One space before a comment at the end of a line; no space at the
  end of a line; `- - a` on one line; `{ a, b }`; explicit entries
  print implicit; the comment after a key stays; the layout of a
  broken flow collection; tag and anchor in the order written; the
  document markers; the three guards.** Each follows from "Prettier is
  the guideline" (rule 3) and, for the comment after a key, rule 2.
- **The line breaks of multi-line scalars stay for the second plan.**
  The spans and the source text would show them today. Indenting a
  multi-line value anew without changing its data is the part of the
  formatter where an error costs most, no design report covers it
  yet, and the second plan builds the printing of a node from its
  written form.
- **A single pair in a flow sequence keeps the braces it was written
  with or without.** Prettier keeps both forms (rule 3); the span of
  the pair shows which was written.
- **A tag a YAML 1.1 reader needs stays with
  `format_remove_redundant_tags`, and a document that declares
  `%YAML 1.1` is read as YAML 1.1.** Gate demand of the Security
  Engineer, Task 11: under `yaml_version` 1.1, or in a document whose
  `%YAML` line names a version below 1.2, a core tag on a plain
  scalar stays where a YAML 1.1 reader resolves the value without it
  to another type (`!!str yes`, `!!str 012`), and quotes stay there
  under `format_remove_unneeded_quotes` too (`"yes"`). The `%YAML`
  line now prints, so the output tells such a reader to apply 1.1.
- **A root flow collection with a comment after its closing bracket
  stands one level in.** Follows from rule 2: Prettier puts the
  bracket at column 0 (`] # e`), and this parser reads a comment after
  a bracket at column 0 as a comment of the document, so a second
  format moves it to its own line. The server indents the elements
  and the bracket of such a root one more level; the docs list it
  under "Differences from Prettier". The parser behavior is a
  pre-existing entry of `.ai/backlog.md`, section "Bugs". Task 12
- **Whether a flow collection holds a comment is found once per
  printed tree; a broken flow collection's lines stand deeper than
  the block node that holds it; the comma after the last element
  appears only when the collection breaks.** Gate demands of the
  Security Engineer, Task 12, with the tests it asked for: the
  bracket column in each context, each kind of last element, the
  width boundary, the deepest nesting on a 2 MiB stack, and deep and
  wide inputs that must not cost depth times width.
- **The test client of the shipped-server depth test announces that
  it shows disabled code actions.** At the deepest nesting the block
  form of a flow mapping now passes the size limit of one edit, so
  "Convert flow mapping to block style" comes disabled; the client
  that hid disabled actions received none. The size limit is
  unchanged. Task 12
- **Replaced by Task 17 (valid YAML counts, not whether Prettier
  reads it): a flow-collection key with
  entries keeps `?` below a blank line or a comment line.** Follows
  from the Decisions entry "Where
  Prettier's output is wrong, ours stays": Prettier cannot read a
  flow-collection key without `?` that follows another entry and
  stands below such a line, not only after an explicit entry, as
  first assumed. The docs section is now "Blank or comment line above
  a flow-collection key". An empty `[]` or `{}` key prints without `?`
  there as before this plan; it is an entry of `.ai/backlog.md`.
  Task 13
- **The 1024-character check of a flow-collection key measures the
  key as it prints, with its properties and flow style, never the
  line width; only an entry the mapping does not force to `?` prints
  without it; a block scalar value keeps its header on the key's
  line (replaced by Task 22); the printer measures and
  prints each continuation once.**
  Gate demands of the Security Engineer, Task 13, with the tests it
  asked for: the forms the output newly takes, the properties and
  comments of the key, the 1024 boundary in each position, and the
  deepest nesting of flow keys.
- **The block collection value of a flow-collection key is built once
  for both forms of the key, in the frame of the entry.** Building it
  for each form doubled the work at every level of nesting, and an
  extra frame per level cut the depth a 2 MiB stack holds. Task 13
- **A comment after a flow-collection key stays on the key's line,
  and a scalar value goes below it (`[a]: # c` above `  v`).** Follows
  the pattern for any other key at `key_comment_before_value_below`
  in `rlsp-yaml/src/editing/formatter/mapping_render.rs`; Prettier
  prints the same. A key that breaks keeps the comment after its
  closing bracket. Task 13
- **A single pair in a flow sequence with a comment on its key or its
  value keeps its braces.** Gate demand of the Security Engineer, Task
  14: every comment stays at its place, and braces are the safe form
  where a rule for the form without them is not met. Prettier prints
  such a pair without braces (`[? a # c` above `: b]`). Task 14
- **"Convert flow mapping to block style" tells the formatter that
  the mapping's properties stay above it.** The conversion prints the
  mapping without its properties, which stay in the text; without
  this, a first key in brackets lost its `?` and the properties were
  read as the key's. Task 13
- **The formatter's tests are not consolidated in this plan.** The
  duplicates among them are entries of `.ai/backlog.md`, section
  "Tests", and stay there.
- **Tasks 16 to 23 come from the user's answers of 2026-12-17 and
  2026-12-19 on the decision page of this plan:** explicit entries,
  a key ending in `:`, long properties, a key of properties alone in a
  single pair, a flow-collection key below a blank or comment line,
  and `#[non_exhaustive]` on `Doc`, each like Prettier, apart from the
  blank before `]` after properties; also like Prettier, and beyond
  the first answers: a flow-collection key without a value prints
  `? [a]`, a broken flow-collection key gets its value on the `:`
  line, and a block scalar header moves below a key that leaves it no
  room.
- **No blank after properties that end a node, and none in an empty
  pair, also before `]` and before a comment.** Follows from the
  user's answer on single pairs (the blank before `]` stays out, as
  before a comma) and from the existing deviation before a comma; a
  comment after such properties gets one space, as every other comment
  at the end of a line. Tasks 18 and 23
- **With `format_remove_unneeded_quotes`, a quoted key ending in `:`
  prints plain where the plain form loads to the same data.** Follows
  from what the setting does: it removes quotes where the value reads
  the same without them. Task 19
- **`RLSP_PRETTIER=add` lists a new difference without a cause.** The
  writer of the differences list must not write a kind the test
  rejects; an entry without a cause fails and says which kinds exist.
  Task 25
- **The form of a block mapping entry stays decided in several
  functions; one function for it is not built now.** User decision of
  2026-12-19 on the design advisor's larger redesign: it would rebuild
  code these tasks change and touches the recursive frames; the second
  plan may take it up.
- **A plain key ending in `:` keeps its quotes where Prettier's plain
  form loads to other data.** Follows from rule 1: `{a:: }` would
  load the key `a`, `[a::]` a mapping. Task 19
- **The line-end comment of a value whose properties move below the
  key stays on the key's line.** Follows from rule 2: in Prettier's
  form this parser attaches the comment to the first inner key.
  Task 22
- **The comment of a flow-collection key that moves to the header line
  of a block scalar value stays at its entry, not at its node,** as after
  any other key (`k: # c` above `  |` prints `k: | # c`): the loader
  reads `[a]: | # c` as a comment of the value. Criterion 2 of Task 23
  requires that form, and criterion 5 asks for the comment at its node;
  the lead read criterion 5 as "at its entry" (rule 2 of
  `rlsp-yaml/AGENTS.md`) for these forms. Reading of two criteria that
  contradict each other, for the user to confirm at the plan review.
  Task 23
- **A flow-collection key with a comment before properties alone on its
  line prints without `?` (`[a]: !t # c`).** Before Task 23 it kept `?`
  (Task 13). Prettier prints it so, and so does any other key
  (`k: !t # c`); with `?` the output changed again on a second pass
  once properties written below a key's comment stay there. Reviewer's
  finding, the lead's decision, Task 23
- **`? [a] # c` before a block scalar with a comment of its own keeps
  `?`.** Follows from rule 2: Prettier joins the two comments into
  one. Task 23
- **A plain key that is an indicator alone stays plain where a `:`
  follows it, and the check covers `---` and `...` too.** Follows
  from the user's decision to treat every case as Prettier does where
  the output loads to the same data (rule 3), from rule 1, and from
  the pattern of Task 19 (`colon_follows`). Plan revision of
  2026-12-19, the lead's decision under the user's instruction to
  decide follow-up questions alone and present them at the end. With
  `format_remove_unneeded_quotes` a quoted key `"-"` keeps its quotes,
  as Prettier keeps them. Task 24
- **Replaced by Task 27 (quotes only where the scalar can start a
  line): a plain scalar that starts with `---` or `...` and a blank
  keeps its quotes, also where it does not start a line.** Prettier prints
  `{--- a: 1}` as `{ --- a: 1 }` and `k:\n  --- a: 1` with the key
  plain, which loads the same; at the start of a line the plain form
  reads as a document marker. The quote decision does not know the
  column a scalar prints at, and no comparison input shows the form.
  Pre-existing, outside the indicator alone that Task 24 fixes; Task
  24 documents it, and it goes to `.ai/backlog.md` for the second
  plan, which builds the printing of a node from its written form.
  The lead's decision under the user's instruction to decide
  follow-up questions alone. Task 24
- **The fix of the key ending in `:` is part of this plan.** The
  defect in `[a:: :b]` came with Task 14; rule
  `.claude/rules/introduced-defects.md` puts its fix into the plan
  that introduced it, and Task 19 removes its cause.
- **The docs section of a new deviation comes with the task that
  makes it**, as Task 13 did; Task 25 gives sections to the deviations
  the comparison inputs already show.

- **The four deviations without a reason beyond today's code go.**
  The user's answers on the decision page of 2026-12-19: a
  flow-collection key with properties of its own below properties of
  its mapping prints without `?` (Task 26); a scalar starting with
  `---` or `...` keeps its quotes only where it can start a line
  (Task 27, replaces the Task 24 entry on that scalar); the first
  comment above an explicit entry's block collection value prints on
  the `:` line (Task 28); the comment on the `:` line of an empty
  value stays there (Task 29). Plan revision of 2026-12-19
- **Task 29 changes the comment attachment of `load()`.** The user
  chose to fix the comment on the `:` line now; the design-advisor
  found its cause in the loader, which gives the comment to the next
  key. The root `AGENTS.md` allows a parser change where the AST needs
  to surface what the event stream already holds; the API stays. The
  Non-Goal on `rlsp-yaml-parser` makes this exception. The lead's
  decision under the user's instruction to decide follow-up questions
  alone, following from the user's answer. Task 29
- **An entry whose key and empty or block scalar value each have a
  comment keeps `?`.** Prettier prints `a: # c` above `  # d`, where
  this parser gives `# d` to the next key, and `? a # c\n: | # d`
  as `a: | # d # c`, one comment where there were two. The server
  today prints `# c` above `a: | # d`, where `# c` becomes a comment
  of the document (same output at `805d8996`). Follows from rule 2 and the
  Task 23 entry on `? [a] # c` before a block scalar with a comment;
  it replaces, for these entries, the pattern that moves the key's
  comment above the entry. The lead's decision. Task 29
- **Task 30 fixes a test harness gap that Task 12 left.** Found by
  the release stack cases during Task 29; bisected to the Task 12
  commit. The security engineer of Task 29 made a green
  `case_3_flow_mappings` a condition before any push. The lead's
  decision under the user's instruction to decide follow-up questions
  alone; plan revision of 2026-12-19. Task 30
- **Gate demands on Task 29.** The security engineer's pre-gate
  required more tests: empty keys and set members, flow values with
  an anchor or tag, nesting, loader and formatter depth, both code
  actions, and a suppression comment. Two defects these tests found
  are fixed in the task. In flow style, an empty value's comment
  without a key comment prints in the key's role (`a: # c` above
  `  !t,`, the comma below), since no text of the value can hold it
  and the output reads back the same. With a key comment, the entry
  keeps `?` and the value's anchor or tag after its `:` (`? a # c`
  above `: !t # d` above `,`). The formatter depth test runs on
  4 MiB, since the same nesting of flow keys without comments needs
  more than 2 MiB unoptimized at the baseline too. The
  implementation preceded the pre-gate request; the security
  engineer assessed it as a proposal; the user accepted that
  assessment as the pre-gate on 2026-12-19. Prettier 3.10.1 rejects
  `!!set\n? a\n: # c\n` (set items must have null values), which the
  second criterion lists; the server prints it unchanged, and its test
  says so. Task 29
- **Task 28 replaces, for the first comment above an explicit
  entry's block collection value, the part of Task 21 that keeps
  today's form for a value with a comment after `:` or above its
  first entry.** Follows from the Decisions entry "The four deviations without a
  reason beyond today's code go". Task 28
- **The scalar quotes check column 0 through the tree, not through a
  flag every print call passes on.** A missed reset of such a flag
  would leave a key at column 0 plain and change the data; the tree
  names the two places positively. Design-advisor's proposal,
  following the pattern of `Tree::stands_below_properties`. Task 27

## Non-Goals

- Work of the second plan (separate plan after this one), listed as
  `later` until then: comments after `-` or `?`, after `:` apart from
  the `:` line of an explicit entry (Tasks 28 and 29), and on a line
  with `---`; indented comment lines; the line breaks of multi-line
  plain and quoted scalars; blank lines inside a multi-line value the
  formatter joins; unknown directives, which the AST does not
  hold; the indentation digit of block scalars; the written line
  breaks of folded block scalars (`>`); a comment after `...` or a
  directive that stays on its line; a comment between a key and its
  scalar value that stays above the value; comment lines below the tag
  of a root node, of which Prettier keeps several below the tag and
  moves a single one onto the tag's line (`!t # c`); a comment after a key inside `{ }`,
  for which Prettier keeps the flow form with `?`; a lone `...`
  without a document before it, which the parser does not report. A
  comment after properties that move below the key stays on the key's
  line until the second plan gives the comment its place at the
  properties; then that deviation can go.
- Any change to the API or the behavior of `rlsp-yaml-parser`, apart
  from the comment attachment of Task 29.
- A guard in `format_yaml` that returns the input when the output
  does not load to the same data (`.ai/backlog.md`, Security).
