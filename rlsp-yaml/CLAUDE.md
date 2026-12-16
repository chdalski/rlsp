# rlsp-yaml

YAML language server with a built-in formatter. See `README.md` for usage,
`docs/configuration.md` for the settings, and `docs/feature-log.md` for the
feature decisions.

## Text the Server Writes

The formatter and the code actions both write YAML text, and the code actions
print through the formatter (`format_subtree`). Everything that writes YAML
text follows these rules in this order; an earlier rule wins over a later one.

1. **The output loads and keeps the data.** It loads with `rlsp-yaml-parser`
   and gives the same data — see Crate Boundaries in the root `CLAUDE.md`.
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
