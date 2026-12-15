**Repository:** root
**Status:** Completed (2026-12-15)
**Created:** 2026-12-15

# Raise the VS Code Minimum Version to 1.150

## Goal

Dependabot's pull request #111 for `@types/vscode` cannot be merged: the
type definitions must move together with `engines.vscode`, the minimum
VS Code version of the extension. Raise both to 1.150.0, the newest
`@types/vscode` release, on `main`, so that the pull request can be closed
and Dependabot opens no further one for the releases published so far.

## Context

- The work is in `rlsp-yaml/integrations/vscode/`: `package.json` holds
  `engines.vscode` (`^1.140.0`) and the exact pin
  `devDependencies["@types/vscode"]` (`1.140.0`); `pnpm-lock.yaml` holds
  the resolved version.
- `src/engine-compat.test.ts` is the guard for the two fields: equal
  major.minor in both directions, an exact pin, and a lockfile that
  resolves to the pin.
- `@types/vscode` 1.150.0 is the newest release, published 2026-12-10
  (`npm view @types/vscode version` and `time`). The current VS Code
  stable is 1.151.0 (`https://update.code.visualstudio.com/api/releases/stable`).
  The integration tests download the current stable.

## Steps

- [x] Decide the target version with the user
- [x] Raise `engines.vscode` and `@types/vscode` to 1.150.0 together
- [x] File the proposal to run the integration tests on the minimum
      VS Code version in `.ai/backlog.md`

## Tasks

### Task 1: `@types/vscode` and `engines.vscode` move to 1.150.0 together

Raise the minimum VS Code version of the extension from 1.140 to 1.150
and the type definitions with it, so the two stay in lockstep and the
extension compiles against the API of its minimum version.

Review path: Reviewer-only

- [x] `engines.vscode` is `^1.150.0`, and
      `devDependencies["@types/vscode"]` is the exact pin `1.150.0`
- [x] Compared with the lockfile before the task, the only change in
      resolved package versions is `@types/vscode` 1.140.0 → 1.150.0
- [x] `src/engine-compat.test.ts` is unchanged
- [x] `pnpm run build`, `pnpm run test`, `pnpm run typecheck`,
      `pnpm run lint`, `pnpm run format`, and `pnpm run audit` pass
- [x] `xvfb-run -a pnpm run test:integration` passes
- [x] `pnpm run package` produces a `.vsix` without a `@types/vscode`
      compatibility error from vsce

## Decisions

- **Both fields move to 1.150.0, not to the 1.146.0 of pull request #111.**
  Users on VS Code 1.140 to 1.149 stop receiving extension updates until
  they upgrade. A raise to 1.146 would bring the next red pull request for
  1.150 at Dependabot's next weekly run.
- **The change lands as our own commit on `main`; pull request #111 is
  superseded, not merged, and is closed by hand after the push.**
  Settled: follows the pattern of commits `3a66a743` and `db998a39`, which
  raised both fields together in the project's own commit, not by merging
  the Dependabot pull request. The pull request also has a merge conflict
  and targets 1.146.0.
- **No integration test run on the minimum VS Code version** (design
  proposal, declined). The request is to land the Dependabot update, and
  the minimum is one minor release behind the current stable. The proposal
  goes to `.ai/backlog.md`.
- **`.github/dependabot.yml` stays unchanged.** `@types/vscode` keeps its
  own pull requests outside the dependency group, because the minimum
  version keeps following new releases.
