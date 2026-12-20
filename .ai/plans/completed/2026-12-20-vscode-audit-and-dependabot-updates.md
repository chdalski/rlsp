**Repository:** root
**Status:** Completed (2026-12-20)
**Created:** 2026-12-20

## Goal

The `VS Code Extension` workflow fails on `main` at its
`Audit dependencies` step, so no VSIX is built and nothing
reaches the Marketplace. Make the audit pass again and take
in the dependency updates of the open Dependabot pull
request for the extension.

## Context

- The changes are in `rlsp-yaml/integrations/vscode/`
  (`package.json`, `pnpm-lock.yaml`, comments in
  `src/overrides.test.ts`) and in the comment on the
  `Audit dependencies` step of
  `.github/workflows/vscode-extension.yml`.
- The audit and the integration tests run only in
  `vscode-extension.yml`, on a push to `main`; no pull
  request check runs them.
- The `audit` script passes `--ignore-registry-errors`, so
  it exits 0 when the registry does not answer. An audit
  result counts only when the output shows that the audit
  ran: no registry error, and the summary of found
  vulnerabilities.
- Risk categories: dependency resolution, the audit gate's
  exception list (`pnpm.auditConfig.ignoreCves`), and
  third-party code that runs in CI.
- Checks every task runs in `rlsp-yaml/integrations/vscode/`,
  all passing: `pnpm install --frozen-lockfile`, `build`,
  `test`, `typecheck`, `lint`, `format`, and
  `xvfb-run -a pnpm run test:integration`.

## Steps

- [x] Refresh the lockfile so `semver` resolves to the
      patched release
- [x] Apply the dependency updates of pull request #124 and
      drop the audit exception they make obsolete
- [x] Push, check the `VS Code Extension` workflow on every
      job of its matrix, and confirm that pull request #124
      is closed

## Tasks

### Task 1: Resolve semver to the patched release

The lockfile resolves `semver` for `@vscode/test-electron`
to a release without GHSA-rfgr-cjwv-66j6 (`semver` below
7.8.6), so the audit gate passes again.
`@vscode/test-electron@3.1.0` declares `semver: ^7.6.2`
(`npm view @vscode/test-electron@3.1.0 dependencies`), so
the patched release is inside its range; only the lockfile
holds 7.8.5.

Review path: Security-Hybrid

- [x] `pnpm-lock.yaml` holds no `semver` release below
      7.8.6, and `pnpm why semver` shows none
- [x] `package.json` is unchanged
- [x] The lockfile changes nothing but the `semver`
      resolution
- [x] `pnpm run audit` exits 0, and its output shows that
      the audit ran and reports no vulnerability other than
      the ignored one
- [x] The checks named in Context pass

### Task 2: Apply the dependency updates of pull request #124

Take in the six dev-dependency updates Dependabot proposes
in pull request #124. `@vscode/test-cli` 0.0.16 moves
`mocha` to 12 and with it `diff` to 9, past the release that
fixes CVE-2026-24001; the audit exception for that CVE and
its reason in the workflow comment then cover nothing and
go. `mocha` 12 also declares other ranges for `glob`,
`minimatch` and `serialize-javascript` than `mocha` 11; the
comments in `src/overrides.test.ts` give the reasons for the
overrides in terms of the old ranges.

Review path: Security-Hybrid

- [x] `package.json` declares the ranges of pull request
      #124: `@types/node` `^26.6.12`, `@vscode/test-cli`
      `^0.0.16`, `eslint` `^10.17.0`, `prettier` `^3.10.3`,
      `typescript-eslint` `^8.76.0`, `vite` `^8.4.3`; no
      other dependency range and no override changes
- [x] `pnpm-lock.yaml` matches `package.json` and still
      holds no `semver` release below 7.8.6
- [x] With `pnpm.auditConfig` left out, `pnpm audit
      --audit-level=low` runs without a registry error and
      reports no advisory for `diff`
- [x] `package.json` holds no `pnpm.auditConfig` block, and
      the comment on the `Audit dependencies` step of
      `vscode-extension.yml` no longer names CVE-2026-24001
- [x] The comments in `src/overrides.test.ts` that state a
      dependent's declared range or the reason for an
      override match the dependency graph after the update;
      the test's assertions are unchanged
- [x] `pnpm run audit` exits 0, and its output shows that
      the audit ran and reports no vulnerability
- [x] The checks named in Context pass

## Decisions

- **semver fix through the lockfile only:** the lockfile
  resolves `semver` to the patched release;
  `package.json` gets no override for it. Smallest change;
  the audit gate reports it if a later lockfile
  regeneration brings the old release back. Declined: a
  pnpm override for `semver`, which the override rule in
  the root `AGENTS.md` does not count as redundant, because
  `^7.6.2` is bounded below the patched release.
- **Pull request #124 is rebuilt as a task, not merged:**
  its lockfile keeps `semver` 7.8.5, and its checks cover
  neither gate named in Context.
- **The audit exception for CVE-2026-24001 goes with
  Task 2:** follows from the revisit trigger in the comment
  on the `Audit dependencies` step ("when
  `@vscode/test-cli` or `mocha` bump their `diff`
  dependency past 8.0.3") and from the `ignoreCves` rule in
  the root `AGENTS.md`. The emptied `auditConfig` block goes
  too; the rule in `AGENTS.md` says how an exception is
  added.
- **The four existing overrides stay:** follows from the
  override rule in the root `AGENTS.md`; removing one needs
  a check of every dependent's declared range, which this
  plan does not make.

## Non-Goals

- Pull request #123 (`taiki-e/install-action` in
  `coverage.yml`) — merged on GitHub, outside this plan
- Raising `@vscode/test-electron` to its next major
- Pull request #122, the release-plz release
