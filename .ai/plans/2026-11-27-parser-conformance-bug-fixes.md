**Repository:** root
**Status:** NotStarted
**Created:** 2026-11-27

# Parser Conformance Bug Fixes

## Goal

`rlsp-yaml-parser` departs from YAML 1.2.2 in places `.ai/backlog.md` lists as bugs: it rejects
valid documents, loads invalid ones, yields wrong values, wrong events, or wrong positions, and
resolves `-0` to the wrong type. The language server and other users of the library take the
parser as the authority on valid YAML, so each departure is wrong data or a wrong verdict for
them. Each bug the specification decides is fixed where it arises; the under-indented lines of a
flow collection are left to a separate plan that lets the parser report them and read on.

## Context

- Paths are under `rlsp-yaml-parser/` unless a task names `rlsp-yaml/` or starts at the
  repository root. Every task ends with the yaml-test-suite runs for events and for the loader
  passing.
- In the inputs of this plan, `\n` and `\t` stand for a line break and a tab, `\uFEFF` for the
  byte order mark (BOM), and `\x01` for the byte 0x01; every other backslash is a backslash of
  the text. Spans are byte offsets `start..end`.
- The YAML 1.2.2 specification (root `CLAUDE.md` References) decides parser behavior; each task
  names the productions it rests on. The reference parser for the comparison that
  `rlsp-yaml-parser/CLAUDE.md` requires is libfyaml 1.0.0-rc2.
- `parse_events` and `load` are tested separately: a criterion on what a document "yields" is
  tested on `parse_events`, one on what it "loads" on `load`, and "is an error" on both.
- A task records its change in `docs/feature-log.md` when a document that loads before the task
  is an error after it or loads with another value.
- `rlsp-yaml` loads every document with `load` in `LoadMode::Lossless` and turns a load error
  into one diagnostic and no document (`rlsp-yaml/src/parser.rs`); it reads `parse_events` only
  for comments.

## Steps

- [x] Clarify scope with the user
- [x] Design review of the approach
- [x] Task 1: The rest of a physical line is built in one place
- [x] Task 2: Positions after a flow line stand after its line break
- [x] Task 17: A tab after a token on its line is separation
- [x] Task 18: A line keeps its indentation when its BOM is stripped
- [x] Task 19: The value-indicator test and the first-node scan stand in one place
- [x] Task 20: A block mapping does not start on the line of its parent key's value
- [x] Task 21: A block collection does not start on the `:` line of an alias or flow key
- [x] Task 22: The `:` after a flow key needs a blank or the line end after it
- [x] Task 3: A `:` in a flow plain scalar is content only before a safe character
- [x] Task 4: The implicit key length limit applies where the specification sets it
- [x] Task 25: A value glued to a `:` in a flow collection needs a JSON-like key
- [x] Task 24: An alias, a property, or an empty key on a continuation line is a single-line key
- [x] Task 5: A reserved indicator in a flow collection gets the message of block context
- [x] Task 6: A document without a node yields an empty scalar
- [x] Task 7: A BOM after a directive is an error
- [x] Task 23: A `%YAML` directive line may end in white space
- [x] Task 8: A BOM before a `---` marker ends the open document
- [x] Task 9: A BOM is no content of a comment, a block scalar, or a plain scalar
- [x] Task 10: An escaped line break keeps the empty lines after it
- [x] Task 11: A block scalar detects its indentation from its first non-empty line
- [x] Task 12: An anchor before a flow collection or quoted scalar loads on the `---` line
- [x] Task 13: One rule decides what may start at a block mapping's column
- [x] Task 14: A value at its mapping's column is an error
- [x] Task 15: `-0` resolves to an integer in the JSON schema
- [x] Task 16: The conformance docs name the remaining differences from libfyaml
- [x] Task 26: A `:` before a tab ends a plain scalar on a continuation line
- [x] Task 27: A line that starts with a BOM ends a block scalar at the root
- [x] Task 28: A blank line with a tab is no empty line of a flow scalar
- [x] Task 29: Both block scalar loops read their lines through one function
- [x] Task 30: A line of spaces past the content indentation is text of a block scalar
- [x] Task 31: A line of spaces and a tab below the content indentation ends a block scalar
- [x] Task 32: A node property is separated from its content
- [ ] Push to `main` and confirm the full CI matrix is green

## Tasks

### Task 1: The rest of a physical line is built in one place

The parser hands the text after a token back to the lexer as a line of its own (the rest of
`[a]: v` after `]`, the text after a `- ` or a `key: `). Thirteen places build that `Line` by
hand (`src/event_iter/flow.rs`, `src/event_iter/block/mapping.rs`, `src/event_iter/block/sequence.rs`,
`src/event_iter/step.rs`, `src/lexer.rs`), and the tail after a multi-line quoted scalar
(`pending_multiline_tail`, `src/lexer.rs`) carries the same data as a tuple. One constructor
builds such a line from its text, its position, and its line break, and the tail is a `Line`.
Behavior is unchanged: each place passes the line break it passes today.

- [x] No place outside the constructor builds the `Line` of a rest of a line field by field, and
      `pending_multiline_tail` holds a `Line`
- [x] `tests/loader_spans.rs`, `tests/unicode_positions.rs`, `tests/smoke/flow_collections.rs`,
      `tests/smoke/documents.rs`, and `tests/conformance/libfyaml_events.rs` pass with their
      assertions unchanged
- [x] A differential run of the parser before and after the task over the yaml-test-suite inputs
      and the inputs of the test files above shows the same events, spans, and errors for
      `parse_events`, and the review request reports it

### Task 2: Positions after a flow line stand after its line break

This task runs after Task 1. The four places in `src/event_iter/flow.rs` that hand back the rest
of a line, and the tail after a multi-line quoted scalar, mark that rest as ending the input, so
the position after it stands before the line break: `["a", "b"] # c\n` (15 bytes) ends its
document and its stream at 14..14, where `[a]\n` ends at 4..4, after the break. The rest of a
line carries the line break of its physical line, as the other places already pass it. The
specification defines no spans; `StreamEnd` is documented as standing after the last byte of the
input (`src/event.rs`).

- [x] `DocumentEnd` and `StreamEnd` stand at 15..15 for `["a", "b"] # c\n`, at 8..8 for
      `[a] # c\n`, at 6..6 for `["a"]\n`, and at 9..9 for `["a\n b"]\n`
- [x] `- [a] # c\n---\nx\n` yields the end of the block sequence at 10..10, as `- [a]\n---\nx\n`
      yields it at 6..6, and its loaded sequence spans 0..10
- [x] `[a: 1]: v\n` loads a root mapping that spans 0..10, as `a: [x]\n` spans 0..7; the test of
      `tests/loader_spans.rs` that pins 0..9 asserts 0..10
- [x] `["a"\n` reports "unterminated flow collection" at line 2, column 0, byte 5, as `[a\n`
      reports it at line 2, column 0
- [x] The spans of flow collections and of the scalars inside them are the same as before the
      task, and the review request reports a differential run over the yaml-test-suite and the
      span tests that shows every changed span is the end of a document, a stream, or a block
      collection, the position of that error, or one of the three classes below
- [x] The empty value after a flow collection used as a key stands where the empty value after a
      plain key stands: `[a]:\n` at 5..5 as `a:\n` at 3..3, and `[a]: # c\n` at 9..9
- [x] A block scalar after a flow key ends where it ends after a plain key: `[x]: |\n` at 5..7 as
      `x: |\n` at 3..5
- [x] An error at the end of the input inside a flow collection stands where the same error
      stands at the document root: "unterminated double-quoted scalar" for `["a\n` at line 2,
      column 0, as for `"a\n`
- [x] Through the server, the selection chain at (0,3) of `- [a] # c\n` ends with the sequence
      range (0,0)-(1,0), as the chain at (0,3) of `- [a]\n` does, and the two inputs get the same
      document symbols and folding ranges (`rlsp-yaml/tests/lsp_lifecycle/`)

### Task 17: A tab after a token on its line is separation

This task runs after Task 2. Two checks reject a tab at the start of a line as indentation: one
in the flow loop (`src/event_iter/flow.rs`) and one in the block step (`src/event_iter/step.rs`).
Both also see the rest of a line that the parser handed back after a token, so a tab that
follows a token on its own line is rejected: `["q"\t, b]` and `[x]\t: 2`. YAML 1.2.2 [66]
`s-separate-in-line` is spaces or tabs, and it separates a flow item from the `,`, `]`, or
comment after it ([137], [140], [81]) and an implicit key from its `:` ([155], [193]). With both
checks skipping a rest of a line, the flow inputs load, and `[x]\t: 2` reports "unexpected
content in document" at its `:`, which this task also fixes. A tab at the start of a physical
line stays rejected (see Decisions, "Flow line indentation is left out").

- [x] `["q"\t, b]\n` loads the sequence `q`, `b`; `["q"\t# c\n]\n` loads the sequence `q`; and
      `{"q"\t: b}\n` loads the mapping `q: b`
- [x] `[x]\t: 2\n` and `{a: 1}\t: 2\n` load a block mapping whose key is the flow collection and
      whose value is `2`
- [x] `[a,\n\tb]\n`, `[\n\ta\n]\n`, `k: [\n  "a"\n\t, b\n  ]\n`, `a:\n\tb: 1\n`, and `- \ta: 1\n`
      are the errors they are before the task
- [x] The tab tests of `tests/smoke/flow_collections.rs`, `tests/smoke/scalars.rs`, and
      `tests/error_reporting.rs` pass with their assertions unchanged, except those that pin one
      of the first two criteria's inputs as an error; the review request names each such test and
      its new assertion

### Task 18: A line keeps its indentation when its BOM is stripped

This task runs before Tasks 7 and 8. A line's indentation is counted while its BOM still stands
at its start (`scan_line`, `src/lines.rs`), so it is 0 whatever blanks follow the BOM, and
`signal_document_boundary` strips the BOM without counting again. Every reader of the line's
indent then takes an indented first line for one at column 0: `\uFEFF  a: 1\n  b: 2\n` is an
error, `\uFEFF  - a\n  - b\n` loads the one scalar `a - b`, and `\uFEFF  - "k": v\n  c: d\n`
loads though it is an error without the BOM. YAML 1.2.2 puts the BOM in the document prefix
([202], [3]), and indentation is spaces only ([63]). The indent is counted again where the BOM
is stripped, with the count `scan_line` uses; positions and columns stay as they are.

- [x] For each input X of a table, `\uFEFF` + X yields the events of X, each with the span it
      has for X moved by three bytes, except `StreamStart` and an implicit `DocumentStart` at the
      start of the BOM's line, which keep the span they have for X; or it yields the error of X
      with its message, line, and column and its byte offset moved by three; and `load` gives
      the verdict and the values of X. The table holds `  a: 1\n  b: 2\n`,
      `  - a: 1\n    b: 2\n`, `  - a\n  - b\n`, `  - "k": v\n  c: d\n`, `  a:\n  b: 1\n`,
      `  a: 1\nb: 2\n`, `  a: |\n  x\n`, `  a: [x,\n  y]\n`, `  ? a\n  : b\n`,
      `  # c\n  a: 1\n`, ` \ta: 1\n`, and `a: 1\n`
- [x] For the same table, `a\n...\n\uFEFF` + X yields, after the events of `a` and its `...`,
      the events or the error that `a\n...\n` + X yields after them, under the same comparison
- [x] For every input of the yaml-test-suite, valid or not, `\uFEFF` + input compares to the
      input as the first criterion states, by a test of `tests/conformance/`; before the task
      three cases differ (2AUY, 93JH, F2C7)
- [x] After `signal_document_boundary`, the line `\uFEFF  k` has the indent 2: a line read from
      the input has an `indent` equal to the number of leading spaces of its `content`, also
      after its BOM is stripped
- [x] The existing tests of the parser and of `rlsp-yaml` pass with their assertions unchanged
- [x] No comment in `src/lines.rs` gives a BOM as a reason why a line's indent is not its
      column; a reader of the entries for [3] in `docs/conformance/bnf-§5.md` and for [202] in
      `docs/conformance/bnf-§9.md` finds that a BOM does not change the indentation of its
      line; and `docs/conformance/prose.md` no longer says that `scan_line` strips the BOM
- [x] Through the server, `\uFEFF  a: 1\n  b: 2\n` gets no diagnostic and the document symbols
      `a` and `b` (`rlsp-yaml/tests/lsp_lifecycle/`)

### Task 19: The value-indicator test and the first-node scan stand in one place

This task runs after Task 17. The test "a `:` followed by a blank, a tab, or the end of the
line" is written out twice (`is_value_indicator_line` in `src/event_iter/block/mapping.rs` and
the alias branch of `src/event_iter/step.rs`), and `is_implicit_key_line`
(`src/event_iter/line_mapping.rs`) holds its own copy of the property loop of `skip_properties`
and its own skip over an alias or a closed flow collection. Tasks 20 to 22 need the same test
and the same skip. Each stands once in `line_mapping.rs`, and the three places call it.
Behavior is unchanged.

- [x] The value-indicator test and the skip over a line's first alias or flow collection each
      stand in one function of `src/event_iter/line_mapping.rs`, and `is_implicit_key_line` skips
      properties through `skip_properties`
- [x] `is_implicit_key_line_cases` and `skip_properties_returns_the_node_after_its_properties`
      (`src/event_iter/line_mapping.rs`), `tests/error_reporting.rs`, and
      `tests/conformance/libfyaml_events.rs` pass with their assertions unchanged
- [x] A differential run of the parser before and after the task over the yaml-test-suite inputs
      and the inputs of `tests/error_reporting.rs` shows the same events, spans, and errors, and
      the review request reports it

### Task 20: A block mapping does not start on the line of its parent key's value

This task runs after Task 19. `consume_mapping_entry` (`src/event_iter/block/mapping.rs`)
rejects a value that is itself a mapping entry (`a: b: c`, `a: "q": v`) or a sequence entry
(`a: - v`), but its test, `find_value_indicator_offset`, gives no answer for a value that starts
with `[`, `{`, `*`, `&`, or `!`, and none for a `?` before a blank, a tab, or the line end (the
explicit-key indicator; [126] makes `?b` a plain scalar): `a: [x] : 2` loads `{a: {[x]: 2}}`,
and `a: ? b` loads. YAML 1.2.2 [194] `c-l-block-map-implicit-value` takes a block node or an empty
node, and a block collection ([196] → [198], [200]) needs `s-l-comments`, a line break, before
it; a flow node as value ([197]) is followed by comments only. One predicate of
`src/event_iter/line_mapping.rs` answers "this value text starts a block collection" for every
node start, and the error is the one `a: b: c` reports, at the start of the value; a value
starts at its first property.

- [x] `a: [x] : 2\n`, `a: [x]\t: 2\n`, `a: [q]: v\n`, `k: [x]: c\n`, `a: {b: c}: d\n`,
      `k: *b : c\n`, `a: *z :\n`, `a: &x [q]: v\n`, `a: !t [q]: v\n`, `a: &x q: v\n`,
      `a: !t q: v\n`, `a: &x "q": v\n`, `- a: [x]: 2\n`, `? a: [x]: 2\n`, `a:\n  b: [x]: 2\n`,
      `a: [x] : 2 # c\n`, and `: [x]: 2\n` are errors with the message of `a: b: c\n`, at the
      start of the value
- [x] `a: ? b\n`, `a: ?\n`, `a: ? \n`, `a: ?\tb\n`, `"a": ? v\n`, `: ? b\n`, `a: &x ? v\n`,
      and `a: !t ? b\n` are that error at the start of the value
- [x] `a: [x]\n`, `a: {b: c}\n`, `a: "q"\n`, `a: *z\n`, `a: [x] # c\n`, `- [x]: 2\n`,
      `- *a : 2\n`, `- "q": 2\n`, `a:\n  - [x]: 2\n`, `? [x] : 2\n`, `? a\n: [x]: 2\n`,
      `? a\n: b: 2\n`, `[x]: 2\n`, `a:\n  [x]: 2\n`, `- a: [x]\n  b: 3\n`, `a: &x\n  b: c\n`,
      `a: !t [x]\n`, `a: ?b\n`, `a: ??\n`, `- ? b\n`, `? ? b\n`, and `? a\n: ? b\n  : c\n` load as
      before the task
- [x] An input that is an error before the task reports the same message at the same position
      after it, unless it holds a construct of the two error lists above before its present
      error (`a: [x]: 2\n  c: 3\n`, `a: [x]: 2\n- b\n`, `a: &x *z : v\n`), which then reports
      the error of this task; a differential run over the yaml-test-suite and the inputs of
      `tests/error_reporting.rs` shows it, and the review request reports it
- [x] `anchor_count_limit_exceeded_returns_error` (`tests/conformance/loader.rs`) tests the
      limit with an input that is valid YAML
- [x] "Deviations from libfyaml" in `docs/conformance/design-decisions.md` records that
      `: [x]: 2` and `: ? b` are errors here and load in libfyaml 1.0.0-rc2, with [192], [194],
      and [200]; its entry for [194] no longer says that `: ? b` or `a: ? b` load or that the
      user's decision is pending, and it names the check and every node start it covers
- [x] Through the server, `a: [x] : 2\n` gets one syntax diagnostic at the value

### Task 21: A block collection does not start on the `:` line of an alias or flow key

This task runs after Task 20. When the key of a block mapping is an alias or a flow collection,
its value passes through `consume_own_key_indicator` and `consume_explicit_value_line`
(`src/event_iter/block/mapping.rs`), where no check for a block collection runs: `[a]: - v`,
`*a : k: v`, and `[a]: [q]: v` load, while `a: - v` and `a: k: v` are errors. YAML 1.2.2 [194]
with [200] decides them as it decides the plain key. The value of such a key is tested with the
predicate of Task 20. The value after the `:` of an explicit key (`? a\n: - b`) stays allowed:
[191] `l-block-map-explicit-value` takes `s-l+block-indented` ([185]), which holds compact
collections.

- [x] `*a : - v\n`, `[a]: - v\n`, `*a :\t- x\n`, `[x]:\t- x\n`, `[x]\t:\t- a\n`,
      `- [a]: - v\n`, `*a : k: v\n`, `[a]: k: v\n`, `[a]: [q]: v\n`, `[x]\t: a\t: 3\n`,
      `[x]\t: [y]\t: 3\n`, `*a : *b : c\n`, `[a]: "q": v\n`, `*a : &x k: v\n`,
      `[a]: !t k: v\n`, `*a : ? v\n`, `*a : ?\n`, `[a]: ? v\n`, `*a : : b\n`, and `[a]: : b\n` are
      errors
      with the message of `a: b: c\n`, at the start of the value
- [x] `? a\n: - b\n`, `? a\n: k: v\n`, `? [x]\n: - b\n`, `[x]: 2\n`, `*a : 2\n`, `[x]: [y]\n`,
      `[x]: |\n  t\n`, `[x]:\n  - a\n`, and `*a :\n  k: v\n` load as before the task
- [x] An input that is an error before the task reports the same message at the same position
      after it, unless it holds a construct of the error list above before its present error
      (`*a : - v\n- b\n`, `[a]: k: v\n  c: 3\n`), which then reports the error of this task; a
      differential run over the yaml-test-suite and the inputs of `tests/error_reporting.rs`
      shows it, and the review request reports it
- [x] "Deviations from libfyaml" in `docs/conformance/design-decisions.md` records that
      `*a : : b` and `[a]: : b` are errors here, as `a: : b` is, and load in libfyaml 1.0.0-rc2

### Task 22: The `:` after a flow key needs a blank or the line end after it

This task runs after Task 19. After a flow collection that is the key of a block mapping, the
flow handler (`src/event_iter/flow.rs`) takes any `:` as the key's indicator: `[x]:2` loads the
value `:2`, and `{a: b} :&a c` loads. YAML 1.2.2 §8.2.2 says that in block mappings the value
is never adjacent to the `:`, and [194] with [197] and [79] puts a separation or the line end
after it; the alias branch (`src/event_iter/step.rs`) already asks for the blank
(`a: *z :x` is an error). The flow handler uses the value-indicator test of Task 19.

- [x] `[x]:2\n`, `[a] :v\n`, `[a]\t :v\n`, `{a: b} :&a c\n`, `{"a" : b, c: [d]} :: e\n`,
      `[x]:# c\n`, and `a: [x]:2\n` are errors that report "unexpected content after flow
      collection" at the text after the collection (`[x]:2\n` at line 1, column 3)
- [x] `[x]: 2\n`, `[x]:\n`, `[x]:\t2\n`, `[x]: # c\n`, `[x] : 2\n`, `{a: b}: c\n`, `- [x]: 2\n`,
      and `? [x] : 2\n` load as before the task
- [x] `[a,\n b]:c\n` is the error it is before the task, with its message and position
- [x] The doc comment of `consume_own_key_indicator` no longer says that `[x]:2` is left alone,
      the header comment of `tests/conformance/libfyaml_events.rs` no longer says that `[x]:2`
      loads, and the entry for [197] in `docs/conformance/bnf-§8.md` says that the `:` of a flow
      key needs a blank or the line end after it

### Task 3: A `:` in a flow plain scalar is content only before a safe character

`scan_plain_line_flow` (`src/lexer/plain.rs`) takes a `:` as content unless one of a list of
bytes follows, so `[a:\x01b]` yields the scalar `a:` before its error. YAML 1.2.2 [130]
`ns-plain-char` allows `:` only before `ns-plain-safe(c)`, which in flow context ([129]) is
`ns-char` without the flow indicators; the block scanner in the same file already tests this
with a predicate. Only the scanner changes: the flow loop (`src/event_iter/flow.rs`) takes a `:`
as a value indicator before a blank, a line end, `,`, `]`, or `}`, and reports any other `:`
after a plain scalar as an invalid character, as it does for `[a:[b]]` (an error by [147], which
gives a plain key's `:` an empty value unless a separation follows).

- [x] `[a:\x01b]`, `[a:\uFEFFb]`, and `{a:\x01b: 1}` yield the scalar `a` at 1..2 where they
      yield `a:` at 1..3 before the task, and then the error the flow loop reports for
      `[a:[b]]`: "invalid character ':' inside flow collection" at byte 2
- [x] `[a:[b]]`, `{a:[b]}`, and `[a:{b: 1}]` are the errors they are before the task
- [x] `[a:b]`, `[a:\u0085b]`, `[a::b]`, `[a:é]`, and `{a:b: 1}` yield the same scalars as before
      the task
- [x] `load` returns the same result as before the task for each of these inputs
- [x] A differential run over the yaml-test-suite inputs shows the same events for every input,
      and the review request reports it

### Task 4: The implicit key length limit applies where the specification sets it

The flow loop (`src/event_iter/flow.rs`) rejects an implicit key over 1024 characters in a flow
mapping too: `{[a,a,…]: v}` with a key of 1200 characters is an error. YAML 1.2.2 limits the key
of a single pair in a flow sequence ([154], [155]: "at most 1024 characters") and the implicit
key of a block mapping ([193]); the entries of a flow mapping ([145], [148]) carry no limit, as
`docs/conformance/design-decisions.md` ("BNF-trace Analysis: §7.3.x vs §7.4.2 Implicit Keys")
reads the single-line rule.

Review path: Security-Hybrid

- [x] A flow mapping whose key is a flow sequence of 1200 characters, and one whose key is a
      plain scalar of 1100 characters, load with that key
- [x] A single pair in a flow sequence whose key is over 1024 characters stays the error it is,
      for a plain key and for a flow sequence as key
- [x] The tests of `tests/implicit_key_length.rs` pass with their assertions unchanged, except
      those that assert the error for a flow mapping entry; the review request names each such
      test and its new assertion
- [x] The entries of `docs/feature-log.md` on the implicit key limit say that it applies to the
      implicit key of a block mapping and to the key of a single pair in a flow sequence, and no
      entry says it applies to the entries of a flow mapping

### Task 25: A value glued to a `:` in a flow collection needs a JSON-like key

This task runs after Task 4 and before Task 24. In a flow sequence, the flow loop
(`src/event_iter/flow.rs`) takes a `:` with no separation after it as the `:` of a single pair
when the text it reads is the rest of a line that the parser handed back to the lexer. That says
where the text comes from, not what the key is. So `x: [a:[b]]` loads, because the text after
`x: ` is such a rest, while `[a:[b]]` at the document root is an error; and `[[x]:2]` at the
root is an error, because a root line is no such rest, while `x: [[x]:2]` loads. In a flow
mapping the loop takes such a `:` after every key that is no plain scalar, an alias among them:
`{*a :b}` loads. YAML 1.2.2 allows a value adjacent to the `:` only after a JSON-like key
([148], [149], [153]), which is a quoted scalar or a flow collection, with or without
properties ([157], [160]). After a plain scalar or an alias ([159]) the `:` needs a separation
before its value ([147], with [145] and [152]), and the key of a single pair in a flow sequence
stands on the line of its `:` ([155]). It is one cause: the test for an adjacent value does not
ask what kind of node the key is. Both arms of the test ask it through one function that reads
the key's kind from the last event. For a flow collection as the key of a single pair, the task
tests the whole of [155] on the glued form: the key, with its properties, starts on the line of
its `:`, unless a `?` introduces it ([150], [143]). A quoted key keeps the results it has (see
Decisions, "Adjacent values").

Review path: Security-Hybrid

- [x] `x: [a:[b]]\n`, `- [a:[b]]\n`, `x: [a:{b: 1}]\n`, `--- [a:[b]]\n`, `x: !t [a:[b]]\n`,
      `["q", a:[b]]\n`, `x: [a\t:[b]]\n`, `x: [a:[b]] # c\n`, `x: [*a :[b]]\n`, and
      `{*a :[b]}\n` are the error "invalid character ':' inside flow collection" at their `:`;
      `x: [*a :b]\n` is the error "missing comma in flow sequence" at its `:`, as `[*a :b]\n`
      is before the task; `{*a :b}\n` and `x: {*a :b}\n` are the error "missing comma in flow
      mapping" at their `:`
- [x] `[[x]:2]\n`, `[{a: 1}:2]\n`, `[x, {a: b}:c]\n`, `[[x]:[y]]\n`, `[[x]:"y"]\n`,
      `[[x]:2, [y]:3]\n`, `[&a [x]:2]\n`, `[!t [x]:2]\n`, `[? [x]:2]\n`, `[ [x] :2 ]\n`,
      `[[x]\t:2]\n`, `[\n[x]:2]\n`, `x: [\n [x]:2]\n`, `k: [\n  [x]:2\n  ]\n`,
      `[[x]:2 # c\n]\n`, and `[? [a,\n b]:v]\n` load a sequence whose entry is a single pair
      with the flow collection as key, with the events libfyaml 1.0.0-rc2 yields for them
- [x] `[ [a,\n "b"]:v ]\n`, `x: [ [a,\n "b"]:v ]\n`, and `[ {a: 1,\n "b": 2}:v ]\n`, which
      load before the task, are the error `[ [a,\n b]:v ]\n` is: "missing comma in flow
      sequence" at their `:`
- [x] `[[x]:2]\n` yields the events of its pair at the positions `x: [[x]:2]\n` yields them,
      moved by 3 bytes
- [x] `[a:[b]]\n`, `{a:[b]}\n`, `x: {a:[b]}\n`, `[a:{b: 1}]\n`, `[[x]\n:2]\n`, `["a"\n:b]\n`,
      `x: ["a"\n :b]\n`, `[ [a,\n b]:v ]\n`, `x: [ [a,\n b]:v ]\n`, `[&a\n [x]:2]\n`,
      `[!t\n [x]:2]\n`, `x: [&a\n [x]:2]\n`, and `["a":#c\n]\n` are the errors they are
      before the task, with their message and position
- [x] `x: [a:b]\n`, `[a:"b"]\n`, `["a":b]\n`, `x: ["a":[b]]\n`, `{"a":b}\n`, `{[x]:2}\n`,
      `x: [[x]:2]\n`, `{*a : b}\n`, `[*a : b]\n`, `[&x :b]\n`, `{&x :b}\n`, `[a:\n[b]]\n`,
      `{"a"\n:b}\n`, `{[x] # c\n:2}\n`, `[[x]: #c\n 2]\n`, `[ [a,\n b] : v ]\n`,
      `[ [a,\n "b"] : v ]\n`, `[&a\n [x] : 2]\n`, `["a\n b":v]\n`, `[&a\n "q":v]\n`, and
      `[? [a,\n "b"]:v]\n` give the results they give before the task (from
      `[ [a,\n b] : v ]\n` on, all but the last are kept deviations, see Decisions)
- [x] An input that is an error before the task and after it reports the same message at the
      same position, unless the task changes how its glued `:` is read and another error of the
      entry then shows. That holds for `[[x]:#c\n 2]\n`, for a flow sequence at the root whose
      single pair has a flow sequence of 1100 characters as key and a glued value, and for
      `x: [a:\x01[b]]\n`; each then reports the error of its sibling form, which is
      `x: [[x]:#c\n 2]\n`, the same pair after `x: `, and `[a:\x01b]\n`
- [x] `load` returns the verdict of `parse_events` for each input of these criteria
- [x] A differential run over the yaml-test-suite inputs shows no changed result. It runs each
      input as it is, on its own lines under `x:` and under `-`, and on the line of `x: ` and
      of `- `. The review request reports it
- [x] `docs/feature-log.md` records that a value glued to the `:` of a plain or alias key in a
      flow collection is an error, with one input for the flow sequence and one for the flow
      mapping, and that a value glued to a flow collection that starts on an earlier line is
      one (`[ [a,\n "b"]:v ]`)
- [x] "Deviations from libfyaml" in `docs/conformance/design-decisions.md` has one entry for
      `[a:[b]]`, `{a:[b]}`, `x: [a:[b]]`, `x: [*a :b]`, and `{*a :b}`, rejected here and loaded
      by libfyaml 1.0.0-rc2 ([147], [152], [145]), which says what was found in libfyaml's issue
      tracker for it, or that nothing was
- [x] A reader of the entries for [147], [148], [149], [151], [153], and [155] in
      `docs/conformance/bnf-§7.md` finds which keys take an adjacent value, flow collections
      among them, what the flow loop tests for it, and for which keys it tests that the key
      starts on the line of its `:`; no entry names a check the code does not make

### Task 24: An alias, a property, or an empty key on a continuation line is a single-line key

This task runs after Task 25. For a single pair in a flow sequence, the flow loop
(`src/event_iter/flow.rs`) checks that the key stands on the line of its `:` by comparing that
line with the line of the last token it recorded. The alias, anchor, and tag branches record no
line, and an empty key has no token, so for such a key the record still holds the line of the
`[` or `,` before it: `[\n  *a :\n]` reports "single-pair mapping key in a flow sequence must
be on a single line", while `[\n  a :\n]` and `[*a :\n]` load. YAML 1.2.2 [152] with [154] and
[159] takes an alias or properties with an empty scalar as an implicit key, and [151] with [146]
takes an entry with an empty key, which has no implicit key and so no single-line rule; [137]
and [138] allow a line break before an entry. It is one cause: for a key that is neither a
scalar nor a collection, the record does not hold the key's line. The three branches record
their line, and the check leaves out an entry with an empty key.

Review path: Security-Hybrid

- [x] `[\n  *a :\n]\n`, `k: [\n  *a :\n  ]\n`, `[\n  *a : b\n]\n`, `[x,\n  *a : 1]\n`,
      `[ # c\n  *a : b]\n`, `[\n  &x : b\n]\n`, `[x,\n  &x : b]\n`, `[\n  !t : b\n]\n`,
      `[\n &x !t : b]\n`, `[\n  : b\n]\n`, `[x,\n  : b]\n`, `[\n :\n]\n`, and `[ # c\n : b]\n`
      load a sequence whose entry on the continuation line is a single pair, with the events
      libfyaml 1.0.0-rc2 yields for them
- [x] `[\n  *a\n  : b]\n`, `[*a\n : b]\n`, `[\n  a\n  : b]\n`, `[[a]\n : b]\n`,
      `[\n &x\n : b]\n`, and `[\n !t\n : b]\n` are the errors they are before the task, with
      their message and position
- [x] `[\n  a :\n]\n`, `[\n  "a" :\n]\n`, `[\n  [a] : b]\n`, `[\n  &x a : b]\n`,
      `{\n  *a : b\n}\n`, `[ [a,\n b] : v ]\n`, `[\n "a\n b" : c]\n`, `["a"\n : b]\n`, and
      `[\n &x\n a : b]\n` give the results they give before the task (the last four are kept
      deviations, see Decisions)
- [x] `h5_flow_seq_single_line_restriction_fires_before_length_check` and
      `h8_flow_seq_overlong_multiline_key_fires_single_line_error_not_length_error`
      (`tests/implicit_key_length.rs`) and
      `explicit_key_in_flow_sequence_suppresses_multiline_key_error`
      (`tests/smoke/flow_collections.rs`) pass with their assertions unchanged
- [x] An input that is an error before the task reports the same message at the same position
      after it, unless its key is one of the first criterion's kinds and the single-line error
      stood before another error of the entry (`[\n *a : b : c]\n`, `[\n *a : b\n : c]\n`,
      `[\n : : b]\n`), which then reports that other error
- [x] A differential run over the yaml-test-suite inputs, and over those inputs with a line
      break added after every `[` and `,`, shows that every changed result is an error that now
      loads with a key of the first criterion's kinds, or an error of the kind the previous
      criterion excepts, and the review request reports it
- [x] A reader of the entries for [146], [151], and [154] in `docs/conformance/bnf-§7.md` finds
      what the single-line check compares and that an entry with an empty key in a flow sequence
      has no such rule

### Task 5: A reserved indicator in a flow collection gets the message of block context

`[%a]`, `{@a: 1}`, and `` [`a] `` report "indicator '%' inside flow collection is not yet
supported", which claims a missing feature. YAML 1.2.2 [126] `ns-plain-first` lets no plain
scalar start with these indicators; block context reports "cannot start a plain scalar" with
that production (`src/event_iter/base.rs`).

Review path: Security-Hybrid

- [x] The three inputs report an error whose message says the character cannot start a plain
      scalar and names [126], at the position and with the kind they have before the task
- [x] No message of the parser says "not yet supported", and the comment at that place names the
      rule, not a later task

### Task 6: A document without a node yields an empty scalar

`parse_events` yields no node event for an explicit document without content (`---\n---\n`),
where YAML 1.2.2 [208] `l-explicit-document` gives such a document the empty node `e-node`
([106]); the loader makes up for it with a branch of its own. The yaml-test-suite event trees
expect the scalar in eight valid cases (6XDY, 6ZKB, 9DXL, DK95, MUS6, PUW8, UT92, W4TN). The
event iterator emits the empty plain scalar at the document's end, where it already emits the
scalar of a root that holds only properties (`--- &a\n` yields the empty scalar at 7..7). The
loaded root of such a document moves with it, from the span 0..0 to the span of that event; in
`rlsp-yaml`, the "Document N" symbols (`src/analysis/symbols.rs`), the choice of the document for
selection ranges (`src/analysis/selection.rs`), hover (`src/hover.rs`), and the marker-line
checks of completion (`src/completion/cursor_location.rs`) read the root's span.

Review path: Security-Hybrid

- [x] `---\n---\n` yields an empty plain scalar at 4..4 in its first document and at 8..8 in its
      second; `---\n` yields it at 4..4, `---\n...\n` at 4..4 before the document end at 4..7,
      `a\n---\n` at 6..6 in its second document, and `--- # c\n` at 8..8 after the comment
- [x] `load` returns for these inputs the same number of documents as before the task, each
      empty one with a null scalar root whose span is the span of that event
- [x] An empty input, `\n`, and `# c\n` yield no document, as before the task
- [x] For every valid case of the yaml-test-suite (`tests/yaml-test-suite/src/` at the repository
      root) that has a `tree` field, the events of `parse_events` (kind, anchor, tag, style, and
      value) equal that field: 308 of 308 cases, counting the cases that inherit the field (see
      Decisions), by a test of `tests/conformance/` that compares them; before the task 296
      match
- [x] The loader has no branch of its own that makes up the root of a document without a node
- [x] Tests that assert the event list of such a document assert it with the scalar; the review
      request names them
- [x] Through the server, the "Document 2" symbol of `a: 1\n---\n` has its range at (2,0), the
      position of the empty root, where it stands at (0,0) before the task; the selection chain
      and the hover at (0,0) of that input are those of `a: 1\n`; and completion at every
      position of `---\n...\n` and of `a: 1\n---\n` gives the same items as before the task,
      except on the `---` line of a document without content when a schema applies: there it
      gives no items, where it gave the missing keys of the document before it (see Decisions;
      with a schema that has the properties `a`, `b`, `c`, the `---` line of `a: 1\n---\n` below
      the schema modeline gave `b` and `c`) (`rlsp-yaml/tests/lsp_lifecycle/`)
- [x] Every other test of `rlsp-yaml` passes with its assertions unchanged

### Task 7: A BOM after a directive is an error

After a directive line the lexer still strips a BOM from the next line (`src/lexer.rs`), so
`%YAML 1.2\n\uFEFF---\nk\n` loads. YAML 1.2.2 [209] `l-directive-document` is directive lines
followed by `l-explicit-document`, with no place for a BOM or a document prefix between them.

Review path: Security-Hybrid

- [x] `%YAML 1.2\n\uFEFF---\nk\n`, `%YAML 1.2\n\uFEFF# c\n---\nk\n`, and
      `%YAML 1.2\n# c\n\uFEFF\n---\nk\n` are errors at the BOM
- [x] `\uFEFF%YAML 1.2\n---\nk\n`, `\uFEFF\n%YAML 1.2\n---\nk\n`, and `%YAML 1.2\n# c\n---\nk\n`
      load one document, as before the task
- [x] The tests of `tests/encoding.rs` that pin the first criterion's inputs as loading assert
      the error and name [209]

### Task 23: A `%YAML` directive line may end in white space

`parse_yaml_directive` (`src/event_iter/directives.rs`) tests every character after `%YAML `
for `ns-char`, the blanks after the version among them, so `%YAML 1.2 \n---\nk\n` reports
"directive parameter contains non-printable character U+0020", while `%YAML 1.2 # c\n` loads.
YAML 1.2.2 [82] `l-directive` ends in `s-l-comments`, and [77] `s-b-comment` with [66] takes
blanks and tabs before the line break with or without a comment. The check tests the
parameters and skips the white space around them, as the checks of `%TAG` and of reserved
directives do.

Review path: Security-Hybrid

- [x] `%YAML 1.2 \n---\nk\n`, `%YAML 1.2\t\n---\nk\n`, `%YAML 1.2  \t \n---\nk\n`, and
      `%YAML 1.2 \r\n---\r\nk\r\n` load one document with the version 1.2
- [x] `%YAML 1.2 x\n---\nk\n` is an error whose message names the trailing content `x`, and
      `%YAML 1.2 \x01\n---\nk\n` is an error that names U+0001, both at the position they
      report before the task; `%YAML 1.2 \n` without a `---` reports that a directive must be
      followed by `---`
- [x] `%YAML 1.2 # c\n---\nk\n`, `%YAML 1.2\n---\nk\n`, `%TAG ! tag:x \n---\n!a k\n`, and
      `%FOO a b \n---\nk\n` load as before the task, and `%YAML 1.2#c\n---\nk\n` and
      `%YAML 1.2\x0C\n---\nk\n` are the errors they are before the task
- [x] The directive tests of `tests/smoke/directives.rs` and `tests/error_reporting.rs` pass
      with their assertions unchanged, and yaml-test-suite case H7TQ stays an error
- [x] A reader of the entry for [82] in `docs/conformance/bnf-§6.md` finds that white space
      before the line break belongs to the directive line, and the entries for [84] and [85]
      name functions that exist

### Task 8: A BOM before a `---` marker ends the open document

This task runs after Task 7. Inside a document the parser rejects every line that starts with a
BOM (`src/event_iter/step.rs`), so `a: 1\n\uFEFF---\nb: 2\n` is an error. YAML 1.2.2 [211]
`l-yaml-stream` allows, after a document, a `c-byte-order-mark`, comment lines, and an
`l-explicit-document` without a `...` between them. A BOM at the start of a line, followed on
that line or after blank and comment lines by a `---` marker, ends the open document; a BOM
before any other content stays the error it is ([27] excludes it from content).

Review path: Security-Hybrid

- [x] `a: 1\n\uFEFF---\nb: 2\n`, `a\n\uFEFF\n---\nb\n`, and `a: 1\n\uFEFF# c\n---\nb: 2\n` load
      two documents with the values they hold without the BOM, and the second document's start
      event stands at its `---`
- [x] `a: 1\n\uFEFFb: 2\n` and `a: 1\n\uFEFF\nb: 2\n` are the errors they are before the task
- [x] `a\n\uFEFF...\n` is the error it is before the task (see Non-Goals)
- [x] The test of `tests/encoding.rs` that pins `a\n\uFEFF\n---\nb\n` as an error asserts the two
      documents and names [211]
- [x] `docs/conformance/bnf-§5.md` and row 4 of `docs/conformance/prose.md`, which say a BOM
      inside a document is rejected, name the BOM before a `---` marker as the exception

### Task 9: A BOM is no content of a comment, a block scalar, or a plain scalar

The checks of comment text, block scalar lines, and the continuation lines of a plain scalar
(`src/lexer/comment.rs`, `src/lexer/block.rs`, `src/lexer/plain.rs`) test for `c-printable`
([1]), which holds the BOM, where YAML 1.2.2 [75] `c-nb-comment-text`, [171] `l-nb-literal-text`,
[175] `s-nb-folded-text`, and the lines of a plain scalar ([130] through [34] `ns-char`) take
`nb-char` ([27]), which excludes it. So `# c\uFEFFd`, `k: |\n  a\uFEFFb\n`, and
`k: >\n  a\uFEFFb\n` load, and `a: b\n  c\uFEFFd\n` loads the value `b c` and drops `d`, while
`a: x\uFEFFy\n` is already an error.

Review path: Security-Hybrid

- [x] `# c\uFEFFd\nk: v\n`, `k: v # c\uFEFFd\n`, `k: |\n  a\uFEFFb\n`, `k: >\n  a\uFEFFb\n`, and
      `a: b\n  c\uFEFFd\n` are errors of the kind `InvalidCharacter` at the BOM
- [x] `k: "a\uFEFFb"\n` and `k: 'a\uFEFFb'\n` load the value with the BOM, as before the task
      (YAML 1.2.2 §5.2 allows a BOM inside quoted scalars), and `a: x\uFEFFy\n` stays the error
      it is
- [x] Every other character that these checks accept or reject before the task gets the same
      verdict after it, shown by the existing character tables of `tests/smoke/char_validation.rs`
      and `tests/smoke/comments.rs` passing with only their BOM cases changed
- [x] The entry for [75] in `docs/conformance/bnf-§6.md` says what the check enforces and holds
      no claim that an earlier commit fixed it
- [x] "Deviations from libfyaml" in `docs/conformance/design-decisions.md` says, in its entries
      for [75] and [1], that a BOM in a comment, in a block scalar line, and in a plain
      continuation line is an error here and loads in libfyaml 1.0.0-rc2, with the productions
      [27], [34], [75], [171], and [175]

### Task 10: An escaped line break keeps the empty lines after it

In a double-quoted scalar the lexer (`src/lexer/quoted.rs`) drops the empty lines that follow an
escaped line break: `k: "a\` followed by a line break, an empty line, and `  b"` loads `ab`. YAML
1.2.2 [112] `s-double-escaped` is the escape, the break, then `l-empty(n,FLOW-IN)*`, and each
empty line is a line feed of the value.

Review path: Security-Hybrid

- [x] `k: "a\` + `\n\n  b"\n` loads `a\nb`, the same with two empty lines loads `a\n\nb`, and the
      same with an empty line of two blanks loads `a\nb`
- [x] `k: "a\` + `\n  b"\n` loads `ab`, and `k: "a\n\n  b"\n` without the escape loads `a\nb`, as
      before the task
- [x] The span of each scalar is the same as before the task
- [x] Through the server, hover on the value of the first input shows `a\nb`
      (`rlsp-yaml/tests/lsp_lifecycle/`)

### Task 11: A block scalar detects its indentation from its first non-empty line

The literal and the folded scanner (`src/lexer/block.rs`) each detect the content indentation
with a copy of the same code, which treats a line of blanks and a tab as empty and falls back to
the parent's indentation plus one when no line has content: `- >\n    \t\n` loads `   \t\n`, and
`- >+\n    \n  \n` is an error. YAML 1.2.2 §8.1.1.1 detects the indentation from the first
non-empty line, and [70] `l-empty` in block context is a line of indentation spaces only, so a
line that holds a tab is not empty; with no non-empty line, the content indentation is the
number of spaces of the longest line. Both scanners use one detection function.

Review path: Security-Hybrid

- [x] `- >\n    \t\n` and `- |\n    \t\n` load `\t\n`
- [x] `- >+\n    \n  \n` and `- |+\n    \n  \n` load `\n\n`
- [x] `- >\n    \t\n  x\n` is an error (the line of four spaces and a tab sets the indentation to
      four, and `x` stands outside the scalar)
- [x] The block scalar tests of `src/lexer/block.rs`, `tests/smoke/block_scalars.rs`, and
      `tests/smoke/folded_scalars.rs` pass with their assertions unchanged, except those whose
      result changes under the detection rule above; the review request names each such test
      and its new assertion
- [x] The literal and the folded scanner call the same function to detect the indentation

### Task 12: An anchor before a flow collection or quoted scalar loads on the `---` line

For an anchor on the `---` line the lexer (`src/lexer.rs`) searches the rest of the line for
`: ` to reject a block mapping there, and finds the `: ` inside `{a: 1}`: `--- &a {a: 1}\n` is
an error. YAML 1.2.2 [208] → [207] → [196] → [197] → [161] allows properties and flow content on
the marker line; a block mapping cannot start there ([200] needs a line break first). The anchor
branch decides with the rule the plain and flow branches of the same function use
(`is_implicit_key_line` after `skip_properties`).

Review path: Security-Hybrid

- [x] `--- &a {a: 1}\n`, `--- &a [a: 1]\n`, `--- &a !t {a: 1}\n`, `--- &a {a: *a}\n`, and
      `--- &a "x: y"\n` load one document whose root has the anchor `a`
- [x] `--- &anchor a: b\n` and `--- &a {a: 1}: v\n` stay errors
- [x] `--- "a": 1\n`, `--- 'a': 1\n`, and `--- !t a: b\n` load as before the task (see Decisions,
      "Marker line with a tag or a quoted key")
- [x] The anchor branch decides with `is_implicit_key_line` after `skip_properties`, and no
      separate search of the line for `: ` remains
- [x] `--- &a[x]: v\n`, `--- &a{a: 1}\n`, and `--- &a[x]\n` are errors (see Decisions, "Anchor
      glued to a flow collection on the marker line")

### Task 13: One rule decides what may start at a block mapping's column

Two pieces of `src/event_iter/step.rs` decide whether a node may start at the column of the open
block collection: an inline chain for plain scalars and `check_node_line_position` for lines
that start with `[`, `{`, `*`, `&`, or `!`. They differ in one case: after an explicit key's
`?`, the inline chain reports an error and `check_node_line_position` lets the line through. The
plain-scalar path calls `check_node_line_position`, and that one difference stays as a named
exception. Behavior is unchanged.

Review path: Security-Hybrid

- [x] The plain-scalar path holds no copy of the column rule
- [x] `plain_text_at_column_zero_under_a_collection_is_an_error` and its neighbours in
      `tests/smoke/scalars.rs`, and the stray-content and column rows of
      `tests/error_reporting.rs`, pass with their assertions unchanged
- [x] `?\n!!str\nb: 1\n` and `?\nx\n` give the results they give before the task
- [x] A differential run of the parser before and after the task over the yaml-test-suite inputs
      and the inputs of `tests/error_reporting.rs` shows the same events and errors, and the
      review request reports it

### Task 14: A value at its mapping's column is an error

This task runs after Task 13. While a block mapping waits for the value of a key, a node on the
next line at the mapping's own column is taken as that value: `a:\nw\n` loads `{a: w}`. YAML
1.2.2 [194] → [196] → [197] puts a value on a later line at more than the mapping's indentation
(`s-separate(n+1,c)`), and only a block sequence may stand at the mapping's column ([201]
`seq-space`).

Review path: Security-Hybrid

- [x] `a:\nw\n`, `a:\n"w"\n`, `a:\n'w'\n`, `a:\n[w]\n`, `a:\n{w: 1}\n`, `a:\n&x w\n`,
      `a:\n!t w\n`, `a:\n*x\n`, `a:\n|\n x\n`, `? a\n:\nw\n`, and `k:\n  a:\n  w\n` are errors at
      the node on the mapping's column
- [x] `a:\n- w\n`, `a:\n w\n`, `a:\nb: 1\n` (two keys), and `k:\n  a:\n   w\n` load as before the
      task
- [x] `?\n!!str\nb: 1\n` gives the result it gives before the task (see Non-Goals)
- [x] Tests whose input holds such a value by accident keep what they test with a corrected
      input (the value indented, or the builder `block_sequences_and_mappings_in_turn` of
      `rlsp-yaml/tests/formatter_keeps_data.rs` emitting valid YAML); tests that pin such an
      input as loading assert the error; the review request names each changed test
- [x] Through the server, `a:\nw\n` gets one syntax diagnostic at line 1

### Task 15: `-0` resolves to an integer in the JSON schema

`is_json_int` (`src/schema.rs`) follows the regular expression `0 | -? [1-9] [0-9]*`, which
YAML 1.2.2 §10.2.1.3 gives for the canonical form of an integer, so `-0` resolves to `!!float`
under `Schema::Json`. The tag resolution table of §10.2.2 matches integers with
`-? ( 0 | [1-9] [0-9]* )`, first match wins, and Example 10.8 lists `-0` among the integers.
`rlsp-yaml` resolves with the core schema only, where `-0` is an integer already.

Review path: Security-Hybrid

- [x] Under `Schema::Json`, `-0` resolves to `!!int`, and `-0.0`, `-0e0`, `+0`, `-00`, and `-`
      resolve as before the task
- [x] The tests of `src/schema.rs` and `tests/schema_resolution.rs` that pin `-0` as a float
      assert the integer
- [x] `docs/conformance/design-decisions.md` holds no "Spec Errata" entry that reads the
      canonical-form expression as the resolution rule
- [x] No statement in `docs/conformance/prose.md` or `docs/conformance/design-decisions.md` says
      that `-0` resolves to `!!float` under the JSON schema; the row of `prose.md` for the JSON
      integer says `!!int`, and its "Spec errata" subsection on `-0` is gone or states the
      reading of §10.2.2

### Task 16: The conformance docs name the remaining differences from libfyaml

The backlog entries this plan closes without a code change are inputs where the parser follows
the specification and libfyaml 1.0.0-rc2 does not, or where both now agree. A difference that
stays is recorded in `docs/conformance/design-decisions.md` under "Deviations from libfyaml"
(`rlsp-yaml-parser/CLAUDE.md`), and the tests and docs that still describe libfyaml 0.9.6
results that 1.0.0-rc2 no longer gives say what holds now.

Review path: Reviewer-only

- [x] "Deviations from libfyaml" has an entry, with the deciding production and one input, for
      each of: `{?}` and `[?]` rejected here ([126], [142]); `- \ta: 1` rejected here ([185]);
      `? \ta\n: \tb` loaded here ([185], [197]); `{ [a,\n b] : v }` loaded here ([148]);
      `k: [a\nb]` rejected here ([69]); `--- :` and `--- : a` rejected here ([200], [207]);
      `%TAG ! tag:x,` loaded here ([95], [39]). The entry of Task 25 covers `[a:[b]]` and
      `{a:[b]}`
- [x] Each entry says what was found in libfyaml's issue tracker for it, or that nothing was
- [x] A test pins each of these inputs with the verdict the entry gives, once
- [x] The entries for [208], [209], and [211] in `docs/conformance/bnf-§9.md` describe the
      behavior after Tasks 6, 7, and 8, with the deviations that stay (Decisions, "Kept
      deviations")
- [x] No test comment or doc of the crate states a libfyaml 0.9.6 result for an input on which
      1.0.0-rc2 differs; the review request lists the inputs checked

### Task 26: A `:` before a tab ends a plain scalar on a continuation line

The continuation reader of a plain scalar (`collect_plain_continuations`, `src/lexer/plain.rs`)
ends the scalar at a `:` that a space or the line end follows, with a test of its own. A `:`
before a tab passes that test, and the rest of the line is dropped: `a: b\n  c:\td\n` loads
`{a: "b c"}`. YAML 1.2.2 [130] takes a `:` into a plain scalar only before an `ns-plain-safe(c)`
character, so `c:` before a tab is a key, and the line is the error its form with a space is.
The reader calls `starts_with_value_indicator` (`src/event_iter/line_mapping.rs`), the one test
Task 19 gave the event iterator.

Review path: Security-Hybrid

- [x] `a: b\n  c:\td\n`, `a\n  c:\td\n`, `- a\n  b:\tc\n`, `a: b\n  c:\t\n`,
      `a: b\n  c:\t# x\n`, `a: b\n  c:\tx # y\n`, `a: b\n  c:\td\n  e\n`, `? a\n  c:\td\n`,
      `? a\n  c:\t\n`, and `a: w\n\tc:\td\n` are each the error, with message and position,
      that the input is with a space in place of the tab after the `:`
- [x] `a: b\n  c:\t"x\uFEFF"\n` is that error too, and no longer "invalid character U+FEFF in
      plain scalar"
- [x] `a: b\n  c:d\n` loads `{a: "b c:d"}` and `k: [a\n  c:\td]\n` gives the result it gives
      before the task
- [x] `src/lexer/plain.rs` holds no test of its own for a `:` as value indicator
- [x] `a: b\n  c:` and `a: b\n  c:\t`, which end the input after the `:`, are the error that
      their form with a space is
- [x] A continuation line whose scan stops before the end of the line is an error or loads with
      its whole text up to its comment: `a: b\n  c:\td\n`, `a: b\n  c: d\n`,
      `a: b\n  c:\t\n`, and `a: b\n  c:\uFEFF\n` are errors; `a: b\n  c #x\n` and
      `a: b\n  c\t#x\n` load `{a: "b c"}`, `a: b\n  c d:e\n` loads `{a: "b c d:e"}`, and
      `a: b\n  c d\t\n` loads `{a: "b c d"}`

### Task 27: A line that starts with a BOM ends a block scalar at the root

A block scalar ends at a line indented less than its content. At the root with content at
column 0 no line is indented less, and only a `---` or `...` marker line ends the scalar
(`is_document_marker_line`, `src/lexer/block.rs`). A line that starts with a BOM is then read
as text, and Task 9 made it an error: `--- |\na\n\uFEFF---\nb\n` reports "invalid character
U+FEFF in block scalar", where the indented form `k: |\n  a\n\uFEFF---\nb\n` loads two
documents. YAML 1.2.2 [27] keeps the BOM out of `nb-char`, so no block scalar line starts with
it, and [211] with [202] ends the open document at a BOM before `---`. The helper also names a
line that starts with a BOM, for both loops and for the indentation detection; what follows the
scalar is decided where it is decided for every other node (Task 8).

Review path: Security-Hybrid

- [x] `--- |\na\n\uFEFF---\nb\n`, `--- >\na\n\uFEFF---\nb\n`, `|\na\n\uFEFF---\nb\n`,
      `--- |\na\n\uFEFF# c\n---\nb\n`, `--- |\na\n\uFEFF\n---\nb\n`, and
      `--- |+\na\n\n\uFEFF---\nb\n` load two documents, the first with the scalar `a\n`
      (`a\n\n` for `|+`) and the second with `b`
- [x] `--- |\n\uFEFF---\nb\n` and `--- |\n   \n\uFEFF---\nb\n` load two documents, the first
      with an empty scalar, as `--- |\n   \n---\nb\n` does
- [x] `--- |\na\n\uFEFF--- |\nb\n\uFEFF---\nc\n` loads three documents
- [x] `--- |\na\n\uFEFFb\n`, `--- |\na\n\uFEFF...\n`, and `--- |\na\n\uFEFF%YAML 1.2\n---\nb\n`
      are the error "invalid character U+FEFF in document" at the BOM, as their forms with
      `k: |` and an indented `a` are
- [x] `--- |\na\n  \uFEFF---\nb\n` and the cases of `tests/conformance/bom_in_text.rs` give the
      results they give before the task
- [x] `--- |\na\n\uFEFF\uFEFF---\nb\n`, `--- >\na\n\uFEFFb\n`, and `--- |\na\n\uFEFF# c\n# c\nb\n`
      are the error "invalid character U+FEFF in document" at the first BOM
- [x] `|\n\uFEFF---\n` loads two documents with an empty scalar each, and
      `--- |\r\na\r\n\uFEFF---\r\nb\r\n` loads the documents `a\n` and `b`
- [x] No scalar of a document that a criterion above loads holds U+FEFF

### Task 28: A blank line with a tab is no empty line of a flow scalar

Between the lines of a double-quoted, single-quoted, or plain scalar, each of the three readers
(`collect_double_quoted_continuations` and the single-quoted reader in `src/lexer/quoted.rs`,
`collect_plain_continuations` in `src/lexer/plain.rs`) takes a line of spaces and tabs for an
empty line and leaves out its indentation check: `k: "a\n\t\n  b"\n` loads `a\nb`. YAML 1.2.2
[70] `l-empty(n,c)` is `s-line-prefix(n,c)` or `s-indent-less-than(n)` before the line break: a
line with too few spaces is empty only when it holds spaces alone. It is one cause in three
readers: only a line of spaces alone skips the check, and a white-space line that holds a tab
gets the indentation check its reader has for a text line. One predicate in `src/lines.rs`
names "spaces only"; the indentation detection of block scalars (Task 11) uses it too.

Review path: Security-Hybrid

- [x] `k: "a\n\t\n  b"\n`, `k: "a\` + `\n\t\n  b"\n` (an escaped line break before the tab
      line), and `k:\n  j: "a\n \t\n    b"\n` are the error "continuation line does not have enough
      indentation" at the tab line
- [x] `k:\n  j: 'a\n \t\n    b'\n` and `k:\n  j: 'a\n\t\n    b'\n` are that error at the tab line
- [x] `k:\n  j: a\n \t\n    b\n` and `k:\n  j: a\n\t\n    b\n` are an error: the scalar `a` ends
      before the tab line, and the line `    b` is content after a complete node
- [x] `k: "a\n \t\n  b"\n`, `k: "a\n  \t\n  b"\n`, `k:\n  j: "a\n   \t\n    b"\n`, `"a\n\t\nb"\n`,
      `k: "a\n\n  b"\n`, `k: "a\n \n  b"\n`, `k:\n  j: a\n\n    b\n`, `- a\n \t\n- b\n`, and
      `k:\n  j: a\n \t\n  l: b\n` load what they load before the task
- [x] `k: 'a\n\t\n  b'\n`, `k: a\n\t\n  b\n`, and `k: [a\n\t\n  b]\n` load what they load before
      the task (kept deviations and a Non-Goal, see Decisions)
- [x] The three readers and `detect_block_scalar_indent` test "spaces only" through one
      predicate
- [x] `docs/conformance/design-decisions.md` has an entry under "Deviations from libfyaml" for
      `k:\n  j: a\n \t\n    b\n`, which libfyaml 1.0.0-rc2 loads, in the form of the entries
      Task 16 wrote
- [x] With CRLF and CR line breaks the quoted forms are the same error at the tab line;
      `k:\n  j: "a\n\t` is that error, `k:\n  j: a\n\t` and `k:\n  j: a\n \t` load
      `{k: {j: a}}`, and in `k:\n  j: a\n\n  \n\t\n    b\n` the scalar `a` ends at its text
- [x] Each error criterion asserts line and column; a unit test pins the predicate on `""`,
      `"   "`, `" \t"`, `"\t"`, `"\t "`, and `" a"`

### Task 29: Both block scalar loops read their lines through one function

The literal and the folded loop of `src/lexer/block.rs` each hold a copy of the code that reads
the next line of the scalar: the error for a tab at the line start, the test that ends the
scalar, the split into text line, empty line, and end, the `nb-char` check with its position,
and consuming the line. They differ in how they append a line, and in two error branches that
Task 30 removes. Tasks 30 and 31 each change that code, so one function reads and classifies
the line and each loop keeps its appending; the two error branches stay in their loops as named
branches. Behavior is unchanged.

Review path: Security-Hybrid

- [x] The literal and the folded loop get each line of the scalar from one function, and
      neither holds a copy of the tab error, the end test, or the `nb-char` check
- [x] The block scalar tests of `src/lexer/block.rs`, `tests/smoke/block_scalars.rs`,
      `tests/smoke/folded_scalars.rs`, `tests/conformance/block_scalar_indent.rs`, and
      `tests/conformance/bom_in_text.rs` pass with their assertions unchanged
- [x] A differential run of the parser before and after the task over the yaml-test-suite inputs
      and the string literals of the five test files above shows the same events and errors,
      and the review request reports it
- [x] In the throughput benchmark (`cargo bench -p rlsp-yaml-parser --bench throughput`), run
      before and after the task, the medians of `throughput_style/rlsp/load/scalar_heavy` and
      `throughput_style/rlsp_events/parse_events/scalar_heavy` (the fixture with literal block
      scalars; no fixture holds a folded one) slow down by no more than two percentage points
      beyond the change of the libfyaml `scalar_heavy` median between the same two runs, and
      the review request reports the medians

### Task 30: A line of spaces past the content indentation is text of a block scalar

A line that holds only spaces, and more of them than the content indentation, is an error in
two places of `src/lexer/block.rs`: in a folded scalar after its first text line
(`>\n a\n   \n b\n`), and before the first text line also when the header gives the indentation
(`|2\n      \n  x\n`): "block scalar blank line has more indentation than the content". YAML
1.2.2 [171] and [177] make such a line a text line whose text is the spaces past the
indentation. Only §8.1.1.1 forbids something here: a leading empty line with more spaces than
the first non-empty line, when the indentation is detected. That rule moves into
`detect_block_scalar_indent`, which reads exactly those lines; both loops then take a line of
spaces past the indentation as text.

Review path: Security-Hybrid

- [x] `>\n a\n   \n b\n` and `>1\n a\n   \n b\n` load `a\n  \nb\n`, `- >\n  a\n    \n  b\n` loads
      `a\n  \nb\n`, `>\n a\n   \n` loads `a\n  \n`, and `>\n a\n   \n\n b\n` loads
      `a\n  \n\nb\n`
- [x] `|2\n      \n  x\n` and `>2\n      \n  x\n` load `    \nx\n`, and `|1\n   \n a\n` loads
      `  \na\n`
- [x] `|\n a\n   \n b\n` loads `a\n  \nb\n` as before the task
- [x] `|\n   \n a\n`, `>\n   \n a\n`, and the error cases of
      `tests/conformance/block_scalar_indent.rs` are the errors they are before the task, with
      message and position
- [x] Neither loop holds the check for a leading empty line with too many spaces
- [x] The error is at the first leading line with too many spaces (`- |\n  \n     \n  x\n`
      at line 3, `- |\n   \n     \n  x\n` at line 2); `- |\n     \nx\n` is the error it is
      before the task; `>2-\n      \n  x\n` loads `    \nx` and `>\n a\n   ` loads `a\n  \n`
- [x] Formatting `k: >\n  a\n    \n  b\n` with the formatter of `rlsp-yaml` keeps its value, as
      for its literal form; the review request reports it

### Task 31: A line of spaces and a tab below the content indentation ends a block scalar

A line with fewer spaces than the content indentation counts as an empty line of a block
scalar whenever the rest of it is white space, tabs included: `- |\n  a\n \t\n  b\n` loads
`a\n\nb\n`. YAML 1.2.2 [70] `l-empty(n,block-in)` is `s-indent(n)` or `s-indent-less-than(n)`
before the line break: spaces only. A line below the content indentation that holds anything
but spaces ends the scalar (`src/lexer/block.rs`, in the function Task 29 adds, with the
predicate Task 28 adds).

Review path: Security-Hybrid

- [x] `- |\n  a\n \t\n  b\n` and `- >\n  a\n \t\n  b\n` are an error: the scalar is `a\n`, and
      the line `  b` is content after a complete node
- [x] `- |+\n  a\n \t\n` loads `a\n` (before the task: `a\n\n`), and `- |\n  a\n \t\n` loads
      `a\n` as before the task
- [x] `- |\n  a\n \t\n- b\n` and `k: |\n  a\n \t\nl: b\n` load what they load before the task,
      pinned by a test that names the Decisions entry "White-space line after a block scalar"
- [x] `k:\n  - |\n \t\n     a\n` is an error (before the task it loads `\n  a\n`)
- [x] `- |\n  a\n \n  b\n` loads `a\n\nb\n`, `- |\n  a\n  \t\n  b\n` loads `a\n\t\nb\n`, and
      `- |\n  a\n\t\n  b\n` and `|\n a\n\t\n` are the tab errors they are before the task
- [x] The tab line keeps the nested collections after the scalar: `k:\n  j: |\n    a\n \t\n  l: b\n`,
      `k:\n  - |\n    a\n \t\n  - b\n`, `- - |\n    a\n \t\n  - b\n`, several tab lines with an
      empty line (`k: |\n  a\n \t\n \t\n\nl: b\n`) and CRLF breaks (`- |\n  a\n \t\r\n- b\r\n`)
      load what they load before the task
- [x] `- |\n  a\n \t` and `- |+\n  a\n \t` load `a\n`, and `- >+\n  a\n \t\n` loads `a\n`; a test
      checks that the scalar's span ends after its line `  a`
- [x] The review request reports a differential of `parse_events` over the yaml-test-suite and
      the block scalar test inputs: every change is an input with a white-space line with a tab
      below a block scalar's content indentation

### Task 32: A node property is separated from its content

After an anchor or a tag, the node's content needs white space or a line break before it (YAML
1.2.2 [161], [96]). Four places read a property (anchor and tag in `src/event_iter/step.rs`,
anchor and tag in `src/event_iter/flow.rs`), and each checks this in part or not at all: the
block tag branch rejects a list of characters, the flow tag branch checks verbatim tags only,
and the two anchor branches check nothing. So `&a{a: 1}`, `&a\x01[x]: v`, `!t"x"`, and
`!foo<bar val` load. One predicate in `src/event_iter/properties.rs` says whether the text
after a property token separates it from content: the text is empty, or starts with a space or
a tab; in a flow collection also when it starts with `,`, `]`, or `}`, which end an empty node.
All four branches and `property_glued_to_content` (Task 12) use it.

Review path: Security-Hybrid

- [x] `&a[x]\n`, `&a{a: 1}\n`, `k: &a[x]\n`, `- &a[x]\n`, `? &a[x]\n`, `!t &a[x]\n`,
      `[&a[x]]\n`, `{&a[x]: 1}\n`, `{&a{b: 1}: 2}\n`, `&a\x01[x]: v\n`,
      and `&a\x01 x\n` are the error "anchor must be separated from node content by
      whitespace" at the `&`
- [x] `!t"x"\n`, `k: !t"x"\n`, `- !t"x"\n`, `&a !t"x": v\n`, `--- !t"x": v\n`, `!!str"x"\n`,
      `!foo<bar val\n`, `!t|\n x\n`, `k: !t|\n x\n`, `k: !t>\n x\n`, `--- !t|\n x\n`,
      `!té\n`, `!é b\n`,
      `[!t"x"]\n`, `[!t[x]]\n`, and `[!t{a: 1}]\n` are the error "tag must be separated from node
      content by whitespace" at the `!`
- [x] `[!<x>]\n` and `[!<x>,b]\n`, errors before the task, load a sequence whose first entry is
      an empty scalar with the tag `x`
- [x] `&a"x"\n`, `&a'x'\n`, `k: &a|\n x\n`, `!t'x'\n`, `&a: v\n`, `!t: v\n`, `[&a]\n`, `[!t]\n`,
      `[&a,b]\n`, `[!t,b]\n`, `{&a}\n`, `{!t}\n`, `[!t ]\n`, `&a\n`, `!t\n`, `!<x>\n`, `!<x> a\n`,
      `k: !<x>\n`, `[&a: v]\n`, `{!t: v}\n`, and `[&a :v]\n` load what they load before the task
- [x] `!t[x]\n`, `!t{a: 1}\n`, `!<x>a\n`, `[!<x>a]\n`, `!<x>: v\n`, and `--- &a[x]\n` are
      the errors they are before the task, with message and position
- [x] The four property branches and `property_glued_to_content` decide the separation through
      one predicate
- [x] `tag_with_invalid_char_stops_at_boundary` (`tests/smoke/tags.rs`) is replaced by the row
      for `!foo<bar val\n` above
- [x] `docs/conformance/design-decisions.md` has an entry under "Deviations from libfyaml" for
      an anchor glued to a flow collection (`&a[x]`, `[&a[x]]`), which libfyaml 1.0.0-rc2
      loads, in the form of the entries Task 16 wrote
- [x] A property after multi-byte text (`\u{e9}: &a[x]`, `[\u{e9}, &a[x]]`) and an anchor before
      a byte order mark are the error at the property, with the column in code points; the
      errors of the task end the event stream and hold no character of the input
- [x] `[!<x>]`, `[!<x>,b]`, `{!<x>}` and `{!<x>,b}` give the events of the shorthand form,
      and the tagged empty node has the spans it has after a shorthand tag
- [x] `--- &a x\n` and `--- &a\n` load as before; `[&a\n[x]]\n` and `[!t\n x]\n` load
- [x] A proptest in `tests/robustness.rs` over text of property indicators, flow indicators,
      quotes, white space, line breaks, a control character, a letter outside ASCII and the
      byte order mark shows that `parse_events` and `load` end without a panic

## Decisions

- **Found bugs:** a pre-existing bug found while fixing a task of this plan becomes a new task of
  this plan when the specification decides it and it lies in what the parser accepts, rejects,
  or yields; every other one goes to `.ai/backlog.md`. A bug found while fixing an added task
  goes to the backlog.
- **Internal design:** the shape of each fix follows the design advisor's report; follows from
  the run rule that internal design follows the design advisor. That covers the three
  behavior-preserving refactors (Task 1, Task 13, the shared detection function of Task 11,
  and Task 29), each ahead of the fix that needs it. Replacing the lexer's synthetic rest lines
  with a cursor in the physical line was considered and left out: Tasks 1 and 2 fix the
  observed cases at a fraction of its cost.
- **Constructor of a rest line:** it takes the indent from its caller beside the text, the
  position, and the line break, because after the explicit `:` of an alias or flow key and after
  a quoted key the indent of the rest is not its column; with the indent derived from the
  position, Task 1 would have changed behavior. On a line after a BOM the two differ only
  through the bug Task 18 fixes.
- **BOM before an indented line:** Task 18 falls under "Found bugs". It makes an error of
  documents that load before it (a BOM before an indented first line whose later lines are
  indented less, such as `\uFEFF  a: 1\nb: 2\n`), and gives others another value
  (`\uFEFF  - a\n  - b\n`); each gets the result it has without the BOM.
- **Columns on a BOM line stay:** an error's column does not count the BOM, while `LineIndex`
  and the server's ranges count it as one code point, so a syntax diagnostic on such a line
  starts one column left of where a span-based range puts the same byte. The specification
  defines no columns; the choice is in `.ai/backlog.md` under Open decisions, and Task 18 does
  not change it.
- **Positions after a flow key:** Task 2 also moves the empty value and the empty block scalar
  after a flow collection used as a key, and the end-of-input errors inside a flow collection,
  to where their plain-key and root forms stand; they had the same cause, and the differential
  run of the task found them.
- **Review paths:** the open tasks carry a `Review path:` line since the team setup changed
  after Task 3. Every task that changes parser code is Security-Hybrid, the refactors
  among them (Task 13, the shared function of Task 11, and Task 29), because the parser reads
  untrusted input; Task 16 changes only docs and tests of existing behavior and is
  Reviewer-only. No task meets an escalation trigger of `risk-assessment.md`. The tasks
  committed before the change ran under the earlier setup and carry no line.
- **The specification decides, not libfyaml:** follows from the run rule for parser bugs. Under
  it these tasks make an error of documents that load before them: Task 7 (a BOM after a
  directive), Task 9 (a BOM in a comment, a block scalar line, or a plain continuation line;
  libfyaml loads all of them), Task 11 (`- >\n    \t\n  x\n`), Task 14 (a value at its
  mapping's column), Tasks 20 to 22 (see "Block collections on the line of a `:`"), and Task 25 (see "Adjacent values"). Task 10 and Task 11 change loaded values, and Task 15 the resolved type of
  `-0` under `Schema::Json`.
- **Second round of found bugs:** Tasks 26 to 32 fall under "Found bugs": their bugs come
  from the gates of the original Tasks 9 to 12. Task 27 repairs what Task 9 left: a root block scalar before a BOM line loaded with that line in its value before
  Task 9 and is an error since; [211] wants two documents. Task 29 is the behavior-preserving
  refactor the design report puts ahead of Tasks 30 and 31 (see "Internal design"). A bug
  found while fixing one of these tasks goes to the backlog.
- **What Tasks 26 to 32 change beyond their first inputs:** follows from "The specification
  decides". Documents that load before the task and are errors after it: Task 26 (a `:` and a
  tab on a continuation line of a plain scalar, also after `? a` and on a tab-led line);
  Task 28 (a tab-only or space-and-tab line with too little indentation between the lines of a
  quoted or plain scalar; libfyaml 1.0.0-rc2 loads the plain form); Task 31 (such a line
  between the lines of a block scalar); Task 32 (an anchor glued to a flow collection or to a
  control character, which libfyaml loads for the collection, and a tag glued to any character
  its scan stops at: `"`, `|`, `>`, `<`, a letter outside ASCII, and in a flow collection `[`
  and `{`; this reverses the reading the test `tag_with_invalid_char_stops_at_boundary` pinned).
  Another loaded value: Task 31 (`- |+\n  a\n \t\n` loads `a\n`). Errors that load: Task 27,
  Task 30, and in Task 32 a verbatim tag before the end of a flow entry (`[!<x>]`), which the
  shared predicate brings with it. Task 32 also decides `!é b`, which `.ai/backlog.md` lists
  under Open decisions beside `!t ? b`: [161] decides it, and libfyaml 1.0.0-rc2 rejects it
  too; the task's commit takes it out of that entry. Another message at the same position:
  Task 27 (a BOM line
  after a root block scalar that leads to no `---` says "in document").
- **Limits of Task 28:** the indentation check each reader has stays as it is, so the task does
  not touch the kept deviations: a single-quoted scalar accepts a continuation line at its
  parent's column, so `k: 'a\n\t\n  b'` keeps loading while the double-quoted form becomes an
  error; a tab-led continuation line of a plain scalar under a mapping at column 0 loads, so
  `k: a\n\t\n  b` keeps loading. A line inside a flow collection (`k: [a\n\t\n  b]`) belongs
  to the Non-Goal on flow line indentation.
- **White-space line after a block scalar:** once Task 31 ends the scalar before a line of
  spaces and a tab, that line stands between the scalar and the next entry
  (`- |\n  a\n \t\n- b\n`, `k: |\n  a\n \t\nl: b\n`). [167] `l-strip-empty` takes spaces only
  and [169] `l-trail-comments` needs a `#`, so the specification has no place for it there; at
  the end of the input it is an `l-comment` ([211]). The parser keeps skipping it as a blank
  line, as it does before the task and as libfyaml 1.0.0-rc2 does: an error would take every
  server feature from a file for a stray tab on a blank line. Follows from the run rule that
  a visible risk beyond the bug goes to the user; it goes to `.ai/backlog.md` under Open
  decisions.
- **Security gate demands on Task 26:** the Security Engineer's pre-implementation assessment
  demands two more criteria of the task: the input that ends right after the `:` or the tab,
  and a table showing that no continuation line loads with part of its text dropped. Both only
  tighten the task.
- **Security gate demands on Task 27:** the Security Engineer's pre-implementation assessment
  demands more inputs of the task: two BOMs before `---`, a folded scalar before a BOM and
  text, a BOM before comment lines and text, a bare document that ends after `---`, CRLF line
  breaks, and no U+FEFF in a loaded scalar. They only tighten the task.
- **Security gate demands on Task 28:** the Security Engineer's pre-implementation assessment
  demands more inputs of the task: CRLF and CR line breaks, a tab line at the end of the
  input, empty lines before the tab line, the position of each error, and a unit test of the
  predicate. They only tighten the task.
- **Security gate demands on Task 30:** the Security Engineer's pre-implementation assessment
  demands more inputs of the task: the first of several leading lines with too many spaces, a
  leading line before a line outside the scalar, a strip indicator, a last line without a line
  break, and a check that the formatter keeps the new folded values. They only tighten the
  task.
- **Security gate demands on Task 31:** the Security Engineer's pre-implementation assessment
  demands more inputs of the task: nested collections after the scalar, several tab lines,
  the end of the input without a line break, CRLF breaks, a folded keep scalar, the scalar's
  span, and a differential of the event stream. They only tighten the task.
- **Security gate demands on Task 32:** the Security Engineer's pre-implementation assessment
  demands more inputs of the task: properties after multi-byte text, an anchor before a byte
  order mark, the end of the event stream at each error, the events and spans of the
  verbatim-tag empty nodes, the `---` line, a line end after a property in a flow collection,
  and a proptest. They only tighten the task.
- **`!<x>: v` stays an error:** [161] with `e-scalar` makes a verbatim tag before the `:` of an
  empty key valid, and the parser and libfyaml 1.0.0-rc2 reject it. It was found while
  designing the added Task 32, so under "Found bugs" it goes to `.ai/backlog.md`.
- **`--- &a ? b` is left out:** it is the marker-line form of the root forms `!t ? b` and
  `&a ? b`, which "Block collections on the line of a `:`" keeps under Open decisions; it
  joins them there, and `--- !t ? b` with it; the commit of this revision moves its backlog
  line.
- **Flow line indentation is left out:** a closing `]` or `}`, or an item, at or below the column
  of the enclosing block key is forbidden by [197], [81], and [69], and the parser rejects it
  except after a quoted item that ends its line (`k: [\n  "a"\n]` loads). The form is widespread
  and other parsers load it, and a load error takes every feature of the server from the whole
  file. A separate plan after this one lets the parser report such a line and read on, with the
  strict error as the default for library users. Until then the gap stays, and so does the
  rejection of a tab at the start of a line in a flow collection at the document root
  (`[a,\n\tb]`), which [69] allows with n = 0: with that check dropped and the indentation not
  yet checked on every line, `k: [\n  "a"\n\t, b\n  ]` would load. Both are in `.ai/backlog.md`
  under Bugs.
- **Kept deviations:** these departures from YAML 1.2.2 stay, because each waits for the user's
  decision under "Open decisions" in `.ai/backlog.md` ("Parser conformance to the YAML spec and
  libfyaml"), and this plan takes the entries of its Bugs section. From the entries of this
  plan: the number of BOMs one document prefix may hold ([202], [211]: `# c\n\uFEFF\uFEFFk: v\n`
  loads, `\uFEFF\uFEFF\n---\nk\n` is an error); a property line at the column of an explicit
  key's `?` ([190], [200]: `?\n!!str\nb: 1\n`); a multi-line implicit key in a flow sequence
  ([153], [155]: `[ [a,\n b] : v ]` loads); the continuation lines of a quoted scalar ([124],
  [116], [69]: `a: 'x\n%y'` and `k: ['a\nb']` load). Open there before this plan: a
  non-printable character or a BOM in an implicit key ([1], [27], [34]: `\x07b: 2` and
  `  \uFEFFk: v` load); a continuation line that starts with a tab ([69]: `a: w\n\tx\n` loads
  `w x`); a pair in a flow sequence whose key runs over an empty line ([154]: `[a\n\n b: 1]`
  loads); and the tag tests that reject `!%20invalid` and `!t!%00` ([39]).
- **Block collections on the line of a `:`:** Tasks 19 to 22 fall under "Found bugs", from the
  review of Task 17, which made the tab forms of these inputs load as their blank forms do. They
  make errors of documents that load before them: a mapping entry or an explicit key on the
  line of a parent key's value (`a: [x] : 2`, `a: &x q: v`, `a: ? b`), a block collection on
  the `:` line of an alias or flow key (`[a]: - v`, `*a : k: v`), and a flow key whose `:` has
  no blank after it (`[x]:2`). Between Task 17 and these tasks, the tab forms load. The root
  forms `!t ? b` and `&a ? b`, and properties that stay on a flow key instead of its mapping
  (`&y\n[x]: v`), are other causes and stay under Open decisions.
- **Directive line and continuation-line keys:** Tasks 23 and 24 fall under "Found bugs", from
  the review of Task 17. Both make errors load and change the error that some inputs report
  which stay errors; no document that loads before them becomes an error. Task 24 leaves the
  kept deviation on multi-line implicit keys as it is ([153], [154], [155]): a key that really
  spans lines loads or fails as before, and a quoted key that ends its line before its `:`
  (`["a"\n : b]`) and properties on the line before their key (`[\n &x\n a : b]`) still load.
- **Adjacent values:** Task 25 falls under "Found bugs", from the review of Task 3. It takes the
  root form `[[x]:2]` with it, which the review of Task 22 found, because the design report
  shows one cause for both. On the user's decision of 2026-12-07 it also covers the alias key of
  a flow mapping (`{*a :b}`), which the design report for the task found and which "Found bugs"
  would send to the backlog: it is the other arm of the same test. Under "The specification
  decides" the task makes errors of documents that load before it, and libfyaml 1.0.0-rc2 loads
  them: a value glued to the `:` of a plain or alias key in a flow sequence, wherever the text
  of the pair is the rest of a line (after `x: `, `- `, `--- `, `? `, a property, or a quoted
  scalar on the line), and in a flow mapping after an alias key. For a flow collection as the
  key of a single pair, the glued form gets the whole of [155]: the key with its properties
  starts on the line of its `:`, unless a `?` introduces it. So `[ [a,\n b]:v ]` and
  `[&a\n [x]:2]` stay errors, and `[ [a,\n "b"]:v ]`, which loads before the task because a
  quoted scalar stands before the `]`, becomes one; libfyaml rejects all three. Follows from
  "The specification decides". The spaced forms (`[ [a,\n b] : v ]`, `[&a\n [x] : 2]`) and a
  quoted key that spans lines or has its properties on the line before it (`["a\n b":v]`,
  `[&a\n "q":v]`) load as before; they are kept deviations.
- **Marker line with a tag or a quoted key:** `--- "a": 1`, `--- 'a': 1`, and `--- !t a: b` load,
  though [207] with [200] puts no block mapping on the marker line. Task 12 leaves them: the
  user's decision on them is open in `.ai/backlog.md`, and Task 12 changes the anchor branch
  only.
- **Anchor glued to a flow collection on the marker line:** Task 12 rejects `--- &a[x]` and
  `--- &a{a: 1}` (gate demand of the security engineer's pre-implementation assessment on the
  running task): `is_implicit_key_line` ends a property at white space, the anchor scanner at the
  flow indicator, so `--- &a[x]: v` would pass as no key and open a block mapping. [161] wants a
  separation between properties and content. `--- &a[x]` loaded before the task; on a later line
  the glued form still loads (`.ai/backlog.md`). The same holds for every other character after
  the name that is no space or tab: `--- &a,b` and `--- &a]` stay errors and now carry the
  marker-line message. A tag after the anchor is held to the same rule (review finding):
  `--- &a !t"x": v` stays an error, and `--- &a !t"x"`, which loaded before the task, is an
  error now.
- **BOM in block scalars:** Task 9 rejects it though no earlier decision named block scalars;
  follows from the run rule that the specification decides, and from the decisions recorded in
  `docs/conformance/design-decisions.md` for comments ([75]) and plain scalars ([1]).
- **`-0`:** Task 15 reverses the "Spec Errata" entry of `docs/conformance/design-decisions.md`,
  which took the canonical-form expression of §10.2.1.3 for the resolution rule of §10.2.2.
- **Replaced tests:** an existing test that new table rows cover is removed instead of kept
  beside them — same input, same entry point, and everything it asserts is asserted by the rows.
  The review request names each removed test with its rows.
- **No bug:** these inputs of the backlog entries need no change, because the parser gives what
  the specification gives: `? ?\n    k\n`, `? ? a\n  : 1\n: v\n`, `&x\n!!str\n&x v\n`,
  `? ? a\n[x] :\n`, `%TAG ! tag:x#y` and `!t#c` ([39] holds `#`), `[!!null , b]`, `[&a , b]`,
  `[!t , b]`, `{ a: b: c }`, `{ ? a : b : c }`, `[ ? a, b: c ]`, `{ ? {a: b}, c: d }`,
  `a: 1\n? ?\n`, `- :\n  - x\n  ? ?`, `--- :`, `{?}`, and the over-long key of a single pair. The error position of a
  directive after `...` (`a: 1\n...\n%a\n` at line 4) follows every other error at the end of
  the input; the specification defines no positions.
- **Position of an empty document's root:** Task 6 moves the loaded root of a document without a
  node from 0..0 to the document's end, so its "Document N" symbol in the server moves from the
  start of the file to that document; follows from [208], which puts the empty node after the
  marker.
- **What moves with an empty document's root (Task 6):** everything the server reports at the
  root's span moves with it. Besides the "Document N" symbol, that is a schema diagnostic for
  the empty document (`a: 1\n---\n` with a schema that wants an object: "expected object, got
  null" moves from (0,0) to the empty document's end) and the position of a load error for it
  (the JSON schema's "plain scalar does not match any type pattern"). Follows from the decision
  on the position of an empty document's root; found by the Security Engineer at Task 6.
- **No completion on the `---` line of an empty document (Task 6):** with a schema, completion
  on the `---` line that starts a document without content gives no items. Before, it gave the
  missing keys of the document before it, because the empty root at 0..0 kept the server from
  seeing that line as a marker line (`locate_cursor` in
  `rlsp-yaml/src/completion/cursor_location.rs`, whose contract is no completion on a `---` or
  `...` line). Decided by the user on 2026-12-07 after the Reviewer found it at Task 6; the
  server code is unchanged.
- **Event trees the suite inherits (Task 6):** a yaml-test-suite entry without a `tree` field
  takes the field of the entry before it, like `yaml`. The test of Task 6 compares these cases
  too: 308 valid cases, of which 302 have a field of their own; before the task 296 of the 308
  match (294 of the 302).
- **A stream without a root node is a loader error (Task 6):** the loader reports "document
  without a root node" for an event stream whose document has no node event, also when the
  stream ends right after the document start. `parse_events` yields no such stream; demanded by
  the Security Engineer at Task 6.
- **No test consolidation task:** the duplicate parser tests that `.ai/backlog.md` lists under
  Tests stay there; this plan removes only tests its own rows replace.

## Non-Goals

- Under-indented lines of a flow collection, and a tab at the start of a line in a flow
  collection (separate plan after this one)
- A BOM before a `...` marker (`a\n\uFEFF...\n`), and a flow collection over 1024 characters as
  a block mapping key — Open decisions in `.ai/backlog.md`
- The kept deviations (see Decisions)
- Consolidating the parser's duplicate tests
- The selection-range, validator, schema, document-symbol, and formatter bugs of
  `.ai/backlog.md`

## Task Notes

- **Task 9:** The comment check covers the comment of a directive line too: `%YAML 1.2 # x\uFEFF\n---\nk\n`
  is the error of the task at the BOM
- **Task 13:** At the baseline the two pieces differ in three cases, not one, and the task keeps
  all three as named exceptions of the one rule, so that no event and no error changes: for a
  scalar line the error of the sequence and mapping column sits at the start of the line
  (`- - a\n  b\n`: column 0; `- - a\n  [b]\n`: column 2); after a complete explicit key a scalar
  line gives "invalid content after explicit key: expected ':' or a mapping key" where a node
  line gives the mapping-column message (`? a\nb\n`, `? a\n[b]\n`); and after a bare `?` a
  scalar line at the column is an error where a node line is the key's content (`?\nx\n`,
  `?\n[x]\n`). Whether these should be one behavior is an open decision in `.ai/backlog.md`.
- **Task 25:** The check that the key starts on the line of its `:` belongs to the single pair
  of a flow sequence only: `{ [a,\n b]:v }\n`, `x: { [a,\n b]:v }\n`, `[{ [a,\n b]:v }]\n`,
  and `{&a\n [x]:2}\n` load before the task and keep loading ([148] has no single-line rule).
  The `?` exception covers properties and a key on the next line: `[?\n [a,\n b]:v]\n` and
  `[? &a\n [x]:2]\n` load after the task, as in libfyaml 1.0.0-rc2. The feature-log sentence
  on the multi-line key names its scope: the key of a single pair in a flow sequence, without
  `?`, that starts on an earlier line than its `:`.
