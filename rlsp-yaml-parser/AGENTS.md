# rlsp-yaml-parser

Spec-faithful streaming YAML 1.2.2 parser; its loader can also type plain scalars
by the YAML 1.1 schema. Exposes two independently
conformance-tested APIs: a flat event stream (`parse_events()`) and an AST
loader (`load()`). See `README.md` for usage and `docs/conformance/README.md`
for full conformance status.

## Conventions

<!-- Agents: add non-obvious project conventions discovered during work — things a future agent would need to know to avoid mistakes. One line each. Remove when no longer true. -->

- Public `pub struct` and `pub enum` types must be `#[non_exhaustive]` — internal evolution stays semver-compatible for external consumers; mark individual variants `#[non_exhaustive]` when they gain new fields.

## Spec and Reference Parser

Every change to parser behavior must conform to the YAML 1.2.2 spec. A green test suite does not show that: the yaml-test-suite misses many shapes, so a change can pass it and still reject valid YAML or accept invalid YAML.

1. **Read the spec.** Look up the production or prose that decides the changed behavior in the [spec text](https://yaml.org/spec/1.2.2/) and name it in the handoff. Memory is not a check.
2. **Compare with libfyaml to find differences.** Compare `parse_events` with `fy-tool --testsuite <file>` from the newest [libfyaml release](https://github.com/pantoniou/libfyaml/releases), pre-releases included, on the changed inputs and the yaml-test-suite inputs, and compare with the last `rlsp-yaml-parser-v*` tag so that everything since the release is covered. libfyaml is a sparring partner, not a source: the comparison finds shapes the test suite misses, and it decides nothing. The distro package in the devcontainer is older and has no `fy-tool`; build the release tarball outside the repo.
3. **Settle each difference by the order of sources.** An explicit yaml-test-suite case decides; without one, the spec's productions; without those, its prose. Where that order decides, fix the parser if it is the wrong side, and otherwise do nothing: no entry and no question to the user. Where it does not decide — the spec is silent, ambiguous, or contradicts itself — report the case to the user with the productions and with libfyaml's reading as a second opinion. The user decides; no agent decides alone. That decision goes into `docs/conformance/design-decisions.md`.

## The Type of a Scalar

The parser alone says what type and value a scalar has — see "The parser reads, the server reports" in the root `AGENTS.md`.

1. **A tag the author wrote fixes the type.** No schema resolves that scalar again.
2. **Without a written tag, the schema of the load decides.** The caller chooses the schema by YAML version; it never passes a reading of a single value.
3. **The Core schema follows YAML 1.2.2 section 10.3.2,** by the order of sources above.
4. **The YAML 1.1 schema follows the YAML 1.1 type pages** ([int](https://yaml.org/type/int.html), [float](https://yaml.org/type/float.html), [bool](https://yaml.org/type/bool.html), [null](https://yaml.org/type/null.html), [timestamp](https://yaml.org/type/timestamp.html)). The pages decide, as the specification does for YAML 1.2.2. Other programs are compared to find differences and decide nothing: they disagree with one another. Compare at least libfyaml (`fy-tool --generic --schema yaml1.1 --mode json <file>`; without `--generic` the schema has no effect) and PyYAML (`yaml.safe_load`), and name each program's version with the result.
5. **A form departs from its type page only where the page's pattern takes it and no compared program reads a value of the page's type from it, or where the pattern does not take it and every compared program does;** not-a-number out of a failed conversion counts as no such value. An example on the page decides nothing. The user decides each departure, and `docs/conformance/design-decisions.md` records it.
6. **The `%YAML` directive chooses the schema only through an opt-in loader option.** It departs from sections 6.8, 6.8.1 and 3.3.2 of the specification by user decision, is off by default, and `docs/conformance/design-decisions.md` records it with the other departures. `parse_events()` and a `load()` without the option stay conformant.

The schema a YAML version chooses types plain scalars only: the syntax is YAML 1.2.2 for every document.

## Conformance Sync

<!-- Agents: update this table when new enforcement sites or conformance consumers are added. When fixing a conformance finding, update the corresponding docs/conformance/ entry and add a /// doc comment at the enforcement site in the same commit. -->

The parser enforces YAML 1.2.2 BNF productions and normative prose. When
adding or changing enforcement, keep the following locations in sync:

| Source of truth | Consumers | Sync when |
|-----------------|-----------|-----------|
| Enforcement site in source (e.g., `chars.rs`, `directive_scope.rs`) | `docs/conformance/bnf-§N.md` entry for the affected production | Any change to character-set predicates, tag validation, schema matchers, or indent enforcement |
| `docs/conformance/design-decisions.md` | Feature log (`docs/feature-log.md`) user-facing entries | Stricter-than-spec or formally-accepted-lenient decision added or changed |
| `docs/conformance/README.md` pass-rate table | README.md conformance section | Conformance pass rate changes |
