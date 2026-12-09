import { readFileSync } from 'fs';
import * as path from 'path';
import { describe, expect, it } from 'vitest';

// Regression guard for the pnpm.overrides entries that patch npm security
// advisories. The guarded packages, their advisories and their patched
// floors live in one place, the patchedFloors table below; the
// lockfileRules table declares which of those packages must resolve and on
// which majors. A package is added to the guard by adding a row to each.
//
// The advisory data is reference data only, not executable acceptance --
// see the patchedFloors table and isPatchedVersion below for which floors
// this guard actually checks against.
//
// Before retiring any override: re-derive the current direct
// dependents from the lockfile and check each one's own declared range
// against the floor below -- a resolved version is not evidence. An
// override is redundant only when every direct dependent's declared
// range is bounded at or above that major line's patched floor; a
// resolved version above the floor proves nothing, because pnpm picks
// the newest version satisfying a range when nothing else constrains it,
// so an observed resolved version reflects resolver preference (registry
// mirror state, store contents, incremental lockfile history), not a
// range guarantee. The brace-expansion@2 override was once retired on
// exactly that wrong evidence -- a resolved version above the floor was
// read as proof the dependent's range was safe -- and was restored once
// the retirement was found to rest on a resolved version rather than a
// bounded declared range. Both brace-expansion overrides were later
// retired on a declared range: the minimatch override leaves minimatch 11
// as the only dependent, and minimatch 11 declares brace-expansion at its
// patched floor (see the brace-expansion row of patchedFloors below).
// Re-derive from the lockfile; don't trust a snapshot.
//
// The patchedFloors table (checked by isPatchedVersion below) only
// contains the major lines vetted as reachable in this graph for each
// package, not every major the advisories have patched. A major absent
// from a package's row is unvetted, not safe, and the lookup fails closed
// on it rather than falling back to another major or another package; see
// patchedFloors/isPatchedVersion below for the exact mechanics. The
// lockfileRules table independently pins the exact set of majors each
// package must resolve on, so an unvetted major, or a vetted one that
// vanished, fails there with the majors named, not only through the floor
// lookup.

// Windows checkouts of this repository read text files with CRLF line
// endings unless normalized at checkout (see ../.gitattributes, which
// pins pnpm-lock.yaml to LF as the checkout-time fix). Normalizing here
// too makes the parsing below robust for any checkout that predates that
// pin, or has a stale local git config. This only changes how this test
// process reads the file into memory -- it does not rewrite the file on
// disk and does not change what pnpm itself uses to resolve or install
// packages.
function normalizeLineEndings(text: string): string {
  return text.replace(/\r\n/g, '\n');
}

describe('normalizeLineEndings', () => {
  it('converts CRLF to LF without corrupting content', () => {
    const input = 'a:\r\n  b: 1\r\n\r\nc:\r\n  d: 2\r\n';
    const expected = 'a:\n  b: 1\n\nc:\n  d: 2\n';
    expect(normalizeLineEndings(input)).toBe(expected);
  });

  it('is a no-op on already-LF content', () => {
    const input =
      'packages:\n\n  minimatch@5.1.9:\n    dependencies:\n      brace-expansion: 2.1.7\n';
    expect(normalizeLineEndings(input)).toBe(input);
  });
});

// Plain `major.minor.patch` version comparison. The lockfile only ever
// carries release versions for the packages this guard checks, so an
// unexpected format (pre-release tag, build metadata) is a hard failure
// rather than something to silently miscompare.
function parseVersion(version: string): [number, number, number] {
  const match = /^(\d+)\.(\d+)\.(\d+)$/.exec(version);
  if (!match) {
    throw new Error(`unexpected version format: ${version}`);
  }
  return [Number(match[1]), Number(match[2]), Number(match[3])];
}

function isAtLeast(actual: string, floor: string): boolean {
  const [aMajor, aMinor, aPatch] = parseVersion(actual);
  const [fMajor, fMinor, fPatch] = parseVersion(floor);
  if (aMajor !== fMajor) return aMajor > fMajor;
  if (aMinor !== fMinor) return aMinor > fMinor;
  return aPatch >= fPatch;
}

// Direct unit coverage for isAtLeast/parseVersion. The lockfile-driven
// tests below only ever exercise these against whatever versions happen to
// be resolved right now -- once the lockfile holds a non-vulnerable
// version, no floor value in those tests can exercise the false branch
// again. These cases are the standing proof that the comparison itself
// rejects vulnerable versions, independent of what the lockfile currently
// resolves.
describe('isAtLeast', () => {
  it.each([
    // The exact regression this task closes: the pre-fix floor accepted
    // this vulnerable patch version.
    ['3.1.5', '3.1.6', false],
    // Inclusive floor.
    ['3.1.6', '3.1.6', true],
    // Currently resolved by the lockfile.
    ['3.1.7', '3.1.6', true],
    // Numeric comparison, not lexicographic -- '3.1.10' < '3.1.6' as
    // strings, but 10 > 6 as numbers.
    ['3.1.10', '3.1.6', true],
    ['3.2.0', '3.1.6', true],
    ['4.0.0', '3.1.6', true],
    ['3.0.9', '3.1.6', false],
    ['2.9.9', '3.1.6', false],
    // The brace-expansion major-5 patched floor (GHSA-q2hr-2g5m-vwhr): one
    // patch below it, then the floor itself.
    ['5.0.11', '5.0.12', false],
    ['5.0.12', '5.0.12', true],
    // Numeric comparison again: '5.0.9' > '5.0.12' as strings, but 9 < 12
    // as numbers.
    ['5.0.9', '5.0.12', false],
    ['7.1.10', '7.1.3', true],
  ])('isAtLeast(%s, %s) === %s', (actual, floor, expected) => {
    expect(isAtLeast(actual, floor)).toBe(expected);
  });
});

describe('parseVersion', () => {
  it('throws on a non-release version string', () => {
    expect(() => parseVersion('3.1.6-beta.1')).toThrow('unexpected version format');
  });
});

// Package-specific patched-version check, keyed first by package name and
// then by major line. isAtLeast alone cannot express this: it is
// major-agnostic, so isAtLeast(version, floor) for one major's floor would
// accept any higher major, including majors nobody has vetted for this
// graph. Keying the floor table by package name first -- rather than one
// shared major -> floor map -- prevents one package's vetted floor for a
// major line from leaking into another package's fail-closed default for
// that same major, because each package only ever looks up its own row.
// The GuardedPackage union restricts the package parameter to the packages
// this guard vets, so a typo in the package name is a compile error rather
// than a silent miss.
type GuardedPackage =
  'brace-expansion' | 'fast-uri' | 'glob' | 'minimatch' | 'serialize-javascript' | 'source-map-js';

// The single declared table of patched floors, with the advisories that set
// each package's floors verified directly against the GitHub Advisory API.
// A major line absent from a package's row -- including majors its
// advisories cover with floors of their own -- is unvetted rather than
// safe, and isPatchedVersion below fails closed on it instead of falling
// back to any other row or major.
const patchedFloors: Record<GuardedPackage, Record<number, string>> = {
  // GHSA-6j4f-fj2g-mc7p (HIGH, CVE-2026-102276), GHSA-qhr7-859c-m2p7 (HIGH,
  // CVE-2026-102278) and GHSA-q2hr-2g5m-vwhr (MEDIUM, CVE-2026-102277). The
  // binding floor per major line is the highest of the three, the one set
  // by GHSA-q2hr-2g5m-vwhr: `>= 4.0.0, < 5.0.12` (patched 5.0.12). No
  // override pins this package: its only dependent is minimatch 11, which
  // the minimatch override holds at releases that declare
  // `brace-expansion ^5.0.12`, so the declared range keeps it patched. The
  // same advisory also publishes `< 1.1.21` (patched 1.1.21),
  // `>= 2.0.0, < 2.1.7` (patched 2.1.7) and `>= 3.0.0, < 3.0.9` (patched
  // 3.0.9); majors 1, 2 and 3 are unvetted because nothing in this graph
  // depends on them -- major 2 since the minimatch override lifted mocha
  // off its declared minimatch 9.x. Major 4 has no patched release at all
  // -- every 4.x version is vulnerable and the fix is moving to major 5, so
  // the missing major-4 row means migrating off major 4 entirely, not that
  // no floor has been found yet.
  'brace-expansion': { 5: '5.0.12' },
  // GHSA-5jgf-p345-68v8 / GHSA-fph4-wmhf-6fwf / GHSA-f65p-4m7j-42xc /
  // GHSA-jqff-g426-hqxp, with verified patched floors of 3.1.6 and 4.1.3.
  // Major 2 is covered by an advisory floor of its own but is unvetted.
  'fast-uri': { 3: '3.1.6', 4: '4.1.3' },
  // GHSA-3g3m-2fjr-6pw4 (MEDIUM, CVE-2026-118773): on major 14
  // `>= 14.0.0, <= 14.0.1`, patched 14.0.2. GHSA-c6wh-w8c3-cv3g (MEDIUM,
  // CVE-2026-144291): `<= 14.0.5`, and GHSA-qxr8-q827-836c (MEDIUM,
  // CVE-2026-137196): `>= 13.0.5, <= 14.0.5`, both patched 14.0.6. The
  // floor is 14.0.8 rather than the advisories' 14.0.6 because glob 14.0.6
  // and 14.0.7 declare `minimatch ^11.0.5`, which admits minimatch releases
  // vulnerable to GHSA-cf2h-pxjq-68xw (patched 11.0.7), GHSA-c859-jr93-m5j4
  // and GHSA-hqmv-qgp3-jx75 (both patched 11.0.8); from 14.0.8 on glob
  // declares `minimatch ^11.0.8`. That range still admits minimatch 11.0.8
  // and 11.0.9 (GHSA-3924-r96c-gp9w), so glob's declared range alone does
  // not keep minimatch patched -- the minimatch override below does. The
  // override is not scoped to a major: it lifts every glob dependent --
  // mocha's declared 10.x and @vscode/test-cli's and test-exclude's 13.x --
  // onto major 14, the only vetted line. Other majors are unvetted.
  glob: { 14: '14.0.8' },
  // GHSA-3924-r96c-gp9w (LOW, CVE-2026-141514): `>= 11.0.6, <= 11.0.9`,
  // patched 11.0.10 -- the binding advisory for the floor, which therefore
  // must not drop to the 11.0.8 that glob declares. The floor also lies
  // above the fixes of GHSA-g3hv-75wg-m249 (MEDIUM, CVE-2026-118764,
  // patched 11.0.1), GHSA-cf2h-pxjq-68xw (HIGH, CVE-2026-140008, patched
  // 11.0.7), GHSA-c859-jr93-m5j4 (MEDIUM, CVE-2026-140006) and
  // GHSA-hqmv-qgp3-jx75 (MEDIUM, CVE-2026-140007), both patched 11.0.8.
  // GHSA-g3hv-75wg-m249 has no patched release below major 11. The
  // override is not scoped to a major: it lifts mocha off its declared 9.x
  // and @vscode/test-cli and test-exclude off their declared 10.x onto
  // major 11, the line the bundled vscode-languageclient declares and the
  // only vetted one.
  minimatch: { 11: '11.0.10' },
  // GHSA-m5mm-p8h7-m29v (LOW, CVE-2026-115897): `< 7.1.3`, patched 7.1.3 --
  // the binding advisory for the floor. It also covers the range of the
  // earlier GHSA-gfhx-hw2g-v5hg (LOW, CVE-2026-97711): `>= 7.1.1, < 7.1.2`,
  // patched 7.1.2. Major 7 is the only line the override permits; it also
  // forces @vscode/test-cli's mocha off its declared ^6.0.2 onto major 7,
  // because the 6.x line carries older advisories.
  'serialize-javascript': { 7: '7.1.3' },
  // GHSA-68fv-2mgg-jv7q (HIGH, CVE-2026-93749): `>= 1.0.0, < 1.2.2`,
  // patched 1.2.2. Major 1 is its only published line.
  'source-map-js': { 1: '1.2.2' },
};

// Single decision point for "is this version of this package patched".
// Looks up the package's row, then that row's floor for the version's
// major line; a missing entry (an unvetted major for that package) returns
// false rather than falling through to another major's or another
// package's floor. Keeping the floor lookup and the major dispatch in one
// place means there is no way to satisfy the guard by editing only one of
// them.
function isPatchedVersion(packageName: GuardedPackage, version: string): boolean {
  const [major] = parseVersion(version);
  const floor = patchedFloors[packageName][major];
  return floor !== undefined && isAtLeast(version, floor);
}

// Boundary coverage for isPatchedVersion, independent of what the lockfile
// currently resolves: every package's patched floors and false-positive
// traps, and the fail-closed default for majors this guard has not vetted
// for each package. This is the one place a floor boundary is asserted; the
// allPatched and lockfileViolations cases below test what those functions
// add, not the floors again. There is no runtime "unknown package name"
// case here: GuardedPackage's literal union type makes that a compile
// error, not a reachable branch.
describe('isPatchedVersion', () => {
  it.each<[GuardedPackage, string, boolean]>([
    // fast-uri covers both patched floors and the two 4.x false-positive
    // traps (4.0.0 is major-4 but pre-floor; 4.1.2 is one patch below the
    // floor) that isAtLeast alone would miss.
    ['fast-uri', '3.1.5', false],
    ['fast-uri', '3.1.6', true],
    ['fast-uri', '4.0.0', false],
    ['fast-uri', '4.1.2', false],
    ['fast-uri', '4.1.3', true],
    ['fast-uri', '4.2.0', true],
    ['fast-uri', '2.9.9', false],
    ['fast-uri', '5.0.0', false],
    // Trap: major 1's advisory-patched floor (GHSA-q2hr-2g5m-vwhr), but
    // major 1 has no dependent in this graph, so it must stay unvetted --
    // same reasoning as fast-uri's major-2 case above.
    ['brace-expansion', '1.1.21', false],
    // Trap: major 2's advisory-patched floor and a later 2.x release -- the
    // line was vetted while a minimatch 9.x depended on it and is unvetted
    // since the minimatch override removed that dependent.
    ['brace-expansion', '2.1.7', false],
    ['brace-expansion', '2.1.8', false],
    // Trap: major 3's advisory-patched floor (GHSA-q2hr-2g5m-vwhr) -- must
    // still reject, for the same reason as 1.1.21 above.
    ['brace-expansion', '3.0.9', false],
    // Major 4's lowest version -- no patched release exists on this line.
    ['brace-expansion', '4.0.0', false],
    // High into major 4, still vulnerable -- proves this isn't
    // accidentally implemented as a floor check (e.g. isAtLeast(v,
    // '4.0.0'), which would wrongly return true here).
    ['brace-expansion', '4.9.9', false],
    // One patch below the major-5 floor, then the floor itself.
    ['brace-expansion', '5.0.11', false],
    ['brace-expansion', '5.0.12', true],
    ['brace-expansion', '5.1.0', true],
    // Fail-closed default: major 0 also falls inside the advisories' real
    // `< 1.1.21` band, so this is doubly correct, not just unvetted.
    ['brace-expansion', '0.9.9', false],
    // Fail-closed default for a future major the advisories don't cover
    // at all.
    ['brace-expansion', '6.0.0', false],
    // glob: the two majors the lockfile resolved before the override (10.x
    // via mocha, 13.x via test-cli and test-exclude), the advisories' own
    // fix 14.0.6, 14.0.7 one patch below our floor, the floor,
    // numeric-not-lexicographic (14.0.10 sorts below 14.0.8 as a string), a
    // later minor, and a future major.
    ['glob', '10.5.0', false],
    ['glob', '13.0.6', false],
    ['glob', '14.0.6', false],
    ['glob', '14.0.7', false],
    ['glob', '14.0.8', true],
    ['glob', '14.0.10', true],
    ['glob', '14.1.0', true],
    ['glob', '15.0.0', false],
    // minimatch: the two majors the lockfile resolved before the override
    // (9.x via mocha, 10.x via test-cli and test-exclude), the lower bound
    // glob declares (11.0.8, still vulnerable per GHSA-3924-r96c-gp9w), one
    // patch below the floor, the floor (numeric-not-lexicographic: 11.0.10
    // sorts below 11.0.9 as a string), a later minor, and a future major.
    ['minimatch', '9.0.9', false],
    ['minimatch', '10.2.6', false],
    ['minimatch', '11.0.8', false],
    ['minimatch', '11.0.9', false],
    ['minimatch', '11.0.10', true],
    ['minimatch', '11.1.0', true],
    ['minimatch', '12.0.0', false],
    // serialize-javascript: one patch below the floor (7.1.2, the previous
    // floor, vulnerable per GHSA-m5mm-p8h7-m29v), the version
    // GHSA-gfhx-hw2g-v5hg names, a lower minor, the floor,
    // numeric-not-lexicographic, and majors with no floor (6.9.9 is the line
    // mocha declares; 8.0.0 is a future major).
    ['serialize-javascript', '7.1.2', false],
    ['serialize-javascript', '7.1.1', false],
    ['serialize-javascript', '7.0.9', false],
    ['serialize-javascript', '7.1.3', true],
    ['serialize-javascript', '7.1.10', true],
    ['serialize-javascript', '7.2.0', true],
    ['serialize-javascript', '6.9.9', false],
    ['serialize-javascript', '8.0.0', false],
    // source-map-js: same shapes against GHSA-68fv-2mgg-jv7q's floor.
    ['source-map-js', '1.2.1', false],
    ['source-map-js', '1.1.9', false],
    ['source-map-js', '1.2.2', true],
    ['source-map-js', '1.2.10', true],
    ['source-map-js', '1.3.0', true],
    ['source-map-js', '0.9.9', false],
    ['source-map-js', '2.0.0', false],
  ])('isPatchedVersion(%s, %s) === %s', (packageName, version, expected) => {
    expect(isPatchedVersion(packageName, version)).toBe(expected);
  });

  // Cross-contamination trap, derived from patchedFloors so it grows with
  // the table: every package's real floor, handed to every other package
  // that does not vet that floor's major, must be rejected. A table keyed
  // by major only (dropping packageName) would wrongly accept them.
  it("rejects another package's floor on a major the package does not vet", () => {
    const guardedPackages = lockfileRules.map(([packageName]) => packageName);
    const foreignFloors = guardedPackages.flatMap((packageName) =>
      guardedPackages
        .filter((other) => other !== packageName)
        .flatMap((other) => Object.entries(patchedFloors[other]))
        .filter(([major]) => patchedFloors[packageName][Number(major)] === undefined)
        .map(([, floor]): [GuardedPackage, string] => [packageName, floor]),
    );
    expect(foreignFloors).not.toEqual([]);
    expect(
      foreignFloors.filter(([packageName, floor]) => isPatchedVersion(packageName, floor)),
    ).toEqual([]);
  });
});

// Single aggregation decision point: every resolved version of the named
// package must be patched, and the empty-set outcome is supplied by the
// caller via the named onEmpty field rather than hardcoded per package --
// a named field keeps the polarity legible at each call site, where a bare
// positional boolean would not be. The caller derives it from the package's
// lockfileRules row: a package that must resolve passes onEmpty: false,
// because an empty set means an override silently went dead, which must
// fail loudly rather than pass vacuously on `[].every(...)`; a package
// whose absence from the graph is tolerated passes onEmpty: true.
function allPatched(
  versions: string[],
  packageName: GuardedPackage,
  { onEmpty }: { onEmpty: boolean },
): boolean {
  if (versions.length === 0) return onEmpty;
  return versions.every((version) => isPatchedVersion(packageName, version));
}

// Coverage for what allPatched adds to isPatchedVersion, independent of
// what the lockfile currently resolves: the empty set, which the onEmpty
// flag alone decides; that every element is checked against its own major's
// floor; and that the package's own row is used. The versions are well
// clear of any floor on purpose -- the floor boundaries themselves are
// asserted in the isPatchedVersion cases above.
describe('allPatched', () => {
  it.each<[string[], GuardedPackage, boolean, boolean]>([
    // The empty set: onEmpty decides, for either package and either value.
    // A per-package branch hardcoded inside allPatched would fail one row of
    // each pair.
    [[], 'fast-uri', true, true],
    [[], 'fast-uri', false, false],
    [[], 'glob', true, true],
    [[], 'glob', false, false],
    // A non-empty set ignores onEmpty.
    [['14.1.0'], 'glob', false, true],
    [['14.1.0'], 'glob', true, true],
    [['13.1.0'], 'glob', true, false],
    // Mixed majors, both patched -- each element is checked against its own
    // major's floor, which one global floor could not express.
    [['3.2.0', '4.2.0'], 'fast-uri', true, true],
    // One unpatched element, first or last -- every element is checked.
    [['3.0.0', '4.2.0'], 'fast-uri', true, false],
    [['4.2.0', '3.0.0'], 'fast-uri', true, false],
    // An unvetted major beside a patched one -- the aggregation does not
    // bypass isPatchedVersion's fail-closed default.
    [['4.2.0', '5.0.0'], 'fast-uri', true, false],
    // Package keying: a version patched for one package, handed to the
    // aggregator under another package's name, must not pass.
    [['14.1.0'], 'serialize-javascript', false, false],
    [['7.2.0'], 'glob', false, false],
  ])('allPatched(%j, %s, onEmpty=%s) === %s', (versions, packageName, onEmpty, expected) => {
    expect(allPatched(versions, packageName, { onEmpty })).toBe(expected);
  });
});

const lockfilePath = path.join(__dirname, '..', 'pnpm-lock.yaml');

const lockfile = normalizeLineEndings(readFileSync(lockfilePath, 'utf8'));

// Slice the `overrides:` block out of a lockfile string.
function overridesBlockOf(text: string): string {
  const overridesStart = text.indexOf('overrides:');
  const overridesEnd = text.indexOf('\n\n', overridesStart);
  return text.slice(overridesStart, overridesEnd === -1 ? undefined : overridesEnd);
}

// The `overrides:` block as a key -> range map, so the pins can be asserted
// by exact equality: a substring match would also accept `^7.1.30` for
// `^7.1.3`, or a longer key that merely ends in the expected one.
function overridesOf(text: string): Record<string, string> {
  const entries: Record<string, string> = {};
  for (const line of overridesBlockOf(text).split('\n').slice(1)) {
    const match = /^ {2}(\S+): (\S+)$/.exec(line);
    if (!match?.[1] || !match[2]) {
      throw new Error(`unexpected line in overrides block: ${line}`);
    }
    entries[match[1]] = match[2];
  }
  return entries;
}

// Every `<packageName>@<version>:` header in the lockfile, deduplicated.
// Used to check a package across every resolved version simultaneously
// present in the graph, not just the one an override would have forced.
// The version token is captured as-is rather than constrained to
// `X.Y.Z`: a pre-release tag or a URL-sourced spec must reach
// parseVersion and fail loudly, because silently dropping it here would
// shrink the set this security guard checks. Peer-suffixed snapshot
// headers (`name@1.2.3(peer@4):`) capture the same version as the plain
// `packages:` key and are deduplicated. Scanning starts at `packages:` so
// the `overrides:` block's own `name@major: range` keys are not mistaken for
// resolved versions.
function allResolvedVersions(lockfileText: string, packageName: string): string[] {
  const packagesStart = lockfileText.search(/^packages:$/m);
  if (packagesStart === -1) {
    throw new Error('lockfile has no packages: section');
  }
  const text = lockfileText.slice(packagesStart);
  const escapedName = packageName.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const headerPattern = new RegExp(`\\n  ${escapedName}@([^\\s:(]+)(?=[:(])`, 'g');
  const versions = new Set<string>();
  for (const match of text.matchAll(headerPattern)) {
    const version = match[1];
    // The capture group is unconditional in the pattern, so it is always
    // present whenever the overall match succeeds -- this branch is
    // unreachable in practice. It throws rather than skipping the match
    // because silently dropping a resolved version here would shrink the
    // set this security guard checks, which is worse than a crash.
    if (version === undefined) {
      throw new Error(`unexpected header match with no captured version: ${match[0]}`);
    }
    versions.add(version);
  }
  return [...versions];
}

describe('allResolvedVersions', () => {
  const fragment = [
    'packages:',
    '',
    '  serialize-javascript@7.1.3:',
    '    resolution: {}',
    '',
    '  serialize-javascript@7.2.0-beta.0:',
    '    resolution: {}',
    '',
    '  foo@1.0.0(bar@2.0.0):',
    '  foo@1.0.0:',
    '  fooXbar@3.0.0:',
    '  foo.bar@4.0.0:',
  ].join('\n');

  it('captures a pre-release header so parseVersion can reject it', () => {
    const versions = allResolvedVersions(fragment, 'serialize-javascript');
    expect(versions).toEqual(['7.1.3', '7.2.0-beta.0']);
    expect(() => allPatched(versions, 'serialize-javascript', { onEmpty: false })).toThrow(
      'unexpected version format',
    );
  });

  it('deduplicates peer-suffixed headers', () => {
    expect(allResolvedVersions(fragment, 'foo')).toEqual(['1.0.0']);
  });

  it('treats dots in the package name literally', () => {
    expect(allResolvedVersions(fragment, 'foo.bar')).toEqual(['4.0.0']);
  });
});

// What the lockfile must hold for one guarded package. A package that must
// resolve is an overridden one: an empty set means its override silently
// went dead, which must fail loudly. Its majors are the exact set it must
// resolve on -- equality, not a subset, so a listed major that vanished (a
// dead override on one branch) fails just like an unlisted one that appeared.
// A package whose absence from the graph is tolerated carries no majors
// check; wherever it is present, its versions must still be patched.
type LockfileRule =
  | { readonly mustResolve: true; readonly majors: readonly number[] }
  | { readonly mustResolve: false };

// One row per guarded package. The majors are literals, deliberately not
// derived from patchedFloors: this is an independent canary, so widening a
// floor row never silently widens what the lockfile may resolve.
const lockfileRules: [GuardedPackage, LockfileRule][] = [
  // No override pins brace-expansion: it is in the graph only as long as
  // minimatch depends on it.
  ['brace-expansion', { mustResolve: false }],
  ['fast-uri', { mustResolve: false }],
  // The unscoped glob override lifts every dependent onto major 14, so no
  // other major may remain.
  ['glob', { mustResolve: true, majors: [14] }],
  // The unscoped minimatch override lifts every dependent onto major 11, so
  // no other major may remain.
  ['minimatch', { mustResolve: true, majors: [11] }],
  ['serialize-javascript', { mustResolve: true, majors: [7] }],
  ['source-map-js', { mustResolve: true, majors: [1] }],
];

// The decision behind the lockfile tests: every way the lockfile text breaks
// the package's rule, as messages; empty when the lockfile holds. Returning
// the violations rather than asserting lets the same decision run against
// the real lockfile and against synthetic fragments below.
function lockfileViolations(
  lockfileText: string,
  packageName: GuardedPackage,
  rule: LockfileRule,
): string[] {
  const versions = allResolvedVersions(lockfileText, packageName);
  const violations: string[] = [];
  if (!allPatched(versions, packageName, { onEmpty: !rule.mustResolve })) {
    violations.push(
      `${packageName}: resolved versions [${versions.join(', ')}] are not all patched` +
        (rule.mustResolve ? ' or none resolve' : ''),
    );
  }
  if (rule.mustResolve) {
    const resolved = new Set(versions.map((version) => parseVersion(version)[0]));
    const expected = new Set(rule.majors);
    if (resolved.size !== expected.size || [...expected].some((major) => !resolved.has(major))) {
      violations.push(
        `${packageName}: resolves on majors [${[...resolved].sort((a, b) => a - b).join(', ')}], ` +
          `expected exactly [${[...expected].join(', ')}]`,
      );
    }
  }
  return violations;
}

function ruleOf(packageName: GuardedPackage): LockfileRule {
  const row = lockfileRules.find(([name]) => name === packageName);
  if (!row) {
    throw new Error(`no lockfileRules row for ${packageName}`);
  }
  return row[1];
}

function lockfileFragment(packageName: string, versions: string[]): string {
  return [
    'packages:',
    ...versions.flatMap((version) => ['', `  ${packageName}@${version}:`, '    resolution: {}']),
  ].join('\n');
}

// Coverage for what lockfileViolations adds to allPatched, independent of
// what the lockfile currently resolves: against a healthy lockfile the
// decision would pass whether or not it can detect anything. The rules are
// literals, not lockfileRules rows, so these cases keep testing the decision
// when a row changes; the rows themselves are checked against the real
// lockfile below. The versions are well clear of any floor, as above.
describe('lockfileViolations', () => {
  const bothMajors: LockfileRule = { mustResolve: true, majors: [3, 4] };
  const oneMajor: LockfileRule = { mustResolve: true, majors: [3] };
  const mayBeAbsent: LockfileRule = { mustResolve: false };

  it.each<[string[], LockfileRule, boolean]>([
    // A package that must resolve on exactly its listed majors.
    [['3.2.0', '4.2.0'], bothMajors, true],
    // Two patched versions of one major: the majors are a set, not a count.
    [['3.2.0', '3.3.0', '4.2.0'], bothMajors, true],
    // Nothing resolves: the override went dead.
    [[], bothMajors, false],
    // A listed major vanished, on either branch.
    [['3.2.0'], bothMajors, false],
    [['4.2.0'], bothMajors, false],
    // An unlisted major appeared, although every version is patched.
    [['3.2.0', '4.2.0'], oneMajor, false],
    // The same number of majors, but not the listed one.
    [['4.2.0'], oneMajor, false],
    // The listed majors resolve, but one version is unpatched.
    [['3.0.0', '4.2.0'], bothMajors, false],
    // A package whose absence is tolerated: absent passes, any set of
    // patched majors passes, and what is present is still checked.
    [[], mayBeAbsent, true],
    [['3.2.0'], mayBeAbsent, true],
    [['3.2.0', '4.2.0'], mayBeAbsent, true],
    [['3.0.0'], mayBeAbsent, false],
    [['5.0.0'], mayBeAbsent, false],
  ])('lockfileViolations(fast-uri %j, %j) is clean === %s', (versions, rule, clean) => {
    const violations = lockfileViolations(lockfileFragment('fast-uri', versions), 'fast-uri', rule);
    expect(violations.length === 0).toBe(clean);
  });

  it('does not swallow a pre-release version', () => {
    expect(() =>
      lockfileViolations(
        lockfileFragment('serialize-javascript', ['7.2.0-beta.0']),
        'serialize-javascript',
        ruleOf('serialize-javascript'),
      ),
    ).toThrow('unexpected version format');
  });

  it('names the resolved and the expected majors when a branch vanished', () => {
    expect(
      lockfileViolations(lockfileFragment('fast-uri', ['3.2.0']), 'fast-uri', bothMajors),
    ).toEqual(['fast-uri: resolves on majors [3], expected exactly [3, 4]']);
  });

  it('names the unpatched versions of a package whose absence is tolerated', () => {
    expect(
      lockfileViolations(lockfileFragment('fast-uri', ['3.0.0']), 'fast-uri', mayBeAbsent),
    ).toEqual(['fast-uri: resolved versions [3.0.0] are not all patched']);
  });

  it('reports the pre-override glob resolution as both unpatched and on the wrong majors', () => {
    expect(
      lockfileViolations(lockfileFragment('glob', ['10.5.0', '13.0.6']), 'glob', ruleOf('glob')),
    ).toEqual([
      'glob: resolved versions [10.5.0, 13.0.6] are not all patched or none resolve',
      'glob: resolves on majors [10, 13], expected exactly [14]',
    ]);
  });

  it('reports a minimatch copy the override did not lift onto major 11', () => {
    expect(
      lockfileViolations(
        lockfileFragment('minimatch', ['10.2.6', '11.0.10']),
        'minimatch',
        ruleOf('minimatch'),
      ),
    ).toEqual([
      'minimatch: resolved versions [10.2.6, 11.0.10] are not all patched or none resolve',
      'minimatch: resolves on majors [10, 11], expected exactly [11]',
    ]);
  });

  it('tolerates a lockfile without brace-expansion but rejects a 2.x copy as unvetted', () => {
    const rule = ruleOf('brace-expansion');
    expect(
      lockfileViolations(lockfileFragment('brace-expansion', []), 'brace-expansion', rule),
    ).toEqual([]);
    expect(
      lockfileViolations(lockfileFragment('brace-expansion', ['2.1.8']), 'brace-expansion', rule),
    ).toEqual(['brace-expansion: resolved versions [2.1.8] are not all patched']);
  });

  it('has a lockfileRules row for exactly the packages patchedFloors vets', () => {
    expect(lockfileRules.map(([name]) => name).sort()).toEqual(Object.keys(patchedFloors).sort());
  });
});

describe('pnpm.overrides regression guard', () => {
  it('overrides block declares exactly the retained pins', () => {
    expect(overridesOf(lockfile)).toEqual({
      'serialize-javascript': '^7.1.3',
      'source-map-js': '^1.2.2',
      glob: '^14.0.8',
      minimatch: '^11.0.10',
    });
  });

  it.each(lockfileRules)(
    '%s: the lockfile satisfies its lockfileRules row',
    (packageName, rule) => {
      expect(lockfileViolations(lockfile, packageName, rule)).toEqual([]);
    },
  );
});
