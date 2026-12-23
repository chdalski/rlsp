**Repository:** root
**Status:** Completed (2026-12-23)
**Created:** 2026-12-20

# The type of a scalar follows the YAML version

## Goal

Several places decide today what type a scalar has: the
parser reads YAML 1.2 only and reads `0644` as text against
the specification, the server retypes `yes` in YAML 1.1
mode at one check, and further places in the server carry
their own lists of YAML 1.1 spellings. After this plan the
parser alone reads a scalar, by its written tag or by the
YAML version of its document, and the server only reports:
nothing, a hint, an error that explains the spelling and
offers a fix, or, where no unambiguous spelling satisfies
the schema, the ordinary type error. The rule stands in the
project rules already; this plan brings the code to meet
it.

Revision of 2026-12-22, from the user's review of Tasks 1
to 10: the plan also settles when two keys of a mapping
are the same key and what the formatter may remove on its
own, warns on a key that programs may round into another,
and records these rules in the project rules for later
work (Tasks 11 to 18).

## Context

- **The rule** this plan implements:
  1. A written tag fixes the type of its scalar, in both
     modes.
  2. An untagged value is what a program of the document's
     YAML version reads.
  3. Where the document's JSON Schema wants another type
     and the spelling is ambiguous, the server explains and
     offers a fix wherever a fix exists: where the text in
     quotes, or the other version's reading, satisfies the
     site. The diagnostic then says what the version reads,
     and a quick fix writes an unambiguous spelling. Where
     no such spelling exists (`count: yes` at an integer
     site in mode 1.1), the ordinary type error stands; its
     message names the type that was read. The schema
     overrides nothing; it shows what was meant.
  4. A key is the text as written and is compared with the
     schema as such, in both modes (so today).
  5. Hints about the other version exist only in mode 1.2.
- **The rule is recorded.** "The parser reads, the server
  reports" in the root `AGENTS.md`, "The Type of a Scalar"
  in `rlsp-yaml-parser/AGENTS.md` and in
  `rlsp-yaml/AGENTS.md`, and "Diagnostics" in the latter
  state it. Every task is reviewed against these sections.
  The two "The Type of a Scalar" sections each carry a
  note that the code does not meet them yet; Task 4
  removes the parser's and Task 10 the server's. The entry
  on the type of a scalar under "Bugs" in `.ai/backlog.md`
  lists the places. The note under "Diagnostics" concerns
  codes that `docs/configuration.md` does not describe,
  has its own backlog entry, and stays.
- **Two levels.** The parser says what the document holds:
  the written tag, else the reading of the YAML version.
  The server passes the parser a version, never a reading
  of a single value, and never retypes a scalar.
- **Terms.**
  - *Mode 1.1 / mode 1.2* — the YAML version a document is
    read with: its `%YAML` directive, else the
    `$yamlVersion` modeline of its file, else the setting
    `yamlVersion`, else 1.2. The mode chooses the types of
    plain scalars and nothing else: the syntax is YAML 1.2
    in both modes.
  - *Written tag* — a tag the author wrote on the node
    (`Node::tag_loc` is set).
  - *Reading* — the type and value the parser gives a
    scalar under a schema.
  - *Diverging spelling* — a plain scalar without a written
    tag whose readings under YAML 1.2 and YAML 1.1 differ
    in type or value as schema validation sees them. A
    YAML 1.1 timestamp counts as a string there, so a date
    is no diverging spelling.
  - *Ambiguous spelling* (rule 3) — a diverging spelling,
    or a plain scalar without a written tag that is a
    decimal integer with a leading zero (`007`, `-0644`).
  - *String site* — a place where the schema accepts a
    string and not the type of the scalar's reading: `type`,
    or an `enum` or `const` whose values are strings.
    *Number site*, *boolean site* — the same for a number
    or a boolean.
  - *Explained diagnostic* — an error whose message names
    the version and what it reads, with a quick fix.
- **Which code an ambiguous spelling gets where**, in the
  mode of its document. Every other type mismatch keeps
  `schemaType`, `schemaEnum` or `schemaConst` as today
  (`port: 8080` at a string site, in both modes).

  | Site | The scalar's reading | The other version's reading | Code and quick fix |
  |---|---|---|---|
  | string, and the text as a string satisfies the site | number or boolean | any | `schemaUnquotedString`, "Quote as string" |
  | boolean, mode 1.2 | string | boolean | `schemaYaml11BooleanType`, as today |
  | number | string | a number that satisfies the site | `schemaYaml11NumberType`, "Write as N" |

  The rows are the cases in which a fix exists (rule 3). An
  ambiguous spelling outside them keeps the ordinary code:
  `yes` at an integer site in mode 1.1, `0644` against an
  `enum` of strings that does not hold `0644`, any scalar
  at an object or array site.

- **Where the code is.** Parser: `rlsp-yaml-parser/src/
  schema.rs` (`Schema`, `resolve_scalar`), `loader.rs`,
  `node.rs`. Server, under `rlsp-yaml/src/`:
  `schema_validation/`, `scalar_helpers.rs`,
  `validation/validators/yaml11_compat.rs`,
  `editing/code_actions/`, `editing/formatter/`,
  `document_store.rs`, `server.rs` (`get_yaml_version`,
  `validate_and_publish`).
- **Specifications.** YAML 1.2.2: section 10.3.2 (Core
  schema, tag resolution), section 3.3.2 (resolved tags),
  section 6.8 (directives), section 6.8.1 (`%YAML`
  directives), section 10.4 (other schemas). YAML 1.1
  types: `https://yaml.org/type/int.html`, `float.html`,
  `bool.html`, `null.html`, `timestamp.html`. They decide
  what mode 1.1 reads, as YAML 1.2.2 decides for mode 1.2;
  other programs (PyYAML, libfyaml, go-yaml, the JavaScript
  library `yaml`) are compared to find differences and
  decide nothing. Decisions lists the two departures from a
  pattern and the YAML 1.1 types left out. JSON Schema
  validation (the draft a schema
  declares, Draft-07 without one): `type`, `enum`, `const`,
  the numeric and string keywords. Language Server Protocol
  3.17: `textDocument/publishDiagnostics`,
  `textDocument/codeAction`,
  `textDocument/semanticTokens`,
  `textDocument/documentSymbol`.
- **Diagnostics can be switched off** with the comments
  `# rlsp-yaml-disable-next-line <code>` and
  `# rlsp-yaml-disable-file <code>`; the filter in
  `validate_and_publish` runs after schema validation and
  covers its codes.
- **Risk categories:** untrusted input (document text
  drives new resolution and number parsing, with radix,
  `_` and base-60 arithmetic); a widened accepted input
  form (the `%YAML` directive chooses the reading); a
  setting change that reloads documents.
- **Shared criteria of every task:** `cargo fmt --all`,
  `cargo clippy --workspace --all-targets -- -D warnings`
  and `cargo test --workspace --no-fail-fast` pass; a
  behavior change a task makes visible to users has an
  entry in `rlsp-yaml/docs/feature-log.md`, and
  `rlsp-yaml/docs/configuration.md` and
  `rlsp-yaml/README.md` describe the behavior as it is
  after the task; a change of parser behavior updates
  `rlsp-yaml-parser/docs/conformance/` as its `AGENTS.md`
  ("Conformance Sync") asks.
- **Public API of the parser.** Tasks 2, 3 and 4 change it.
  Each such commit is marked as breaking.
- **The parser stays conformant by default.** The loader
  option of Task 4 is off by default and only the server
  switches it on; `parse_events()` and a `load()` without
  the option read every document as YAML 1.2.2 says.
- **Revision of 2026-12-22 (Tasks 11 to 18).**
  - *Specifications.* YAML 1.2.2 section 3.2.1.3 and YAML
    1.1 section 3.2.1.3 ("Node Comparison", "Equality"):
    "Two scalars are equal only when their tags and
    canonical forms are equal character-by-character", and
    equal keys in one mapping are an error. They decide
    Task 14. `https://yaml.org/type/timestamp.html` and
    `float.html` decide Task 11. LSP 3.17
    `textDocument/codeAction` for Tasks 15, 16 and 18.
  - *Where the code is,* under `rlsp-yaml/src/`:
    `validation/validators/duplicate_keys.rs`,
    `version_readings.rs`, `editing/formatter/`
    (`dedup.rs`, `flow_comments.rs`, `scalar_render.rs`,
    `node_to_doc.rs`, `options.rs`), `settings.rs`,
    `editing/code_actions/` (`same_data.rs`,
    `delete_anchor.rs`, `tab_to_spaces.rs`),
    `schema/association.rs` (the modeline reader); the
    VS Code extension's `package.json` and `src/config.ts`;
    `rlsp-yaml-parser/src/schema.rs`.
  - *A setting key the server does not know is ignored*
    (`SettingsRead::from_json` in `settings.rs`): a client
    that still sends `formatRemoveDuplicateKeys` gets no
    error and no removal.
  - *Measured programs.* Design report of 2026-12-22:
    PyYAML 6.0.5, the JavaScript libraries `yaml` 2.9.1 and
    js-yaml 5.6.1, go-yaml 2.4.0 and 3.0.1. On 2026-12-21:
    libfyaml 1.0.0-rc2, PyYAML 6.0.2, go-yaml 2.4.0 and
    3.0.1. Plan review of 2026-12-22: `yaml` 2.9.1 and
    2.8.3 and js-yaml 5.6.1 in their YAML 1.1 mode.
  - *The formatter's safety net* is, in
    `editing/formatter/`: `looks_like_a_yaml_1_1_number`
    and `looks_like_number` in `scalar_render.rs`, and the
    cases `<<` and `=` of `Printed::resolved_tag` in
    `node_to_doc.rs`. It covers strings: a string it takes
    keeps its quotes and its `!!str` tag.
  - *Risk categories:* untrusted input (document text
    drives the key comparison and the ranges the new quick
    fixes delete); a quick fix that removes an entry or
    changes the YAML version of a whole file; a removed
    setting key.
  - *The design* rests on two design reports of 2026-12-22,
    made on the code at `cb208bf9` against the decisions
    of this revision: one for Tasks 11 to 16, one for
    Tasks 17 and 18.
  - *Large integer keys, measured* (Security Engineer's
    advice and design report of 2026-12-22). go-yaml 2.4.0
    and 3.0.1, sigs.k8s.io/yaml 1.6.0, `yaml` 2.9.1 with
    `uniqueKeys: false` and js-yaml 5.6.1 with `json: true`
    read `99999999999999999999` and `99999999999999999998`
    as one key and keep the last entry without a message;
    PyYAML 6.0.5 and ruamel.yaml 0.19.1 keep two keys. In
    quotes the two stay distinct in all seven. go-yaml
    3.0.1 keeps `9223372036854775808` beside `…809` and
    `18446744073709551614` beside `…615` as two keys and
    merges `18446744073709551616` beside `…617` (plan
    review of 2026-12-22). The parser
    converts with overflow checks and gives no value
    (`ScalarValue::Int(None)`); it also gives none for a
    YAML 1.1 form without digits (`0b_`, `0x_`). A block
    key of more than 1024 characters does not load in
    quotes (implicit-key limit).
- The plan for GitHub issue 125 (YAML 1.1 warnings on keys
  follow the schema) builds on the types as this plan
  leaves them.

## Steps

- [x] Share the lookup and the quote action of the
      diagnostic quick fixes
- [x] Give the parser the value of a Core scalar, build
      every schema check on one reading, and compare
      numbers by value
- [x] Read a leading-zero decimal as a number; explain it
      at string sites
- [x] Add the YAML 1.1 schema to the parser
- [x] Load each document with the schema of its version
- [x] Hint at every diverging spelling in mode 1.2; explain
      it at number sites
- [x] Pin the formatter's quoting in mode 1.1, then build
      its YAML 1.1 check on the parser
- [x] Colour scalars by their reading
- [x] Offer the quoted-boolean action by the parser's
      reading
- [x] Read a YAML 1.1 timestamp by its page's pattern
- [x] Remove the setting `formatRemoveDuplicateKeys`
- [x] Remove quotes and tags only where YAML 1.1 and YAML
      1.2 read the same data afterwards
- [x] Compare the keys of a mapping by their reading
- [x] Offer quick fixes that remove a duplicate entry
- [x] Explain a key that only YAML 1.2 takes for a
      duplicate, and offer the YAML 1.1 modeline
- [x] Share the key lookup and the collision check of the
      quoted-boolean action
- [x] Warn on a key that is an integer outside 64 bits, and
      offer to make it text

## Tasks

### Task 1: One lookup and one quote action for the diagnostic quick fixes

`yaml11_bool.rs` and `yaml11_octal.rs` under
`editing/code_actions/` find the scalar of a diagnostic and
build a quoted replacement with the same code twice. Tasks
3 and 6 add quick fixes; without this task each would be a
further copy. Behavior is unchanged.

Review path: Reviewer-only

- [x] One function finds the plain scalar a diagnostic
      points at, given a predicate, and one builds the
      "quote it" action; both modules use them and hold no
      copy
- [x] The tests of both modules, the code-action tests in
      `editing/code_actions.rs`,
      `tests/code_action_property_preservation.rs`,
      `tests/lsp_lifecycle/code_actions.rs` and the YAML
      1.1 cases of `tests/lsp_lifecycle/utf16_positions.rs`
      pass with their assertions unchanged; only import
      paths and helper names change
- [x] The backlog entry on diagnostic-driven code actions
      that search the document again names the shared
      lookup and no longer says the two modules hold
      near-copies

### Task 2: The parser gives the value of a Core scalar, and every schema check uses one reading

Today the type of a scalar comes from its tag
(`yaml_type_name`), its numeric value from a second copy of
the Core grammar (`scalar_helpers::parse_integer`,
`parse_float`), and the numeric checks are chosen by plain
style instead of by tag. This task gives the parser one
definition per Core spelling that both recognises it and
computes its value, and one function in the schema checks
that gives a scalar's reading; type, `enum`, `const`,
`uniqueItems` and the numeric keywords take it from there.
The same code compares numbers by their spelling today, so
`1.0` fails `const: 1`; JSON Schema compares them by value
in every draft, and this task corrects that. Sections: YAML
1.2.2 section 10.3.2; JSON Schema validation, `type`,
`enum`, `const`, `uniqueItems` and the numeric keywords;
JSON Schema core, instance equality.

Review path: Security-Hybrid

- [x] The parser crate offers the value of a scalar for a
      schema, a resolved tag and the text: null, boolean,
      integer, float or string; an integer that is
      recognised but does not fit the value type is still
      an integer, with no value
- [x] In the parser each Core spelling of an integer and a
      float has one definition, used for recognising and
      for the value
- [x] `scalar_helpers::parse_integer` and `parse_float` are
      gone, and no code under `schema_validation/` parses a
      YAML number from scalar text
- [x] Every schema check that reads a scalar's type or
      value takes it from the one reading, `yaml_to_json`
      included, which holds no boolean word
- [x] Behavior changes, each with a test: a scalar with a
      written tag other than a number tag (`!!str 5`,
      `!custom 5`) gets no numeric check; a quoted scalar
      tagged `!!int` gets it; `-0o10` and `+0x1F`, which
      section 10.3.2 reads as strings, get none; `+.inf`
      gets it; `!!float 5` has the value 5 (the float row
      of section 10.3.2 matches `5`)
- [x] `enum`, `const` and `uniqueItems` take two numbers
      for equal when their mathematical value is equal,
      with a test for each: `1.0` passes `const: 1` and
      `enum: [1]`, `1` passes `const: 1.0`, and `[1, 1.0]`
      fails `uniqueItems`
- [x] The string keywords apply to every scalar that counts
      as a string, so also to one with a tag JSON Schema
      does not know (`!custom abc` against `minLength`),
      with a test; the feature log names it (gate demand,
      see Decisions)
- [x] One function answers whether a reading is an integer
      for JSON Schema, and every check that asks uses it;
      `1.0` at `type: integer` stays an error, pinned by a
      test that names its Decisions entry;
      `rlsp-yaml/docs/feature-log.md` records that `1.0` is
      no integer yet, with the reason
- [x] Unit tests of the parser function cover each Core
      integer and float row of section 10.3.2, a value out
      of range, and a tag whose text the schema does not
      read as that type (no value)
- [x] A lifecycle test sends a document with `!!str 5`
      against a schema with `maximum` and receives no
      diagnostic for it
- [x] The backlog entry on YAML that JSON Schema does not
      know loses its clause on numeric constraints applying
      whatever the tag, and the backlog entry on the
      type of a scalar loses the places this task removes

### Task 3: A leading-zero decimal is a number, and a string site explains it

The parser reads `0644` and `007` as text, against section
10.3.2 (`[-+]? [0-9]+`), so that the server could hint at
octal intent. The server reads the spelling from the node,
so the deviation has no reason left. With it gone, a
leading-zero number at a string site would become a bare
`schemaType` error; this task replaces that with the
explained diagnostic. Sections: YAML 1.2.2 section 10.3.2;
LSP `textDocument/publishDiagnostics` (`Diagnostic.code`)
and `textDocument/codeAction`.

Review path: Security-Hybrid

- [x] A plain decimal with leading zeros resolves to an
      integer with its decimal value in the Core schema
- [x] Every conformance text that describes the
      leading-zero rule, and every count it enters, matches
      the new verdict: the decision "S4", the per-area
      tables of `docs/conformance/README.md`, and the Core
      schema rows and tally of `docs/conformance/prose.md`
- [x] In mode 1.2, `defaultMode: 0644` against
      `type: integer` gets no error and keeps the
      `yaml11Octal` hint; a `maximum` is checked against
      644
- [x] In mode 1.2, an ambiguous spelling that reads as a
      number at a string site gets `schemaUnquotedString`
      as the table in Context says: `0644`, `0899`, `007`
      and `-0644` against `type: string`, against an `enum`
      of strings that holds the text and against a `const`
      of that text; the message
      says that YAML 1.2 reads the number N, and "Quote as
      string" writes the text in quotes
- [x] In mode 1.2 a leading-zero number at a string site
      gets no `pattern`, `minLength`, `maxLength` or
      `format` diagnostic, and `uniqueItems` takes `0644`
      and `644` for the same value; tests pin both
- [x] A scalar with a written tag gets neither
      `schemaUnquotedString` nor the `yaml11Octal` hint
- [x] The code `schemaYaml11Octal`, its dispatch and its
      mentions in code, tests and `docs/configuration.md`
      are gone, without an alias in the suppression
      comments; the backlog entry for GitHub issue 125 no
      longer names it as a live code
- [x] A leading-zero number that both versions read with
      the same value (`007`) gets no `yaml11Octal` hint
- [x] The `yaml11Octal` hint says what each version reads,
      and offers three quick fixes named by intent: octal
      for YAML 1.2 (`0o755`), decimal (`755`), text
      (`"0755"`)
- [x] The outline (`documentSymbol`) shows `0644` as a
      number
- [x] With `formatRemoveRedundantTags`, `!!int 012` loses
      its tag in mode 1.2, and the formatter's
      duplicate-key removal no longer merges `012:` and
      `"012":`; tests pin both; formatter comments that say
      the parser reads `012` as a string are corrected; no
      other formatter fixture or Prettier comparison output
      changes
- [x] The backlog entry on the type of a scalar loses the
      place this task removes
- [x] Lifecycle tests: the integer site, the string site
      with its quick fix applied, an `enum` of strings that
      holds the text, and
      a `# rlsp-yaml-disable-next-line
      schemaUnquotedString` comment that removes the error
- [x] Completion inserts a string value of an `enum` in
      double quotes where the plain text loads as another
      type in YAML 1.2 (`"0644"`, `"123"`, `"true"`,
      `"null"`); the label stays the text

### Task 4: The parser has a YAML 1.1 schema

Staged infrastructure: Task 5 loads documents with it. The
schema follows the YAML 1.1 type pages named in Context
with the two departures Decisions lists. Sections: the five
type pages; YAML 1.2.2 sections 3.3.2, 6.8, 6.8.1 and 10.4.

Review path: Security-Hybrid

- [x] `Schema` has a variant for YAML 1.1; `resolve_scalar`
      and the value function of Task 2 serve it, with one
      definition per spelling
- [x] Unit tests cover every row of the int, float, bool
      and null pages (binary, octal, decimal, hex and
      base-60 integers with `_` and sign; decimal and
      base-60 floats, infinity, not-a-number; all boolean
      words including `y` and `n`; `~`, `null`, empty) and
      the texts next to them: `1e3`, `0899` and `0o17` are
      strings because no pattern matches them; `0x_` and
      `0b_` match a pattern without a digit and are an
      integer with no value; `1.2.3` and a dot without a
      digit (`.`, `-.`, `+.`) are strings, the two
      departures; `=` and `<<` are strings
- [x] A plain scalar that matches the timestamp page (a
      date; a date and time with `T`, `t` or spaces, a
      fraction, a time zone) resolves to
      `tag:yaml.org,2002:timestamp`, and the value function
      gives its text; tests cover each form of the page and
      texts next to them that are strings (`2001-12-14x`,
      `2001-1-1`)
- [x] Base-60 and long numbers cannot overflow or panic:
      tests cover a value past the range of the integer
      type
- [x] A loader option, off by default and named for what it
      does, lets the `%YAML` directive of a document choose
      its schema: below 1.2 the YAML 1.1 schema, 1.2 or
      higher Core; without the option, and for a document
      without a directive, the loader's schema applies as
      today, and `parse_events()` is not affected
- [x] `Document` records the schema it was resolved with
- [x] `Schema`, `Document` and `LoaderOptions` are
      `#[non_exhaustive]`
- [x] Loader tests: a multi-document text with mixed
      directives resolves each document with its own
      schema; a written tag is never resolved again under
      either schema
- [x] The conformance docs gain a section on the YAML 1.1
      schema that names its sources and its departures
- [x] `design-decisions.md` gains a section on the loader
      option that quotes the clauses it departs from
      (section 6.8: directives "must not be used to convey
      content information"; section 3.3.2: tag resolution
      "must not consider presentation details"; section
      6.8.1: "should process version 1.1 documents as if
      they were version 1.2") and says that the default
      stays conformant; its existing entry on `%YAML 1.1`
      quotes section 6.8.1 as the specification words it,
      and so do the two places in `prose.md` that speak of
      an "adjustment"; the section 6.8 row of `prose.md`
      names the option
- [x] Every text in the repository that describes this
      parser as a YAML 1.2 or YAML 1.2.2 parser says what
      it reads after this task. Today these are the
      Components row of the
      root `AGENTS.md`, the root `README.md`,
      `rlsp-yaml-parser/README.md`, `AGENTS.md`,
      `src/lib.rs` and the `description` in `Cargo.toml`
      there, `CONTRIBUTING.md` and
      `.github/ISSUE_TEMPLATE/bug_rlsp_yaml_parser.yml`
- [x] "The Type of a Scalar" in `rlsp-yaml-parser/AGENTS.md`
      no longer says that the code does not meet its rules,
      and the backlog entry on the type of a scalar holds
      no parser place
- [x] `.ai/backlog.md` gains an entry: a `%YAML 1.1`
      document gets no warning on the line breaks YAML 1.1
      knows and YAML 1.2 does not (U+0085, U+2028, U+2029),
      which section 6.8.1 recommends

### Task 5: Each document is read with the schema of its version

The server loads every text with Core and corrects one
check afterwards (`effective_yaml_type`). After this task
the document store loads with the YAML 1.1 schema where the
version says so, and every reader takes the version from
the document. Sections: YAML 1.2.2 section 6.8.1; JSON
Schema validation, `type`, `enum`, `const` and the string
keywords.

Review path: Security-Hybrid

- [x] The version of a document is its `%YAML` directive,
      else the modeline, else the setting, else 1.2; in a
      file with several documents each follows its own
      directive
- [x] A change of `yamlVersion` retypes open documents at
      once, without an edit; the formatter and the code
      actions read the text they produce the way the store
      read the document
- [x] Validation, the formatter, duplicate-key removal and
      the code actions take the version per document from
      the loaded document, not per file from the text
- [x] Every text that says the server's parse ignores
      `yamlVersion` or the `%YAML` directive is corrected;
      known today are the doc comment of `YamlVersion` in
      `server.rs` and the test-module comment in
      `validation/validators/yaml11_compat.rs`, which also
      calls the diagnostics version-agnostic
- [x] `effective_yaml_type` is gone, and so is the
      plain-or-quoted stand-in in
      `editing/formatter/dedup.rs`: duplicate-key removal
      compares the tag and the text the parser gives
- [x] Mode 1.1, with tests for each: `yes` passes
      `type: boolean` and an `enum` of booleans; `0755`
      passes `type: integer` and a `maximum` is checked
      against 493; `22:22` is the integer 1342; `!!str yes`
      against `type: boolean` is a type error
- [x] Mode 1.1: an ambiguous spelling that reads as a
      boolean or a number (`yes`, `0755`, `1_000`, `22:22`)
      at a string site gets `schemaUnquotedString` as the
      table in Context says, with a message that names YAML
      1.1 and the reading; `0899` at a string site gets
      nothing, and `8080` keeps `schemaType`
- [x] Mode 1.1: `pattern`, `minLength`, `maxLength` and
      `format` do not apply to a scalar read as a boolean
      or a number
- [x] Mode 1.1: a date (`2001-12-14`, plain) is a string
      for every schema check: it passes `type: string`, and
      `pattern`, `format` and `enum` see its text; at an
      integer site it gets `schemaType`; the outline shows
      it as a string; it gets no diagnostic that it does
      not get in mode 1.2; tests pin each
- [x] `rlsp-yaml/docs/feature-log.md` records, as rule 4 of
      "What the Server Answers" asks: every scalar tag that
      JSON Schema does not know counts as a string for
      schema validation (a YAML 1.1 timestamp read in mode
      1.1, a written `!!timestamp` or `!!binary`, a local
      tag), and a merge key `<<` is an ordinary key; the
      backlog entry on YAML that JSON Schema does not know
      loses its merge-key clause
- [x] A scalar with a written number tag whose text its
      document's schema does not read as that type
      (`!!int 0o17` in mode 1.1) keeps the type of its tag
      and gets no numeric check
- [x] A `%YAML 1.2` document in a file whose modeline or
      setting says 1.1 is read, validated and formatted in
      mode 1.2
- [x] The outline shows `yes` as a boolean in mode 1.1
- [x] Keys are compared as text in both modes: `yes:` and
      `true:` are no duplicate in mode 1.1, and `on:`
      matches a schema property `on`
- [x] Lifecycle tests: a setting change retypes an open
      document without an edit; a modeline; a multi-document
      file with one `%YAML 1.1` document; in a mode-1.1
      document that holds `yes`, a code action whose result
      `same_data` guards still applies
- [x] The backlog entry on duplicate-key removal taking the
      version from `yamlVersion` and not from `%YAML` is
      removed; the clause "in YAML 1.1 mode a plain `yes`
      passes `type: boolean`" leaves its entry; the backlog
      entry on the type of a scalar loses the places this
      task removes
- [x] `docs/configuration.md` describes `yamlVersion` by
      the rule and no longer as a parser limitation, and a
      user learns from it when to set `yamlVersion` to 1.1;
      the description of `rlsp-yaml.yamlVersion` in
      `integrations/vscode/package.json` says what the
      setting decides after this task and that a `%YAML`
      directive goes before it
- [x] Duplicate-key removal takes two keys for one only
      when the tag and the text are equal for every reader
      of the text: a YAML 1.2 reader, and a YAML 1.1 reader
      where the file's version is 1.1 or the document's
      directive is below 1.2. The tag of a key without a
      written tag comes from the parser. Tests pin, for a
      file of version 1.1, that `1e3:`/`"1e3":`,
      `0o17:`/`"0o17":`, `0899:`/`"0899":` and
      `yes:`/`true:` both stay, that a `%YAML 1.2` document
      there keeps `yes:`/`"yes":`, and that `a:`/`"a":` are
      one key (gate demand of the Security Engineer, see
      Decisions)
- [x] The settings carry the version of the setting alone
      through a reload; the modeline is read from each text
      at its load, and the formatter and the code actions
      take the version the store loaded the text with
      (gate demand of the Security Engineer, see Decisions)

### Task 6: Mode 1.2 hints at every diverging spelling, and a number site explains it

`yaml11_compat.rs` knows two forms through
`scalar_helpers`. After this task one function compares the
parser's two readings of a text, and every caller that
asks "does YAML 1.1 read this differently" uses it.
Sections: YAML 1.2.2 section 10.3.2; the YAML 1.1 type
pages; LSP `textDocument/publishDiagnostics` and
`textDocument/codeAction`.

Review path: Security-Hybrid

- [x] One function gives, for a text, how its YAML 1.2 and
      YAML 1.1 readings differ: a boolean in 1.1 only, a
      number in both with different values, a number in
      exactly one version; a date differs in nothing
- [x] In mode 1.2 a diverging spelling gets a hint:
      `yaml11Boolean` (Warning) and `yaml11Octal`
      (Information) as today, and the new `yaml11Number`
      (Information) for a number in exactly one version
      (`1_000`, `0b101`, `22:22`, `0o17`); mode 1.1 gets
      none of them
- [x] A plain scalar with a written tag gets none of
      `yaml11Boolean`, `yaml11Octal`, `yaml11Number` and
      `schemaYaml11Boolean`, and at a boolean site
      `schemaType` in place of `schemaYaml11BooleanType`;
      the tests that expect a hint or a quick fix on
      `!mytag yes` or `!!str yes`, wherever they are, assert
      the new outcome
- [x] `yaml11Number` offers a quick fix that writes a
      spelling both versions read alike and that keeps the
      YAML 1.2 reading: quotes where YAML 1.2 reads text,
      the decimal where it reads a number
- [x] `schemaYaml11NumberType` as the table in Context
      says, for `type`, `enum` and `const`: `1_000` or
      `22:22` at a number site in mode 1.2, `0o17` or `1e3`
      at a number site in mode 1.1; the message says what
      each
      version reads, and "Write as N" writes the decimal of
      the other version's value
- [x] `yes` against an `enum` or `const` of booleans in
      mode 1.2 gets `schemaYaml11BooleanType`, as against
      `type: boolean`
- [x] `0o17` at a string site in mode 1.2 gets
      `schemaUnquotedString`
- [x] An ambiguous spelling outside the rows of the table
      keeps the ordinary code, with a test for each: `yes`
      at an integer site in mode 1.1 gets `schemaType`
      whose message names boolean, and `0644` against an
      `enum` of strings that does not hold `0644` gets
      `schemaEnum`
- [x] For an untagged scalar `schemaYaml11Boolean`,
      `schemaYaml11BooleanType` and their quick fixes
      behave as before
- [x] `scalar_helpers.rs` is gone; `yaml11_compat.rs`, the
      schema checks and the code actions for these codes
      hold no list of YAML 1.1 words or patterns; the backlog
      entry on the type of a scalar loses the places this
      task removes
- [x] Unit tests cover each kind of difference and a text
      both versions read alike; lifecycle tests cover the
      new hint with its fix applied, the number-site error
      with its fix applied in each mode, and a disable
      comment for each new code
- [x] A quick fix of these codes is offered only where the
      condition of its diagnostic holds for the scalar in
      the document as the server read it, the document's
      version included (gate demand of the security
      pre-implementation assessment)
- [x] A quick fix writes a plain number only when both YAML
      versions read it back as the number meant; where no
      such spelling exists the scalar gets the ordinary
      code and no `yaml11Number` hint (gate demand of the
      security pre-implementation assessment)

### Task 7: Tests pin the formatter's quoting in mode 1.1

The formatter keeps the quotes and the tag of a string that
a YAML 1.1 reader may type (`reads_as_yaml_1_1_number`,
`yaml_1_1_reads_as_another_type` in
`editing/formatter/scalar_render.rs`). Its check is wider
than the YAML 1.1 schema, and the existing tests pin only a
few of its forms. This task adds tests only, so that Task 8
can change the check without changing output.

Review path: Reviewer-only

- [x] Tests assert, for mode 1.1 with
      `formatRemoveUnneededQuotes` and with
      `formatRemoveRedundantTags`, the output for one
      string of each form today's check keeps: every
      boolean word class, `_` in a number, binary, hex,
      octal and base-60 forms, a date, a comma, several
      dots, and forms the YAML 1.1 schema of Task 4 reads
      as text (`"1-2"`, `"1e"`, `"1e3"`, `"1:60"`, `"0_8"`)
- [x] A test pins that `!!timestamp 2001-12-14`,
      `!!bool yes` and `!!int 0x1F` keep their tags in mode
      1.1 with `formatRemoveRedundantTags`
- [x] The tests pass on the code before this task's commit
      changes anything else

### Task 8: The formatter's YAML 1.1 check is built on the parser

The check of Task 7 repeats the YAML 1.1 schema and adds a
safety net. This task takes the schema part from the parser
and keeps the rest. Output is unchanged except as
Decisions records. Sections: the YAML 1.1 type pages.

Review path: Security-Hybrid

- [x] The formatter asks the parser whether YAML 1.1 reads
      a text as another type, timestamps included; of its
      own check it drops the forms the parser's schema
      reads in full (the boolean words, the binary form)
      and keeps the rest whole, with the reason stated at
      that check (see Decisions)
- [x] The tests of Task 7, the formatter fixtures, the
      Prettier comparison (`tests/formatter_prettier.rs`)
      and the tests of `scalar_render.rs` pass with their
      assertions and expected outputs unchanged; which tag
      the formatter takes for redundant does not change
- [x] The backlog entry on the type of a scalar loses the
      place this task removes
- [x] In mode 1.1 a timestamp with a one-digit month or
      day and a time keeps its quotes and its `!!str` tag;
      no string that kept them before loses them (see
      Decisions)

### Task 9: Semantic tokens colour a scalar by its reading

`analysis/semantic_tokens.rs` classifies scalar text with
its own rules: `yes` is a keyword in both modes, `0x1F` and
`.inf` are no numbers. After this task the token type comes
from the node's resolved tag; a quoted scalar stays a
string. Sections: LSP `textDocument/semanticTokens`; YAML
1.2.2 section 10.3.2.

Review path: Reviewer-only

- [x] A plain scalar's token type follows its reading:
      `yes` is a string in mode 1.2 and a keyword in mode
      1.1; `0x1F`, `.inf` and `0644` are numbers
- [x] `semantic_tokens.rs` holds no pattern of a scalar
      spelling
- [x] The semantic-token tests assert the new types; a
      lifecycle test requests tokens for one document in
      each mode
- [x] A date in mode 1.1 is a string token
- [x] The backlog entry on the type of a scalar holds only
      the place Task 10 removes

### Task 10: The quoted-boolean action follows the parser's reading

"Convert quoted boolean to unquoted" in
`editing/code_actions/quoted_bool.rs` is offered where the
quoted text is `true` or `false`, by a comparison of its
own. After this task it is offered where the document's
schema reads the text, without quotes, as a boolean.
Sections: YAML 1.2.2 section 10.3.2; the YAML 1.1 bool
page; LSP `textDocument/codeAction`.

Review path: Security-Hybrid

- [x] The action asks the parser whether the schema of the
      document reads the quoted text as a boolean, and
      `quoted_bool.rs` holds no boolean word
- [x] Mode 1.2: the action is offered on `"true"`,
      `"True"`, `"FALSE"` and not on `"yes"`; mode 1.1: it
      is offered on `"yes"`, `"on"` and `"n"` too; tests
      pin each, and that the document read again holds a
      boolean at that place
- [x] The action is offered on a key as on a value, as
      today; a test pins it for `"true":` in mode 1.2 and
      `"on":` in mode 1.1. It is not offered on a key whose
      mapping has another key that reads as the same
      boolean under a YAML 1.2 or a YAML 1.1 reader, an
      alias key or a merge key, nor on a scalar inside a
      key that is a collection (see Decisions)
- [x] The tests of `quoted_bool.rs` and the code-action
      test files that cover it pass; an assertion changes
      only where it expected no action on a text the mode
      reads as a boolean, or an action on a scalar with a
      written tag (see Decisions)
- [x] The action is not offered on a scalar with a tag the
      author wrote (see Decisions)
- [x] The backlog entry on the type of a scalar is removed
      from `.ai/backlog.md`, and "The Type of a Scalar" in
      `rlsp-yaml/AGENTS.md` no longer says that the code
      and the feature log do not meet its rules
- [x] Every Decisions entry of this plan that binds later
      work is found in the repository without the plan: a
      rule in an `AGENTS.md`, a case with its reason in
      `rlsp-yaml/docs/feature-log.md` or in
      `rlsp-yaml-parser/docs/conformance/design-decisions.md`.
      The handoff lists each entry with its place

### Task 11: A YAML 1.1 timestamp follows its page's pattern

The YAML 1.1 schema reads `2001-12-14 21:59:43.10 -5` as a
timestamp, because the timestamp page shows it as an
example; the page's pattern takes blanks before `Z` only.
After this task the pattern decides and the text is a
string. `685.230_15e+03`, which the float page's pattern
does not take either, stays a float as a recorded
departure: every compared program reads a float. Sections:
`https://yaml.org/type/timestamp.html`, `float.html`.

Review path: Security-Hybrid

- [x] In `Schema::Yaml11`, a text with blanks before a
      numeric zone (`2001-12-14 21:59:43.10 -5`) resolves
      to a string, and `scalar_value` gives no value for it
      under a written `!!timestamp`; a text the pattern
      takes (`2001-12-14 21:59:43.10 Z`,
      `2001-12-14t21:59:43.10-05:00`) stays a timestamp;
      tests in `rlsp-yaml-parser/tests/yaml11_schema.rs`
      pin both, with the page's pattern as their source
- [x] `685.230_15e+03` stays a float; its test names the
      departure
- [x] Rule 5 of "The Type of a Scalar" in
      `rlsp-yaml-parser/AGENTS.md` says: a form departs
      from its type page only where the pattern takes it
      and no compared program reads a value of the page's
      type from it, or where the pattern does not take it
      and every compared program does; an example on the
      page decides nothing; the user decides each
      departure. It keeps its sentence that not-a-number
      out of a failed conversion counts as no such value,
      on which the departure for a dot without a digit
      rests
- [x] The section on the YAML 1.1 schema in
      `rlsp-yaml-parser/docs/conformance/design-decisions.md`,
      its text and its tables, lists `685.230_15e+03` as a
      departure with the programs and versions that read a
      float (PyYAML 6.0.2, libfyaml 1.0.0-rc2, go-yaml
      2.4.0 and 3.0.1, `yaml` 2.9.1, js-yaml 5.6.1), no
      longer lists the timestamp as one, names for it the
      programs that read a timestamp (PyYAML 6.0.2, `yaml`
      2.9.1, js-yaml 5.6.1) and those that read a string
      (libfyaml 1.0.0-rc2, go-yaml 2.4.0 and 3.0.1), names
      go-yaml and the
      JavaScript libraries in its table of compared
      programs, and holds no sentence that a departure is
      open for the user's review
- [x] The formatter's safety net
      (`looks_like_a_yaml_1_1_number` in `scalar_render.rs`)
      takes exactly the texts that `Schema::Yaml11`
      resolved to a timestamp before this task and to a
      string after it, and no other new text: the tests
      `a_file_of_yaml_1_1_keeps_a_timestamp_with_a_short_month_or_day`
      and
      `a_file_of_yaml_1_1_drops_the_quotes_of_a_text_that_is_no_timestamp`
      pass unchanged
- [x] With `formatRemoveDuplicateKeys` on, in a file of
      YAML version 1.1, a plain key that is a timestamp but
      for blanks before its offset and the same text in
      quotes both stay, as before this task; two such plain
      keys still lose the earlier one (gate demand of the
      Security Engineer, see Decisions)
- [x] The commit is marked as breaking for
      `rlsp-yaml-parser`

### Task 12: The setting `formatRemoveDuplicateKeys` is removed

With the setting on, the formatter removes all but the last
entry of equal keys. A duplicate key is an error in both
YAML versions, which entry is the right one is the
author's choice, and neither Prettier nor the Red Hat
server removes one. After this task the setting does not
exist; Tasks 15 and 16 give the author quick fixes.

Review path: Security-Hybrid

- [x] `YamlFormatOptions` has no `format_remove_duplicate_keys`,
      the settings reader no `formatRemoveDuplicateKeys`,
      and `editing/formatter/dedup.rs` and
      `flow_comments.rs` are deleted with their tests
- [x] A document with equal keys, formatted through the
      server's formatting handler by a client whose
      settings still hold `formatRemoveDuplicateKeys:
      true`, keeps every entry, and the server answers
      without an error; a lifecycle test pins it
- [x] The fixtures under `rlsp-yaml/tests/fixtures/formatter/`
      that set the key are deleted, and
      `rlsp-yaml/tests/prettier/` (expected outputs, the
      differences list, the formatter's outputs) is
      brought in line as the head of
      `tests/formatter_prettier.rs` says; no fixture sets
      the key, and no test but the lifecycle test above
      names it
- [x] The VS Code extension has no
      `rlsp-yaml.formatRemoveDuplicateKeys` in
      `package.json`, `src/config.ts` and its tests; its
      build, tests, typecheck and lint pass
- [x] `rlsp-yaml/docs/configuration.md` has no section for
      the setting, and no text in it, in `options.rs` or in
      the extension says that removing matches the YAML
      specification; `feature-log.md` has an entry that
      names the removal as a change users see and says
      that an old setting is ignored without a message,
      its earlier entries that describe the setting or
      duplicate-key removal are marked as replaced, the
      way the file marks them ("Replaced in part on …"),
      and no link in the docs points to the removed section
- [x] "Text the Server Writes" in `rlsp-yaml/AGENTS.md`
      says that the formatter never removes an entry
- [x] No entry of `.ai/backlog.md` names the setting,
      `dedup.rs` or `flow_comments.rs`: an entry that is
      about them alone is removed, and another loses that
      part

### Task 13: Quotes and tags go only where both YAML versions read the same data

`formatRemoveUnneededQuotes` and `formatRemoveRedundantTags`
ask today what the mode of the document reads, plus a
safety net whose wide part works in mode 1.1 only. After
this task one question decides in every file: do the Core
schema and the YAML 1.1 schema both read, from the text
without quotes or tag, the type and value it has with them?
The safety net stays as a named exception and applies in
every file, in the parts Context names. The mode no longer
changes what the formatter removes. Sections: YAML 1.2.2
section 10.3.2; the YAML 1.1 type pages.

Review path: Security-Hybrid

- [x] One function in `version_readings.rs` gives the tag
      both schemas give a plain text, or none where tag or
      value differ; `needs_quoting` and
      `Printed::resolved_tag` are built on it, and the
      formatter's own lists of reserved words
      (`always_reserved`) and its version parameters
      (`Directives::reader_version`, `declares_yaml_1_1`,
      the `version` of `needs_quoting`) are gone
- [x] With `formatRemoveUnneededQuotes`, in mode 1.2 and in
      mode 1.1 alike: `"yes"`, `"y"`, `"1_000"`, `"0b101"`,
      `"22:22"`, `"2001-12-14"`, `"0o17"`, `"1e3"`,
      `"0644"`, `"true"`, `"<<"` and `"="` keep their
      quotes; `"abc"` loses them; tests pin each in both
      modes
- [x] With `formatRemoveRedundantTags`, in both modes:
      `!!str yes`, `!!str 2001-12-14`, `!!int 012`,
      `!!int 0o17`, `!!float 1e3` and `!!bool yes` keep
      their tag; `!!int 1`, `!!int 0x1F`, `!!float 1.5`,
      `!!str abc` and `!!bool true` lose it; tests pin each
      in both modes
- [x] The safety net applies in every file. A string it
      takes keeps its quotes and its `!!str` tag in mode
      1.2 as in mode 1.1: `"1.2.3"`, `"192.168.1.1"`,
      `"8080:80"`, `"1,000"`, `"0:30"`, `"inf"`, `"nan"`,
      `"<<"`, `"="`, and `!!str 1.2.3`, `!!str inf`,
      `!!str <<`, `! <<`, `!!str =`. A tag of another type
      is judged by the question of both schemas alone
      (`!!int 1` loses it). Tests pin each in both modes
- [x] The formatter writes the same text for a document
      whether `yaml_version` is 1.1 or 1.2; a property test
      pins it with both settings on, over every input the
      formatter's data tests run (`rlsp-yaml/tests/inputs/`)
      and the spellings of the three criteria above
- [x] The data check of the formatter tests
      (`data_signature` in `rlsp-yaml/tests/loaded_data/`
      and its users) loads input and output with the Core
      schema and with the YAML 1.1 schema and compares each
      pair
- [x] A formatting request through the server on a file
      without a modeline, with both settings on, keeps
      `"yes"` and `!!int 0o17`; a lifecycle test pins it
- [x] In `rlsp-yaml/AGENTS.md`, the paragraph below the
      rules of "The Type of a Scalar" keeps its first
      sentence (code under `src/` takes type and value from
      the parser and holds no list of spellings of its
      own) and names the formatter's safety net as the one
      exception to it; its sentence on the exception is
      replaced by three statements. Reading and reporting
      follow the mode alone. What the formatter removes on its own does not
      depend on the mode: it removes quotes or a tag only
      where YAML 1.1 and YAML 1.2 read the same data
      afterwards, and beyond that the safety net keeps the
      quotes and the `!!str` tag of a string that a program
      more lenient than both schemas may type (measured:
      `0:30`, a lone `.`, `0_8`), out of caution toward
      programs nobody measured. A quick fix the author
      picks follows the mode, but one that rewrites a key
      cannot be applied where the new key would be the same
      key as another of its mapping under YAML 1.1 or YAML
      1.2: it is not offered, or offered disabled with its
      reason. Rule 5 says that a hint warns without a schema
      and exists only in mode 1.2, and that the explained
      error of rule 3 stands in both modes
- [x] `rlsp-yaml/docs/configuration.md` describes both
      settings by this rule, with a table of the spellings
      that keep quotes or tag, and names the safety net as
      a deviation with its reason; `feature-log.md` records
      the rule and the cases, and its earlier entries that
      tie kept quotes or tags to the YAML version are
      marked as replaced; the description of `yamlVersion`
      in the VS Code extension's `package.json` no longer
      says that the setting decides what the formatter
      removes
- [x] No formatter fixture ties the removal of quotes or
      tags to the mode, in its file name, its `test-name`
      or its text; a renamed fixture moves its files under
      `rlsp-yaml/tests/prettier/` with it
- [x] The backlog entry on `!!int 0o17` losing its tag in a
      file of YAML version 1.1 is removed

### Task 14: Two keys are the same key when the parser reads the same type and value

`duplicateKey` compares the text of two keys: `1:` beside
`"1":` is reported, `true:` beside `True:` is not. Both
YAML specifications compare tag and value. After this task
the validator compares what the parser reads in the
document's mode. Sections: YAML 1.2.2 and YAML 1.1, section
3.2.1.3.

Review path: Security-Hybrid

- [x] A module of `rlsp-yaml/src/` holds the reading of a
      key (null, boolean, integer, float, text with its
      tag, alias) and one function that finds the
      duplicates of a mapping under a schema; the validator
      uses it, and it holds no list of spellings
- [x] Mode 1.2, reported: `true`/`True`, `~`/`null`/an
      empty key, `0x1F`/`31`, `012`/`12`, `1.0`/`1.00`,
      `.inf`/`+.inf`, `0.0`/`-0.0`, `.nan`/`.NaN`,
      `0.1`/`0.10000000000000000001` (one 64-bit float),
      `a`/`"a"`, `yes`/`"yes"`, `<<` twice, `!!merge <<`
      beside `<<`.
      Not reported: `1`/`"1"`, `1`/`1.0`, an empty key
      beside `""`, `!!str 1`/`1`, `yes`/`true`. Tests pin
      each through the server's diagnostics
- [x] Mode 1.1, reported: `yes`/`true`, `yes`/`on`,
      `010`/`8`, `true`/`True`. Not reported:
      `yes`/`"yes"`, `2001-12-14`/`"2001-12-14"`,
      `!!str yes`/`yes`. Tests pin each through the
      server's diagnostics, for a modeline and for a
      `%YAML 1.1` document
- [x] Where the parser gives no value, or an infinity the
      text does not spell, two keys are the same key only
      when tag and text are equal: an
      integer outside 64 bits, for which it gives none
      (`99999999999999999999` beside
      `99999999999999999998` and beside
      `+99999999999999999999`), a decimal that overflows,
      for which it gives an infinity the text does not
      spell (`1e400` beside `.inf` and beside `1e401`), a tag
      whose text its type cannot read (`!!int abc` beside
      `!!int abd`), a tag the schema does not know (`!foo
      a` beside `a` and beside `!bar a`). A YAML 1.1
      timestamp is compared by its text
      (`2001-12-14` beside `2001-12-14 00:00:00 Z` is not
      reported). The same text with the same tag twice is
      reported. `9223372036854775807` beside
      `9223372036854775808` is not reported; in mode 1.1
      `0b_` beside `0x_` is not reported and `0b_` twice
      is. Tests pin each and name the Decisions entry on
      section 3.2.1.3
- [x] An alias key is a duplicate of an alias key of the
      same name only when no node between them defines
      the anchor anew; an alias key and the text `"*a"`
      are two keys; collection keys are not compared, as
      today. Tests pin each
- [x] Where the key and the nearest earlier entry it
      duplicates differ in their source text (`True` after
      `true`, `"a"` after `a`), the message names that
      earlier key and its line; where the two are written
      alike it stays `Duplicate key: '<key>'`. With three
      equal keys each message names the nearest earlier
      one; tests pin `true`/`True`/`TRUE` and `a`/`"a"`
- [x] Rule 4 of "The Type of a Scalar" in
      `rlsp-yaml/AGENTS.md` says: compared with the
      schema, a key is the text as written, in both modes;
      compared with another key of its mapping, it is its
      reading in the document's mode
- [x] `rlsp-yaml/docs/configuration.md` and
      `feature-log.md` describe the comparison with its
      cases, and
      `rlsp-yaml-parser/docs/conformance/design-decisions.md`
      gives "`<<` is a string" without the sentence that a
      key is the text as written; `feature-log.md` records
      the departures from section 3.2.1.3 with their
      reasons, and its earlier entries that say keys are
      compared as text are marked as replaced
- [x] No comment or test under `rlsp-yaml/` says that two
      keys are compared as text or that `duplicateKey`
      ignores the YAML version (so the test at the end of
      `validation/validators/yaml11_compat.rs`)
- [x] `scripts/perf-guard.sh` reports no case of the
      validator above its limit against `HEAD` before the
      task (`validate_duplicate_keys`, `parse_and_validate`,
      `server_did_change`); the handoff names the counts

### Task 15: Quick fixes remove one entry of a duplicate key

`duplicateKey` has no quick fix. After this task it offers
"Remove this entry" and "Remove the earlier entry on line
N", in both modes, on the diagnostic, which stands on the
later key. Section: LSP `textDocument/codeAction`.

Review path: Security-Hybrid

- [x] Both fixes are offered on a `duplicateKey`
      diagnostic; each deletes the text of one entry and
      leaves every other byte of the file; the fix finds
      its pair with the function of Task 14 and is not
      offered where the document no longer holds the
      duplicate
- [x] With more than two equal keys, the fix on an entry
      names and removes the nearest earlier one; a test
      pins three
- [x] The fixes work on an entry in a block mapping, on the
      first entry after `- `, on an explicit entry (`? a`
      and `: 1`), in a flow mapping, as the last entry of
      the file without a final line break, with CRLF line
      ends and after a byte order mark; a test pins each
      through the server's code-action handler and loads
      the result
- [x] The document loaded from the result equals the tree
      before without that entry; where it would not, or
      where a comment of the entry would be lost or move
      to another entry, the fix is offered disabled with
      its reason (rule 2 of "Text the Server Writes")
- [x] A fix is offered disabled with its reason, and
      removes nothing, for an entry whose key is an alias
      or a merge key and for an entry that defines an
      anchor an alias outside it uses; tests pin each
- [x] `configuration.md` lists the fixes at `duplicateKey`,
      and `feature-log.md` records them

### Task 16: A key that only YAML 1.2 takes for a duplicate is explained

`yes:` beside `"yes":` is one key for YAML 1.2 and two keys
for YAML 1.1. A file written for a YAML 1.1 program is
correct there, and in mode 1.2 the bare error does not say
so. After this task the message explains it, and a quick
fix marks the file as YAML 1.1. Sections: YAML 1.2.2 and
YAML 1.1, section 3.2.1.3; LSP `textDocument/codeAction`.

Review path: Security-Hybrid

- [x] In mode 1.2, where exactly one earlier entry has the
      same reading and the YAML 1.1 schema reads two
      different keys from the pair (`yes`/`"yes"`,
      `0o17`/`15`, `012`/`12`, `1e3`/`1000.0`), the
      `duplicateKey` message says that YAML 1.2 reads one
      key and YAML 1.1 two; in mode 1.1 no message names
      YAML 1.2; tests pin both through the server's
      diagnostics
- [x] On such a diagnostic the fix "Treat this file as YAML
      1.1" is offered beside the fixes of Task 15; its
      title adds "(yes, no, on, off are booleans)" where
      one of the two keys is a YAML 1.1 boolean word. It
      writes the modeline
      `# yaml-language-server: $yamlVersion=1.1` through
      the module that reads modelines
      (`schema/association.rs`)
- [x] The fix is not offered in a document with a `%YAML`
      directive. It is offered disabled with its reason
      where the file read as YAML 1.1 holds a duplicate key
      anywhere (`yes: a` beside `true: b` in another
      mapping or document), and where the new line would
      push another modeline of the file (`$schema`,
      `$tags`) out of the lines the server reads modelines
      from; tests pin each
- [x] The modeline replaces an existing `$yamlVersion`
      modeline comment and stands after a byte order mark
      and before any directive; tests pin each, and that
      the server reads the result in mode 1.1 without the
      diagnostic
- [x] Rule 1 of "Diagnostics" in `rlsp-yaml/AGENTS.md`
      says that a fix offered disabled with its reason
      counts as the fix an explanation brings: the reason
      tells the author what to do by hand
- [x] `configuration.md` describes the message and the fix
      at `duplicateKey`; `feature-log.md` records them

### Task 17: The quoted-boolean action's key lookup and collision check are shared

`quoted_bool.rs` finds a scalar that is a value or a key,
with the other keys of its mapping, and judges whether a
rewritten key would collide with one of them under both
YAML versions; both are private to it and know booleans
only. Task 18 needs the same for another reading, and the
plan for GitHub issue 125 for `yaml11Boolean` on keys.
After this task both are shared; the action behaves as
before.

Review path: Security-Hybrid

- [x] The lookup (`Found`, `find_quoted_scalar`) lives in a
      shared module of `editing/code_actions/` and takes
      the test "is this the scalar" from its caller
- [x] The collision check answers "may this key be the same
      key as that reading under this schema" for any
      reading, built on the key reading of Task 14; an
      alias key and a merge key still count as a collision
- [x] `quoted_bool.rs` uses both and holds no copy; every
      existing test of the action, its fixtures under
      `rlsp-yaml/tests/fixtures/code_actions/` included,
      passes without a changed assertion

### Task 18: A key that is an integer outside 64 bits gets a warning and a fix

Programs disagree on a mapping key that is an integer
outside the signed 64-bit range: some round it, so that two
different keys become one and the last entry wins without
a message (Context, "Large integer keys, measured"). The
duplicate-key check of Task 14 compares such keys by their
text and cannot see it. After this task the server warns
on such a key and offers to quote it, which keeps it
distinct in every measured program. Sections: YAML 1.2.2
section 10.3.2; LSP `textDocument/codeAction`.

Review path: Security-Hybrid

- [x] A validator of its own reports the code
      `largeIntegerKey` as a warning on a plain, untagged
      mapping key that the schema of its document reads as
      an integer without a value and whose text the Core
      schema's float form reads as a number; one function
      in `version_readings.rs` answers this for the
      validator and the fix, and no code under
      `rlsp-yaml/src/` holds a list of spellings for it
- [x] Reported in both modes: `99999999999999999999`,
      `-99999999999999999999`, `9223372036854775808`,
      `07777777777777777777777`; in mode 1.2 only
      `0099999999999999999999`. Not reported:
      `9223372036854775807`, `-9223372036854775808`,
      `0x1FFFFFFFFFFFFFFFFF`,
      `0o7777777777777777777777`, in mode 1.1 `0b_`, `0x_`
      and `99_999_999_999_999_999_999`, the number as a
      value or a sequence item, in quotes, or with a
      written tag. Tests pin each through the server's
      diagnostics, mode 1.1 by a modeline and by `%YAML 1.1`
- [x] The message says that programs read the number
      differently and that some round it, so that two
      different keys become one; it does not name a bit
      width. Both suppression comments switch the code off
- [x] The fix "Make the key text" names the quoted key in
      its title, writes the key in double quotes and leaves
      every other byte of the file; tests pin it through
      the server's code-action handler for a block mapping,
      a flow mapping, an explicit entry (`? key`) and a key
      with an anchor, and that the result loads with a
      string key and without the warning
- [x] The fix is offered disabled with its reason, and
      changes nothing, where another key of the mapping
      would be the same key as the quoted one under the
      Core or the YAML 1.1 schema (`"N"`, `'N'`, `!!str N`
      beside `N`), where the mapping has an alias key or a
      merge key, where the key lies inside a collection
      key, where an alias uses the key's anchor, and where
      the result does not load to the same tree with that
      key as a string (a block key of 1024 digits); it is
      not offered where the document no longer holds such
      a key. Tests pin each
- [x] With `formatRemoveUnneededQuotes`, the formatter
      keeps the quotes the fix wrote; a test pins it
- [x] The validator runs where the server validates a
      document and is in the validator lists of
      `rlsp-yaml/tests/corpus_invariants/`; the bench
      `parse_and_validate` is not changed
- [x] Rule 5 of "The Type of a Scalar" in
      `rlsp-yaml/AGENTS.md` says that a warning about what
      programs make of a number is no hint about the other
      version: it is given in either mode, wherever that
      mode's reading meets its condition
- [x] `configuration.md` describes the code, its fix, and
      what it leaves out (integers between 2^53 and the
      signed 64-bit range, which JavaScript programs
      round; hexadecimal, `0o`, binary, base-60 and `_`
      forms; keys with a written tag; values); `feature-log.md` records the warning with
      the measured programs and their versions; the lists
      of diagnostics in `rlsp-yaml/README.md` and the VS
      Code extension's `README.md` name it
- [x] Every item of the Decisions entry "Not in this
      revision" stands as an entry in `.ai/backlog.md`
- [x] Every Decisions entry of this revision that binds
      later work is found in the repository without the
      plan: a rule in an `AGENTS.md`, a case with its
      reason in `rlsp-yaml/docs/feature-log.md` or in
      `rlsp-yaml-parser/docs/conformance/design-decisions.md`.
      The handoff lists each entry with its place

## Decisions

- **The parser reads, the server reports.** Reading a
  leading-zero decimal as a number and YAML 1.1 as a parser
  schema follow from the project rules "the parser is the
  authority on valid YAML" and "settings that change parsing
  belong as `rlsp-yaml-parser` options". The alternative,
  retyping in the server, needs the same correction at four
  checks, and the one that exists has already drifted: in
  mode 1.1 `yes` passes `type: boolean` while `enum` sees
  the text
- **This plan ends a departure from YAML 1.2.2 section
  10.3.2:** leading-zero decimals as text (conformance
  decision S4). Its reason, that the server needs the text
  reading to hint at octal intent, no longer holds
- **The `%YAML` directive chooses the schema: a departure
  from YAML 1.2.2 in three clauses** (user decision of
  2026-12-20, with the clauses in view). Section 6.8:
  "Directives are a presentation detail and must not be
  used to convey content information". Section 3.3.2: tag
  resolution "must not consider presentation details".
  Section 6.8.1: a version 1.2 processor "should process
  version 1.1 documents as if they were version 1.2".
  Reason: the document names its version, and libfyaml
  (`--schema auto`), the JavaScript library `yaml`,
  yaml-language-server and go-yaml v2 read its scalars by
  it (run on 2026-12-20); without it every file that
  declares YAML 1.1 gets false hints. The departure lives
  in a loader option that is off by default, so the parser
  itself stays conformant
- **Mode 1.1 is the YAML 1.1 types, not the YAML 1.1
  syntax.** The parser reads every document with the
  productions of YAML 1.2.2; U+0085, U+2028 and U+2029 are
  no line breaks in either mode. The warning section 6.8.1
  recommends for them in a `%YAML 1.1` document is not
  given, as today, and goes to the backlog (user decision
  of 2026-12-20)
- **The YAML 1.1 type pages decide what mode 1.1 reads**
  (user decision of 2026-12-20). Other programs disagree
  with one another and decide nothing. So `1e3` is a string
  (the float pattern asks for a dot and a signed exponent;
  PyYAML and libfyaml read it so, the JavaScript library
  and go-yaml v2 read a number), `22:22` is the integer
  1342, `y` and `n` are booleans, and `0x_` and `0b_` are
  an integer with no value. Two departures, where the float
  pattern is defective and no compared program reads a
  number (run on 2026-12-20; not-a-number out of a failed
  conversion is no number): a text with more than
  one dot (`1.2.3`) is a string, as PyYAML, libfyaml,
  go-yaml and the JavaScript library read it; a dot without
  a digit (`.`, `-.`, `+.`) is a string, as PyYAML,
  libfyaml and go-yaml read it, while the JavaScript
  library fails to convert it and gives not-a-number. Read
  by the pattern, every `context: .` would get a hint in
  mode 1.2 and an error at a string site in mode 1.1 (the
  lone dot: user decision of 2026-12-20)
- **In mode 1.1 the parser reads a timestamp, and schema
  validation takes it for a string** (user decision of
  2026-12-20, under rule 4 of "What the Server Answers").
  JSON Schema has no type for a date, and the schema checks
  already take every tag they do not know for a string. So
  a date gets the same diagnostics in both modes and no
  hint. Not caught: at a string site PyYAML and the
  JavaScript library hand their program a date object
- **Which tag `formatRemoveRedundantTags` removes does not
  change.** The formatter removes a tag only where readers
  agree on the untagged reading, so `!!timestamp
  2001-12-14` and `!!bool yes` keep their tags in mode 1.1:
  a YAML 1.2 reader would load a string without them. Part
  of the safety net below
- **Rule 3 covers the cases in which a fix exists** (user
  decision of 2026-12-20). The explained error always
  brings a quick fix; where neither quotes nor the other
  version's reading satisfy the site, the ordinary error
  stands, whose message names the type that was read
- **Numbers are equal by value in `enum`, `const` and
  `uniqueItems`** (user decision of 2026-12-20). JSON
  Schema says so in every draft. Visible: `1.0` passes
  `const: 1`, and `[1, 1.0]` now fails `uniqueItems`
- **Duplicate-key removal keeps `012:` next to `"012":`**
  after Task 3. It compares the tag and the text of a key;
  a YAML 1.2 reader loads the number 12 and the text `012`,
  two keys, and removing one would lose data
- **The quoted-boolean action follows the mode** (Task 10).
  Follows from rule 2 and from "the server never reads a
  scalar itself": the action says "this text, unquoted, is
  a boolean", which is a reading. Visible: it is also
  offered on `"True"` and `"FALSE"`, and in mode 1.1 on
  `"yes"`, `"on"`, `"y"` and their like. On a key it is
  offered as on a value, as today: the author asks for it,
  and rule 4 speaks of how the server compares a key, not
  of what an action may write
- **`=` and `<<` stay strings.** `=` (the YAML 1.1 value
  type) marks a default value inside a mapping and has no
  reading as a scalar value of its own; `<<` is a key, and
  a key is text (rule 4). Schema validation keeps treating
  a merge key as an ordinary key
- **Completion quotes a string value that a plain scalar
  would not load as** (gate demand of the Reviewer on
  Task 3). With `0644` a number, completing the enum string
  `"0644"` as plain text would write a value the same task
  flags. The same held before for `"123"`, `"true"` and
  `"null"`, and one decision by the parser's reading covers
  all of them. Mode 1.1 spellings (`"yes"`) are not covered
- **Between Task 3 and Task 5, mode 1.1 reads a
  leading-zero number as YAML 1.2 does** (interim state
  inside this plan; decided by the lead under the user's
  standing instruction of 2026-12-21 to decide questions
  that come up during the work and list them for the
  acceptance). Task 3 changes the Core reading, and a
  document in mode 1.1 is read with the Core schema until
  Task 5. Until then, in mode 1.1: `0899` at a string site
  gets a false `schemaType` error and passes an integer
  site; `0644` at an integer site passes and its bounds
  are checked against 644, not 420; `0644` at a string
  site gets the ordinary `schemaType`, not the explained
  error, whose message would name a YAML 1.2 reading.
  Before Task 3 each of these scalars was a string in mode
  1.1, which was wrong for `0644` too. Task 5's criteria
  on mode 1.1 end all four. Nothing is released between
  the two tasks
- **`0899` in mode 1.1 is a string** (no YAML 1.1 integer
  row matches it) and gets no diagnostic at a string site;
  in mode 1.2 it is the number 899 and gets one
- **A string site is an error, not a warning, in both
  modes.** `8080` at a string site is an error today; a
  leading-zero number is treated no more mildly
- **A leading-zero decimal counts as ambiguous even where
  both versions read the same value (`007`).** At a string
  site the zero is lost in either version; it gets the
  explained error, and no version hint
- **`schemaYaml11Octal` is removed without an alias.** A
  comment that disabled it no longer applies; the release
  carries other breaking changes, and who had silenced the
  warning sees the error once
- **`yaml11Octal` needs different values.** It is a hint
  that the versions disagree; `007` is 7 in both. Follows
  from rule 5
- **The `yaml11Octal` quick fixes are named by intent** and
  include `0o755`, which a strict YAML 1.1 reader takes as
  text: the octal spelling stays readable as a file mode,
  and the fix name says which version it is for
- **The `%YAML` directive goes before modeline and setting,
  per document.** The directive is what every program that
  reads the file sees. `%YAML 1.0` reads as 1.1 and a
  version above 1.2 as Core, following the pattern at
  `editing/formatter/options.rs` (`version < (1, 2)`)
- **A `yamlVersion` change reloads open documents at
  once.** Follows the pattern of the nesting limit in
  `document_store.rs`: an input of the load is kept with
  the stored value
- **A written tag ends the version hints (Task 6) and
  decides the numeric checks (Task 2).** Follows from rule
  1: the author fixed the type, so a statement about an
  untagged scalar no longer applies. `!!bool yes` gets no
  hint; that a strict YAML 1.2 reader rejects it is another
  statement than the hint's
- **A tag whose text the schema cannot read gives no
  value.** `!!int 0o17` in mode 1.1 computed 15 before; a
  reading that has no answer is "unknown", and the numeric
  checks are skipped
- **The string keywords follow the reading too** (gate
  demand of the Reviewer on Task 2). Follows from the rule
  "A type of YAML that JSON Schema does not know counts as
  a string in schema validation" (`rlsp-yaml/AGENTS.md`):
  `!custom abc` passed `type: string` while `minLength`,
  `pattern` and `format` skipped it, because that one check
  read the tag itself. Visible: such a scalar now gets the
  string checks
- **`yaml11Number` is Information, like `yaml11Octal`.**
  The new forms are rarer than the boolean words, and a
  Warning on every `22:22` would bury the others
- **`1.0` stays no integer** (user decision of
  2026-12-20). JSON Schema validation (Draft-06 and later)
  says an integer is any number with a zero fractional
  part, Draft-04 says otherwise, and the server does not
  read the draft a schema declares yet. The plan that reads
  `$ref` by the declared draft changes the one function of
  Task 2; the backlog entry stays
- **Where a YAML 1.1 type page's pattern contradicts the
  page's own example, the example decides** (Task 4; decided
  by the lead under the user's standing instruction of
  2026-12-21, open for the user's review at the
  acceptance). Two texts: `685.230_15e+03` is a float (the
  float pattern takes no `_` after the dot), and
  `2001-12-14 21:59:43.10 -5` is a timestamp (the pattern
  takes blanks before `Z` only). Both are the pages' own
  examples of their types, and PyYAML 6.0.2 reads both so;
  libfyaml 1.0.0-rc2 reads the float and takes the
  timestamp for a string. `design-decisions.md` lists them
  with the two departures the user decided on 2026-12-20.
- **Duplicate-key removal compares two keys under every
  reader of the text** (Task 5; gate demand of the Security
  Engineer's pre-implementation assessment, taken without a
  new approval because it tightens the task). Follows from
  the entry "Duplicate-key removal keeps `012:` next to
  `"012":`": removing a key that some reader takes for
  another key loses data. The readers are a YAML 1.2
  reader and, where the file's version is 1.1 or the
  document's directive is below 1.2, a YAML 1.1 reader.
  Visible: in a file of version 1.1 `1e3:` stays next to
  `"1e3":`, and a `%YAML 1.2` document there keeps `yes:`
  next to `"yes":`; `a:` and `"a":` are one key in both
  versions, where version 1.1 kept them as two before
- **The settings carry no modeline** (Task 5; gate demand
  of the same assessment). A reload after a change of
  `yamlVersion` passes the setting's version, and each
  text's modeline is read at its load; the formatter and
  the code actions take the version the store loaded the
  text with, not the settings of the moment. Otherwise a
  reload would give one file's modeline to every open
  document, or a code action would compare its result
  under another version than the document was read with
- **A string site explains only what a quick fix can
  mend, in mode 1.1 as in mode 1.2** (Task 5, decided by
  the lead under the user's standing instruction, open for
  the user's review). In mode 1.1 the explanation
  `schemaUnquotedString` is given for a leading-zero
  decimal and for a number or boolean that YAML 1.2 reads
  as another type or value; its message shortens a text
  longer than 100 characters (hardening the Security
  Engineer recommended). `0o17` at a string site in mode
  1.2 follows in Task 6, as planned
- **The formatter keeps a safety net wider than the YAML
  1.1 schema (Tasks 7 and 8), and its quoting lists for
  every mode stay** (`always_reserved`,
  `looks_like_number`, `<<` and `=` in `node_to_doc.rs`).
  They answer "may some reader type this", not "what does
  this version read"; unquoting `"2001-12-14"` or `"inf"`
  would put data at risk
- **A quick fix holds its diagnostic's condition, and a
  written number reads back in both versions.** Gate
  demand of the Security Engineer on Task 6, built in
  without a new approval because it only tightens the
  task. A diagnostic comes from the client and can be
  stale: each quick fix of the YAML 1.1 codes checks the
  condition of its diagnostic again on the scalar and on
  the version of its document. A fix writes a plain number
  only when both versions read it back as the number
  meant. Where no such spelling exists (`1e20`, an integer
  beyond 64 bits) the number site keeps the ordinary code
  and a number of YAML 1.2 alone gets no `yaml11Number`
  hint, which narrows the second criterion of Task 6: rule
  1 of "Diagnostics" in `rlsp-yaml/AGENTS.md` wants a fix
  with every explained diagnostic. The `yaml11Octal` fix
  "Octal number for YAML 1.2" is read back by YAML 1.2
  alone, as its title says, and is no longer offered for
  an octal too large for 64 bits. Open for the user's
  review.
- **The formatter's check of Task 8 keeps one string more,
  and its own part stays whole.** Two departures from the
  wording of Task 8, both built in without a new approval;
  open for the user's review. First, output changes for
  one class of string: in mode 1.1 a YAML 1.1 timestamp
  that writes its month or day with one digit and has a
  time (`2001-1-1 1:00:00`) now keeps its quotes and its
  `!!str` tag. The check before asked for `dddd-dd-dd`,
  removed both, and a YAML 1.1 reader then loaded a
  timestamp for a string: a defect at the baseline, which
  the first criterion ("timestamps included") ends. A
  comparison of the old and the new check over generated
  strings found no other difference; it samples and
  enumerates within bounds and is no proof over all
  strings. Second, a gate demand of the Security Engineer:
  the formatter's own part keeps its three forms unchanged
  (number alphabet, `0x`, date head) although they overlap
  what the parser reads, because cutting the overlap out
  would narrow a safety net for no gain; only the boolean
  words and the binary form go, which the parser's schema
  reads in full
- **The quoted-boolean action is not offered where its
  result would not be that boolean and nothing more**
  (Task 10). Two cases, both built in without a new
  approval and open for the user's review. First, a gate
  demand of the Security Engineer: on a key whose mapping
  already has a key that reads as the same boolean (`yes:`
  beside `"on":` in mode 1.1, `true:` beside `"True":`),
  or an alias key or a merge key `<<`, whose content the
  check does not follow. The keys are compared under the
  YAML 1.2 reader and under the YAML 1.1 reader, whatever
  the version of the document, as duplicate-key removal
  compares them (gate demand of the Reviewer: `yes:`
  beside `"True":` in a `%YAML 1.2` document is one key
  for a YAML 1.1 program that ignores the directive). A
  program that loads the result takes the two
  keys for one and drops a value, and the duplicate-key
  diagnostic compares keys as text and stays silent. For
  the same reason the action is not offered on a scalar
  inside a key that is a collection (`["on"]: b`): that
  key could become equal to another key, and the check
  compares scalar keys only. This
  narrows "on a key it is offered as on a value" in the
  entry on the action above. Second, decided by the lead
  under the user's standing instruction of 2026-12-21:
  on a scalar with a written tag (`!!str "true"`, `!mytag
  "true"`, `!!bool "yes"`). The tag stays in the file and
  fixes the type (rule 1), so the result is no new boolean
  under a title that promises one; the wider set of words
  would have offered that on new inputs. The action was
  offered on `!mytag "true"` before, and the tests that
  pinned it now assert no action, which departs from the
  fourth criterion of Task 10 as approved
- **Revision of 2026-12-22: reading and reporting follow
  the mode alone; what the server removes on its own does
  not depend on the mode** (user decision of 2026-12-22,
  after the review of Tasks 1 to 10). The three removal
  settings were to act only where YAML 1.1 and YAML 1.2
  read the same data afterwards; hints about the other
  version stay in mode 1.2 only. A version the author
  wrote (`%YAML 1.2`) is treated like a defaulted one: no
  warning at a place a setting leaves alone. Supersedes
  "Which tag `formatRemoveRedundantTags` removes does not
  change", and "The formatter's check of Task 8 keeps one
  string more"; of "The formatter keeps a safety net wider
  than the YAML 1.1 schema" it supersedes the mode split
  and the list `always_reserved`, whose words both schemas
  read as another type than a string, while
  `looks_like_number` and the cases `<<` and `=` stay
- **The guarantee binds the formatter, not a quick fix**
  (follows from the two user decisions "what the server
  removes on its own does not depend on the mode" and "the
  quoted-boolean action stays as built"). The formatter
  acts without the author looking at each place; a quick
  fix is picked by the author for one place and follows
  the mode. A quick fix that rewrites a key cannot be
  applied where the new key would be the same key as
  another of its mapping under either version: it is not
  offered, as the quoted-boolean action does it, or
  offered disabled with its reason
- **`formatRemoveDuplicateKeys` is removed** (user decision
  of 2026-12-22, answer C on the question of the removal
  settings). A duplicate key is an error under both
  specifications, the author chooses the entry, and
  Prettier and the Red Hat server remove none. Supersedes
  "Duplicate-key removal keeps `012:` next to `"012":`" and
  "Duplicate-key removal compares two keys under every
  reader of the text". Visible: with the setting on,
  `a: 1` and `a: 2` printed `a: 2`; both now stay with the
  error. An old setting is ignored without a message
  (follows the pattern of `SettingsRead::from_json`:
  unknown keys are ignored)
- **Two keys are compared by the parser's reading in the
  document's mode** (user decision of 2026-12-22). Both
  specifications compare tag and canonical form. The
  checked criterion of Task 5 "Keys are compared as text
  in both modes: `yes:` and `true:` are no duplicate in
  mode 1.1" read rule 4 too widely and is superseded for
  the comparison of two keys; `on:` still matches a schema
  property `on`. Results that change, mode 1.2: no longer
  reported `1`/`"1"`, an empty key/`""`, `!!str 1`/`1`,
  `!foo a`/`a`, `!!int abc`/`abc`, `*a`/`"*a"`, `*a` twice
  with `&a` defined anew between; newly reported
  `true`/`True`, `~`/`null`/an empty key, `0x1F`/`31`,
  `012`/`12`, `1.0`/`1.00`, `.inf`/`+.inf`, `0.0`/`-0.0`,
  `.nan`/`.NaN` (section 10.2.1.4 gives both one canonical
  form), and two texts of one 64-bit float (`0.1` and
  `0.10000000000000000001`: the parser reads one value
  from both, and so does every program that loads floats
  as 64-bit). Mode 1.1: newly reported
  `yes`/`true`, `010`/`8`; no longer reported
  `yes`/`"yes"`, `2001-12-14`/`"2001-12-14"`. Unchanged:
  `a`/`"a"` and `<<` twice reported, `1`/`1.0` not
- **Departures from section 3.2.1.3 that Task 14 keeps.**
  The section makes two scalars equal when tag and
  canonical form are equal.
  (1) `!!merge <<` beside `<<` is reported though the tags
  differ: both are the merge key of their mapping, and the
  parser reads `<<` as a string (shown to the user in the
  settled list of 2026-12-22).
  (2) An integer outside 64 bits and a decimal that
  overflows are compared by text, so `99999999999999999999`
  beside `+99999999999999999999` is not reported: the
  parser gives no value for the integer, and for the
  decimal an infinity that the text does not spell, and a
  missed duplicate costs less than a report on two
  different numbers.
  (3) A YAML 1.1 timestamp is compared by its text, so two
  spellings of one instant are not reported: the parser
  gives a timestamp no canonical form.
  (4) Collection keys are not compared, and an alias key
  is compared by its name alone: not with the text it
  stands for, and not with an alias of another name, or of
  the same name defined anew, that stands for an equal
  node. The plan for the remaining finds on keys takes
  them (user decision of 2026-12-22).
  (5) Two texts that round to one 64-bit float (`0.1` and
  `0.10000000000000000001`) are one key though their
  canonical forms differ: the parser reads one value from
  both (follows from the decision that two keys are
  compared by the parser's reading).
  (2) and (3) are the user's decision of 2026-12-22
- **Where the parser gives no value, or an infinity the
  text does not spell, two keys are the same only with
  equal tag and text** (requirement of the
  Security Engineer's advice of 2026-12-22: an unknown
  value must never make two different keys one)
- **The message names the nearest earlier key where the
  two source texts differ** (user decision of 2026-12-22).
  With `true` beside `True`, or `31` beside `0x1F`, the
  reader cannot see from `Duplicate key: 'True'` which key
  is meant. Quotes count as a difference; the nearest
  earlier entry is the one the fix of Task 15 removes
- **The fixes stand on the diagnostic, which stands on the
  later key** (corrected with Task 15: not every quick fix
  of the server stands on a diagnostic, `tab_to_spaces.rs`
  and `quoted_bool.rs` offer theirs by position; the reason
  is the last sentence of this entry). From there the author removes either entry. A
  second diagnostic on the earlier key would report one
  duplicate twice
- **A fix that cannot be applied is offered disabled with
  its reason** (follows the pattern of `tab_to_spaces.rs`
  and `flow_to_block.rs`, and rule 2 of "Text the Server
  Writes" for a comment). Rule 1 of "Diagnostics" is
  completed to say that such a fix counts as the fix an
  explanation brings (user decision of 2026-12-22):
  otherwise the validator would have to work out, for each
  message, whether a fix can be applied
- **The explained duplicate and the modeline fix** (user
  decision of 2026-12-22). Explained is every pair that is
  one key in mode 1.2 and two under the YAML 1.1 schema,
  not only boolean words (follows from "reading and
  reporting follow the mode alone"). With three or more
  equal keys the explanation is given only where exactly
  one earlier entry has the same reading. In a document
  with `%YAML 1.2` the explanation stays and only the
  modeline fix is missing, since the directive outranks
  the modeline
- **The safety net stays as a named exception and applies
  in every file, in its whole width** (user decisions of
  2026-12-22). It keeps the quotes and the `!!str` tag of
  strings neither schema types: measured programs type
  some of them (`0:30`, a lone `.`, `0_8`, short dates),
  and the rest stays out of caution toward programs nobody
  measured. Visible in mode 1.2 with
  `formatRemoveUnneededQuotes`: `"1.2.3"`, `"192.168.1.1"`,
  `"8080:80"` and `"1,000"` keep their quotes, which they
  lost before; no measured program types these four, and
  Ruby's Psych was not run. A tag of another type is not
  the net's matter, so `!!int 1` loses its tag
- **Quotes and tags that change with the revision.** Mode
  1.2, kept where removed before: `"yes"`, `"y"`,
  `"1_000"`, `"0b101"`, `"22:22"`, `"2001-12-14"`,
  `!!str yes`, `!!str 2001-12-14`, `!!int 012`,
  `!!int 0o17`, `!!float 1e3`, and the quotes and the
  `!!str` tag of the strings the safety net took in mode
  1.1 only (`"1.2.3"`, `!!str 1.2.3`). Mode 1.1, kept where
  removed before: `!!int 0o17`; removed where kept before:
  `!!int 1`, `!!int 0x1F`, `!!float 1.5`. The `!!str` tag
  and the quotes of `<<`, `=`, `inf` and `nan` stay in
  both modes, as before
- **A YAML 1.1 type page's pattern decides; its example
  decides nothing** (user decision of 2026-12-21, answer B,
  with the rule sharpened at the user's word). Supersedes
  "Where a YAML 1.1 type page's pattern contradicts the
  page's own example, the example decides".
  `2001-12-14 21:59:43.10 -5` is a string: the pattern
  does not take it, and not every compared program reads a
  timestamp (PyYAML 6.0.2, `yaml` 2.9.1 and js-yaml 5.6.1
  do; libfyaml 1.0.0-rc2 and go-yaml 2.4.0 and 3.0.1 read
  a string). `685.230_15e+03`
  stays a float as a departure: PyYAML 6.0.2, libfyaml
  1.0.0-rc2, go-yaml 2.4.0 and 3.0.1, `yaml` 2.9.1 and
  js-yaml 5.6.1 all read a float. The formatter's safety
  net takes, from the same task on, the texts the schema
  no longer reads as timestamps, so that no quotes it
  keeps today are lost (follows from the decision that the
  net stays)
- **The quoted-boolean action stays as built** (user
  decision of 2026-12-22): it is offered by the mode's
  reading and judges collisions under both versions,
  because it rewrites a key. The first case of "The
  quoted-boolean action is not offered…" stands
- **Explained schema errors stay in mode 1.1** (user
  decision of 2026-12-22): `schemaYaml11NumberType` and
  `schemaUnquotedString` name the YAML 1.2 reading there
  too. They are the explained error of rule 3, not a hint;
  Task 13 writes the difference into rule 5
- **A large integer key gets a warning and a quote fix, in
  this plan** (user decision of 2026-12-22, after the
  Security Engineer's advice). The departures (2) and (3)
  from section 3.2.1.3 stay; the warning covers what no
  comparison can: two different numbers that a program
  rounds to one key. The limit is the signed 64-bit range:
  from 2^53 on JavaScript programs round too, but a
  warning there would mark ordinary 17- to 19-digit IDs
  that Go and Python read exactly (named on the user's
  decision card). Between 2^63 and 2^64−1 the warning is
  given although go-yaml 3.0.1 reads such keys exactly, as
  an unsigned integer; JavaScript programs round them. Reading such a key as text was declined:
  `N` beside `"N"` would become one key, which all measured
  programs but one read as two, and Task 15 would offer to
  delete an entry
- **What the warning leaves out, and that it stands in
  both modes** (settled by the lead, shown to the user in
  the settled list of 2026-12-22). Hexadecimal keys are
  left out as the Security Engineer's advice allows
  (go-yaml reads a large one as a string); `0o`, binary,
  base-60 and `_` forms follow from the trigger, which
  asks the parser two questions and holds no list of
  spellings (rule "code under `src/` holds no list of
  spellings of its own"). Of these, go-yaml 3.0.1 merges
  two keys of the `_` form (`99_999_999_999_999_999_999`
  beside `…_998`), and in mode 1.1 two keys of the form
  `0099999999999999999999`, the way the warning exists
  for; they are left out all the same. A key with a
  written tag is left out too (go-yaml 3.0.1 rejects
  `!!int 99999999999999999999` with an error). The warning
  is not bound to mode 1.2: it is about programs, not
  about the other YAML version, and is given in either
  mode wherever that mode's reading meets its condition.
  No severity setting (follows the Non-Goal on workspace
  switches)
- **The key lookup and the collision check are shared
  before the warning is built** (Task 17; user decision of
  2026-12-22 on the design report's preparatory refactor).
  Without it the fix of Task 18 copies both from
  `quoted_bool.rs`, and the plan for GitHub issue 125
  copies them again
- **`find_plain_scalar` stays as it is** (follows from the
  decision that quick fixes for `yaml11Boolean` on keys
  belong to the plan for GitHub issue 125): widened to
  keys, it would offer the fixes of three other codes on
  keys without a collision check
- **Not in this revision** (user decisions of 2026-12-21
  and 2026-12-22): the hint dropped where the explained
  error stands, and quick fixes for `yaml11Boolean` on
  keys, go to the plan for GitHub issue 125; duplicates
  between collection keys, and between an alias key and a
  text or another alias that stand for an equal node,
  goto-definition with an anchor defined anew, the outline
  text of a collection key, `uniqueItems` and the quoting
  of completion labels go to a plan of their own before
  the release

- **Gate demand on Task 11: duplicate-key removal keeps
  the pair the parser no longer tells apart.** Found by the
  Security Engineer's pre-implementation assessment of
  2026-12-22: once the YAML 1.1 schema reads
  `2001-12-14 21:59:43.10 -5` as a string, `dedup.rs`
  would take that plain key and the same text in quotes
  for one key and remove the earlier entry, although
  PyYAML and the JavaScript libraries read two keys. Task
  11 gives such a plain key a discriminator of its own, so
  its commit loses no entry that the code before it kept.
  Task 12 removes the setting and this code with it.

- **Gate demand on Task 13: more spellings than the list
  of the revision names.** From the Security Engineer's
  pre-implementation assessment of 2026-12-22. An integer
  whose value is not known keeps its tag in both modes
  (`!!int 99999999999999999999`, `!!int 0x_`; mode 1.2
  removed the first before): nothing says that both
  schemas read the same number, and the rule gives no
  common tag where a value is not known. The safety net
  takes its strings in every file, so a string of dots off
  the start of a line (`a: "..."`) keeps its quotes in
  mode 1.2, as it did in mode 1.1. The data check of the
  tests loads with each schema whatever a `%YAML`
  directive says, and fails where one of the two loads
  fails
- **Gate demands on Task 14.** From the Security Engineer's
  assessments and the Reviewer's first verdict of
  2026-12-22. (1) The reading of an alias key holds the
  anchor it refers to, the last one of its name that starts
  before the alias in its document; no node between two
  entries is searched. The result is that of the criterion,
  without a cost that grows with the square of the mapping.
  (2) A decimal too small for a float is the float zero, so
  `1e-400` is the same key as `0.0` and as `1e-500`: a case
  of departure (5), pinned with tests and named in the
  feature log. (3) Keys of one fingerprint are read once
  more and compared by their readings; the fingerprint
  leaves the tag out. (4) Whether two keys are written
  alike is decided from their source text, which the
  parser's `LineIndex` gives through the new `text_of`; a
  quoted key is shown in its quotes
- **Gate demands on Task 15.** From the Security Engineer's
  assessments and the Reviewer's first verdict of
  2026-12-22. (1) One request builds its index of duplicate
  keys once and checks the fixes of at most eight
  diagnostics; the fixes of further ones are offered
  disabled, never unchecked, since each check loads the
  text. (2) Every alias outside the entry is resolved to
  its anchor; the fix is disabled where that anchor lies in
  the entry. (3) A comment disables the fix where it stands
  in the removed text, on a line of the entry (in a flow
  mapping: before the closing brace), on a line of its own
  directly above an entry that starts its line, or below
  the entry and indented deeper. A comment above a blank
  line, and one after the closing brace, do not. (4) The
  modelines the server reads are the same before and after.
  (5) The text after the edit is loaded and compared per
  document: markers, directives, the tree without that
  entry, the comment texts. (6) No fix where two reported
  keys share a range; a merge key is told by its reading.
  (7) Every case runs with `\r\n`, with a lone `\r`, after
  a byte order mark and as a second document after one.
  Accepted risks: an edit carries no document version; a
  fix can delete a large subtree; an entry that ends in a
  nested `|+` scalar leaves its blank lines
- **Gate demands on Task 16.** From the Security Engineer's
  pre-implementation assessment of 2026-12-22; the first two
  narrow the criterion "replaces an existing `$yamlVersion`
  modeline comment". (1) Only the first line that reads like
  the modeline is considered, and it is rewritten only where
  the parser knows it as a comment; otherwise the modeline
  becomes the new first line. Such a line can be text of a
  block or quoted scalar, and rewriting it would change the
  data. (2) It is not rewritten where the comment holds
  white space in its value: a note of the author would be
  lost. (3) No explanation and no fix where YAML 1.1 reads
  no value from one of the two keys (`!!float 1` beside
  `1.0`, `!!int 0o17` beside `15`): that YAML 1.1 reads two
  keys would be a guess. (4) Message and fix use one
  predicate on the stored documents; the fix does not read
  the message. (5) The text with the modeline is loaded once
  for a request. From the Reviewer's first verdict: the
  reason of the fix disabled for another modeline tells the
  author to move that modeline further up. Accepted risks:
  the fix changes how the whole file is read, values
  included; in a file read as YAML 1.1, pairs without a
  YAML 1.1 value are not reported
- **Gate demands on Task 17.** From the Security Engineer's
  pre-implementation assessment of 2026-12-22. (1) The
  shared lookup asks its caller's test for scalars only, so
  that a caller cannot get a collection as the found
  scalar. (2) The collision check keeps its order of
  checks, and its doc comment says that the reading must be
  one under the same schema as the reader. (3) The new
  module tests readings that are no boolean, since no
  production code calls that part before Task 18
- **Gate demands on Task 18.** Four, each beyond the task's
  criteria. From the Security Engineer's pre-implementation
  assessment of 2026-12-22: (1) in one request the fix is
  checked for at most eight diagnostics of the code,
  counted before the search; beyond them it is offered
  disabled with a fixed reason. (2) The fix is disabled
  where a merge key brings the key's mapping into another
  mapping, through an alias, a list, an inline mapping or
  an alias to a sequence: the quoted key would stand beside
  the plain key of that mapping, which the comparison of
  the two trees does not see. (3) The fix is disabled where
  the mapping holds the same integer key a second time:
  with one of the two in quotes the `duplicateKey` error
  would disappear and both entries would stay. From the
  Reviewer: (4) the fix is disabled where an alias may
  bring the key's mapping into a key that is a collection,
  judged by names alone and so more often than a duplicate
  could arise. Accepted risks named by the Security
  Engineer: the edit carries no document version; the fix
  changes the key's type, so a program that reads the whole
  number no longer finds the entry under the number; two
  spellings of one number (`N` beside `+N`) are two keys
  after the fix; the forms the warning leaves out stay
  without a warning; in a file of several megabytes with
  eight or more such keys in the requested lines a request
  takes a few seconds

## Non-Goals

- YAML 1.1 warnings on keys the schema names, `serverInfo`,
  the README example for Neovim and the CI job for the
  stack tests: the plan for GitHub issue 125 (separate plan
  after this one). It adds `yaml11Number` to the codes it
  filters on a named key, drops the hint where the
  explained error stands, and gives `yaml11Boolean` its
  quick fixes on keys
- Duplicates between collection keys, and between an alias
  key and a text or another alias that stand for an equal
  node, goto-definition with an anchor defined
  anew, the outline text of a collection key, `uniqueItems`
  for collections, aliases and large integers, and the
  quoting of completion labels (separate plan after this
  one)
- `$ref` read by the draft a schema declares, and `1.0` as
  an integer by that draft (separate plan after this one)
- Aliases at typed sites; they keep the type "unknown"
- A setting that switches the new diagnostics off for a
  workspace; the disable comments and `yamlVersion` cover
  it
