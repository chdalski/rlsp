**Repository:** root
**Status:** Completed (2026-12-28)
**Created:** 2026-12-23

# YAML 1.1 hints on keys follow the schema

## Goal

`rlsp-yaml` warns about `on:` in a GitHub workflow although
the workflow schema prescribes that key (GitHub issue 125).
After this plan a key the document's schema names gets no
YAML 1.1 hint unless a setting asks for it, every hint on a
key brings a quick fix, a key is checked against
`propertyNames` as the document's mode reads it, an alias
in it as the node it refers to, and
a scalar carries one diagnostic about its YAML 1.1 reading,
not two or three. The points the issue's reporter ran into are closed
too: the README shows Neovim users both ways to pass
settings, the server tells a client its name and version,
and CI runs the release-only stack tests.

## Context

- All paths are under `rlsp-yaml/` unless they start at the
  repository root. The rules that settle the behavior are
  "The Type of a Scalar", "What the Server Answers" and
  "Diagnostics" in `rlsp-yaml/AGENTS.md`; the decision
  record is `docs/feature-log.md`.
- **Hint** — a diagnostic with the code `yaml11Boolean`,
  `yaml11Octal` or `yaml11Number`, from
  `src/validation/validators/yaml11_compat.rs`; given in
  mode 1.2 only. **Explained error** — `schemaUnquotedString`,
  `schemaYaml11BooleanType` or `schemaYaml11NumberType`
  from `src/schema_validation/`, which stands in place of
  an ordinary type error and brings a quick fix. **Schema
  warning** — `schemaYaml11Boolean`, on a scalar at a place
  where the schema wants a string. **Named key** — a key
  the schema names at its place: completion would offer it
  there, that is, the schema resolved for the mapping lists
  it in `properties`, directly or through `$ref`, `allOf`,
  `anyOf`, `oneOf`, with a schema other than `false`.
  **Mode** — as "The Type of a Scalar" defines it.
  **Version diagnostic** — a hint, an explained error or a
  schema warning. **Embedded content** — the YAML in a
  string whose schema has `contentSchema`, which schema
  validation loads and validates
  (`src/schema_validation/scalar_constraints.rs`).
- The server computes the diagnostics of a document in
  `Backend::validate_and_publish` (`src/server.rs`): the
  validators, then `run_schema_validation`, then a filter
  that drops what a comment suppresses. Quick fixes are in
  `src/editing/code_actions/`; a fix that rewrites a key
  shares the key lookup and the collision check of
  `mapping_key.rs` (`find_scalar`, `may_be_the_same_key`,
  `is_merged_into_another`,
  `may_lie_in_a_key_through_an_alias`), which the fix of
  `largeIntegerKey` (`large_integer_key.rs`) uses in full.
- Specifications:
  - YAML 1.2.2, section 3.2.1.3 (equality of keys, which
    the collision check of a key fix rests on), section 7.1
    (what an alias refers to), sections
    3.3.2 and 10.3.2, and the YAML 1.1
    type pages `bool`, `int`, `float`
    (`https://yaml.org/type/`): none tells keys from values
    when a plain scalar is resolved, so the user decides
    (rules 4 and 5 of "What the Server Answers").
  - JSON Schema, the draft a schema declares (Draft-07
    without one): `properties`, `propertyNames`, `anyOf`,
    `oneOf`, `not`, `if`, `contains`. 2020-12 core,
    section 8.2.3.1: "other keywords can appear alongside
    of "$ref" in the same schema object" (fetched
    2026-12-23). Its sentence on `propertyNames`,
    "the property name that the schema is testing will
    always be a string" (2020-12 core, section 10.3.2.4;
    draft-handrews-json-schema-validation-01, section
    6.5.8; fetched 2026-12-23), describes JSON and does not
    say what a YAML key that is a number is.
  - Language Server Protocol 3.17: `InitializeResult`
    (`serverInfo`); `InitializeParams.initializationOptions`
    and `workspace/didChangeConfiguration`;
    `CodeAction.disabled` with the client capability
    `textDocument.codeAction.disabledSupport`. A client
    that did not announce the capability gets no disabled
    fix (the `code_action` handler in `src/server.rs`
    filters them, rule 2 of "What the Server Answers").
- Reference tool: yaml-language-server 2.0.0, measured on
  2026-12-23 through its LSP interface with
  `yaml.yamlVersion` `1.2` and `1.1` (rule 5 of "What the
  Server Answers": other tools are a second opinion; rule 4
  of "Diagnostics": measured, with the version). Its
  results are named where a task rests on them.
- Risk categories: untrusted input — document text and
  schemas fetched from the network drive the new lookup and
  the new recursion into keys that are collections; quick
  fixes that rewrite a key and can lose an entry; a new
  accepted setting; a CI workflow.
- Nothing is pushed without the user's word. The CI job of
  Task 12 is therefore checked on its first push, not
  inside the task.
- The local branch `plan/load-signature` changes the
  parser's load API. No task changes the public API of
  `rlsp-yaml-parser`.
- Apart from the behavior changes that Decisions names,
  every task keeps what a client observes.
- Criteria for every task: `cargo fmt --all -- --check`,
  `cargo clippy --workspace --all-targets -- -D warnings`
  and `cargo test --workspace` pass. A task that changes
  what the server reports or offers has at least one test
  through the server's handlers
  (`tests/lsp_lifecycle/`).

## Steps

- [x] Clarify the design and the behavior changes with the
      user
- [x] A warning no longer makes a schema branch fail
- [x] One lookup says whether a schema names a key
- [x] Quick fixes find their scalar by its exact range
- [x] Diagnostics of embedded content stand on their string
- [x] Hints on keys get their quick fixes
- [x] `propertyNames` checks a key as the mode reads it
- [x] An alias in a key is checked as the node it refers to
- [x] Named keys get no hint
- [x] One version diagnostic per scalar
- [x] The server names itself and its version
- [x] The README shows both ways to pass settings in Neovim
- [x] CI runs the release-only stack tests
- [x] Performance measurement and user review

## Tasks

### Task 1: A warning no longer makes a schema branch fail

`anyOf`, `oneOf`, `not`, `if` and `contains` try a schema
on a node without reporting (`probe_passes`,
`src/schema_validation.rs`) and count every diagnostic the
attempt produces as a failure, the schema warning included
(`src/schema_validation/type_validation.rs`, the string
branch of the type check). In mode 1.2, `k: on` under
`anyOf: [{type: string}, {type: null}]` therefore gets the
error "does not match any of the 2 allowed schemas",
although `on` is a string there. JSON Schema: a branch
fails only when the instance is invalid against it. No test
covers this today.

Review path: Security-Hybrid

- [x] A schema warning is given only where the node is
      reported, not while a schema is tried
- [x] Tests through the server's handlers in mode 1.2:
      `k: on` under `anyOf` and under `oneOf` of string and
      null gets no schema error; under `oneOf` of two
      schemas that both accept a string it gets the error
      that two match; under `not: {type: string}` it gets
      `schemaNot`; under `if: {type: string}` the `then`
      branch applies; `[on]` under
      `contains: {type: string}` gets no error, and
      `[on, a]` with `maxContains: 1` gets the error
- [x] The same documents in mode 1.1, where `on` is a
      boolean, keep today's results: the type error under
      `anyOf` and `oneOf`, nothing under `not`, `then` not
      applied, the `contains` error
- [x] In mode 1.2 the value in a passing branch keeps the
      hint `yaml11Boolean`
- [x] `docs/feature-log.md` records the fix, and the
      `.ai/backlog.md` entry on `anyOf` with a string
      branch no longer says `yes` has that gap; the handoff
      says where else a tried schema counts a diagnostic
      that is no error

### Task 2: One lookup says whether a schema names a key

The walk over the schemas that apply at one place
(`walk_properties`, `src/completion/schema_completions.rs`)
moves to `src/schema/path.rs`, and one function there
answers whether a schema names a given key.
Behavior-preserving: the completion tests pin it. The walk
has no limit of its own and gets none; it is linear in the
schema.

Review path: Reviewer-only

- [x] The walk through `$ref`, `allOf`, `anyOf` and `oneOf`
      lives in `src/schema/path.rs`; completion uses it
      from there
- [x] One function there answers whether a resolved schema
      names a key. It looks the key up in each visited
      schema's `properties` and does not iterate over them
- [x] `complete_on_key` asks that function, and
      `collect_schema_properties_keys` is gone; the cases
      of its unit tests become unit tests of the new
      function
- [x] Unit tests of the function: a key in `properties`;
      one reached through `$ref`, `allOf`, `anyOf`,
      `oneOf`; a key only in `patternProperties` or covered
      by `additionalProperties` (not named); a key whose
      schema is `false` (not named); a key that is `false`
      in one `allOf` branch and described in another
      (named); a `$ref` cycle
- [x] Every other completion test passes with its
      assertions unchanged
- [x] The `.ai/backlog.md` entry on the order of schema
      keys in completion names the walk's new place

### Task 3: Quick fixes find their scalar by its exact range

The fixes of `schemaYaml11Boolean` and
`schemaYaml11BooleanType` find their scalar with
`Locate::OnlyOneOnLine`
(`src/editing/code_actions/diagnosed_scalar.rs`,
`yaml11_bool.rs`), which takes the one candidate on the
diagnostic's line. Two such diagnostics on one line get no
fix, and with `on: yes` under
`propertyNames: {type: string}` the warning on the key `on`
offers "Quote value" and "Convert to boolean", which
rewrite the value `yes`. Every diagnostic about a scalar
of the document itself stands on that scalar's own token.

Review path: Security-Hybrid

- [x] Every fix of a version diagnostic is offered only for
      the scalar whose range is the diagnostic's range, and
      it checks the condition of its diagnostic on that
      scalar again; `Locate::OnlyOneOnLine` and the count
      per line are gone
- [x] A diagnostic on a key offers no fix that rewrites
      another scalar; until Task 5 a diagnostic on a key
      offers none
- [x] `a: [yes, no]` with `items: {type: string}` and with
      `items: {type: boolean}`: each diagnostic gets its
      own fixes; so does a scalar that is the root of its
      document
- [x] Tests through the server's handlers for the three
      cases above. Tests of `code_actions` with a
      diagnostic that is stale, since the handler uses the
      stored diagnostics: a range one column beside the
      scalar, on another line, and on a scalar that no
      longer meets the condition
- [x] Rule 5 of "Diagnostics" in `rlsp-yaml/AGENTS.md` says
      that a fix serves the scalar at the diagnostic's
      exact range
- [x] `docs/configuration.md` and `docs/feature-log.md`
      say that each scalar gets its own fix; the
      `.ai/backlog.md` entry that names `count_on_line` is
      corrected

### Task 4: Diagnostics of embedded content stand on their string

The diagnostics from the validation of embedded content
carry line and column inside the embedded text, so for
`a: yes` / `e: 'a: yes'` the error about the content of `e`
is reported on the value of `a`. Once they stand on the
string, a version diagnostic from the content would share
its range with the string's own: its fix would rewrite the
string, and Task 9 would drop the string's hint. No fix can
rewrite text inside a string, so by rule 1 of "Diagnostics"
the ordinary diagnostic stands there.

Review path: Security-Hybrid

- [x] Every diagnostic from the validation of embedded
      content has the range of the string that holds the
      content
- [x] Embedded content gets no version diagnostic: where a
      document would get an explained error, the content
      gets the ordinary schema error; it gets no schema
      warning
- [x] Two findings of one code in one embedded text are
      both reported (`a: 0644` and `b: 0755` at string
      sites of the content give two errors)
- [x] A plain string that holds content (`e: yes` under
      `{type: string, contentSchema: {type: boolean}}`)
      keeps its own version diagnostics and their fixes,
      and no fix there answers a diagnostic about the
      content
- [x] The two properties above, one range for every
      diagnostic of a sub-walk and no version diagnostic in
      it, are built so that Task 7 can use them for the
      target of an alias; where they nest, the outermost
      range stands
- [x] Tests through the server's handlers: the cases above;
      a block scalar as the holding string; content nested
      in content; a document with CRLF line ends and one
      with characters outside the Basic Multilingual Plane
      before the string
- [x] "Diagnostics" in `rlsp-yaml/AGENTS.md` says that a
      diagnostic about embedded content stands on the
      string and that the content gets no version
      diagnostic; `docs/configuration.md` and
      `docs/feature-log.md` record it

### Task 5: Hints on keys get their quick fixes

No hint on a key has a fix today, against rule 1 of
"Diagnostics". The shared rewrite of
`diagnosed_scalar.rs` (`quote_action`, `plain_action`)
asks the collision check whenever its scalar is a key or
lies inside one, so that no fix can leave it out; the check
is the one `large_integer_key.rs` runs today, moved next to
its parts in `mapping_key.rs` and given the new spelling as
input. "Convert quoted string to …" (`quoted_bool.rs`)
stays as built.

Review path: Security-Hybrid

- [x] `yaml11Boolean` on a key offers one fix, which puts
      the key in double quotes and whose title names the
      quoted key as the fix of `largeIntegerKey` does;
      "Convert to boolean" is not offered on a key
- [x] `yaml11Octal` on a key offers the text fix and the
      decimal fix, not the `0o` spelling; `yaml11Number` on
      a key offers the fix it offers on a value
- [x] The message of a hint on a key advises only what its
      fixes do
- [x] A fix on a key is offered disabled with its reason
      where the key lies inside a key that is a collection;
      the mapping holds the same key twice; the new key
      would be the same key as another of its mapping under
      YAML 1.1 or YAML 1.2, or the mapping has an alias key
      or a merge key that may bring it in; an alias uses
      the key's anchor; a merge key brings the mapping into
      another one; an alias may bring the mapping into a
      key that is a collection; or the text after the edit
      does not load to the same data but for that key
- [x] A scalar inside a key that is a collection
      (`? [yes]`) gets its fixes disabled with the reason
- [x] In one request the collision check runs for at most
      `MAX_CHECKED_DIAGNOSTICS` diagnostics of a code whose
      scalar is a key or lies inside one; the fixes of
      further such diagnostics are offered disabled, never
      unchecked. A diagnostic on a value does not count,
      and its fix is never disabled by the limit
- [x] Tests through the server's handlers: each fix on a
      block key, a flow key, an explicit key (`? on`), a
      key with an anchor, with CRLF and after a byte order
      mark; each disabled reason; the limit, one below, at
      and above; more values with a hint on one line than
      the limit, alone and mixed with keys, each value
      with its fixes; a client without `disabledSupport`
      gets no disabled fix; the result of each applied fix
      loads with the key meant and without the hint
- [x] The fix of `largeIntegerKey` and its tests keep their
      results
- [x] "The Type of a Scalar" in `rlsp-yaml/AGENTS.md` says
      that a hint on a key that YAML 1.1 reads as a boolean
      offers only the fix that makes the key text, and
      that "Convert to boolean" is offered on a key only
      with an explained error, that is, where the schema
      itself wants a boolean as the key
- [x] `docs/configuration.md` describes the fixes on keys
      and their disabled reasons; `docs/feature-log.md`
      records the case, and its entry that says a hint on a
      key has no quick fix is marked as replaced

### Task 6: `propertyNames` checks a key as the mode reads it

The `propertyNames` check builds a plain, untagged copy of
every key and validates that
(`src/schema_validation/mapping_constraints.rs`). So
`"off":` and `!!str yes:` get the schema warning although
their author made them strings, and in mode 1.1 `on:`
passes `type: string` although the mode reads a boolean.
The check validates the key node itself.

Target, with the schema
`{"type": "object", "propertyNames": {"type": "string"}}`,
which names no key. yaml-language-server 2.0.0 reports a
type error at every cell with an explained error or
`schemaType`, and nothing elsewhere:

| key | mode 1.2 | mode 1.1 |
|---|---|---|
| `on:` | `yaml11Boolean` | explained error |
| `"off":`, `!!str yes:` | nothing | nothing |
| `0755:` | explained error, hint `yaml11Octal` (until Task 9) | explained error |
| `1_000:` | `yaml11Number` | explained error |
| `true:`, `12:`, `? [k]` | `schemaType` | `schemaType` |

Review path: Security-Hybrid

- [x] The table above holds through the server's handlers,
      row by row and mode by mode
- [x] The key node itself is validated: a scalar key with
      its style and written tag, a key that is a collection
      in full. `<<` stays an ordinary string. An alias in a
      checked key, as the key or inside it, is not checked
      until Task 7, and a schema tried on such a key
      (`not`, `anyOf`) reports nothing because of it
- [x] Schema validation gives no schema warning for a key
      itself, so `on:` in mode 1.2 carries `yaml11Boolean`
      alone; a scalar inside a key that is a collection
      keeps its schema warning
- [x] An explained error on a key brings its fix through
      the shared rewrite of Task 5, with the same disabled
      reasons: `schemaUnquotedString` the quote fix,
      `schemaYaml11NumberType` the number,
      `schemaYaml11BooleanType` "Convert to boolean"
- [x] The path in a message about a key ends in `(key)`
- [x] Tests for the other keywords under `propertyNames`,
      each as the reading decides: `type: integer` and
      `type: boolean`; `enum` and `const` with strings and
      with numbers; `pattern`, `minLength`, `maxLength` and
      `format` without `type`, which do not test a key
      that is no string; `not`; `anyOf` with a string
      branch; the schema `false`, also on a key that is a
      collection. In embedded content under
      `propertyNames: {type: string}`, `on:` gets nothing
      and `0755:` the ordinary `schemaType` on the holding
      string
- [x] A key that is a collection nested to the limit of
      schema validation is reported one level below the
      limit and not at it. `tests/lsp_lifecycle/stack_depth.rs`
      has a pair of cases for keys nested in keys under
      `propertyNames`, as its neighbours have: one that
      `cargo test` runs and one `#[ignore]` case for the
      release build
- [x] A node in a checked key without a JSON value to
      compare (a collection, a number without a known
      value) fails `enum` and `const` where no listed value
      has its JSON type. Where one has, for such an item
      of `uniqueItems` without a duplicate found, and for a
      number without a known value under a numeric keyword,
      and for a keyword that looks a key up by its text
      beside a key that is an alias or a collection,
      nothing is reported and a tried schema reports
      nothing because of it (gate demand, see Decisions)
- [x] In `rlsp-yaml/AGENTS.md`, rule 4 of "The Type of a
      Scalar" says: looked up in the schema (`properties`,
      `patternProperties`, `additionalProperties`,
      `required`, the dependency keywords,
      `unevaluatedProperties`), a key is the text as
      written; checked against `propertyNames`, it is its
      reading in the document's mode. Rule 5 says that on a key itself the
      hint stands and schema validation gives no schema
      warning
- [x] `docs/configuration.md` and `docs/feature-log.md`
      describe the change with the departures Decisions
      names, and every place that states the old rule is
      corrected or marked as replaced

### Task 7: An alias in a key is checked as the node it refers to

Schema validation knows nothing about the target of an
alias. An alias key is skipped by every check, and an alias
inside a key that is a collection (`? [*b]`) would get
"expected string, got unknown" once Task 6 checks such
keys. The anchor table of `src/mapping_keys.rs`, which the
duplicate-key check uses, follows YAML 1.2.2 section 7.1
(an alias refers to the most recent preceding node with its
anchor) and is built only when asked. One target is
validated once per alias that refers to it, within the
step, depth and diagnostics limits of schema validation;
a document of a few bytes whose key refers to its own
mapping can use up the step limit under a schema that
recurses through `propertyNames`, and the rest of the file
is then not validated, as with every exhausted run.

Review path: Security-Hybrid

- [x] Checked against `propertyNames`, an alias, as the key
      or inside a key that is a collection or inside the
      node an alias in a key refers to, stands for the node
      it refers to: the last node before it with that
      anchor. `*a` passes `type: string` where that node is
      a string as the mode reads it, with its tag and
      style, and fails where it is a number; an anchor
      defined anew before the alias counts, one after it
      does not
- [x] Every finding about the target stands on the alias
      token of the key, as an ordinary schema error with
      `(key)` in its path, without a version diagnostic and
      without a fix; a target that is a collection with two
      wrong items gives two errors
- [x] An alias with no anchor before it is not checked, and
      a schema tried on it reports nothing because of it;
      under `propertyNames: false` every alias key is
      reported
- [x] A key that refers to an ancestor (`&a` on the mapping,
      `*a : 1` inside) is checked as that mapping. Under a
      schema that recurses through `propertyNames`, a
      mapping with one such key ends at the depth limit of
      schema validation, without a crash and without a log
      message, as any nesting past that limit does; a
      mapping with two such keys ends at the step limit,
      with the log message of a cut run
- [x] The anchor table is not built for a document without
      an alias in a checked key; embedded content resolves
      against its own anchors
- [x] One resolver: the duplicate-key check and this check
      ask the same table
- [x] A node's path is not copied for its children, and
      the text of a path in a message ends where the
      message is cut, with unchanged messages; a tried
      schema writes no message and ends its loops once it
      has failed
- [x] In a checked key, reading the texts of a mapping's
      keys and of the items under `uniqueItems` costs steps
      on every visit, so many aliases to one node end at
      the step limit; `uniqueItems` there compares an alias
      item as the node it refers to. Stack cases cover the
      first alias at the deepest key the validator reaches,
      in a document of 256 levels and in the innermost of
      eight embedded documents (gate demand, see
      Decisions)
- [x] Tests through the server's handlers for each bullet
      above that a client can observe, in mode 1.2, and in
      mode 1.1 for the target's reading (`&a on`); the
      depth limit one below, at and above through alias
      hops; the two-key case that the step limit ends.
      `tests/lsp_lifecycle/stack_depth.rs` has a pair of
      cases for the one-key case that ends at the depth
      limit, one that `cargo test` runs and one `#[ignore]`
      case
- [x] The handoff names the time of validation in a release
      build for alias keys that refer to one collection, at
      one size where the run completes and one where the
      step limit cuts it, with the number of keys and items
      of each, and the time for the same number of plain
      keys
- [x] The hint on the anchored scalar is unchanged, and the
      lookups by text (`properties`, `required`,
      `additionalProperties`) skip an alias key as before
- [x] Rule 4 of "The Type of a Scalar" in
      `rlsp-yaml/AGENTS.md` says that an alias in a key
      checked against `propertyNames` stands for the node
      it refers to, with every finding on the alias as an
      ordinary error, and that looked up in the schema an
      alias key has no name and is skipped
- [x] `docs/feature-log.md` records the case with the
      departure from yaml-language-server and the two
      inconsistencies Decisions names; `docs/configuration.md`
      describes it; `.ai/backlog.md` gains the entry that
      an alias before any anchor of its name gets no
      diagnostic, and its two entries on aliases in schema
      validation say what stays open: alias values and the
      lookups by text

### Task 8: Named keys get no hint

The hint validator learns the schema and gives no hint on
a named key. `run_schema_validation` hands back the schema
it used, and the hints are computed after it.

Review path: Security-Hybrid

- [x] With a schema that names `on`, `0755` and `1_000` at
      their place, those keys get no hint; the same keys
      one level deeper, where the schema does not name
      them, keep it. Values keep every hint
- [x] The setting `yaml11KeysFollowSchema` (boolean,
      default `true`) brings the hints on named keys back
      when `false`; it has no modeline and takes effect
      with the next change of a document
- [x] The hint stays on every key when no schema applies,
      with `$schema=none`, when the fetch failed, and when
      the path resolution to the key's mapping
      (`resolve_schema_path`, `src/schema/path.rs`) stops
      at its step allowance; on a key named only under
      `patternProperties`, `additionalProperties`,
      `if`/`then`/`else` or the dependency keywords; on a
      key named only beside a `$ref`; on a key whose only
      schema is `false`; on a key in the value of a key
      that is a collection; and on a key named only in an
      `anyOf` branch of an ancestor that completion does
      not take
- [x] A mapping used through an alias or merged in through
      `<<` is judged where it is written; in a file with
      several documents, and for Kubernetes, the schema is
      the one schema validation uses for that file
- [x] In mode 1.1 nothing changes
- [x] The published diagnostics keep their order: the hints
      before the schema diagnostics
- [x] The validator resolves the schema of a mapping only
      when one of its keys would get a hint. Its own code
      adds no randomly seeded hash collection; the lookups
      of `src/schema/path.rs` answer hover and completion
      as before
- [x] All lookups of one run of the validator, for every
      document of the file, pay from one step budget: the
      path to a mapping before it is built, both passes of
      its resolution, and the walk that asks whether a key
      is named. A key whose lookup the budget does not
      cover keeps its hint, and so does every later one; no
      path leads below an alias key. Tests one below, at
      and above the budget, and a stack case at 256 levels
      on 2 MiB and at 512 levels in a release build
- [x] Tests through the server's handlers for each bullet
      above, with the GitHub workflow case of the issue
      (`on:` under a schema that names it) among them, and
      the step allowance one below, at and above
- [x] The setting is in the VS Code extension
      (`package.json`, `src/config.ts`, their tests) and in
      `docs/configuration.md`, which no longer says that
      `yamlVersion` alone controls the hints; `README.md`
      lists named keys among the places without a hint
- [x] `rlsp-yaml/AGENTS.md` holds the rule (a hint warns
      where no schema says what was meant: the schema says
      it for a key it names), and `docs/feature-log.md` the
      case with its reason, the exception for the value of
      a key that is a collection, and the key beside a
      `$ref`
- [x] `.ai/backlog.md`: the entry for GitHub issue 125 is
      removed; a new entry says that completion offers keys
      in the value of a key that is a collection

### Task 9: One version diagnostic per scalar

A scalar with an explained error also carries its hint;
`a: yes` at a string site carries `yaml11Boolean` beside
`schemaYaml11Boolean`, with the same fixes; and where two
schemas type one place as a string (`properties` beside an
`allOf` branch or a `then`), the scalar carries
`schemaYaml11Boolean` twice. Where one schema allows a
string and another keyword at the same place wants a
boolean (`type: [string, boolean]` with
`enum: [true, false]`), `k: yes` carries the schema warning
beside the explained error.

Review path: Security-Hybrid

- [x] After the suppression filter, a hint is dropped where
      an explained error or a schema warning has the same
      range, and a schema warning is dropped where an
      explained error has the same range. A suppressed
      diagnostic drops nothing: beside a suppressed
      explained error the schema warning stands, and beside
      both suppressed the hint
- [x] `k: yes` in mode 1.2 carries the explained error
      alone under each of: `k` with
      `type: [string, boolean]` and `enum: [true, false]`;
      `k` with `type: [string, boolean]` and an `allOf`
      branch that types `k` as boolean; the same with a
      `then` whose `k` has `enum: [true]`
- [x] A scalar gets `schemaYaml11Boolean` at most once:
      `k: yes` with `k` typed as string in `properties` and
      again in an `allOf` branch, and again in a `then`
- [x] Through the server's handlers: `0755` at a string
      site carries the explained error alone, on a value
      and on a key under `propertyNames: {type: string}`;
      `yes` at a boolean site and `1_000` at a number site
      likewise; `a: yes` at a string site carries
      `schemaYaml11Boolean` alone. For each, the test names
      the fixes that remain
- [x] Where a composition reports only the general
      `schemaType`, the hint stays
- [x] The drop does not scan all diagnostics once per hint
- [x] Rule 5 of "The Type of a Scalar" in
      `rlsp-yaml/AGENTS.md` says that a scalar carries one
      version diagnostic: the explained error before the
      schema warning, the schema warning before the hint
- [x] `docs/configuration.md` says which diagnostic stands
      and which fixes go with the hint; `docs/feature-log.md`
      records the case, and its sentence that the hint and
      the error stand side by side is marked as replaced

### Task 10: The server names itself and its version

`initialize` answers without `serverInfo`, so a client
cannot show which version runs.

Review path: Security-Hybrid (escalated: a behavior change
no existing test covers; the user chose to proceed, with a
test through the entry point)

- [x] The answer to `initialize` carries `serverInfo` with
      the name `rlsp-yaml` and the version of the crate as
      Cargo builds it in; no version number is written in
      the source
- [x] A lifecycle test sends `initialize` and asserts the
      name and that the version equals the crate's version
- [x] `docs/feature-log.md` names the change

### Task 11: The README shows both ways to pass settings in Neovim

The Neovim section of `README.md` shows only `init_options`
with `vim.lsp.start`. The server reads the same flat
settings object from `initializationOptions` (`initialize`)
and from `workspace/didChangeConfiguration`
(`did_change_configuration`, both in `src/server.rs`); an
`init_options` table nested inside `settings` arrives as
one unknown key, which the server ignores.

Review path: Reviewer-only

- [x] The Neovim section has a second example that passes
      the settings through `settings` with
      `vim.lsp.config` and `vim.lsp.enable`, and says that
      both ways carry the same flat object and that
      `init_options` does not go inside `settings`
- [x] The handoff names the place in Neovim's
      documentation each Neovim name in the examples was
      checked against, and how Neovim delivers `settings`
      to a server
- [x] `docs/configuration.md` agrees with the section where
      it describes the two ways; the handoff says whether
      it needed a change

### Task 12: CI runs the release-only stack tests

The `#[ignore]` tests of
`tests/lsp_lifecycle/stack_depth.rs` need a release build
and one process per case, and no workflow runs them. A job
in `.github/workflows/ci.yml` runs them on every CI run.

Review path: Reviewer-only

- [x] A job in `ci.yml` builds the `lsp_lifecycle` test
      binary in release mode and runs every ignored case
      that the binary lists under `stack_depth::`, each in
      a process of its own, the way the tests' `#[ignore]`
      reasons say
- [x] The job takes the cases from the binary's list and
      fails when the list is empty or a case fails
- [x] The job keeps the workflow's permissions; the handoff
      names each action version the workflow uses and the
      repository it was checked against, as the project's
      rule for workflow files asks when one is touched
- [x] The job's commands, run locally from the repository
      root, pass for every case; the handoff names the
      number of cases, the ignored cases of Tasks 6 and 7
      among them
- [x] The backlog entry on these tests is removed
- [x] Every Decisions entry that binds later work is found
      in `rlsp-yaml/AGENTS.md`, `docs/feature-log.md` or
      `docs/configuration.md` without this plan; the
      handoff names the place of each

## Decisions

- **A named key gets no hint** (Task 8). The schema
  prescribes the key word for word;
  `yaml11KeysFollowSchema: false` brings the hint back for
  those who feed the file to a YAML 1.1 reader. Named is
  what completion would offer: `properties`, through
  `$ref`, `allOf`, `anyOf`, `oneOf`; not
  `patternProperties`, not `additionalProperties`. A key
  merged in through `<<` is judged where it is written
- **A key named only beside a `$ref` keeps its hint.**
  JSON Schema 2020-12 core, section 8.2.3.1, lets other
  keywords stand beside `$ref`; the server ignores them
  there in every draft, as completion does, until `$ref` is
  read by the declared draft (separate plan). A known
  departure, kept
- **`yaml11Number` follows the same rule** as
  `yaml11Boolean` and `yaml11Octal`. Follows from the
  Non-Goals of plan
  `2026-12-20-scalar-types-follow-yaml-version`, which
  assign it to this plan, and from the decision on
  `yaml11Octal`
- **The hint validator decides "named" itself** (Task 8).
  It replaces the earlier answer to compute the hints as
  before and drop those on named keys afterwards: that
  needed a second walk and a match by range, and no guard
  case calls the validator directly. The published order of
  the diagnostics stays
- **The lookups of the hint validator work within one step
  budget for the file** (Task 8, gate demand of the
  Security Engineer). The document and its schema both come
  from outside, and the validator looks up once per mapping
  on every change, where hover and completion look up once
  per request: 10,000 small mappings under a schema with
  patterns could cost about 180 s (computed, not measured).
  `src/schema/path.rs` gets entries that pay a budget
  (`resolve_schema_path_within`, `names_key_within`);
  hover and completion call the old ones, which answer as
  before. This replaces the criterion that the lookups of
  that file stay as they are. A key beyond the budget keeps
  its hint, which is the safe direction. The value of an
  alias key gets no path either: an alias key has no name
  (rule 4 of "The Type of a Scalar")
- **The value of a key that is a collection keeps its
  hints**, although completion offers keys there. Follows
  from rule 5 of "The Type of a Scalar": a schema cannot
  name a key that is a collection, so no schema says what
  was meant there
- **Checked against `propertyNames`, a key is its reading
  in the document's mode** (Task 6), like
  yaml-language-server 2.0.0, in both modes. JSON Schema's
  sentence that the tested name "will always be a string"
  describes JSON and does not say what a YAML key that is a
  number is, so rule 5 of "What the Server Answers" applies.
  Rule 4 of "The Type of a Scalar" changes for this
  keyword; looked up in the schema, a key stays the text as
  written, so `12:` matches a property `"12"` and can fail
  `propertyNames: {type: string}`, as with
  yaml-language-server
- **A key that is a collection is checked against
  `propertyNames`** (Task 6). It was never checked: `? [k]`
  under `propertyNames: false` got nothing and gets the
  error. Follows from the decision above;
  yaml-language-server 2.0.0 reports it
- **A key without a JSON value fails `enum` and `const`
  where no listed value has its type** (Task 6, demanded by
  the Security Engineer's pre-implementation gate). `enum`
  and `const` skip a node whose JSON value the server does
  not hold: a collection, an integer outside 64 bits, an
  infinity. Every scalar key used to be a string and had a
  value, so with keys read in the mode, `12e4567890:`
  would pass `enum: ["reserved"]` and fail
  `not: {enum: ["reserved"]}`. In a checked key such a node
  fails where no listed value has its JSON type, so
  `? [k]` under `propertyNames: {enum: ["a"]}` gets
  `schemaEnum`; where a listed value has its type, nothing
  is reported and a tried schema does not pass. The same
  holds in a checked key for `uniqueItems` with an item
  that has no JSON value and no duplicate found, and for a
  numeric keyword on a number without a known value:
  `12345678901234567890:` under
  `propertyNames: {not: {maximum: 7}}` got `schemaNot` and
  gets nothing. Demanded by the Reviewer for the same
  reason: in a mapping inside a checked key, a keyword that
  looks a key up by its text (`properties`,
  `patternProperties`, `additionalProperties`,
  `unevaluatedProperties`, `required`, the dependency
  keywords) reports nothing and is undecided where a key
  that is an alias could be the name, or where a key that
  is a collection leaves its entry unjudged. Values keep
  what they had: `v: [k]` still passes `enum` unchecked (in
  `.ai/backlog.md`)
- **Text read through an alias in a key counts toward the
  step limit, and `uniqueItems` in a key resolves an alias
  item** (Task 7, gate demand of the Security Engineer and
  the Reviewer). One node can be read once per alias that
  refers to it, so the texts of a mapping's keys and of the
  items under `uniqueItems` are paid for in a checked key
  before they are read: without that, 100,000 alias keys to
  a mapping with one key of a megabyte copy the megabyte
  each time. `? [*a, *a]` under
  `propertyNames: {uniqueItems: true}` is reported, which
  follows from the decision that an alias inside a checked
  key stands for its node. Values are as before
- **The path of a node is no longer copied for each child,
  and a tried schema writes no message** (Task 7, gate demand
  of the Reviewer and the Security Engineer). Schema
  validation copied the texts of a node's path for every
  child and built the whole path for every message. Through
  aliases that cost was multiplied: 30 alias keys to a
  mapping with a key of 500,000 bytes over 50,000 items
  held validation for 13.6 s, and a key that refers to an
  ancestor for 15 s. A path now refers to the path above it
  (`Path` in `src/schema_validation/support.rs`), its text
  for a message ends where the message is cut. A tried
  schema (`not`, `anyOf`, `oneOf`, `if`, `contains`) only
  decides whether it fails: it keeps one diagnostic without
  a text (`Ctx::report`), and its loops over entries, names
  and patterns end once it has failed; before, `contains`
  over `required` with 1,000 names took 9.6 s through 30
  alias keys. Messages and results are unchanged, for
  values too; the cases named take under 60 ms. Two lists
  of a schema were walked on every visit without a cost: a
  list of types now costs steps like the other lists (a
  schema with tens of thousands of types can end a run
  early, for values too), and an empty mapping no longer
  walks the triggers of `dependentRequired` and
  `dependentSchemas`
- **String keywords of `propertyNames` do not test a key
  that is no string.** `12:` under
  `propertyNames: {pattern: "^[a-z]+$"}` was an error and
  is not reported; yaml-language-server 2.0.0 does the
  same. JSON Schema's sentence above is why schema authors
  leave `type` out there.
- **An alias in a key checked against `propertyNames`
  stands for the node it refers to** (Task 7). JSON Schema
  knows no alias, so rule 4 of "What the Server Answers"
  applies. A departure from yaml-language-server 2.0.0,
  which does not resolve an alias key: it is silent on one
  under `type: string` whatever the anchor holds, and
  tests the anchor's name against `enum`. Two
  inconsistencies stay until aliases are resolved in all of
  schema validation (separate plan): an alias value still
  gets "got unknown", and an alias key is still skipped by
  `properties`, `required` and `additionalProperties`
- **Aliases inside a checked key and inside its target are
  resolved too** (Task 7). Skipping them would leave a
  wrong item unreported, and not handling them gives a
  false "got unknown" error. Cost: one target is validated
  once per alias that refers to it, bounded by the limits
  of schema validation.
- **A finding about the target of an alias key is an
  ordinary error on the alias, without explanation and
  without fix.** A fix would have to rewrite the anchored
  node, not the key. Follows from rule 1 of "Diagnostics"
  and from the decision on embedded content
- **On a key itself the hint stands, not the schema
  warning** (Task 6). The decision on named keys then
  covers both without a second lookup in schema validation,
  and suppression comments that name `yaml11Boolean` keep
  working.
- **A message about a key names `(key)` in its path.**
  Follows the pattern of `(content)` for embedded content
  in `src/schema_validation/scalar_constraints.rs`
- **On a boolean key the hint offers only the quote fix**
  (Task 5): `true:` is another key for a YAML 1.2 reader.
  Where the schema wants a boolean key, the explained error
  offers "Convert to boolean", since quotes do not satisfy
  the schema there.
- **Hints on octal and number keys get their fixes too**
  (Task 5). Follows from rule 1 of "Diagnostics"
- **A scalar inside a key that is a collection gets its
  fixes disabled with the reason** (Task 5); `? [yes]`
  offers them enabled today. Follows from the rule that a
  fix that rewrites a key is not offered where the new key
  could be the same key as another. A client without
  `disabledSupport` gets none
- **The limit on checked fixes counts keys only** (Task 5).
  Fixes on values need no collision check and keep today's
  result. Follows from Context: no change beyond the named
  ones
- **A fix finds its scalar by the diagnostic's exact
  range** (Task 3). Follows the pattern of
  `large_integer_key.rs` and rule 5 of "Diagnostics".
  Behavior changes: two scalars on one line with
  `schemaYaml11Boolean` or `schemaYaml11BooleanType` each
  get their fixes, where neither got one; so does a scalar
  that is the root of its document
- **The collision check sits in the shared rewrite**
  (Task 5), so that a fix on a key cannot leave it out.
  Follows from the earlier decision that
  `find_plain_scalar` stays closed to keys until each fix
  asks the check. "Convert quoted string to …" stays as
  built
- **A scalar carries one version diagnostic: the explained
  error before the schema warning, the schema warning
  before the hint, and each once** (Task 9). Dropping the
  hint beside the explained error was decided for plan
  `2026-12-20-scalar-types-follow-yaml-version`; the rest
  follows from rule 5 of "The Type of a Scalar" (the
  explained error stands; a hint warns where no schema says
  what was meant) and from rule 3, since the warning's
  quote fix does not satisfy a site with an explained
  error. A suppressed diagnostic drops nothing. With
  the hint its fixes go: the octal and decimal fixes of
  `0755` at a string site, the quote fix of `yes` at a
  boolean site, the text fix of `1_000` at a number site.
  They would not satisfy the site, which rule 3 asks of a
  fix there
- **Diagnostics of embedded content stand on their
  string** (Task 4). A defect that was there before this
  plan; Task 9 relies on ranges
- **Embedded content gets no version diagnostic** (Task 4):
  ordinary schema errors only, and no schema warning; a key
  `on:` in embedded content under
  `propertyNames: {type: string}` gets nothing. No fix can
  rewrite text inside a string, and rule 1 of "Diagnostics"
  lets the ordinary diagnostic stand where no fix exists.
  The warning was reported at a wrong place so far.
- **A warning no longer makes a tried schema fail**
  (Task 1). A defect that was there before this plan and
  that Task 6 would bring to keys. In mode 1.2 its visible
  results beyond the false `anyOf` error: `on` under a
  `oneOf` of two schemas that accept a string changes from
  "matches none" to "matches two"; `[on]` under
  `contains: {type: string}` loses its error and `[on, a]`
  with `maxContains: 1` gains one; `not: {type: string}`
  reports `on`. Each is what JSON Schema asks.
- **Behavior change: `initialize` answers with
  `serverInfo`** (Task 10). No existing test covered that
  answer, so the task adds one through the entry point
- **The stack tests run in CI** (Task 12). The cost, one
  release build of the test binary more on every CI run, is
  accepted
- **Declined: splitting `process_schema`** (`src/server.rs`)
  into fetching and validating. The design advisor proposed
  it and advised against doing it now; handing back the
  schema is enough for Task 8
- **Declined: pruning the tests of
  `src/editing/code_actions/yaml11_bool.rs`** in Task 3, as
  a plan reviewer suggested. `.ai/backlog.md` holds the
  wish; the task changes the lookup, and its tests are the
  net for that

## Non-Goals

- A hint on a key without a schema, or on a key the schema
  does not name, stays.
- The schema warning on a value stays: the author chooses a
  value.
- `$ref` read by the draft a schema declares (separate plan
  after this one).
- Aliases as values in schema validation, and go-to-definition
  and the anchor checks on the same resolver (separate plan
  after this one, with the remaining finds below).
- The remaining finds on keys and anchors in
  `.ai/backlog.md` (separate plan after this one).
- A quick fix for "Convert quoted string to …" where an
  alias or a merge key brings the mapping elsewhere
  (backlog entry).
- Applying a changed validation setting to open documents
  at once.

## Task Notes

- **Task 4:** embedded content is always loaded as YAML 1.2,
  also inside a document read as YAML 1.1 (comment in
  `validate_content_schema`). The feature-log entry of
  Task 1 says a YAML 1.1 document is unchanged; state the
  embedded case where Task 4 writes the rules for embedded
  content (Reviewer of Task 1, Low, no defect).
- **Task 8:** add a unit test of `names_key`
  (`src/schema/path.rs`) for a property that is a `$ref` to
  a `false` schema: `with_targets(object_schema(vec![("a",
  reference_to(0))]), vec![JsonSchema::always_failing()])`
  does not name `a` (Reviewer of Task 2, Low, no defect).
- **Task 4:** test that a diagnostic of embedded content
  offers no fix for a scalar of the document: today it
  carries the inner text's coordinates and can lie exactly
  on an outer scalar (`a: yes` beside `e: 'a: yes'`), whose
  fix is then offered (Security Engineer and Reviewer of
  Task 3, Medium, pre-existing; `validate_content_schema`
  passes the content's line index). Task 4 is done before
  anything is pushed.
- **Task 7:** `Ctx::range_of` and `Ctx::explains_versions`
  (`src/schema_validation/context.rs`) serve the target of
  an alias; `Ctx::for_content` does not, since it raises
  `content_depth` and changes the line index. The target
  needs its own constructor that sets the range through
  `range_of` (Security Engineer of Task 4).
- **Task 7:** name the schema in the tests of the
  self-reference criterion: `{"propertyNames": {"$ref":
  "#"}}`. A schema that recurses more than once per level
  reaches the step limit with one key (plan reviewer).
- **Task 7:** once an alias in a checked key is resolved,
  revisit the places that are undecided because of one:
  the lookups by name in `validate_mapping`,
  `validate_dependencies` and
  `validate_unevaluated_properties`, and `uniqueItems`
  (`src/schema_validation/`). Where the target is known
  the server must report again; where the plan leaves the
  lookup by an alias key's text open, the place stays
  undecided (Security Engineer of Task 6).
- **Task 7:** in `docs/configuration.md`, "Mapping keys
  under `propertyNames`", the sentence that `required` and
  the other keywords report nothing beside an alias key is
  too wide: they report nothing that depends on the alias
  key's name; `{*a : 1, k: v}` still gets the finding
  about `k` (Reviewer of Task 6, Low, no defect).
