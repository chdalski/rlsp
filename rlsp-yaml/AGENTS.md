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
