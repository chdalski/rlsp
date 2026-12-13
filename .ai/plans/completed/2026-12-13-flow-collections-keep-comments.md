**Repository:** root
**Status:** Completed (2026-12-13)
**Created:** 2026-12-13

## Goal

A user who formats a YAML file or uses the quick fix "Convert
flow mapping/sequence to block style" must keep the comments
inside a flow collection at the elements they were written on
(for the formatter, three positions excepted, see Decisions) and get a file that loads to the same data; today the
formatter changes the style of such a collection and moves
comments, and the quick fix deletes comments, changes data,
or writes YAML that does not load. Print such a flow
collection in flow style on several lines, correct the quick
fix, and make the corpus invariants report a code action
whose output does not load or lacks a comment of the input,
and a refactor action whose output loads to other data.

## Context

- **Specifications.** The YAML 1.2.2 specification (local copy
  `.ai/references/yaml-1.2.2-spec.md`) defines what the
  formatter and the quick fix may write: sections "Comments",
  "Flow Collection Styles" with "Flow Sequences" and "Flow
  Mappings", "Block Collection Styles", and "Node
  Properties". The Language Server Protocol specification
  (root `CLAUDE.md`, References) defines the `CodeAction`
  structure with its `disabled` property, the client
  capability `codeAction.disabledSupport`, and the range of a
  `Diagnostic`.
- **Formatter.** `rlsp-yaml/src/editing/formatter.rs` and
  `formatter/*.rs` print a document from the AST of
  `rlsp-yaml-parser`. `sequence_render.rs` and
  `mapping_render.rs` hold the two flow renderers. The pass
  `flow_comments::settle_collection_styles` turns a flow
  collection that holds a comment into block style today;
  `docs/feature-log.md` (entry "The Formatter Prints a Flow
  Collection That Holds a Comment in Block Style") and
  `docs/configuration.md` (`formatEnforceBlockStyle`)
  describe that behavior.
- **Quick fixes.** `src/editing/code_actions/flow_to_block.rs`
  holds "Convert flow mapping/sequence to block style" (here:
  "to block style"); `block_to_flow.rs` holds "Convert block
  to flow style" (here: "to flow style"). Both print through
  `format_subtree`, which skips the pre-passes of
  `format_yaml`. `validation/validators/flow_style.rs`
  produces the `flowMap`/`flowSeq` warnings the "to block
  style" fix answers.
- **Terms.** A comment *stays at its element* when the node
  and the slot (leading or trailing) that carry it after
  loading the output are the ones that carried it after
  loading the input. An *inner* flow collection is a flow
  collection inside another flow collection. A *disabled*
  action is a `CodeAction` with `disabled.reason`, as
  `block_to_flow.rs` already offers. The *AST plan* is the
  later plan that gives each comment its span in the AST of
  `rlsp-yaml-parser`; `.ai/backlog.md` holds it under "Open
  decisions", in the entry on whether `rlsp-yaml` keeps its
  own formatter.
- **Corpus invariants.** `rlsp-yaml/tests/corpus_invariants/`
  runs every file of `tests/corpus/` through the server:
  "Code-action output parses" (`i3_code_action_round_trip.rs`),
  "Refactor code actions preserve scalar content"
  (`i4_scalar_preservation.rs`), and the invariant that
  compares validator diagnostics before and after formatting
  (`i11_validator_stability.rs`). The skip list in `shared.rs`
  is empty; no task adds an entry.
- **Changed output readers observe.** After the formatter
  task, a flow collection that holds a comment keeps its
  `flowMap`/`flowSeq` warning after "Format Document"; today
  formatting removes it by changing the style. Readers: the
  diagnostics-stability invariant; "to flow style", whose
  printed flow collection would now show comments its AST
  nodes carry; and `formatter/blank_lines.rs`, which puts the
  input's blank lines back by pairing input and output lines
  and now does so inside a multi-line flow collection.
- **Risk categories.** Untrusted input: every task that
  changes behavior changes how the server writes back or
  marks a document it parsed.
- **Shared criteria.** For every task: `cargo fmt`,
  `cargo clippy --all-targets`, `cargo build` and
  `cargo test` pass for the workspace.

## Steps

- [x] Merge the frame of the two flow renderers
- [x] Print flow collections with comments in flow style
- [x] Make the corpus invariant on code-action output report syntax errors
- [x] Merge the two "to block style" converters
- [x] Disable "to block style" for an inner flow collection
- [x] Take the site of the collection from the AST
- [x] Apply the comment rule to "to block style"
- [x] Keep collection tags in both quick fixes
- [x] Read comment positions from the AST in "to flow style"
- [x] End the warning of a single pair at the pair
- [x] Add flow comment positions and the data check to the corpus

## Tasks

### Task 1: One frame for the two flow renderers

The part of `flow_sequence_to_doc` and `flow_mapping_to_doc`
that sets brackets, padding and indent is the same code
twice, and Task 2 changes exactly that part. Make it one
function. Output is unchanged.

Review path: Reviewer-only

- [x] Both flow renderers build their bracket-and-indent
      frame through one shared function
- [x] Every existing test passes with its assertions and
      fixture files unchanged; the frame is pinned by
      `tests/formatter_fixtures.rs`, the unit tests in
      `formatter.rs`, the `block-to-flow` fixtures of
      `tests/code_action_fixtures.rs` and the print-width
      cases of `tests/lsp_lifecycle/format_options.rs`

### Task 2: The formatter prints a flow collection with comments in flow style

A flow collection that holds a comment prints in flow style
on several lines, every comment at its element; the style
pass that turned it into block style goes. Rests on the
specification sections "Comments", "Flow Collection Styles"
and, for a key that spans lines, "Flow Mappings".

Review path: Security-Hybrid

- [x] `format_yaml` with default options prints
      `k: [[a, # c\n  b], [x, y]]` as a flow sequence whose
      first item is a multi-line flow sequence with `# c`
      after `a`, and whose second item stays `[x, y]` on one
      line
- [x] For each of these positions inside a flow sequence and
      a flow mapping, a test asserts that the comment stays
      at its element (node and slot compared, not only text
      order), that the data is equal, and that formatting the
      output again changes nothing: own line before the first
      element; own line between elements; after a comma;
      before a comma; after the last element; on the line of
      a key before its value; inside a single pair of a flow
      sequence; inside a flow collection used as a key, in a
      block and in a flow mapping; after the closing bracket
      of a nested flow collection; after the closing bracket
      of the collection itself; on a block-mapping key whose
      value is a flow collection that holds a comment; and,
      for blank lines, a blank line between two elements of a
      flow collection that holds a comment
- [x] A flow collection without a comment prints as before:
      every fixture and test without a comment inside a flow
      collection passes unchanged
- [x] With `formatEnforceBlockStyle`, a block-style collection
      prints its comments as before; a flow collection used
      as a key keeps the comments inside it at their elements
- [x] With `formatRemoveDuplicateKeys`, a flow mapping that
      receives the comment of a removed entry stays flow and
      prints that comment
- [x] `{a: # c\n}` — a flow-mapping key that carries a
      comment and has no value — prints `a:  # c` with the
      closing bracket on the next line and no empty line
      between them
- [x] The three excepted positions (own line before the
      closing bracket, inside an empty flow collection, own
      line between a key and its `:` or value) print where
      the AST holds them, each pinned by a test that names
      the Decisions entry "Three comment positions stay an
      exception"
- [x] `settle_collection_styles` and every function only it
      used are removed; no comment or doc comment names the
      removed pass, and the entry of `.ai/backlog.md` on its
      doc comment is removed
- [x] No test name, fixture file name, fixture title or
      description, and no code comment says that a flow
      collection with a comment changes to block style; this
      includes the comment in `block_to_flow.rs` that gives
      that as the reason a comment disables the action
- [x] The tests in `formatter.rs` that reach block-context
      quoting through a flow collection that changed style
      because of a comment still reach that quoting, through
      `formatEnforceBlockStyle`
- [x] "To flow style" gives the same edits as before for
      every existing fixture and test: its printed flow
      collection shows no comment
- [x] The outer "to block style" conversion of
      `k: [[a, # c\n  b], [x, y]]`, called through
      `code_actions`, keeps `# c` at `a` and leaves both
      inner sequences in flow style
- [x] `tests/corpus/comment-positions.yaml` holds a flow
      sequence and a flow mapping, neither nested in a flow
      collection, with a comment inside, and
      `cargo test -p rlsp-yaml --test corpus_invariants`
      passes
- [x] `docs/feature-log.md` has a new entry that tells a user
      what the formatter now does with a comment inside a
      flow collection and names the three excepted positions;
      the entry of 2026-10-31 and the sentence on removed
      duplicate keys no longer describe the block-style
      output as current behavior
- [x] `docs/configuration.md` tells a user correctly what
      happens to flow collections and to comments inside a
      flow key with `formatEnforceBlockStyle` off and on, and
      what `formatPrintWidth` does to a flow collection that
      does not fit on one line
- [x] `.ai/backlog.md` holds the three excepted positions as
      a requirement for the AST plan

### Task 3: The corpus invariant on code-action output reports syntax errors

"Code-action output parses" collects only validator
diagnostics, and the validators see nothing when the edited
text does not load. Make it report the parser's errors.

Review path: Reviewer-only

- [x] A unit test shows that the invariant's error collection
      reports an error for a text that does not load
- [x] `cargo test -p rlsp-yaml --test corpus_invariants`
      passes

### Task 4: One converter for "to block style"

`flow_map_to_block` and `flow_seq_to_block` and their two
finders are the same code twice, and Tasks 5 to 7 change all
of it. Make them one converter and one finder;
`block_text_and_start_col` moves to its only user. Behavior
is unchanged.

Review path: Reviewer-only

- [x] One function converts both kinds, and one finder
      locates both kinds
- [x] Every existing test passes with its assertions and
      fixture files unchanged; the fix is pinned by the unit
      tests in `flow_to_block.rs` and `code_actions.rs`,
      `tests/code_action_fixtures.rs`,
      `tests/code_action_property_preservation.rs`,
      `tests/code_action_idempotency.rs`, and
      `code_actions.rs`, `utf16_positions.rs` and
      `stack_depth.rs` under `tests/lsp_lifecycle/`
- [x] The entry of `.ai/backlog.md` that names the two
      finders of `flow_to_block.rs` names the one finder

### Task 5: "To block style" is disabled for an inner flow collection

A block collection cannot sit inside a flow collection, and
today the fix writes one there: the result does not load.
The specification sections "Flow Collection Styles" and
"Block Collection Styles" apply, and for the disabled action
the `CodeAction` structure and `codeAction.disabledSupport`
of the Language Server Protocol.

Review path: Security-Hybrid

- [x] For the warning on an inner flow collection —
      `k: [[a, b], d]`, `[{a: 1, b: 2}]`, `{k: [x]}`, and a
      single pair `[a: 1, b: 2]` — `code_actions` returns the
      action disabled, with a reason that tells the user to
      convert the surrounding flow collection first, and no
      edit
- [x] The action on the outermost flow collection of the same
      inputs is offered as before, and its result loads to
      the same data
- [x] A test through the `textDocument/codeAction` handler
      shows the disabled action for a client with
      `disabledSupport` and no action for a client without it
- [x] The test that asserted the inner action
      (`flow_map_to_block_inside_flow_seq_no_data_loss`)
      asserts the disabled action
- [x] `docs/feature-log.md` tells a user that the fix is
      offered disabled inside a flow collection and why

### Task 6: "To block style" takes the site of the collection from the AST

The fix decides from the text of the line whether the
collection is a mapping value and how far to indent. Three
inputs go wrong: a property before the collection gives YAML
that does not load, a mapping value inside a sequence item
loads to other data, and a flow collection used as a key
changes the document or does not load. The specification
sections "Node Properties" and "Block Collection Styles"
apply, and for the disabled action the `CodeAction` structure
of the Language Server Protocol.

Review path: Security-Hybrid

- [x] The finder returns where the collection sits — value
      of a key, sequence item, key, or root — and no code of
      the fix reads YAML structure from the text of a line
- [x] For `items: !mytag [a, b, c]`,
      `config: &myanchor {a: 1, b: 2}`, `- !t [a, b]` and
      `- &x {a: 1, b: 2}`, the result loads to the same data
      and keeps the property on the collection
- [x] For `- k: {a: 1, b: 2}` and
      `outer:\n  - k: {a: 1}\n    m: 2`, the result loads to
      the same data
- [x] For a flow collection used as a key (`[a, b]: 1`,
      `{a: 1}: v`), the action is offered disabled with a
      reason, and no edit
- [x] The existing anchor and tag tests of the fix assert
      that the result loads to the same data, not only that
      the property text occurs
- [x] `docs/feature-log.md` tells a user what changed for
      these three cases

### Task 7: "To block style" follows the comment rule

The fix deletes an own-line comment before the closing
bracket, and it moves the collection's own comment after the
closing bracket to the last entry, where it merges with a
comment already there. The specification sections "Comments"
and "Block Collection Styles" apply, and for the disabled
action the `CodeAction` structure of the Language Server
Protocol.

Review path: Security-Hybrid

- [x] When the edit range holds a comment that the converted
      node does not carry — own line before the closing
      bracket, inside an empty flow collection, own line
      between a key and its `:` or value — the action is
      offered disabled with a reason, and no edit
- [x] For `k: [a, b] # c` the result is `k:  # c` followed by
      the block entries; for a sequence item `- [a, b] # c`
      the comment stands on its own line above the `- ` of
      that item; both load to the same data
- [x] For `k: [ x #c\n  ] #d` both comments are present
      after the conversion as two separate comments
- [x] When the key already carries a comment on its line
      (`k: # a\n  [x, y] # c`), when the collection is the
      root (`[a, b] # c`), and when it is the value of an
      explicit key (`? k\n: [a, b] # c`), the action is
      offered disabled with a reason, and no edit
- [x] Each case above is tested through `code_actions`, and
      one through the `textDocument/codeAction` handler
- [x] `docs/feature-log.md` tells a user where the fix puts
      the comment after the closing bracket and when it is
      offered disabled
- [x] The Conventions of the root `CLAUDE.md` state the rule
      for every code action and name its one exception, the
      comment after a closing bracket, and the line of `.ai/backlog.md`
      that lists it as a rule no project document holds is
      removed

### Task 8: Both quick fixes keep collection tags

`format_subtree` skips the pass that spells the tags of
collections, so "to block style" drops the tag of a nested
flow collection and "to flow style" drops `!!set` and
`!!omap`: the data changes. The specification section "Node
Properties" applies.

Review path: Security-Hybrid

- [x] "To block style" on `k: [!!set {a, b}, c]`, and on the
      same input with `!!omap` and with `!`, keeps the tag;
      the result loads to the same data
- [x] "To flow style" on `a: !!set\n  x:\n  y:\n`, and on an
      `!!omap` sequence, keeps the tag; the result loads to
      the same data
- [x] The other callers of `format_subtree` give the same
      edits as before: their existing tests pass unchanged
- [x] `docs/feature-log.md` tells a user that both fixes keep
      collection tags

### Task 9: "To flow style" reads comment positions from the AST

"To flow style" finds the comments in its edit range through
a second run of the parser over the whole text. The loaded
document already holds every comment's span
(`Document::comment_spans()`). Behavior is unchanged.

Review path: Reviewer-only

- [x] The production code of `block_to_flow.rs` takes comment
      positions from `Document::comment_spans()` and parses
      the text no second time
- [x] Every existing test passes with its assertions and
      fixture files unchanged; the fix is pinned by the unit
      tests in `block_to_flow.rs`, the `block-to-flow`
      fixtures of `tests/code_action_fixtures.rs`, and
      `code_actions.rs`, `format_options.rs` and
      `stack_depth.rs` under `tests/lsp_lifecycle/`

### Task 10: The warning of a single pair ends at the pair

The `flowMap` warning adds one column for a closing bracket.
A single pair in a flow sequence (`[a: 1, b: 2]`) has none,
so its warning covers the comma. The Language Server Protocol
specification applies for the range of a `Diagnostic`.

Review path: Reviewer-only

- [x] For `[a: 1, b: 2]` the `flowMap` warning of the first
      pair covers `a: 1` and not the comma; for `[a: 1]` it
      does not cover `]`
- [x] The range of a flow collection is computed in one
      place, which the validator and the code-action match
      both use
- [x] For a single pair with an explicit key (`[? a : 1]`)
      the range is as before; a test pins it and names the
      Decisions entry "Single pair in a flow sequence"
- [x] The `publishDiagnostics` test for a single pair in
      `tests/lsp_lifecycle/utf16_positions.rs` asserts the
      new range, and its doc comment describes it

### Task 11: The corpus covers comments in flow collections and data-preserving fixes

Add the flow comment positions to the corpus, and make the
invariant on refactor fixes compare the loaded data and the
invariant on every code action compare the comments.

Review path: Reviewer-only

- [x] `tests/corpus/comment-positions.yaml` holds a case for
      each comment position Task 2 lists, for each of the
      three excepted positions, and for a nested flow
      collection that holds a comment
- [x] The invariant on refactor code actions fails when the
      text after a `refactor.rewrite` action loads to other
      data than the text before; a unit test shows that
- [x] The invariant that applies every code action fails
      when the comments of the text after an action are not
      the comments of the text before, compared by their text
      and their number; a unit test shows that
- [x] The description and the failure messages of each
      changed invariant say what it checks after the change
- [x] `cargo test -p rlsp-yaml --test corpus_invariants`
      passes

## Decisions

- **Formatter keeps flow style:** a flow collection that holds
  a comment prints in flow style on several lines, each
  comment at its element; no style change and no moved
  comment in the default settings — the user gets back what
  they wrote, as with Prettier. This reverses the decision
  of the plan `2026-10-30-formatter-keeps-every-comment` to
  print such a collection in block style ("no comment logic
  in the flow renderers").
- **Layout of the multi-line flow form:** the layout the
  formatter already uses for a flow collection that exceeds
  the print width (closing bracket inside the indent, no
  trailing comma, two spaces before `#`). This deviates from
  Prettier's layout, which the backlog names as the guideline
  for the formatter; the reason: one layout for every broken
  flow collection, with and without a comment. Aligning that
  layout with Prettier changes every broken flow collection
  and belongs to the work on the guideline.
- **`formatEnforceBlockStyle` is unchanged:** it prints every
  collection in block style and places comments as the block
  renderers do today — the user of that setting asked for
  that style.
- **Three comment positions stay an exception:** an own-line
  comment before the closing bracket, a comment inside an
  empty flow collection, and an own-line comment between a
  key and its `:` or value are attached outside the
  collection by the loader, and the formatter prints them
  where the AST holds them, as today. The exception is
  documented; keeping them in place is a requirement for the
  AST plan.
- **Shared frame of the two flow renderers is merged first:**
  one task of its own, behavior unchanged — the new output
  changes exactly that frame.
- **The two converters and their two finders in
  `flow_to_block.rs` are merged first:** one task of its own,
  behavior unchanged — every later fix is then written once.
- **No "to block style" conversion for a flow collection
  inside a flow collection:** a block collection cannot sit
  inside a flow collection. The warning stays.
- **An inner flow collection gets the action disabled with a
  reason** instead of no action, so that the user sees why
  the warning has no fix. This deviates from the earlier
  decision "no action".
- **Where the inner-collection rule is decided:** in the
  finder; its walk ends at the first flow collection.
  Settled: follows from the decision above.
- **The finder walks below a flow collection** and reports
  whether one lies above the matched node, so that the
  disabled action names exactly the warned collection; a
  warning that matches no node gets no action. This replaces
  "its walk ends at the first flow collection" above: a
  condition of the Security Engineer's pre-implementation
  sign-off for Task 5. The visible result is the same for
  every warning the validator gives.
- **Rule for every code action:** an action keeps every
  comment at its entry; where it cannot, it is offered
  disabled with the reason; it never deletes or moves a
  comment — a comment is the user's text, and a fix must not
  change it silently.
- **"To block style" is disabled when its edit range holds a
  comment the converted node does not carry** (for example
  before the closing bracket). Settled: follows from the rule
  for every code action.
- **The collection's own comment after its closing bracket**
  (`k: [a, b] # c`): "to block style" prints it on the line
  of the key (`k:  # c`); for a sequence item, on its own
  line above the entries. This is a named exception to the
  rule for every code action: the comment changes its node
  from the collection to the key, because block style has no
  slot after a collection and this form is common. No setting
  switches it off — a code action is a choice per click.
- **The comments between the brackets are compared by
  text:** "to block style" is offered disabled unless the
  comments written between the brackets are, as a sorted list
  of texts, the comments the nodes inside carry. A condition
  of the Security Engineer's pre-implementation sign-off for
  Task 7: a count alone lets one lost comment hide behind one
  printed twice. Two comments with the same text can still
  change places inside the collection (accepted by the
  Security Engineer).
- **A comment on its own line before the opening bracket**
  (`k:\n  # lead\n  [a, b]`): the loader gives it to the first
  entry, so the block form would print it a second time.
  "To block style" is offered disabled. Settled: follows from
  the rule for every code action.
- **A comment after a key whose value stands on a later
  line** (`k: {a: # c\n  1}`): block style prints it after
  the value, where it loads as the value's comment. "To block
  style" is offered disabled when a key of the converted
  mapping carries such a comment and has a value. A demand of
  the Reviewer on Task 7. Settled: follows from the rule for
  every code action. A key without a value (`{a: # c\n  }`)
  keeps its comment and stays convertible.
- **The collection on a line below its key**
  (`k:\n  [a, b] # c`): with a comment after the closing
  bracket, "to block style" is offered disabled. Settled:
  follows from the rule for every code action — the key's
  line is not the collection's line, so the exception does
  not name it.
- **The comment of a sequence item goes above the
  collection's line,** at the column of the dashes of the
  sequence that holds the item. The AST has no span for a
  dash: for an item on the line below its dash
  (`-\n  [a, b] # c`) the comment stands between the dash
  and the entries, and for an item of an item
  (`- - [a, b] # c`) above the outer item.
- **Task 7's example `k: [ x #c\n] #d` is written with an
  indented closing bracket:** as written it does not load —
  a flow collection that is a block mapping value must be
  indented on every line — so no action is offered for it.
- **The one-megabyte bound of "to block style" covers the
  new text of all edits together,** the comment and its
  blanks included. A condition of the Security Engineer's
  pre-implementation sign-off for Task 7.
- **Key line already holds a comment:** when the key carries
  a comment on its line and the collection has one after its
  closing bracket, "to block style" is offered disabled.
  Settled: follows from the rule for every code action — the
  exception names one place, and that place is taken.
- **Root collection and value of an explicit key:** with a
  comment after the closing bracket, "to block style" is
  offered disabled. Settled: follows from the rule for every
  code action — the exception covers the value of an
  implicit key and a sequence item; these two sites have no
  key line of that kind.
- **Single pair in a flow sequence (`[a: 1, b: 2]`):** its
  warning ends at the pair, detected from the AST as
  `selection.rs` already does. For a pair with an explicit
  key (`[? a : 1]`) the range stays as today, one character
  too long; accepted.
- **Three pre-existing defects of "to block style" are fixed
  in this plan:** a property before the collection, a
  collection as a mapping value inside a sequence item, and a
  flow collection used as a key — one of them changes data
  without any message, and the fix sits in the function this
  plan rebuilds. The action takes the site of the collection
  from the AST, not from the text of the line.
- **"To block style" writes no replacement text above one
  megabyte** and is offered disabled there: every line of the
  block form is indented to a column the document sets, so
  the text grows with the square of the document size. A
  condition of the Security Engineer's pre-implementation
  sign-off for Task 6, which widens the columns the indent is
  taken from.
- **A flow collection used as a key is disabled also when the
  key is written with `? `**, which converted correctly
  before: the AST does not tell an explicit key from an
  implicit one. Follows from the Task 6 criterion "a flow
  collection used as a key".
- **The root on the line of the `---` marker** (`--- [a, b]`)
  is converted below the marker; its result did not load
  before. Same cause as the three defects above (the place
  was read from the text of the line), fixed with them in
  Task 6. The AST has no span for the marker, so a root that
  does not start at column 0 of a document with a marker
  counts as on the marker's line: a root indented on the
  line below the marker (`---\n  [a, b]`) now leaves a line
  of spaces above the block entries; the data is the same.
- **Corpus invariant "Code-action output parses" reports
  syntax errors**, and the invariant on refactor actions also
  compares the loaded data before and after — these are the
  checks that would have caught the non-loading output and
  the changed data.
- **Flow comment positions are added to the corpus** — it
  held none, so no invariant ran on them.
- **Both follow-ups on "Convert block to flow style" are in
  this plan:** it keeps the tags `!!set` and `!!omap`, and it
  reads comment positions from `Document::comment_spans()`
  and not from a second parse — the tag loss has the same
  cause as in "to block style", and the formatter task
  already changes this action.
- **"To block style" keeps the tags of nested flow
  collections.** Settled: follows from the decision above —
  same cause (`format_subtree` skips the pass that spells
  collection tags), same function.
- **Both quick fixes spell the tags on their own copy of the
  collection** before they call `format_subtree`, which stays
  as it is: the scalar callers get the same text by
  construction, and the subtree is not copied a second time
  (a remark of the Security Engineer on Task 8).
- **A core tag that `!!` cannot write takes the verbatim
  form** (`!<tag:yaml.org,2002:a,b>`): a name with a
  character a shorthand cannot hold unescaped, or no name. A
  condition of the Security Engineer's pre-implementation
  sign-off for Task 8: with the tags spelled, both quick
  fixes would write YAML that does not load for such a tag.
  The pass is shared with the formatter, whose output for
  such a tag did not load before and loads now; no other
  formatter output changes.
- **Below a `%TAG !!` directive that gives `!!` another
  prefix, both quick fixes write a core tag verbatim** — the
  directive stays in the text above the edit, where `!!set`
  would load as another tag. A condition of the Security
  Engineer's pre-implementation sign-off for Task 8. The
  formatter prints no directive and keeps `!!set`.
- **"Convert block to flow style" prints its flow collection
  without comments.** Settled: follows from rule
  `introduced-defects.md` — without it the new flow renderers
  would print a comment twice that lies outside its edit
  range.
- **Risk path:** the tasks that change behavior no existing
  test covers proceed as Security-Hybrid, with tests that
  exercise the changed entry point added by the plan.
- **Order against the AST plan:** this plan runs before the
  plan that gives each comment a position in the AST; the two
  change the same files and do not run at the same time.
- **"To flow style" stays disabled for a collection that
  holds a comment:** lifting it is a separate plan — the lock
  is no defect, and this plan is large already.
- **The corpus checks that every code action keeps the
  comments:** by text and number, not by the node that
  carries them — the exception for the comment after the
  closing bracket changes the node. A lost comment was the
  defect this plan started from, and the rule holds for
  every code action. The data comparison stays on refactor
  actions: a quick fix such as the one for a YAML 1.1
  boolean changes the data on purpose.

## Non-Goals

- Keeping the three excepted comment positions in place
  (part of the AST plan)
- Aligning the formatter's layout and defaults with Prettier
  (the work on the guideline the backlog names)
- Letting "to flow style" convert a collection that holds a
  comment (separate plan after this one)
- A setting that switches off the placement of the comment
  after the closing bracket
