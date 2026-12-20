#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
#
# Performance guard: compares the instruction counts of benchmark cases with
# those of the last release, and fails when a case is above its limit.
#
#   scripts/perf-guard.sh [<reference commit>]
#       Measure every guard case at the reference and in the working tree.
#       Without an argument the reference is the newest commit reachable from
#       HEAD that carries a release tag of rlsp-yaml or rlsp-yaml-parser.
#
#   scripts/perf-guard.sh compare <reference counts> <current counts> \
#                                 <allowances> <tags at the reference>
#       Compare two count files; the measuring mode ends with this step, and
#       scripts/perf-guard-test.sh tests it without valgrind.
#
# A case runs once, in Criterion's test mode, under valgrind's callgrind tool,
# which counts only inside Criterion's `Bencher::iter`. A guard case therefore
# measures through `Bencher::iter`, and keeps its name and its input: the
# reference side runs the bench code of the reference.
#
# Needs valgrind, and libfyaml to link the parser's bench. The build and the
# measurement use the caller's environment as it is, except GLIBC_TUNABLES,
# which the measurement sets.

set -euo pipefail
export LC_ALL=C

# Package, bench target and Criterion name of every guard case.
readonly GUARD_CASES='rlsp-yaml hot_path parse_and_validate/realistic
rlsp-yaml hot_path parse_and_validate/medium
rlsp-yaml hot_path schema_validation/realistic
rlsp-yaml hot_path formatter/realistic
rlsp-yaml latency document_store_change/realistic
rlsp-yaml latency document_store_change/medium
rlsp-yaml latency server_did_change/realistic
rlsp-yaml latency semantic_tokens/realistic
rlsp-yaml latency completion/realistic
rlsp-yaml insight hover_and_references/hover_at/realistic
rlsp-yaml insight hover_and_references/find_references/realistic
rlsp-yaml insight selection_ranges/realistic
rlsp-yaml insight validators_individual/validate_unused_anchors/realistic
rlsp-yaml insight validators_individual/validate_flow_style/realistic
rlsp-yaml insight validators_individual/validate_custom_tags/realistic
rlsp-yaml insight validators_individual/validate_key_ordering/realistic
rlsp-yaml insight validators_individual/validate_duplicate_keys/realistic
rlsp-yaml-parser throughput throughput_real/rlsp/load
rlsp-yaml-parser throughput throughput_real/rlsp_events/parse_events
rlsp-yaml-parser throughput throughput/rlsp/load/medium_10KB
rlsp-yaml-parser throughput throughput/rlsp_events/parse_events/medium_10KB
rlsp-yaml-parser throughput throughput/rlsp/load/realistic
rlsp-yaml-parser throughput throughput/rlsp_events/parse_events/realistic'

die() {
    printf 'perf-guard: %s\n' "$*" >&2
    exit 1
}

# ---------------------------------------------------------------------------
# Comparison
# ---------------------------------------------------------------------------

# Reads its four files through the environment, so that no name or value from
# them becomes part of the program text.
#
# Count files hold one `<case> <count>` per line; the count is `absent` when
# the side has no such case. The allowance file holds one
# `<tag> <case> <accepted ratio> <plan>` per line, and `#` comments. The tags
# file holds the tags that point at the reference commit, one per line.
#
# A case passes when current / reference <= accepted ratio * 1.01, where the
# accepted ratio is 1 without an allowance. The test is done in integers.
readonly COMPARE_PROGRAM='
function fail(message) {
    print "error: " message
    failed = 1
}

function read_tags(file,    line, status) {
    while ((status = (getline line < file)) > 0) {
        tags[line] = 1
    }
    if (status < 0) fail("cannot read " file)
    close(file)
}

# Fills counts[case]; order[1..n] keeps the cases of the current side.
function read_counts(file, counts, keep_order,    line, status, lineno, n, f) {
    lineno = 0
    while ((status = (getline line < file)) > 0) {
        lineno++
        n = split(line, f, " ")
        if (index(line, "\r") || n != 2 || (f[2] != "absent" && f[2] !~ /^[0-9]+$/)) {
            fail(file ":" lineno ": not `<case> <count>`")
            continue
        }
        if (f[1] in counts) {
            fail(file ":" lineno ": case " f[1] " appears twice")
            continue
        }
        counts[f[1]] = f[2]
        if (keep_order) order[++cases] = f[1]
    }
    if (status < 0) fail("cannot read " file)
    close(file)
}

function read_allowances(file,    line, status, lineno, n, f) {
    lineno = 0
    while ((status = (getline line < file)) > 0) {
        lineno++
        if (line ~ /^[ \t]*$/ || line ~ /^[ \t]*#/) continue
        n = split(line, f, " ")
        if (index(line, "\r") || n != 4 || f[3] !~ /^[0-9]+(\.[0-9]+)?$/ || f[3] !~ /[1-9]/) {
            fail(file ":" lineno ": not `<tag> <case> <accepted ratio> <plan>`")
            continue
        }
        if (!(f[1] in tags)) {
            print "stale allowance, " file ":" lineno ": " f[1] " is not a tag of the reference"
            continue
        }
        if (!(f[2] in current)) {
            fail(file ":" lineno ": " f[2] " is no guard case")
            continue
        }
        if (f[2] in accepted) {
            fail(file ":" lineno ": a second allowance applies to " f[2])
            continue
        }
        accepted[f[2]] = f[3]
    }
    if (status < 0) fail("cannot read " file)
    close(file)
}

# Writes the decimal `ratio` as the fraction numerator / denominator.
function split_ratio(ratio,    point, fraction, i) {
    point = index(ratio, ".")
    denominator = 1
    if (point == 0) {
        numerator = ratio + 0
        return
    }
    fraction = substr(ratio, point + 1)
    numerator = (substr(ratio, 1, point - 1) fraction) + 0
    for (i = 0; i < length(fraction); i++) denominator *= 10
}

function is_zero(count) {
    return count ~ /^0+$/
}

function compare_case(name,    ref, cur, ratio, left, right, verdict, note) {
    ref = reference[name]
    cur = current[name]
    ratio = (name in accepted) ? accepted[name] : "1"
    note = (name in accepted) ? " (allowance " ratio ")" : ""
    split_ratio(ratio)
    if (cur == "absent") {
        printf "%-72s %14s %14s %8s %8s  %s\n", name, ref, "-", "-", "-", "MISSING"
        fail(name " is missing in the current state")
        return
    }
    if (ref == "absent") {
        printf "%-72s %14s %14s %8s %8s  %s\n", name, "-", cur, "-", "-", "no reference"
        if (is_zero(cur)) fail(name " counts zero instructions in the current state")
        return
    }
    if (is_zero(ref) || is_zero(cur)) {
        printf "%-72s %14s %14s %8s %8s  %s\n", name, ref, cur, "-", "-", "ZERO COUNT"
        fail(name " counts zero instructions")
        return
    }
    left = (cur + 0) * 100 * denominator
    right = (ref + 0) * 101 * numerator
    if (left >= EXACT || right >= EXACT || numerator >= EXACT || denominator >= EXACT) {
        printf "%-72s %14s %14s %8s %8s  %s\n", name, ref, cur, "-", "-", "TOO LARGE"
        fail(name ": the counts are too large to compare exactly")
        return
    }
    verdict = (left <= right) ? "ok" : "ABOVE LIMIT"
    printf "%-72s %14s %14s %8.4f %8.4f  %s%s\n", name, ref, cur, (cur + 0) / (ref + 0), 1.01 * numerator / denominator, verdict, note
    if (left > right) {
        above = above " " name
        failed = 1
    }
}

BEGIN {
    EXACT = 9007199254740992
    read_tags(ENVIRON["PERF_GUARD_TAGS"])
    read_counts(ENVIRON["PERF_GUARD_REFERENCE"], reference, 0)
    read_counts(ENVIRON["PERF_GUARD_CURRENT"], current, 1)
    for (name in reference) {
        if (!(name in current)) fail("case " name " is in the reference counts only")
    }
    read_allowances(ENVIRON["PERF_GUARD_ALLOWANCES"])
    printf "%-72s %14s %14s %8s %8s\n", "case", "reference", "current", "ratio", "limit"
    for (i = 1; i <= cases; i++) {
        if (!(order[i] in reference)) {
            fail("case " order[i] " is in the current counts only")
            continue
        }
        compare_case(order[i])
    }
    if (cases == 0) fail("no case was measured")
    if (above != "") print "above the limit:" above
    exit failed ? 1 : 0
}
'

compare() {
    local file
    for file in "$@"; do
        [[ -f "$file" && -r "$file" ]] || die "cannot read $file"
    done
    PERF_GUARD_REFERENCE="$1" PERF_GUARD_CURRENT="$2" \
        PERF_GUARD_ALLOWANCES="$3" PERF_GUARD_TAGS="$4" \
        awk "$COMPARE_PROGRAM"
}

# ---------------------------------------------------------------------------
# Measurement
# ---------------------------------------------------------------------------

# Prints the full commit id of the reference: the argument, or the newest
# commit reachable from HEAD that carries a release tag.
resolve_reference() {
    local sha tagged="$tmp/tagged" history="$tmp/history"
    if (($# == 1)); then
        sha=$(git -C "$root" rev-parse --verify --quiet --end-of-options "$1^{commit}") ||
            die "not a commit: $1"
    else
        git -C "$root" for-each-ref --format='%(objectname) %(*objectname)' \
            'refs/tags/rlsp-yaml-v[0-9]*' 'refs/tags/rlsp-yaml-parser-v[0-9]*' |
            awk '{ print ($2 != "") ? $2 : $1 }' >"$tagged"
        git -C "$root" rev-list HEAD >"$history"
        [[ -s "$tagged" ]] || die "no release tag found"
        sha=$(awk 'NR == FNR { tagged[$0] = 1; next } ($0 in tagged) { print; exit }' "$tagged" "$history")
    fi
    [[ "$sha" =~ ^([0-9a-f]{40}|[0-9a-f]{64})$ ]] || die "no release commit is reachable from HEAD"
    printf '%s\n' "$sha"
}

# Prints one line per package of the guard cases: the package and its benches.
guard_benches() {
    printf '%s\n' "$GUARD_CASES" | awk '
        !(($1 " " $2) in seen) { seen[$1 " " $2] = 1; benches[$1] = benches[$1] " " $2 }
        !($1 in packages) { packages[$1] = 1; order[++n] = $1 }
        END { for (i = 1; i <= n; i++) print order[i] benches[order[i]] }'
}

# Writes a `<package> <bench>` line to $2 for every bench target that the
# source tree $1 declares.
declared_benches() {
    (cd -- "$1" && cargo metadata --no-deps --format-version 1 --locked) >"$tmp/metadata.json" ||
        die "cargo cannot read the packages in $1"
    # One line per package and per target; a package starts with its name and
    # version, and a JSON string cannot hold either start unescaped.
    sed -e 's/{"name":"[^"]*","version":/\n&/g' -e 's/{"kind":\[/\n&/g' "$tmp/metadata.json" |
        sed -n -e 's/^{"name":"\([^"]*\)","version":.*/package \1/p' \
            -e 's/^{"kind":\["bench"\],"crate_types":\[[^]]*\],"name":"\([^"]*\)".*/bench \1/p' |
        awk '$1 == "package" { package = $2 } $1 == "bench" { print package, $2 }' >"$2"
    # A bench target that the lines above did not recognize would read as a
    # bench the tree does not have.
    [[ "$(grep -o -F '"kind":["bench"]' "$tmp/metadata.json" | wc -l)" -eq "$(wc -l <"$2")" ]] ||
        die "cannot read the bench targets from the output of cargo metadata in $1"
}

# Builds the bench binaries of the source tree $1 into the target directory $2
# and writes `<package> <bench> <executable>` lines to $3. On the side
# `current` every bench of the guard cases must exist; on the side
# `reference` ($4) a bench that the tree does not declare is left out.
build_benches() {
    local source="$1" target="$2" list="$3" side="$4" package benches bench args executable
    : >"$list"
    if [[ "$side" == reference ]]; then
        declared_benches "$source" "$tmp/declared"
    fi
    while read -r package benches; do
        args=()
        for bench in $benches; do
            if [[ "$side" == reference ]] && ! grep -q -F -x -- "$package $bench" "$tmp/declared"; then
                continue
            fi
            args+=(--bench "$bench")
        done
        ((${#args[@]} > 0)) || continue
        (cd -- "$source" && CARGO_TARGET_DIR="$target" cargo bench --no-run --locked \
            --message-format=json -p "$package" "${args[@]}") >"$tmp/build.json" ||
            die "the build of $package failed in $source"
        for bench in "${args[@]}"; do
            [[ "$bench" != --bench ]] || continue
            executable=$(grep -F '"kind":["bench"]' "$tmp/build.json" |
                grep -F "\"name\":\"$bench\"" |
                sed -n 's/.*"executable":"\([^"]*\)".*/\1/p')
            [[ -n "$executable" && "$executable" != *$'\n'* && -x "$executable" ]] ||
                die "cargo did not report one executable for the bench $bench of $package in $source"
            printf '%s %s %s\n' "$package" "$bench" "$executable" >>"$list"
        done
    done < <(guard_benches)
}

# Makes the bench binaries of the reference commit $1 available and writes
# their list to $2. A finished build of the same commit for the same benches
# is reused; the builds of other references are removed before a new one.
prepare_reference() {
    local sha="$1" list="$2" dir="$work/ref-$1" marker="$work/ref-$1/complete" key
    key="$1 $(guard_benches | paste -s -d ' ' -)"
    if [[ -f "$marker" ]] && [[ "$(head -n 1 -- "$marker")" == "$key" ]] &&
        tail -n +2 -- "$marker" | executables_exist; then
        tail -n +2 -- "$marker" >"$list"
        printf 'perf-guard: reusing the build of the reference\n' >&2
        return
    fi
    rm -rf -- "${work:?}"/ref-*
    mkdir -p -- "$dir/src"
    git -C "$root" archive --format=tar "$sha" | tar -x -C "$dir/src"
    build_benches "$dir/src" "$dir/target" "$list" reference
    {
        printf '%s\n' "$key"
        cat -- "$list"
    } >"$marker.new"
    mv -- "$marker.new" "$marker"
}

# Reads `<package> <bench> <executable>` lines; true when there is at least
# one and every executable exists.
executables_exist() {
    local package bench path found=0
    while read -r package bench path; do
        [[ -x "$path" ]] || return 1
        found=1
    done
    ((found))
}

# Prints the executable that the list $1 names for the bench $3 of package $2.
executable_of() {
    local package bench path
    while read -r package bench path; do
        if [[ "$package" == "$2" && "$bench" == "$3" ]]; then
            printf '%s\n' "$path"
        fi
    done <"$1"
}

# Measures every guard case with the binaries listed in $1 and writes
# `<case> <count>` lines to $2; $3 names the side in messages.
measure() {
    local list="$1" counts="$2" side="$3" package bench name executable cases out count
    : >"$counts"
    while read -r package bench name; do
        executable=$(executable_of "$list" "$package" "$bench")
        if [[ -z "$executable" && "$side" == reference ]]; then
            printf '%s:%s:%s absent\n' "$package" "$bench" "$name" >>"$counts"
            continue
        fi
        [[ -x "$executable" ]] || die "no executable for the bench $bench of $package ($side)"
        cases="$tmp/cases-$side-$package-$bench"
        if [[ ! -f "$cases" ]]; then
            (cd -- "$work" && "$executable" --list) >"$cases" 2>/dev/null ||
                die "the bench $bench of $package cannot list its cases ($side)"
        fi
        if ! grep -q -F -x -- "$name: benchmark" "$cases"; then
            printf '%s:%s:%s absent\n' "$package" "$bench" "$name" >>"$counts"
            continue
        fi
        printf 'perf-guard: measuring %s, %s\n' "$side" "$name" >&2
        out="$tmp/callgrind"
        rm -rf -- "${out:?}"
        mkdir -- "$out"
        # With its per-thread cache the C library's allocator takes a
        # different number of instructions from run to run for the same
        # calls; without it the count repeats.
        if ! (cd -- "$work" && GLIBC_TUNABLES=glibc.malloc.tcache_count=0 \
            valgrind --tool=callgrind --collect-atstart=no \
            '--toggle-collect=*Bencher*iter*' "--callgrind-out-file=$out/count.%p" \
            "--log-file=$out/log.%p" "$executable" --exact "$name") >"$out/stdout" 2>"$out/stderr"; then
            cat -- "$out/stderr" >&2
            die "the case $name failed under valgrind ($side)"
        fi
        # A child process of the bench writes a file of its own, with a zero
        # total; exactly one process may have counted.
        count=$(cat -- "$out"/count.* 2>/dev/null |
            awk '/^totals: [0-9]+$/ && $2 !~ /^0+$/ { found++; value = $2 }
                 END { if (found == 1) print value; else print "none" }')
        [[ "$count" =~ ^[0-9]+$ ]] ||
            die "the case $name counted no instructions, or more than one process counted ($side)"
        printf '%s:%s:%s %s\n' "$package" "$bench" "$name" "$count" >>"$counts"
    done < <(printf '%s\n' "$GUARD_CASES")
}

main() {
    (($# <= 1)) || die "usage: perf-guard.sh [<reference commit>]"
    root=$(git -C "$(dirname -- "${BASH_SOURCE[0]}")" rev-parse --show-toplevel) ||
        die "the script is not inside a git repository"
    tmp=$(mktemp -d)
    trap 'rm -rf -- "${tmp:?}"' EXIT
    local sha
    sha=$(resolve_reference "$@")

    [[ -z "${RUSTUP_TOOLCHAIN:-}" ]] ||
        die "RUSTUP_TOOLCHAIN is set: each side must build with its own toolchain"
    command -v valgrind >/dev/null || die "valgrind was not found"

    work="$root/target/perf-guard"
    mkdir -p -- "$work"
    git -C "$root" for-each-ref --points-at "$sha" --format='%(refname:lstrip=2)' \
        'refs/tags/rlsp-yaml-v[0-9]*' 'refs/tags/rlsp-yaml-parser-v[0-9]*' >"$tmp/tags"

    prepare_reference "$sha" "$tmp/reference-benches"
    build_benches "$root" "$work/current" "$tmp/current-benches" current
    measure "$tmp/reference-benches" "$tmp/reference-counts" reference
    measure "$tmp/current-benches" "$tmp/current-counts" current

    printf 'reference: %s' "$sha"
    if [[ -s "$tmp/tags" ]]; then
        printf ' (%s)' "$(paste -s -d ' ' -- "$tmp/tags")"
    fi
    printf '\nreference toolchain: %s\n' "$(cd -- "$work/ref-$sha/src" && rustc -V)"
    printf 'current toolchain:   %s\n\n' "$(cd -- "$root" && rustc -V)"
    compare "$tmp/reference-counts" "$tmp/current-counts" \
        "$root/scripts/perf-guard-allowances" "$tmp/tags"
}

if (($# == 5)) && [[ "$1" == compare ]]; then
    shift
    compare "$@"
else
    main "$@"
fi
