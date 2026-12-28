# rlsp-yaml

YAML language server with a built-in formatter. See `README.md` for usage,
`docs/configuration.md` for the settings, and `docs/feature-log.md` for the
feature decisions.

## Text the Server Writes

The formatter and the code actions both write YAML text, and the code actions
print through the formatter (`format_subtree`). Everything that writes YAML
text follows these rules in this order; an earlier rule wins over a later one.

1. **The output loads and keeps the data.** It loads with `rlsp-yaml-parser`
   and gives the same data — see Crate Boundaries in the root `AGENTS.md`.
   The formatter never removes an entry, not even one of two with equal
   keys: which entry is right is the author's choice.
2. **Every comment stays at its entry.** No comment is deleted or moved.
   - A code action that cannot keep a comment at its entry is offered disabled
     with the reason. The one exception is the comment after the closing
     bracket of a flow collection, which "to block style" puts on the line of
     the key or above the sequence item — `docs/feature-log.md` describes it.
   - The formatter cannot be offered disabled. The comment positions it does
     not keep yet are deviations from this rule: `docs/feature-log.md` names
     them, and a change adds no new one.
3. **The style follows Prettier.** Where rules 1 and 2 leave a choice, the
   output is what Prettier prints for YAML.
4. **A deviation from Prettier that stays has a reason and an entry in
   `docs/configuration.md`, or it is an option.** A difference that has
   neither is work still to do, not a style of its own.

Before a question of style is decided, read in the
[YAML 1.2.2 specification](https://yaml.org/spec/1.2.2/) whether it counts the
spelling in question as content or as a presentation detail, and name the
section with the question. Memory is not a check. A spelling the specification
counts as content, or one that changes how a reader's schema resolves a node,
is a matter of rule 1, not of style. Where the specification calls it a
presentation detail, the specification decides nothing and rules 2 to 4 do.

## What the Server Answers

Completion, hover, diagnostics and every other answer to the editor follow
these sources in this order; an earlier one wins over a later one.

1. **The AST says what the document holds.** See "One parser, one AST" in the
   root `AGENTS.md`.
2. **The Language Server Protocol says how the server answers.** A form that
   the protocol ties to a client capability goes only to a client that
   announced it.
3. **JSON Schema says what a schema means.** A keyword means what the draft
   says that the schema declares in `$schema`. A schema that declares none is
   read as Draft-07. A keyword that only another draft knows is still read,
   since it has one meaning.
4. **Where YAML holds what JSON Schema does not know — an alias, a merge key,
   a tag — the user decides,** and `docs/feature-log.md` records the decision.
5. **Where no specification decides, the user decides,** and
   `docs/feature-log.md` records the decision. Red Hat's yaml-language-server
   is a sparring partner, not a source: what it does is a second opinion. The
   settings and comment forms its users bring along keep working here.

The code does not meet rules 2 and 3 everywhere yet. `.ai/backlog.md` holds
the known places, and a change adds no new one.

## The Type of a Scalar

How the server treats tags and YAML versions is decided by the user (rules 4
and 5 above). The parser reads a scalar and the server reports — see "The parser
reads, the server reports" in the root `AGENTS.md`.

Terms:

- **Mode 1.1, mode 1.2** — the YAML version a document is read with: its
  `%YAML` directive, else the `$yamlVersion` modeline of its file, else the
  setting `yamlVersion`, else 1.2. The mode chooses the types of plain scalars
  and nothing else.
- **Written tag** — a tag the author wrote on the node.
- **Reading** — the type and value the parser gives a scalar in its mode.
- **Ambiguous spelling** — a plain scalar without a written tag that the two
  YAML versions read with a different type or value as schema validation sees
  them, or that is a decimal integer with a leading zero.
- **Site** — a place where the schema accepts a type other than that of the
  scalar's reading, through `type`, `enum` or `const`.

Rules:

1. **A written tag fixes the type of its scalar,** in both modes. No hint about
   the other version applies to it.
2. **An untagged scalar has the reading the parser gives it in the document's
   mode** — the schema of that YAML version ("The Type of a Scalar" in
   `rlsp-yaml-parser/AGENTS.md`), not what one program or another makes of it.
3. **Where the schema wants another type and the spelling is ambiguous, the
   server explains and offers a fix wherever a fix exists:** where the text in
   quotes, or the other version's reading, satisfies the site. The diagnostic
   says what the version reads, and a quick fix writes an unambiguous
   spelling. Where no such spelling exists, the ordinary type error stands.
   The schema overrides nothing; it shows what was meant.
4. **Looked up in the schema, a key is the text as written,** in both modes:
   by `properties`, `patternProperties`, `additionalProperties`, `required`,
   the dependency keywords and `unevaluatedProperties`. **Checked against
   `propertyNames`, it is its reading in the document's mode:** the key node
   itself is validated, a key that is a collection in full, and a keyword for
   strings does not test a key that is no string. An alias there — as the
   key, inside a key that is a collection, or inside the node an alias in a
   key refers to — stands for the node it refers to, and every finding about
   that node stands on the alias, as an ordinary error. Looked up in the
   schema, an alias key has no name and is skipped. **Compared with another key
   of its mapping, it is its reading in the document's mode** too: two keys
   are the same key when the parser reads the same type and value in them
   (`src/mapping_keys.rs`). Where the parser gives no value, or an infinity
   the text does not spell, they are the same only with equal tag and text.
5. **Hints about the other version exist only in mode 1.2.** A hint warns
   where no schema says what was meant. For a key the schema of the file
   says it by naming the key at its place, as completion would offer it
   there: such a key gets no hint, unless the setting
   `yaml11KeysFollowSchema` asks for it. A schema cannot name a key that is
   a collection, and an alias key has no name, so a key in or below one
   keeps its hint. A lookup that does not end within its step budget names
   nothing. On every other key the hint stands, and
   schema validation gives no warning about the other version there; a
   scalar inside a key that is a collection is no key itself. A scalar
   carries one diagnostic about the versions: the explained error of rule 3
   before the schema's warning that the other version reads a boolean, and
   that warning before the hint. The stronger one says what the schema
   wants. The fix of an explained error satisfies its site, and a weaker
   diagnostic beside it would add only fixes that do not; the schema's
   warning offers the same fixes as the hint about a boolean. A diagnostic
   that a comment suppressed drops no other. The explained
   error of rule 3 stands in both modes. A warning about what programs make
   of a number is no hint about the other version: it is given in either
   mode, wherever that mode's reading meets its condition
   (`src/validation/validators/large_integer_keys.rs`).
6. **On a key, a hint offers only a spelling that leaves the versions
   agreed on the key.** The hint about a boolean offers the one fix that
   keeps the key text: the boolean in its place is another key than the one
   the document holds. The boolean is offered on a key only by the explained
   error of rule 3, where the schema itself wants a boolean as the key. The
   hint about an octal number offers a key no `0o` spelling, which YAML 1.1
   reads as text. The hint's message names only what its fixes write.

Code under `src/` takes the type and the value of a scalar from the parser
and holds no list of spellings of its own. One exception stands: the
formatter's safety net (`is_in_the_safety_net` in
`src/editing/formatter/scalar_render.rs`).

Three statements say what follows the mode:

- **Reading and reporting follow the mode alone.**
- **What the formatter removes on its own does not depend on the mode.** It
  removes quotes or a tag only where YAML 1.1 and YAML 1.2 read the same data
  afterwards. Beyond that the safety net keeps the quotes and the `!!str` tag
  of a string that a program more lenient than both schemas may type
  (measured: `0:30`, a lone `.`, `0_8`), out of caution toward programs
  nobody measured. A tag of another type is judged by the two schemas alone.
- **A quick fix the author picks follows the mode.** One that rewrites a key
  cannot be applied where the new key would be the same key as another of
  its mapping under YAML 1.1 or YAML 1.2: it is not offered, or offered
  disabled with its reason.

A type of YAML that JSON Schema does not know counts as a string in schema
validation; `docs/feature-log.md` records each such type.

## Diagnostics

What every diagnostic owes its reader:

1. **A diagnostic that explains a spelling brings a quick fix.** Where no fix
   exists, the ordinary diagnostic stands; a special message without a fix
   helps nobody. A fix offered disabled with its reason counts as the fix:
   the reason tells the author what to do by hand.
2. **A quick fix that changes what a reader loads says so in its title.** Its
   title names the result, not the mechanism.
3. **Every diagnostic has a code that the suppression comments switch off,**
   and `docs/configuration.md` describes the code.
4. **A statement about what a program reads is measured, not remembered.**
   Run the program and name its version with the result; other tools are a
   second opinion, as rule 5 of "What the Server Answers" says.
5. **A quick fix checks the condition of its diagnostic again.** A
   diagnostic can be stale, so the fix serves only the scalar whose token is
   the diagnostic's exact range, never another one on its line, and reads
   that scalar and the YAML version of its document anew. A fix that writes a
   plain scalar writes only a spelling that reads back as the value meant, in
   every version its title speaks for.

6. **A diagnostic about YAML embedded in a string stands on that string.**
   The string is the place in the document that the author can change and
   that a suppression comment names; of content in content it is the
   outermost one. No quick fix can rewrite text inside a string, so by rule 1
   the content gets no diagnostic that explains what a YAML version reads:
   the ordinary diagnostic of the keyword stands. The string itself keeps the
   diagnostics and fixes of its own spelling.

`docs/configuration.md` does not meet rule 3 for every code yet.
`.ai/backlog.md` holds the known places, and a change adds no new one.

## Release-Only Stack Tests

The `#[ignore]` cases of `tests/lsp_lifecycle/stack_depth.rs` hold only in
a release build, each in a process of its own, so `cargo test` does not run
them. The `stack-depth` job of `.github/workflows/ci.yml` runs every case
the test binary lists. A change to code that recurses over a document runs
them locally, with the command in their `#[ignore]` reason.
