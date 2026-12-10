**Repository:** root
**Status:** Completed (2026-12-09)
**Created:** 2026-12-09

# Close the VS Code extension's Dependabot alerts

## Goal

GitHub lists eight open Dependabot alerts, all for
`rlsp-yaml/integrations/vscode/pnpm-lock.yaml`, and the
extension's `pnpm run audit` fails, which blocks the workflow
that builds and publishes the extension. After this plan the
lockfile resolves no version any of the eight alerts covers,
the audit passes, and the extension ships
`vscode-languageclient` 12. The change stays as small as that
needs: the test tooling is kept, and the vulnerable copies it
pulls in are lifted with pnpm overrides. An override is
removed where the project's rule on override redundancy
allows it: every direct dependent's declared range is
bounded at or above the patched floor.

## Context

- The eight open alerts, by GitHub alert number: `cross-spawn`
  #79 (GHSA-ghv9-86vm-4v8m), #81 (GHSA-m6qr-m48x-3xhh), #82
  (GHSA-w3gc-668g-rf8f); `minimatch` #75 (GHSA-g3hv-75wg-m249,
  CVE-2026-118764), #78 (GHSA-cf2h-pxjq-68xw), #80
  (GHSA-c859-jr93-m5j4, CVE-2026-140006); `glob` #76
  (GHSA-qxr8-q827-836c), #83 (GHSA-c6wh-w8c3-cv3g). Source:
  `gh api 'repos/{owner}/{repo}/dependabot/alerts?state=open'`.
  An alert closes on its own once the lockfile on `main`
  resolves no version in its range; the repository's alerts
  in state `fixed` closed that way (same API,
  `state=fixed`).
- Dependabot PR #116 (head commit 6500063c) raises
  `vscode-languageclient` from `^11.0.0` to `^12.0.0` and
  eight dev dependencies. It rests on an older `main`, so its
  `package.json` changes are applied as commits of this plan,
  not merged.
- `vscode-languageclient` is the one runtime dependency:
  esbuild bundles it into the shipped extension. Version 12
  declares `minimatch ^11.0.9` (npm registry).
- The remaining vulnerable copies come from the dev-only test
  tooling: `@vscode/test-cli` 0.0.15, the latest release,
  declares `glob ^13.0.6` and `minimatch ^10.2.5`; its mocha
  11 declares `glob ^10.4.5` and `minimatch ^9.0.5`;
  `test-exclude` 8 declares `glob ^13.0.6` and
  `minimatch ^10.2.2` (npm registry). minimatch 9.x and 10.x
  have no release with the fixes; they are in 11.0.1, 11.0.7
  and 11.0.8, and a low advisory (GHSA-3924-r96c-gp9w) is
  fixed in 11.0.10.
- The guard: `src/overrides.test.ts` in the extension
  directory checks the `pnpm.overrides` block and the
  lockfile against its `patchedFloors` and `lockfileRules`
  tables. It fails as soon as the override set or the
  resolved majors differ from those tables.
- The audit and the integration tests run only in
  `.github/workflows/vscode-extension.yml`, on a push to
  `main` that touches the extension directory and on manual
  dispatch. Pull requests run neither.
  `.github/workflows/coverage.yml` installs from the same
  lockfile and runs `pnpm run test:coverage`, typecheck,
  lint and format on every push to `main` and every pull
  request against it.
- The integration tests (`pnpm run test:integration`) need
  the server binary under
  `server/x86_64-unknown-linux-gnu/rlsp-yaml` in the
  extension directory; without it the settings-sync tests
  skip themselves.
- Risk categories: a major bump of the shipped runtime
  dependency; supply chain of dev tooling that runs in the
  job that builds the published package; configuration of
  the audit gate and its exceptions.

## Steps

- [x] Give each patched floor one place in the guard's tests
- [x] Apply the dependency bumps of PR #116
- [x] Lift minimatch and glob with overrides, retire the
      brace-expansion overrides and the minimatch audit
      exception
- [x] After the push: the eight alerts are closed and the
      `VS Code Extension` and `Coverage` workflow runs are
      green

## Tasks

### Task 1: Give each patched floor one place in the guard's tests

`src/overrides.test.ts` repeats every package's floor
boundaries in three tables: the cases of `isPatchedVersion`,
of `allPatched` and of `lockfileViolations`, plus a
hand-written matrix that checks that no package accepts
another package's floor. The cases of `isAtLeast` and
`parseVersion` test the version comparison itself and are
not part of this task. A floor change edits all of them.
Reduce the tables so each floor boundary is tested once and
each function's table holds only what that function decides.
The guard's functions, its `patchedFloors` and
`lockfileRules` tables and its verdict on the real lockfile
do not change.

Review path: Reviewer-only

- [x] Among the cases of `isPatchedVersion`, `allPatched`
      and `lockfileViolations`, floor boundaries per package
      and major are asserted only in those of
      `isPatchedVersion`
- [x] The `allPatched` cases cover the empty set under both
      `onEmpty` values, that every element is checked, and
      that the package's own row is used after aggregation
- [x] The `lockfileViolations` cases cover `mustResolve`
      true and false, equality of the resolved and the
      declared set of majors in both directions, the message
      text, and a pre-release version
- [x] One check derived from `patchedFloors` asserts that no
      package accepts another package's floor on a major it
      does not vet; the hand-written matrix is gone
- [x] `isPatchedVersion`, `allPatched`, `lockfileViolations`,
      `patchedFloors`, `lockfileRules`, the cases of
      `isAtLeast` and `parseVersion`, and the tests that read
      the real lockfile are unchanged
- [x] Every branch of `isPatchedVersion`, `allPatched` and
      `lockfileViolations` is executed by a remaining case;
      the review checks this by reading, since the coverage
      run does not measure test files
- [x] The backlog entry on the repeated `allPatched` and
      `lockfileViolations` rows no longer names
      `overrides.test.ts`
- [x] `pnpm run test`, `pnpm run typecheck`, `pnpm run lint`
      and `pnpm run format` pass

### Task 2: Apply the dependency bumps of PR #116

Raise `vscode-languageclient` to `^12.0.0` and the eight dev
dependencies PR #116 raises, and bring the lockfile in line.
This removes the vulnerable minimatch copy from the shipped
bundle and resolves `cross-spawn` to a fixed release.
Overrides and audit exceptions stay as they are, so the full
audit still fails after this task; Task 3 makes it pass.

Review path: Security-Hybrid

- [x] The declared versions in `dependencies` and
      `devDependencies` equal those of PR #116 at commit
      6500063c
- [x] `pnpm.overrides` and `pnpm.auditConfig` are unchanged
- [x] `CI=true pnpm install` succeeds against the committed
      lockfile
- [x] `pnpm audit --prod --audit-level=low` reports no
      vulnerability
- [x] The lockfile resolves no `cross-spawn` version below
      7.1.1 and no `minimatch` 11.x version below 11.0.8
- [x] `pnpm run build`, `pnpm run typecheck`,
      `pnpm run test`, `pnpm run test:coverage`,
      `pnpm run lint` and `pnpm run format` pass
- [x] `xvfb-run -a pnpm run test:integration`, run with the
      server binary in place, reports the same test names
      with the same pass and skip results as on the commit
      before the task, and the two settings-sync tests pass

### Task 3: Lift minimatch and glob with overrides and retire what they make redundant

Add an unscoped `minimatch` override at `^11.0.10`, raise the
`glob` override to `^14.0.8`, and remove the
`brace-expansion@2` and `brace-expansion@5` overrides and
the audit exception for CVE-2026-118764. With minimatch 11
as the only minimatch in the graph, minimatch 11 is the only
dependent of brace-expansion and declares its patched floor,
and no copy that CVE-2026-118764 covers is left. The guard,
the workflow comment and the backlog follow in the same
commit, because the guard fails on any override change it
does not mirror and each audit exception is tied to its
comment. glob 14.0.8 is the first glob release that declares
`minimatch ^11.0.8`; 14.0.6 and 14.0.7 declare `^11.0.5`.
minimatch 11.0.x declares `brace-expansion ^5.0.12`, the
patched floor of the current `brace-expansion@5` override
(npm registry for both). The task edits a workflow file, and
the project's rule for workflow files then asks for a check
of the action versions that file uses.

Review path: Security-Hybrid

- [x] `pnpm.overrides` holds exactly `serialize-javascript`
      `^7.1.3`, `source-map-js` `^1.2.2`, `glob` `^14.0.8` and
      `minimatch` `^11.0.10`
- [x] `pnpm.auditConfig.ignoreCves` holds exactly
      `CVE-2026-24001`
- [x] `pnpm run audit` exits 0 and `CI=true pnpm install`
      succeeds against the committed lockfile
- [x] The lockfile resolves `minimatch` only at 11.0.10 or
      later, `glob` only at 14.0.8 or later, and
      `brace-expansion` only on major 5 at 5.0.12 or later
- [x] The guard treats `minimatch` as an overridden package
      that must resolve on major 11 only, with floor 11.0.10,
      and its cases assert the boundary below and at that
      floor and reject majors 9, 10 and 12
- [x] The guard's `glob` floor is 14.0.8 and its cases assert
      14.0.7 as unpatched and 14.0.8 as patched
- [x] Every comment in the guard that names glob's floor or
      an advisory's fix relative to it agrees with 14.0.8,
      and the comment on the glob floor tells a reader which
      advisories set the floor and why it sits above their
      fix
- [x] The guard keeps `brace-expansion` as a package without
      an override: its absence from the lockfile is no
      violation, major 5 has floor 5.0.12, and a 2.x version
      is rejected as unvetted
- [x] The guard's comments state that the brace-expansion
      overrides were retired on the declared range of
      minimatch 11, and no comment or case in the file
      describes a `brace-expansion@2` or `brace-expansion@5`
      override or a minimatch 9 or 10 dependent as present
- [x] The guard's cases for the empty set and for
      `mustResolve` still use one package of each policy, and
      no comment calls a case another package's policy when
      it is that package's own
- [x] The comment on the `Audit dependencies` step of
      `.github/workflows/vscode-extension.yml` no longer
      mentions CVE-2026-118764; its paragraph on
      CVE-2026-24001 is unchanged
- [x] Every action `.github/workflows/vscode-extension.yml`
      references by a major version tag is at the latest
      stable major of that action; the `dtolnay/rust-toolchain`
      reference, which follows the Rust toolchain pin, is
      unchanged
- [x] `.ai/backlog.md` holds neither the entry on the
      CVE-2026-118764 exception nor the entry on the minimatch
      wording of its workflow comment
- [x] `pnpm run build`, `pnpm run typecheck`,
      `pnpm run test`, `pnpm run test:coverage`,
      `pnpm run lint` and `pnpm run format` pass
- [x] `xvfb-run -a pnpm run test:integration`, run with the
      server binary in place, reports the same test names
      with the same pass and skip results as on the commit
      before the task

## Decisions

- **Overrides over replacing the test tooling:** the
  vulnerable copies are lifted with overrides and
  `@vscode/test-cli` with mocha stays. Replacing the runner
  (an own runner, `node:test`, `jasmine-core`, mocha 12)
  would remove more overrides but is a larger change than
  closing the alerts needs.
- **Unscoped minimatch override at `^11.0.10`:**
  `vscode-languageclient` 12 declares `^11.0.9` and eslint
  `^11.0.5`, both below the floor, so a scoped override
  would not cover them. The test tooling declares minimatch
  9 and 10 and is forced outside its declared range; it
  calls only `minimatch(path, pattern, options)`, which
  minimatch 11 keeps, and the integration tests of Tasks 2
  and 3 are the check.
- **glob floor 14.0.8, not the advisories' fix 14.0.6:**
  follows the guard's existing rule for glob, which takes
  the first release whose declared minimatch range is
  itself patched.
- **The glob override stays:** mocha 11 declares
  `glob ^10.4.5`, `@vscode/test-cli` and `test-exclude`
  declare `^13.0.6`, and the alerts cover every release up
  to 14.0.5, so no fixed release exists inside those ranges
  (npm registry).
- **The serialize-javascript override stays:** mocha 11
  declares `serialize-javascript ^6.0.2`, below the patched
  floor 7.1.3 (npm registry).
- **The source-map-js override stays:** of its two
  dependents, postcss declares a range at the patched floor
  1.2.2 or above, but magicast 0.5.5, the latest release and
  a dependency of `@vitest/coverage-v8`, declares
  `source-map-js ^1.2.1`, which starts below it (npm
  registry). A fixed version lies inside that range and is
  the one resolved; the override stays all the same, because
  the redundancy rule judges the declared range, not the
  resolved version.
- **The redundancy rule governs every override of this
  plan, the unscoped minimatch override included:** it
  outweighs the preference for a fixed version over an
  override wherever a declared range starts below the floor
  but reaches a fixed release.
- **brace-expansion overrides retired:** follows the root
  `CLAUDE.md` rule on override redundancy; the only
  dependent's declared range is at the floor.
- **brace-expansion stays in the guard without an
  override:** follows the pattern of the `fast-uri` row in
  `lockfileRules`, kept after its override was retired.
  Major 2 leaves its floor row: follows the guard's header
  rule that the table holds only majors reachable in this
  graph.
- **No override for cross-spawn:** its dependents declare
  `^7.0.6`, which admits vulnerable releases; the lockfile
  resolves a fixed one. The redundancy rule decides when an
  existing override may go, not when a new one is due; no
  new override is added here, and `pnpm run audit` fails if
  the resolution falls back.
- **The audit exception for CVE-2026-24001 stays:** mocha 11
  declares `diff ^7.0.0`; no alert is open for it and its
  reason in the workflow comment still holds.
- **The audit stays red after Task 2:** it is red on `main`
  today; Task 3 turns it green. Task 2 is kept separate so
  the runtime major bump has its own review and revert
  point.
- **The exact-pins test of the guard stays:** it makes every
  override change a deliberate edit; removing it would
  change the guard's policy.

## Non-Goals

- Replacing `@vscode/test-cli` or mocha
- Running the audit on pull requests
- Changing the audit level or auditing production
  dependencies only
- Releasing the extension
- PR #111 (`@types/vscode`), which waits for a deliberate
  raise of `engines.vscode`
