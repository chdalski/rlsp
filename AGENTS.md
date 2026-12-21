# The Rust Language Server Project

A collection of language server implementations written in Rust, built entirely by AI agents. No human-written application code — every line of source is authored, reviewed, and committed by AI. The purpose is to provide users with small, fast implementations with minimal memory footprint.

## Build and Test

### Rust

```sh
cargo fmt              # format
cargo clippy --all-targets  # lint (zero warnings enforced)
cargo build            # build
cargo test             # run all tests
cargo bench            # run benchmarks (Criterion)
cargo clean            # clean stale build artifacts
```

> After a Rust toolchain change (e.g. a `rustup` update or bumping the
> pinned `channel` in `rust-toolchain.toml`), run `cargo clean` before
> trusting a clippy result — the incremental clippy cache does not re-lint
> unchanged code, so it silently under-reports lints introduced/tightened
> by the new toolchain. CI does clean builds, so an incremental local pass
> is not equivalent.

### Performance Guard

```sh
scripts/perf-guard.sh            # compare instruction counts with the last release (needs valgrind)
bash scripts/perf-guard-test.sh  # test the guard's comparison (no valgrind; cargo test does not run it)
```

### VS Code Extension

```sh
cd rlsp-yaml/integrations/vscode
pnpm install       # install dependencies
pnpm run build     # bundle extension (esbuild)
pnpm run test      # run unit tests (vitest)
pnpm run test:integration  # run VS Code integration tests (requires display; use xvfb-run -a on Linux)
pnpm run typecheck # typecheck without emitting (fast local gate; test:integration also runs tsc)
pnpm run audit     # pnpm audit gate (low+ severity; exceptions via pnpm.auditConfig.ignoreCves, see Conventions)
pnpm run lint      # lint TypeScript source
pnpm run format    # check formatting (prettier)
```

### Zed Extension

Built on Zed's registry toolchain (Rust 1.90), not the root pin. `RUSTUP_TOOLCHAIN` takes precedence over `rust-toolchain.toml`:

```sh
rustup toolchain install 1.90 --profile minimal --target wasm32-wasip2 --component clippy  # once
RUSTUP_TOOLCHAIN=1.90 cargo build --release --manifest-path rlsp-yaml/integrations/zed/Cargo.toml --target wasm32-wasip2
RUSTUP_TOOLCHAIN=1.90 cargo clippy --manifest-path rlsp-yaml/integrations/zed/Cargo.toml --all-targets --target wasm32-wasip2 -- -D warnings
```

### Claude Code Plugin

```sh
claude plugin validate --strict rlsp-yaml/integrations/claude-code  # validate plugin.json / .lsp.json
claude plugin validate --strict .                                  # validate the repo-root marketplace.json
cargo test -p rlsp-yaml --test claude_code_stdio_smoke              # LSP initialize/didOpen smoke test
```

## Components

| Path | Purpose |
|------|---------|
| `rlsp-fmt/` | Generic Wadler-Lindig pretty-printing engine |
| `rlsp-yaml/` | YAML language server |
| `rlsp-yaml/integrations/claude-code/` | Claude Code plugin for rlsp-yaml |
| `rlsp-yaml/integrations/vscode/` | VS Code extension for rlsp-yaml |
| `rlsp-yaml/integrations/zed/` | Zed extension for rlsp-yaml |
| `rlsp-yaml-parser/` | Spec-faithful streaming YAML 1.2 parser; types scalars by YAML 1.2 or YAML 1.1 |

## Language

Project language: English. Everything written to the
repository — code, comments, docs, tests, commit messages,
plans — is in English, regardless of the language the
user chats in. Chat replies may use the user's language.

Format tokens stay verbatim in every language: Conventional
Commit types (`feat`, `fix`, ...), plan header fields,
status values, and section headings, and programming-language
keywords.

## Conventions

<!-- Agents: add non-obvious project conventions discovered during work — things a future agent would need to know to avoid mistakes. One line each. Remove when no longer true. -->

- Workspace lint inheritance — root `Cargo.toml` defines `[workspace.lints]`, crates inherit via `lints.workspace = true`
- Clippy pedantic + nursery at warn; selected lints at deny; `warnings = "deny"`
- Maximum TypeScript strictness — `tsconfig.json` extends `@tsconfig/strictest`, ESLint uses `strictTypeChecked` + `stylisticTypeChecked`
- Automated releases via release-plz; tag format: `<package>-v<version>`. VS Code extension uses CalVer tags: `vscode-v<YYYY.MM.NN>`; Zed extension uses semver tags: `zed-v<semver>`
- Agents must not edit `version = "..."` fields in any `Cargo.toml` — release-plz owns version progression from conventional commits; milestone bumps (e.g., 0.x → 1.0) are user-directed and applied as a single deliberate commit
- Conventional commits required — changelogs auto-generated via git-cliff
- The Zed crate (`rlsp-yaml/integrations/zed/`) follows Zed's registry toolchain (Rust 1.90), not the root pin: its `rust-version` must not exceed it, and the `check` job in `zed-release.yml` fixes it via `RUSTUP_TOOLCHAIN`; raise both only after checking Zed's registry CI
- OIDC trusted publishing to crates.io — no `CARGO_REGISTRY_TOKEN` secret needed
- pnpm as Node.js package manager
- A pnpm override is redundant only when every direct dependent's *declared* range is bounded at or above the advisory's patched floor — an observed resolved version above the floor proves nothing, since it reflects resolver preference (mirror state, store contents, incremental lockfile history)
- A CVE goes into the VS Code extension's `pnpm.auditConfig.ignoreCves` only when its vulnerable code is unreachable from runtime or user input and either the code is dev-only or its patched release is in a major that a dependent cannot run with and that has no release that can; each entry's reason and revisit trigger go in the comment on the `Audit dependencies` step of `.github/workflows/vscode-extension.yml`
- AI-written project — external contributions via GitHub issues only
- Each `rlsp-<language>` crate must have `README.md`, `docs/configuration.md`, `docs/feature-log.md`
- Root `README.md` is landing page; crate `README.md` is self-contained for users; `docs/configuration.md` is pure settings reference; `docs/feature-log.md` is user-facing feature decisions only — internal refactors and implementation rewrites do NOT go there (commit history + plan files carry that record)
- Workspace path dependencies must include a `version` field — `cargo publish` rejects path-only deps
- Use `#[expect(lint, reason = "...")]` instead of `#[allow(lint)]` — enforced by `allow_attributes = "deny"` and `allow_attributes_without_reason = "deny"` in workspace lints
- `clippy.toml` at the workspace root configures test-specific lint allowances (`allow-unwrap-in-tests`, `allow-expect-in-tests`, `allow-panic-in-tests`, `allow-indexing-slicing-in-tests = true`) — `unwrap_used`, `expect_used`, `panic`, and `indexing_slicing` do not need `#[expect]` suppression in test code
- Every commit that changes a file under `rlsp-yaml/integrations/claude-code/` must also bump `plugin.json`'s `version` in the same commit — see Claude Code Plugin Versioning below
- A plan whose commits change a file under the `src/` directory of `rlsp-yaml-parser`, `rlsp-yaml` or `rlsp-fmt` runs the performance measurement `scripts/perf-guard.sh` at its end, before the user review. It needs `valgrind` on `PATH` and libfyaml where the linker finds it; the script's header and its list of guard cases say what it measures and against which reference
- A benchmark case the guard measures keeps its name and its input and measures through `Bencher::iter`: the guard runs the reference's own bench code, so a renamed case has no reference and a changed input compares different work. A guard case must also count the same from run to run — code that iterates a hash set or map does not
- A change to the bench file of a guard case can shift the counts of its cases without any change to the crate's code: the compiler lays out the bench's own code around the measured call anew. The guard reports such a shift like any loss, and it is recorded the same way
- A loss the guard reports is recorded only after the user accepted it: as a line in `scripts/perf-guard-allowances` that names the plan and replaces an allowance that applies to the same case, added by a task that also removes the allowances the guard reports as stale. A change to `scripts/perf-guard.sh` is checked with `bash scripts/perf-guard-test.sh`
- Features in `rlsp-yaml/` count columns in code points; the handlers in `src/server.rs` convert every position they read or answer to and from the client's UTF-16 columns through `src/position_encoding.rs`, and no other file in `src/` counts UTF-16 units
- A change of formatter output, or a new formatter fixture, updates `rlsp-yaml/tests/prettier/` (Prettier's outputs, the differences list, the formatter's outputs of the listed inputs); the head of `rlsp-yaml/tests/formatter_prettier.rs` says how, and `regenerate.sh` there needs Node and pnpm

### Claude Code Plugin Versioning

Claude Code resolves whether a plugin update is available from `plugin.json`'s `version`, not from content — `claude plugin update` compares the installed version against the source version, and if they are equal it reports "already at the latest version" and fetches nothing, even when files changed. Every commit that changes a file under `rlsp-yaml/integrations/claude-code/` must therefore also bump `plugin.json`'s `version` in that same commit, by exactly one step:

| The commit's plugin change | Current major is 0 | Current major ≥ 1 |
|---|---|---|
| breaks existing installs (e.g. removes or renames something users rely on) | minor | major |
| adds a feature | patch | minor |
| anything else (fixes, docs, README, metadata) | patch | patch |

Milestone bumps (e.g. 0.x → 1.0) are user-directed, same as the `Cargo.toml` version rule above. This is a separate rule from "Agents must not edit `version = "..."` fields in any `Cargo.toml`" above — that rule is scoped to `Cargo.toml` files owned by release-plz and does not cover `plugin.json`, which release-plz does not manage.

## Crate Boundaries

<!-- Agents: keep this section current when crates are added, removed, or responsibilities change. During implementation, watch for boundary violations — flag to the requester and fix. -->

The parser is the authority on valid YAML. The formatter must produce output the unmodified parser already handles. If formatted output doesn't round-trip, the formatter is wrong — not the parser.

**One parser, one AST.** No code in `rlsp-yaml/` may re-parse YAML structure from raw text. Validators, code actions, hover providers, and any other LSP feature that reads YAML structure must consume the `rlsp-yaml-parser` AST. Settings that change *interpretation* (severity, enable/disable, allowed alphabets) are fine; settings that change *parsing* belong as `rlsp-yaml-parser` options. Text-handling carve-outs: byte-range arithmetic on parser-provided spans, pre-parse lexical concerns (modelines, BOM), whitespace-preserving edits that don't touch structure.

**The parser reads, the server reports.** What type and value a scalar has is the parser's answer: the tag the author wrote, else the schema of the document's YAML version. Code in `rlsp-yaml/` passes the parser a YAML version, never a reading of a single value, and never gives a scalar another type afterwards; it decides only what to report about the reading. "The Type of a Scalar" in `rlsp-yaml-parser/AGENTS.md` says what the parser reads, and the section of the same name in `rlsp-yaml/AGENTS.md` says what the server reports.

`rlsp-yaml-parser` exposes two distinct APIs that must each be conformance-tested independently:

| API | Function | What it produces | Conformance |
|-----|----------|-----------------|-------------|
| Event stream | `parse_events()` | Flat event sequence from YAML text | Tested against yaml-test-suite |
| Loader | `load()` | AST (`Vec<Document>`) built from events | Must be tested with the same rigour as the event stream — a correct event stream does NOT guarantee a correct AST |

| Crate | Responsibility | Change allowed when |
|-------|---------------|---------------------|
| `rlsp-yaml-parser` | Lex, parse, load YAML → AST | Parser bug (incorrect parse, loader data loss), or AST needs to surface info already in the event stream. Never to accommodate formatter output. |
| `rlsp-yaml` | Language server + formatter (AST → text) | Formatter output doesn't round-trip — fix the output form, not the parser. |
| `rlsp-fmt` | Generic pretty-printer (Doc IR → text) | Must remain YAML-agnostic. |

Each crate's own `AGENTS.md` holds the order of rules that settles its behavior: `rlsp-yaml-parser/AGENTS.md` for what the parser accepts ("Spec and Reference Parser") and how it types a scalar ("The Type of a Scalar"), and `rlsp-yaml/AGENTS.md` for the YAML text that the formatter and the code actions write ("Text the Server Writes"), for completion, hover and diagnostics ("What the Server Answers"), for what the server reports about tags and YAML versions ("The Type of a Scalar"), and for what every diagnostic owes its reader ("Diagnostics").

A decision of the user settles one case; the rule it follows from goes into the `AGENTS.md` of its crate, and the case with its reason into that crate's decision record (`rlsp-yaml/docs/feature-log.md`, `rlsp-yaml-parser/docs/conformance/design-decisions.md`).

### Settings Sync

<!-- Agents: update this table when new integrations or settings consumers are added. -->

Formatter settings flow through three locations that must stay in sync:

| Source of truth | Consumers | Sync when |
|----------------|-----------|-----------|
| `YamlFormatOptions` in `src/editing/formatter/options.rs` | VS Code `package.json` + `config.ts`, fixture files in `tests/fixtures/formatter/` | Any setting added, renamed, or removed |

`max_nesting_depth` is a stack guard, not a formatting style: it gets no fixture key.

## References

<!-- Agents: add authoritative sources used to make implementation decisions. One line each. -->

- [Language Server Protocol](https://microsoft.github.io/language-server-protocol/)
- [release-plz](https://release-plz.ieni.dev/)
- [YAML 1.2 Specification](https://yaml.org/spec/1.2.2/)
- [YAML Test Suite](https://github.com/yaml/yaml-test-suite)
- [YAML Test Matrix](https://matrix.yaml.info/)
- [Kubernetes API Reference](https://kubernetes.io/docs/reference/)
- [KubeSpec](https://kubespec.dev/)
