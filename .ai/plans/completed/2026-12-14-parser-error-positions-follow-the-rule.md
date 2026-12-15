**Repository:** root
**Status:** Completed (2026-12-15)
**Created:** 2026-12-14

## Goal

A user of `rlsp-yaml-parser` and a user of the editor must
find a parse error at the place where the text is wrong. Make
the parser's error sites name their positions by one written
rule, with the exceptions the Decisions name, write that rule
into the parser's documents, count a byte order mark in an
error's column, and take positions out of the message texts a
user of the editor reads.

## Context

- **The rule on error positions.** An error names one point.
  1. The error stands at the first character that must not be
     there.
  2. Where a construct is wrong as a whole, the error stands at
     its start. This holds for a construct that is over a
     length limit and for an escape in a double-quoted scalar.
  3. Where something is missing, the error stands at the place
     where the missing part belongs: inside a line at that
     place, up to the end of the input at the end of the input.
  4. No message names a position; the position stands in the
     field of the error.
- **Positions in this plan** are written `line:column`, the
  line counted from 1 and the column from 0, in code points.
- **The plan of the report channel** is a later plan that lets
  the parser report some violations and read on, and that
  changes the public API of its errors; `.ai/backlog.md` holds
  its items.
- **Specifications.** YAML 1.2.2
  (https://yaml.org/spec/1.2.2/) defines which streams are
  ill-formed and asks only for "a mechanism for reporting such
  errors" (§3.3.1); it defines no position and no message. The
  Language Server Protocol 3.17
  (https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/)
  defines `Diagnostic.range` as "the range at which the message
  applies" and does not say what it covers. No task changes
  which inputs are errors; each task names the productions of
  the inputs it uses where a test must know that an input is
  valid or not.
- **Where errors come from.** Every parser error is built by
  `Error::syntax` or `Error::invalid_character`
  (`rlsp-yaml-parser/src/error.rs`) at one of about 165 sites
  in `src/lexer.rs`, `src/lexer/` and `src/event_iter/`, and
  leaves the event stream at one place, `EventIter::next`
  (`src/event_iter/base.rs`). The loader passes its position on
  unchanged. `rlsp-yaml/src/parser.rs` turns the position into
  a diagnostic that runs from the error's point to the end of
  its line (`error_range`).
- Another session prepares a change that gives each comment
  its span in the AST. It will change
  `rlsp-yaml-parser/src/loader.rs`, the AST node types and
  `rlsp-yaml/src/editing/formatter/**`. No task of this plan
  edits those files.
- A task that moves an error updates, in the same commit, each
  test in both crates that asserts the old position or text,
  the entry of `rlsp-yaml-parser/docs/feature-log.md` that
  describes the error (or adds one), and every other document
  or comment that names the old position.
- The plan closes these items of `.ai/backlog.md`; the lead
  removes each in the commit of the task that closes it: the
  error for a scalar line at the column of an open collection
  and the message after `? a` (Task 8); the key whose `:`
  comment is in error (Task 8); the columns on a line after a
  byte order mark (Task 2); the rule on error positions and
  the rule on the events before an error, in the list of
  rules no project document holds (Tasks 2 and 8); the doc
  comment of `ColumnLine::Scalar` and the head of
  `tests/conformance/collection_column.rs` (Task 8; that
  item's note on `docs/architecture.md` stays in the backlog).
- Risk categories: parsing of untrusted input (Tasks 2 and 4
  to 9), a position computed from the text of an untrusted
  document (Task 2), a diagnostic text built from an error of
  an untrusted document (Task 3).
- Every task's criteria include: `cargo fmt --check`,
  `cargo clippy --all-targets`, `cargo build` and `cargo test`
  pass.

## Steps

- [x] Take the inventory of the error sites and consult the design advisor
- [x] Put the open cases to the user
- [x] Task 1: one shared check for the position of an error
- [x] Task 2: line and column from the byte offset; the rule in the documents
- [x] Task 3: diagnostic texts of the server without a position
- [x] Task 4: errors in quoted scalars
- [x] Task 5: errors in block scalars and after a scalar
- [x] Task 6: errors in directives
- [x] Task 7: errors in tags and anchors
- [x] Task 8: errors in block structure
- [x] Task 9: errors in flow collections
- [x] Task 10: close the list of deviating sites

## Tasks

### Task 1: One shared check for the position of an error

Tests in `rlsp-yaml-parser/tests/` compute the expected
position of an error in several copies: `line_and_column` and
`assert_error_at_last` in `tests/robustness.rs` count code
points and know `\r`; `position_at` in
`tests/tree_support/mod.rs` counts bytes and knows only `\n`.
The tasks after this one write position tests for many sites;
they need one check that names the character in the text and
counts on its own, without the parser's `LineIndex`. This task
changes tests only.

Review path: Reviewer-only

- [x] One helper in the shared test support of
      `rlsp-yaml-parser/tests/` checks that an input's first
      error stands at a character the test names in the text,
      or at the end of the input, and compares byte offset,
      line and column; it counts code points, treats `\n`,
      `\r\n` and a lone `\r` as line breaks, and counts a byte
      order mark as one column
- [x] `robustness.rs` and `tree_support/mod.rs` use this one
      counting; no other helper function in
      `rlsp-yaml-parser/tests/` computes a line and column
      from a text
- [x] A test runs every yaml-test-suite case and every
      generated input set of `tests/robustness.rs`, and for
      each input that ends in an error it compares the error's
      line and column with the ones the helper counts at the
      error's byte offset; it exempts one condition, an input
      with a byte order mark before the error on the error's
      line, and every other input matches
- [x] No file under `rlsp-yaml-parser/src/` or `rlsp-yaml/`
      changes; the tests that used the replaced helpers pass
      with their assertions unchanged

### Task 2: Take an error's line and column from its byte offset, and write the rule down

An error on a line after a byte order mark reports a column
one short: `"\u{FEFF}k: \x07"` gives 1:3, the byte lies at
1:4. The column of an error must count the mark. The parser
computes line and column of every error from its byte offset
at the one place where errors leave the event stream, with the
counting event spans already use (`LineIndex`,
`rlsp-yaml-parser/src/pos.rs`); the columns the parser uses
internally stay as they are. The same task writes the rule
into the documents, because every later task is reviewed
against it.

Review path: Security-Hybrid

- [x] For every error the parser returns, line and column are
      the ones of its byte offset in the text, a byte order
      mark counted as one column: `"\u{FEFF}k: \x07"` 1:4,
      `"\u{FEFF}- [a, \x01]"` 1:7, `"# c\n\u{FEFF}a: @x"` 2:4,
      `"\u{FEFF}\u{FEFF}a"` 1:1
- [x] The test of Task 1 over the yaml-test-suite and the
      robustness inputs has no exemption left: line and column
      match for every input
- [x] No input without a byte order mark before the error on
      the error's line changes its error position: every test
      that asserts a position passes with its assertion
      unchanged, except the tests on a line after a byte order
      mark; `tests/conformance/bom_prefix.rs` asserts one
      column more on the mark's line and the same position on
      every other line
- [x] The event stream of every input that loads is unchanged:
      the conformance tests of `rlsp-yaml-parser` pass with
      their expected events unchanged
- [x] In `rlsp-yaml`, the syntax diagnostic on a line after a
      byte order mark starts at the column a span-based range
      gives for the same byte, and `"\u{FEFF}a: [x"` has the
      empty range at the end of the input; the comment of
      `error_range` no longer says that the column does not
      count the mark
- [x] `rlsp-yaml-parser/docs/conformance/prose.md` states the
      four rules of Context in place of the section
      "Position-precision design contract", and lists the
      error sites that do not follow them yet, grouped as
      Tasks 4 to 9 are, and the kept deviations the Decisions
      name; the doc comment of `Pos` says that an error's
      column counts a byte order mark, and
      `docs/architecture.md` says where an error's line and
      column are computed and that the column counts the mark
- [x] `rlsp-yaml-parser/docs/feature-log.md` has an entry on
      the rule and on the column after a byte order mark

### Task 3: Show the server's diagnostic texts without a position

For a load error that is not a parse error (nesting depth,
anchor count, alias expansion, circular alias, undefined
alias, unresolved scalar) the server uses the library's
`Display` text as the diagnostic message. That text holds the
position as a debug dump: `nesting depth limit exceeded at
Pos { byte_offset: 2, line: 1, column: 2 } (max: 2)`. The
editor shows the place from the diagnostic's range; the dump
counts differently than the editor and repeats it.

Review path: Security-Hybrid

- [x] The diagnostic message of each of these six errors says
      what is wrong and the limit or name the library's text
      gives, and holds no position: for nesting depth
      `nesting depth limit exceeded (max: 2)`
- [x] The range and the code of these diagnostics are
      unchanged; the tests on them pass with those assertions
      unchanged
- [x] No file of `rlsp-yaml-parser` changes; the library's
      `Display` texts stay as they are
- [x] A reader of `rlsp-yaml/docs/feature-log.md` learns that
      the diagnostic text of a load error names no position
      and that the editor shows the place

### Task 4: Errors in quoted scalars follow the rule

`rlsp-yaml-parser/src/lexer/quoted.rs`. An unterminated
single-quoted scalar reports its opening quote, a
double-quoted one the end of the input. A continuation line
with too little indentation reports the start of the line.
The length limit reports the first character after the quote,
the start of a continuation line, the start of the line after
the scalar or the backslash of an escape, by site. YAML 1.2.2
§5.7 (escaped characters), §7.3.1 and §7.3.2 (double- and
single-quoted style) say which of the inputs below are errors.

Review path: Security-Hybrid

- [x] An unterminated single-quoted scalar is an error at the
      end of the input, like a double-quoted one: `a: 'x\n`
      2:0, `a: 'x` 1:5
- [x] A continuation line with too little indentation is an
      error at its first character that is not a blank, for
      both quote styles: `k:\n  a: 'x\n y'\n` 3:1,
      `k:\n  a: "x\n  y"\n` 3:2
- [x] A quoted scalar over the length limit is an error at its
      opening quote, for both quote styles, on one line and
      over several lines, and where an escape crosses the
      limit
- [x] An invalid escape, an escape that gives a non-printable
      character and an escape that gives a bidirectional
      control character stay errors at the backslash; a test
      pins each and names the Decisions entry
- [x] The errors of this file the rule already fits keep their
      positions: the tests on them pass with their assertions
      unchanged
- [x] The rows of these sites are gone from the list in
      `prose.md`

### Task 5: Errors in block scalars and after a scalar follow the rule

`rlsp-yaml-parser/src/lexer/block.rs`,
`src/event_iter/base.rs` and the quoted-key path of
`src/event_iter/block/mapping.rs`. Content after a block
scalar indicator and content after a closing quote report the
blank before the content. A blank line in a block scalar that
is indented more than the content reports the start of the
line. YAML 1.2.2 §8.1.1 (block scalar headers, with §8.1.1.1
on leading empty lines), §6.6 (comments) and §7.3 (flow
scalar styles) say which of the inputs below are errors.

Review path: Security-Hybrid

- [x] Content after a block scalar indicator is an error at
      the first character of the content: `a: | x` 1:5,
      `--- | x` 1:6
- [x] Content after a quoted scalar is an error at the first
      character of the content, as a value and as a key:
      `"a" b` 1:4, `a: "x"  y` 1:8, `'k' x: v` 1:4; `"a"b`
      stays at 1:3
- [x] A blank line of a block scalar that is indented more
      than the content is an error at the first blank beyond
      the content's indentation: `- |\n    \n  x\n` 2:2
- [x] A comment over the length limit stays an error at its
      `#`, and the errors of `src/lexer/plain.rs` and
      `src/lexer/comment.rs` for a character that must not be
      there stay at that character; the tests on them pass
      unchanged
- [x] The rows of these sites are gone from the list in
      `prose.md`

### Task 6: Errors in directives follow the rule

`rlsp-yaml-parser/src/event_iter/directives.rs`. Most errors
of a directive line report its `%`, also where one character
or one parameter is wrong or missing. One message names a
byte offset. YAML 1.2.2 §6.8.1 (`%YAML`), §6.8.2 (`%TAG`) and
§9.1.5 (directives documents) say which of the inputs below
are errors.

Review path: Security-Hybrid

- [x] A non-printable character in a directive's name or
      parameter is an error at that character:
      `%YA\x01ML 1.2` 1:3, `%FOO b\x01r` 1:6,
      `%YAML 1.\x012` 1:8, `%TAG !e! tag:x\x01y` 1:14
- [x] Content after the last parameter is an error at its
      first character: `%YAML 1.2 foo` 1:10,
      `%TAG !e! tag:x foo` 1:15
- [x] A malformed handle is an error at the handle's first
      character, and a character a prefix must not hold at
      that character: `%TAG e! tag:x` 1:5,
      `%TAG !e! tag:x{y` 1:14; the message of the second names
      no byte offset
- [x] A missing part is an error where it belongs: `%YAML 12`
      at 1:8 (the end of the version, where the `.` is
      missing), `%TAG !e!` at 1:8 and `%TAG !e! ` at 1:9 (where
      the prefix belongs)
- [x] A handle or a prefix over its length limit is an error
      at the first character of that handle or prefix
- [x] A wrong character in or after the version of `%YAML` is
      an error at that character: `%YAML 1.2x` 1:9,
      `%YAML 1x.2` 1:7, `%YAML 1.2.3` 1:9, `%YAML 1.2#c` 1:9,
      `%YAML 1.x` 1:8, `%YAML x.2` 1:6; a version number too
      large for its type stays an error at its first digit
- [x] The error for directives without `---` keeps its
      positions: the start of the line where the `---` is
      missing (`%YAML 1.2\n\n  a: b\n` 3:0), the `...` line,
      and the end of the input
- [x] The errors for a duplicate directive, for the count of
      directives and for an unsupported version keep their
      positions; the tests on them pass unchanged
- [x] The rows of these sites are gone from the list in
      `prose.md`

### Task 7: Errors in tags and anchors follow the rule

`rlsp-yaml-parser/src/event_iter/properties.rs` and the
messages of `src/event_iter/directive_scope.rs`. Errors in a
tag report its `!`, also where one character is wrong or the
end is missing. Five messages name a byte offset; in a
resolved tag that offset counts in the resolved tag, not in
the source. YAML 1.2.2 §6.9.1 (node tags), §6.9.2 (node
anchors) and §7.1 (alias nodes) say which of the inputs below
are errors.

Review path: Security-Hybrid

- [x] A wrong character in a verbatim tag is an error at that
      character: `a: !<fo%zz> x` 1:7, `a: !<fo o> x` 1:7,
      `a: !<$x> x` 1:5
- [x] A missing part is an error where it belongs:
      `a: !<foo` 1:8, `!<>` at the `>`, `a: !! x` 1:5,
      `a: !e! x` 1:6, `a: & x` 1:4, `a: *` 1:4
- [x] A tag over its length limit stays an error at its `!`;
      an anchor name over its length limit is an error at its
      `&` or `*`
- [x] No message of `properties.rs` or `directive_scope.rs`
      names a byte offset; the errors of `directive_scope.rs`
      keep their positions
- [x] The rows of these sites are gone from the list in
      `prose.md`

### Task 8: Errors in block structure follow the rule

`rlsp-yaml-parser/src/event_iter/step.rs`,
`src/event_iter/block/sequence.rs`,
`src/event_iter/block/mapping.rs` and the marker lines of
`src/lexer.rs`. Several errors report the
start of the line where the wrong text stands further right.
After a complete explicit key, a wrong line gets one of two
messages by its first character. A key before an error in its
value's line is missing from the events. On the line of a
`---`, content after a complete node reports the start of that
node. YAML 1.2.2 §6.1 (tabs in indentation), §8.2.1 and §8.2.2
(block sequences and mappings), §9.1.3 (bare documents) and
§9.1.4 (explicit documents) say which of the inputs below are
errors.

Review path: Security-Hybrid

- [x] A wrong line at the column of an open block sequence or
      mapping is an error at its first character that is not a
      blank, whatever it starts with: `- - a\n  b\n` 2:2,
      `x:\n  - a\n  b\n` 3:2, `x:\n  a: 1\n  b\n` 3:2,
      `x:\n  ?\n  b\n` 3:2
- [x] After a complete explicit key, a wrong line at the
      mapping's column has the message "invalid content after
      explicit key: expected ':' or a mapping key", whatever it
      starts with: `? a\nb\n`, `? a\n[b]\n`, `? a\n*b\n`
- [x] A tab in indentation after spaces or after an indicator
      is an error at the tab: `a:\n  \t- b\n` 2:2, `-\t- a` 1:1,
      `- a\n-  \t- b` 2:3, `? a\n:\t- b\n` 2:1, `?\t- a` 1:1,
      `a:\n  ?  \tb: c` 2:5
- [x] Content after the root node and a closing bracket outside
      a flow collection are errors at their first character:
      `"a"\n  b\n` 2:2, `a:\n  ]\n` 2:2
- [x] A property glued to its content is an error at the first
      character after the property: `a: !t"x"` 1:5,
      `a: &a[x]` 1:5, `- &a\u{FEFF}x` 1:4, `--- &a[x]: v` 1:6
- [x] Content after a complete node on the line of a `---` is
      an error at that content, as on any other line:
      `--- *a b` 1:7, `--- [x] [y]` 1:8
- [x] An implicit block key over 1024 characters is an error at
      the first character of the key
- [x] The key's event stands before the error for
      `k : # \x07`, `k: # \x07`, `"q" : # \x07` and `a: b: c`;
      `rlsp-yaml-parser/docs/conformance/prose.md` states the
      rule that what is complete before an error stands in the
      events before it
- [x] Every comment in `src/event_iter/step.rs` and in
      `tests/conformance/collection_column.rs` that compares a
      scalar line with another line at a collection's column
      describes only the one difference that remains, the line
      after a bare `?`, and names no open decision on position
      or message
- [x] The errors of these files the rule already fits keep
      their positions, among them the alias with a property at
      its `*`, the second tag or anchor at the second, the
      block collection on the line of a `:` at the start of
      the value, and the nesting depth at the entry over the
      limit; the tests on them pass unchanged
- [x] The rows of these sites are gone from the list in
      `prose.md`

### Task 9: Errors in flow collections follow the rule

`rlsp-yaml-parser/src/event_iter/flow.rs`. A continuation line
with too little indentation reports the start of the line, a
property glued to its content the property, and the length
limits the `:` of the key or the start of a continuation line.
YAML 1.2.2 §7.4 (flow collections) says which of the inputs
below are errors.

Review path: Security-Hybrid

- [x] A continuation line of a flow collection with too little
      indentation is an error at its first character that is
      not a blank: `k:\n  x: [a,\n  b]\n` 3:2
- [x] A property glued to its content is an error at the first
      character after the property: `[!t"x"]` 1:3,
      `[&a[x]]` 1:3
- [x] An implicit flow key over 1024 characters is an error at
      the first character of the key, and a plain scalar over
      the length limit that spans several lines at its first
      character
- [x] The errors of this file the rule already fits keep their
      positions, among them the unterminated flow collection at
      the end of the input, the missing comma, the `?` after a
      property and the nesting depth at the bracket over the
      limit; the two checks on a key over several lines keep
      their positions; the tests on them pass unchanged
- [x] The rows of these sites are gone from the list in
      `prose.md`

### Task 10: Close the list of deviating sites

After Tasks 4 to 9 the documents must say what holds, not what
is planned.

Review path: Reviewer-only

- [x] The list of sites that do not follow the rule in
      `prose.md` holds only the kept deviations the Decisions
      name, each with the reason it stays
- [x] No document under `rlsp-yaml-parser/docs/conformance/`
      lists the findings on imprecise error positions as open
      or unfixed, in its tables, its tallies or its prose
- [x] No document of `rlsp-yaml-parser/docs/` names a position
      for an error that the parser does not report

## Decisions

- **Line and column of an error come from its byte offset, at
  the one exit of the event stream.** The parser uses
  `Pos.column` also as the indentation of the rest of a line
  and does not count a byte order mark there; counting it
  there could change how valid documents parse.
- **Three deviations from the rule stay**, because two other
  decided items of `.ai/backlog.md` rewrite the checks that
  raise them: the two errors on a key over several lines in a
  flow collection (the item on a multi-line implicit key in a
  flow sequence), and the position of an error in a resolved
  tag (the item on tags with percent-encoding). The documents
  list them as kept.
- **The error for directives without `---` stays at the start
  of the line where the `---` is missing**, also where that
  line is indented: the `---` belongs there (rule 3).
- **A version number of `%YAML` that is too large for its type
  is an error at its first digit**: the number is wrong as a
  whole, like a construct over a length limit.
- **The key's event before an error is part of this plan**
  though it changes events and not a position: the error sites
  are the ones Task 8 changes, and the rule is decided. The
  task writes the rule into the documents.
- **A shared test check comes first, as its own task.** The
  later tasks write many position tests, and one of today's
  helpers counts bytes.
- **A construct over a length limit is an error at its
  start**, not at the first character over the limit: the
  construct is wrong as a whole. For the nesting depth and the
  count of directives the construct is the collection or the
  directive that goes over the limit, so these stay where they
  are. For a `%TAG` handle or prefix it is that handle or
  prefix. Follows from the user's decision on length limits.
- **An escape counts as a whole**: an invalid escape stays an
  error at its backslash, though the backslash itself may
  stand there.
- **A continuation line with too little indentation is an
  error at its first character that is not a blank**, like a
  wrong line at the column of an open collection.
- **Something missing inside a line is an error where the
  missing part belongs**, not at the start of the construct:
  it is the place the reader must edit.
- **An unterminated single-quoted scalar is an error at the
  end of the input.** Follows from rule 3; double-quoted
  scalars and flow collections report it there today.
- **A property glued to its content is an error at the first
  character after the property.** Follows from rule 1 and from
  the decision that `- &a` before a byte order mark names the
  mark's place.
- **An alias with a property stays an error at the `*`, a
  second tag, anchor or directive at the second one, a block
  collection on the line of a `:` or `---` at the start of the
  value, and a `?` after a property at the `?`.** Each fits
  rule 1 as it is; the first follows the feature-log entry "An
  Anchor Before an Alias Is an Error at the Alias", the third
  the feature-log entries on that error.
- **`a: b: c` gets its key's event before the error** like the
  decided case of a key whose comment is in error. Follows
  from the decision that what is complete before an error
  stands in the events before it.
- **An error names one point; its end comes with the plan of
  the report channel.** `.ai/backlog.md` holds the decision:
  start and end where the site knows the wrong text, a point
  where something is missing. Until then the server underlines
  from the point to the end of the line.
- **The diagnostic text in the editor and the parser's
  messages name no position; the library's `Display` texts
  keep it.** A user of the library has no editor that shows
  the place.

## Non-Goals

- An end of the error's range, and a readable position in the
  library's `Display` texts (plan of the report channel;
  `.ai/backlog.md`)
- The two errors on a key over several lines in a flow
  collection, and the position of an error in a resolved tag:
  two other decided items of `.ai/backlog.md` rewrite these
  checks
- One way to build a `Pos`, and taking the indentation of the
  rest of a line from somewhere else than `Pos.column`
- Merging the duplicate tests `.ai/backlog.md` lists for the
  files this plan adds tests to
- A position for the loader's `UnexpectedEndOfStream`
- Which inputs are errors
