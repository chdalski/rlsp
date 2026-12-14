**Repository:** root
**Status:** Completed (2026-12-14)
**Created:** 2026-12-13

## Goal

The backlog holds items the user has decided that do not
depend on the coming change to the formatter and to the
comments in the AST. Apply them now, so that they do not wait
for that change: decided corrections to the parser's alias
error, to the ranges of diagnostics and document links, to
the "Convert tabs to spaces" action and to the corpus checks
on code actions, and the agreed wording of two parser
documents. The wider corpus checks show that "Convert to
block scalar" changes the value it converts; the plan
corrects that action too, so that the checks pass without an
exception.

## Context

- Another session prepares a change that gives each comment
  its span in the AST and rebuilds the formatter on spans. It
  will touch `rlsp-yaml-parser/src/loader.rs`, the AST node
  types and `rlsp-yaml/src/editing/formatter/**`. No task of
  this plan edits those files.
- Each task implements one or two entries of
  `.ai/backlog.md`. The lead removes them in the task's
  commit.
- A task that changes what a user sees adds an entry to the
  crate's `docs/feature-log.md`, or updates the entry that
  describes the behavior, and corrects every other
  feature-log entry, doc comment, test comment, README line
  and conformance document that describes the old behavior.
- **Specifications.** YAML 1.2.2
  (https://yaml.org/spec/1.2.2/) defines which documents are
  valid; it defines no error positions. The Language Server
  Protocol 3.17
  (https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/)
  defines `Range`, `Position`, `Diagnostic`, `DocumentLink`
  and `CodeAction`. Each task names the sections it rests on.
- The rule for conformance questions in the parser: an
  explicit yaml-test-suite case decides, then the productions
  of YAML 1.2.2, then its prose; libfyaml decides nothing.
- Risk categories: untrusted input parsing (Tasks 2, 5, 6),
  a link target taken from untrusted text (Tasks 5, 6), data
  integrity of an edit (Tasks 8, 10), loading the text of an
  untrusted document a second time (Tasks 8, 10).

## Steps

- [x] Clarify the scope and the open design points with the user
- [x] Consult the design advisor and the security engineer
- [x] Task 1: documentation of the libfyaml rule
- [x] Task 2: error at an alias that follows an anchor
- [x] Task 3: end of a syntax diagnostic
- [x] Task 4: tag diagnostics mark the tag
- [x] Task 5: link over the URL alone in a block scalar
- [x] Task 6: no link for a URL with hidden escapes
- [x] Task 7: one builder for a disabled code action
- [x] Task 8: "Convert to block scalar" keeps the value
- [x] Task 9: corpus checks at every line start and node start
- [x] Task 10: "Convert tabs to spaces" keeps content and comments

## Tasks

### Task 1: Write the agreed libfyaml rule into the parser documents

The section "Spec and Reference Parser" of
`rlsp-yaml-parser/CLAUDE.md` asks agents to treat libfyaml as
a source. Its steps 2 and 3 get the wording below.
`docs/conformance/design-decisions.md` still reads "User
decision: pending" in its entry on a tab between the
indentation and a property or alias; the decision is to keep
the behavior, because the specification decides.

Step 2: "**Compare with libfyaml to find differences.**
Compare `parse_events` with `fy-tool --testsuite <file>` from
the newest libfyaml release, pre-releases included, on the
changed inputs and the yaml-test-suite inputs, and compare
with the last `rlsp-yaml-parser-v*` tag so that everything
since the release is covered. libfyaml is a sparring partner,
not a source: the comparison finds shapes the test suite
misses, and it decides nothing. The distro package in the
devcontainer is older and has no `fy-tool`; build the release
tarball outside the repo."

Step 3: "**Settle each difference by the order of sources.**
An explicit yaml-test-suite case decides; without one, the
spec's productions; without those, its prose. Where that
order decides, fix the parser if it is the wrong side, and
otherwise do nothing: no entry and no question to the user.
Where it does not decide — the spec is silent, ambiguous, or
contradicts itself — report the case to the user with the
productions and with libfyaml's reading as a second opinion.
The user decides; no agent decides alone. That decision goes
into `docs/conformance/design-decisions.md`."

Review path: Reviewer-only

- [x] Steps 2 and 3 of the section carry the wording above
- [x] The entry on a tab between the indentation and a
      property or alias in `design-decisions.md` states the
      decision and its reason, and no "pending" remains in it;
      no other entry of the section "Deviations from
      libfyaml" changes
- [x] No other file under `rlsp-yaml-parser/` tells an agent
      that libfyaml decides a conformance question

### Task 2: Report an anchor before an alias as an error at the alias

For `&k\n*a\n` the event stream yields an alias and an
anchored empty scalar, and only `load()` reports an error,
at the end of the input. An alias node has no properties
(YAML 1.2.2 §7.1, productions [104] and [161]), so
`parse_events` must report the error itself, at the `*`. The
check for a tag before an alias already stands in
`rlsp-yaml-parser/src/event_iter/step.rs`; the anchor case
joins it, after the point where a pending anchor is given to
an empty value or to the mapping the alias key opens.

Review path: Security-Hybrid

- [x] `parse_events` yields the error "alias node cannot have
      an anchor property" at the position of the `*` for
      `&k\n*a\n`, `--- &k\n*a\n`, `---\n&k\n*a\n`,
      `&k # c\n*a\n`, `x: &k\n  *a\n`,
      `a:\n  &k\n  *b\n`, `- &k\n  *a\n`, `- &k\n\n  *a\n` and
      `? &k\n  *a\n`, and `load()` reports the same error at
      the same position
- [x] `!t &k\n*a\n` yields an error at the `*`
- [x] `x: &k\n*a\n` keeps the error and the position it has
      before the task
- [x] These inputs yield the same events as before the task:
      `&k\n*a : v\n`, `a: &k\n*y : 1\n`, `- &k\n- *a\n`,
      `? &k\n: *a\n`, `&k\n- *a\n`, `- &k\n  - *a\n`,
      `a: &k\nb: *c\n`, `&k\n---\n*a\n`, `&k\n...\n*a\n`
- [x] The iterator yields nothing after the error
- [x] The yaml-test-suite results are unchanged: the
      conformance tests of `rlsp-yaml-parser` pass with no
      case added to a skip or exception list
- [x] The conformance documents follow the change as the
      section "Conformance Sync" of
      `rlsp-yaml-parser/CLAUDE.md` asks
- [x] The feature-log entry on the error for a second root
      node and the comments of the loader tests on these
      inputs no longer say that they load or that
      `parse_events` yields no error for them
- [x] `cargo fmt --check`, `cargo clippy --all-targets`,
      `cargo build` and `cargo test` pass

### Task 3: End a syntax diagnostic at the end of its line

`rlsp-yaml/src/parser.rs` ends every syntax diagnostic at
column `u32::MAX`, and the server publishes that column,
which lies outside the `uinteger` range of LSP 3.17
(§ Basic JSON Structures, `Position`). The range must end at
the real end of the error line, before its line break (`\n`,
`\r\n` or a lone `\r`).

Review path: Reviewer-only

- [x] A syntax diagnostic ends at the last character of the
      line its error starts on, counted in code points
      internally and in UTF-16 units at the client; tests pin
      a line with an astral character, a line that ends in
      `\r\n`, and a line that ends in a lone `\r`
- [x] An error at the end of the input after the final line
      break (`key: [bad\n`) has the empty range (1,0)-(1,0)
- [x] An error whose position lies outside the text, and an
      error in an empty text, give a diagnostic with an empty
      range at the error's position, and no panic
- [x] The corpus invariant on diagnostic ranges
      (`i2_range_validity.rs`) checks the end of a syntax
      diagnostic like every other range and exempts no
      `u32::MAX` column
- [x] `position_encoding.rs` still saturates at `u32::MAX`
      for positions a client sends, and its tests for that
      pass unchanged; its doc no longer says that syntax
      diagnostics end at that column
- [x] `cargo fmt --check`, `cargo clippy --all-targets`,
      `cargo build` and `cargo test` pass

### Task 4: Mark the tag in `unknownTag` and `tagTypeMismatch`

Both diagnostics of
`rlsp-yaml/src/validation/validators/custom_tags_validation.rs`
cover the tagged node, which for a collection is every line
of it and for an empty node is a zero-width range behind the
tag, which for `k: !t\n` lies on the next line. They must cover the tag as written in the source, as
`unusedAnchor` covers the `&name` token (LSP 3.17
§ Diagnostic: `range` is the range at which the message
applies). The server matches a suppression comment against
the diagnostic's start line (`rlsp-yaml/src/server.rs`,
`validation/suppression.rs`), so a diagnostic that moves to
the tag's line is suppressed from the line before the tag.

Review path: Reviewer-only

- [x] Both diagnostics have the range of the tag token for a
      tag on the node's line (`k: !t v`), a tag on its own
      line above a collection (`k: !t\n  a: 1\n`), a tag on an
      empty node (`k: !t\n`, `[!t]`) and a tag written with a
      `%TAG` handle (`!e!x a`)
- [x] The messages are unchanged
- [x] For `k: !t\n  a: 1\n` and `k: !t\n`, a
      `# rlsp-yaml-disable-next-line unknownTag` comment on
      the line before the tag's line suppresses the
      diagnostic, and the same holds for `tagTypeMismatch`;
      `docs/configuration.md` describes where the comment goes
- [x] A tagged node whose tag has no source position still
      gets its diagnostic, on the node's range
- [x] `cargo fmt --check`, `cargo clippy --all-targets`,
      `cargo build` and `cargo test` pass

### Task 5: Link the URL alone in a block scalar

`find_document_links`
(`rlsp-yaml/src/decorators/document_links.rs`) gives every
URL in a literal or folded block scalar the range of the
whole node. Each URL must get the range of its own text, as
in every other scalar style (LSP 3.17 § Document Link
Request: `range` is the range the link applies to).

Review path: Security-Hybrid

- [x] A URL in a literal and in a folded block scalar gets a
      link whose range covers exactly the URL's text; two
      URLs in one block scalar get two different ranges
- [x] For every URL link the function returns, in every
      scalar style, the characters that the source under the
      link's range writes equal the URL text the link was
      made from, before it is parsed into the target; a test
      checks this over the corpus files. Links of `!include`
      nodes are not part of this check
- [x] The link targets of plain and quoted scalars and the
      links of `!include` nodes are unchanged
- [x] No block-scalar special case remains in the function
      or its doc comment
- [x] `cargo fmt --check`, `cargo clippy --all-targets`,
      `cargo build` and `cargo test` pass

### Task 6: Give no link to a URL written with hidden escapes

A URL in a double-quoted scalar can be written with escapes
(`"https:\x2f\x2fevil.example"`): the editor underlines the
escaped text and opens the decoded URL, which the reader
cannot see. A URL gets a link only when every escape inside
it writes the character the reader sees (YAML 1.2.2 §5.7
Escaped Characters, §7.3.1 Double-Quoted Style, §7.3.2
Single-Quoted Style; LSP 3.17 § Document Link Request,
`target`). `\/` is the one escape of §5.7 that keeps the
link.

Review path: Security-Hybrid

- [x] A URL that holds `\/`, a URL in a single-quoted scalar
      that holds `''`, and a URL that runs across an escaped
      line break keep their links
- [x] A URL that holds a `\x..`, `\u....` or `\U........`
      escape, or any other escape of §5.7 except `\/`, gets
      no link, also when the escape writes
      a `/` or stands in the scheme (`"\x68ttps://x.com"`)
- [x] An escape outside the URL's text leaves the link in
      place, including an escape in trailing punctuation
      that is trimmed from the URL
- [x] The doc comment of `find_document_links` states the
      rule
- [x] `cargo fmt --check`, `cargo clippy --all-targets`,
      `cargo build` and `cargo test` pass

### Task 7: Build a disabled code action in one place

The two style conversions
(`rlsp-yaml/src/editing/code_actions/block_to_flow.rs` and
`flow_to_block.rs`) each hold their own function that builds
a code action offered disabled with a reason. Tasks 8 and 10
offer two more actions disabled. One function builds the
disabled form for all of them. Behavior is unchanged. The
tests that pin it: the unit tests of both files that assert a
disabled action and its reason, and
`should_offer_block_to_flow_disabled_to_a_client_that_supports_disabled_actions`
and
`should_offer_no_disabled_action_to_a_client_without_disabled_support`
in `rlsp-yaml/tests/lsp_lifecycle/code_actions.rs`.

Review path: Reviewer-only

- [x] One function builds a disabled code action from its
      title, kind, reason and diagnostics; both style
      conversions use it and hold no builder of their own
- [x] The tests named above pass with their assertions
      unchanged
- [x] `cargo fmt --check`, `cargo clippy --all-targets`,
      `cargo build` and `cargo test` pass

### Task 8: Let "Convert to block scalar" keep the value

The actions "Convert to block scalar (literal)" and
"(folded)"
(`rlsp-yaml/src/editing/code_actions/block_scalar.rs`) always
write the header `|` or `>`, which adds a line break to a
value that ends without one: `k: "long text"` loads to
`long text` before the edit and to `long text\n` after it.
The header's chomping indicator must follow the end of the
value (YAML 1.2.2 §8.1.1.2 Block Chomping Indicator, §8.1.2
Literal Style, §8.1.3 Folded Style), and the action must not
be applied where its result still differs: it is offered
disabled with a reason (LSP 3.17 § Code Action Request,
`disabled`). The expected texts of the fixtures and unit
tests that hold `|` or `>` today come from §8.1.1.2, not
from what the code prints.

Review path: Security-Hybrid

- [x] For a value that ends without a line break the action
      writes `|-` or `>-`; for a value that ends in one line
      break it writes `|` or `>`
- [x] For every enabled offer, the text after the edit loads
      to the same data as the text before and holds the same
      comments, by text and number
- [x] The action is offered disabled with a reason when the
      text after its edit does not load, loads to other
      data, or holds other comments. Each of these is such a
      case, with `<a>` a text long enough for the action:
      `k: "<a>"\n  # note\nm: 1\n` (the comment line would
      become content), `k: "<a>\n\n"\nm: 1\n`,
      `k: "<a>\rb"\n`, and a value that holds a byte order
      mark
- [x] The action is offered disabled with a reason when the
      formatter prints the value in another style than a
      block scalar (`k: "<a>\n   "`); no offer under the
      title "Convert to block scalar" writes a quoted scalar
- [x] One function answers whether a text after an edit
      loads to the same data and comments as the text
      before; it is written so that Task 10 uses it for the
      tab action
- [x] A test through `textDocument/codeAction` shows an
      enabled offer that writes `|-` and a disabled offer
      with its reason
- [x] `cargo fmt --check`, `cargo clippy --all-targets`,
      `cargo build` and `cargo test` pass

### Task 9: Request code actions at every line start and node start in the corpus checks

The two corpus invariants on code actions
(`i3_code_action_round_trip.rs` and
`i4_refactor_keeps_data.rs` in
`rlsp-yaml/tests/corpus_invariants/`) request the actions for
the whole file as one range (LSP 3.17 § Code Action Request:
`range` and `context.diagnostics`). An action bound to the
cursor line then runs only on the first line. Both invariants
must see the actions the server offers at the start of every
line and of every node.

Review path: Reviewer-only

- [x] Both invariants check the actions of one request with
      all diagnostics over the whole file, and of one request
      at column 0 of every line and at the start of every
      node
- [x] One helper builds these requests; neither invariant
      holds its own copy of the request code
- [x] No skip list and no weakened assertion hides an action
      that fails an invariant. A failure whose cause lies in
      the test code is fixed in this task; a failure whose
      cause lies in a code action stops the task until the
      user has decided on it
- [x] `cargo test -p rlsp-yaml --test corpus_invariants`
      passes, and `cargo fmt --check` and
      `cargo clippy --all-targets` pass

### Task 10: Let "Convert tabs to spaces" keep content and comments

The action (`rlsp-yaml/src/editing/code_actions/tab_to_spaces.rs`)
replaces every tab of the cursor line, so it changes a tab
in a quoted, plain or block scalar and a tab in a comment.
It is offered whenever the cursor line holds a tab, whether
the document loads or not; a document with a tab in its
indentation does not load, so no AST exists there (YAML
1.2.2 §6.1 Indentation Spaces, §6.2 Separation Spaces, §8.1
Block Scalar Styles; LSP
3.17 § Code Action Request, `disabled` and the client
capability `disabledSupport`).

Review path: Security-Hybrid

- [x] The action replaces only the tabs in the run of blanks
      at the start of the line; a tab between tokens, in a
      scalar or in a comment stays
- [x] The action is not offered for a line whose only tabs
      are ones it does not replace
- [x] In a document that loads, a content line of a literal
      or folded block scalar is not changed
- [x] In a document that loads, the action is offered
      disabled with a reason when the text after the edit
      does not load, loads to other data, or holds other
      comments; `- |\n  a\n \t\n- b\n` is such a case (the
      edit would add a line to the block scalar). The check
      is the function of Task 8 and the disabled form the
      builder of Task 7; the action holds no copy of either
- [x] For every enabled offer in a document that loads, the
      text after the edit loads to the same data and holds
      the same comments; a corpus file with tabs in a
      comment, in quoted, plain and block-scalar content, in
      separation and in indentation runs through the corpus
      invariants
- [x] A document that does not load because of a tab in its
      indentation still gets the action, and applying it on
      that line removes the tab
- [x] The reason the parser-boundary audit gives for this
      file and the descriptions of the tab-to-spaces fixtures
      state what the action does after the task
- [x] `cargo fmt --check`, `cargo clippy --all-targets`,
      `cargo build` and `cargo test` pass

## Decisions

- **Keywords beside `$ref` get a plan of their own after this
  one.** The item is about as large as all others together
  and opens four questions of its own.
- **The parser's deviations from the rule on error positions
  get a plan of their own after this one**, and that plan
  writes the rule into the documents. About fifty error sites
  deviate and ten cases need a decision first. The rule: an
  error sits at the first character that must not be there;
  where something is missing up to the end of the input, at
  the end of the input; no error message names a line. The
  error of Task 2 follows it.
- **The escape rule for document links is a task of this
  plan.** The same function is open for Task 5, and the item
  closes a security finding.
- **"Convert tabs to spaces" replaces only the tabs in the
  blanks at the start of the line.** Content and comments
  never lie there. Accepted: tabs between tokens stay, and in
  a document that does not load, a tab at the start of a
  block scalar's content line can still be replaced, because
  no AST tells content from indentation there.
- **The tab action is offered disabled when a loading
  document would not load to the same data and comments after
  the edit.** It follows the pattern of the style
  conversions, which are offered disabled with a reason where
  they cannot keep their promise.
- **The test for the disabled tab action pins an input that
  loads only through a kept deviation.** In
  `- |\n  a\n \t\n- b\n` the line of a space and a tab after
  the block scalar fits neither [167] `l-strip-empty` nor
  [169] `l-trail-comments` (YAML 1.2.2 §8.1); the parser
  skips it as a blank line. The item of `.ai/backlog.md` on
  a line of spaces and a tab between a block scalar and the
  next entry records this deviation and the decision to
  report that line. No valid input is known that loads to other
  data after the edit. The test names the clauses and this
  entry; when the parser reports that line, the test goes
  with it.
- **A syntax diagnostic at the end of the input keeps its
  empty range.** It is the place where something is missing.
- **A suppression comment for `unknownTag` and
  `tagTypeMismatch` belongs on the line before the tag.**
  Follows from the decision "both diagnostics mark the tag":
  the comment suppresses the diagnostic on the next line, and
  for a tag above a collection or on an empty value that line
  moves from the content to the tag. A comment a user placed
  for the old line stops suppressing.
- **Two rules that no project document holds stay in the
  backlog**: "what is complete before an error stands in the
  events before the error" and "the server skips exactly the
  BOMs the parser accepts". Each goes into the documents with
  the plan that applies it, and no task of this plan does.
- **`- &k\n  *a\n`, `- &k\n\n  *a\n` and `? &k\n  *a\n` become
  errors** though they load today. Follows from the decision
  "an error at the alias, as for a tag" and from the order of
  sources: production [161] gives an alias no properties.
- **`!t &k\n*a\n` gets the error at the alias.** Follows from
  the same decision; which of the two existing messages it
  carries is the implementor's choice.
- **The range of both tag diagnostics comes from the tag's
  position in the AST, with the node's range as fallback.**
  Follows from the decision "both diagnostics mark the tag"
  and the pattern at
  `rlsp-yaml/src/validation/validators/anchors.rs`
  (`unusedAnchor` uses `anchor_loc`).
- **Block scalars take the same path as the other scalar
  styles in `find_document_links`.** Follows from the decision
  "the link covers the URL alone, as in every other scalar"
  and the pattern of `scan_scalar_for_colors` in
  `rlsp-yaml/src/decorators/color.rs`.
- **The corpus checks request actions at column 0 of every
  line and at the start of every node.** A node start is
  needed because some actions need a column inside a scalar.

- **"Convert to block scalar" is corrected in this plan.**
  The wider corpus checks of Task 9 fail on it in most corpus
  files, and those checks take no exception.
- **The chomping indicator follows the end of the value.**
  Follows from the decision to correct the action: `|` and
  `>` add a line break that the value does not hold.
- **"Convert to block scalar" checks its own result** and is
  offered disabled when the text after the edit does not
  load, loads to other data, or holds other comments. The
  chomping indicator alone leaves inputs that change, and
  the check also covers inputs nobody has found yet.
  Accepted: the document is loaded once more for each offer
  of the action.
- **"Convert to block scalar" is offered disabled when the
  value cannot be a block scalar.** Today it writes a
  double-quoted scalar under its title. A user can no longer
  apply the action there.
- **The comparison "loads to the same data" exists twice on
  purpose**: in the server for the actions, and in the test
  code of the corpus checks. Moving the corpus checks'
  comparison into the server was declined: the corpus checks
  would then judge the actions with the code the actions use
  on themselves.
- **Only the builder of a disabled action is shared ahead of
  the correction** (Task 7). Without it Tasks 8 and 10 would
  add a third and a fourth copy.

## Task Notes

- **Task 7:** The code-action fixtures with a
  `disabled-reason` key and the dispatcher tests in
  `rlsp-yaml/src/editing/code_actions.rs` that assert a
  disabled action also pin the behavior; they pass with their
  assertions unchanged
- **Task 8:** The lifecycle tests that describe clip chomping
  or accept a value with or without a final line break
  (`rlsp-yaml/tests/lsp_lifecycle/utf16_positions.rs`) follow
  the change like the fixtures and unit tests; the action is
  offered only for long values, so tests use a value long
  enough for it
- **Tasks 8 and 10:** "The same data" means the same number of
  documents and in each the same nodes with the same tags,
  the tags the loader resolves included, values, anchors and
  aliases; "the same comments" means the same comment texts,
  each as often
- **Task 8:** Whether a block scalar at the end of the input
  without a final line break loads with or without a line
  break at the end of its value (`k: |\n  text` at the end of
  the file; YAML 1.2.2 production [165]) is not checked; if
  the task meets it, it goes to `.ai/backlog.md` as an open
  conformance question and the task does not decide it
- **Task 9:** The stash "Task 7 corpus request helper, waits
  for the block-scalar fix" holds the attempt made before the
  revision; continue from it

## Non-Goals

- Keywords beside `$ref` for 2019-09 and 2020-12 schemas
  (separate plan after this one)
- The parser's deviations from the rule on error positions,
  the rule's entry in the documents, and the column of an
  error on a line after a BOM (separate plan after this one)
- A tab width other than two spaces in "Convert tabs to
  spaces"
- Replacing tabs between tokens; it needs the comment spans
  of the coming AST change
- The rules on the events before an error and on the BOMs
  the server skips; their backlog items are not part of this
  plan
- Renaming `CLAUDE.md` to `AGENTS.md`
- Every backlog item that touches the formatter or the
  comments in the AST
