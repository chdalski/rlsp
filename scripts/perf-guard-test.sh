#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
#
# Tests of scripts/perf-guard.sh that need neither valgrind nor a build: the
# comparison on fixed counts, and the check of the reference argument.

set -euo pipefail
export LC_ALL=C

guard="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)/perf-guard.sh"
dir=$(mktemp -d)
trap 'rm -rf -- "${dir:?}"' EXIT
cd -- "$dir"

failures=0
status=0
output=""

# Writes the arguments as the lines of the file $1.
lines() {
    local file="$1"
    shift
    if (($# == 0)); then
        : >"$file"
    else
        printf '%s\n' "$@" >"$file"
    fi
}

# Runs the comparison on the fixture files of the working directory.
compare() {
    status=0
    output=$(bash "$guard" compare reference current allowances tags 2>&1) || status=$?
}

# Runs the guard with the given arguments, as a measurement would start.
guard_with() {
    status=0
    output=$(bash "$guard" "$@" 2>&1) || status=$?
}

report() {
    failures=$((failures + 1))
    printf 'FAILED: %s\n%s\n\n' "$1" "$output"
}

# The test named $1 expects the exit status $2 and every further argument as
# a fixed string in the output.
expect() {
    local name="$1" expected="$2" text
    shift 2
    if [[ "$status" != "$expected" ]]; then
        report "$name: exit status $status, expected $expected"
        return
    fi
    for text in "$@"; do
        if ! grep -q -F -- "$text" <<<"$output"; then
            report "$name: the output lacks '$text'"
            return
        fi
    done
}

# The test named $1 expects the fixed string $2 nowhere in the output.
expect_no() {
    if grep -q -F -- "$2" <<<"$output"; then
        report "$1: the output holds '$2'"
    fi
}

# One case `a`, without allowances and tags, unless a test overwrites a file.
fixture() {
    lines reference "a $1"
    lines current "a $2"
    lines allowances
    lines tags
}

# --- the limit ---------------------------------------------------------------

fixture 10000 10101
compare
expect 'a ratio above the limit fails' 1 'ABOVE LIMIT' 'above the limit: a'

fixture 10000 10100
compare
expect 'a ratio at the limit passes' 0 ' ok'
expect_no 'a ratio at the limit passes' 'ABOVE LIMIT'

fixture 12345678901 12469135690
compare
expect 'a large count is printed as read and passes at the limit' 0 '12345678901' '12469135690'

fixture 12345678901 12469135691
compare
expect 'a large count fails one above the limit' 1 'above the limit: a'

fixture 9999999999999999 9999999999999999
compare
expect 'counts too large for an exact comparison fail' 1 'too large to compare exactly'

lines reference 'a 10000' 'b 10000'
lines current 'a 10000' 'b 10200'
lines allowances
lines tags
compare
expect 'only the case above its limit is named' 1 'above the limit: b'

# --- allowances --------------------------------------------------------------

fixture 10000 10605
lines tags 'rlsp-yaml-v1.0.0'
lines allowances '# accepted' '' 'rlsp-yaml-v1.0.0 a 1.05 some-plan'
compare
expect 'an allowance that applies raises the limit' 0 'allowance 1.05' ' ok'

lines current 'a 10606'
compare
expect 'an allowance that applies holds its own limit' 1 'above the limit: a'

fixture 10000 10605
lines tags 'rlsp-yaml-v1.0.0' 'rlsp-yaml-parser-v1.0.0'
lines allowances 'rlsp-yaml-parser-v1.0.0 a 1.05 some-plan'
compare
expect 'an allowance naming the other tag of the reference applies' 0 'allowance 1.05'

fixture 10000 10200
lines tags 'rlsp-yaml-v1.0.1'
lines allowances 'rlsp-yaml-v1.0.0 a 1.05 some-plan'
compare
expect 'a stale allowance changes no limit and is reported' 1 'stale allowance' 'above the limit: a'

fixture 10000 10000
lines tags 'rlsp-yaml-v1.0.1'
lines allowances 'rlsp-yaml-v1.0.0 a 1.05 some-plan'
compare
expect 'a stale allowance does not fail the run' 0 'stale allowance'

fixture 10000 10000
lines tags 'rlsp-yaml-v1.0.0' 'rlsp-yaml-parser-v1.0.0'
lines allowances 'rlsp-yaml-v1.0.0 a 1.03 plan-one' 'rlsp-yaml-parser-v1.0.0 a 1.05 plan-two'
compare
expect 'two allowances that apply to one case fail' 1 'allowances:2' 'a second allowance applies to a'

fixture 10000 10000
lines tags 'rlsp-yaml-v1.0.0'
lines allowances 'rlsp-yaml-v1.0.0 b 1.05 some-plan'
compare
expect 'an allowance for an unknown case fails' 1 'allowances:1' 'is no guard case'

for line in \
    'rlsp-yaml-v1.0.0 a 1.05' \
    'rlsp-yaml-v1.0.0 a 1.05 some-plan more' \
    'rlsp-yaml-v1.0.0 a 1,05 some-plan' \
    'rlsp-yaml-v1.0.0 a -1.05 some-plan' \
    'rlsp-yaml-v1.0.0 a 1.05abc some-plan' \
    'rlsp-yaml-v1.0.0 a 0 some-plan' \
    'rlsp-yaml-v1.0.0 a 0.00 some-plan' \
    $'rlsp-yaml-v1.0.0 a 1.05 some-plan\r'; do
    fixture 10000 10000
    lines tags 'rlsp-yaml-v1.0.0'
    lines allowances '# first line' "$line"
    compare
    expect "the allowance line '$line' fails with its line number" 1 'allowances:2'
done

# A tag is data: it is compared as text and never run. A tag holds no space,
# so the commands are written without one.
# shellcheck disable=SC2016 # the tags must reach the guard unexpanded
for tag in 'rlsp-yaml-v1.0.0$(touch${IFS}PWNED)' 'x";system("touch"FS"PWNED");"' '`touch${IFS}PWNED`'; do
    fixture 10000 10605
    lines tags "$tag"
    lines allowances "$tag a 1.05 some-plan"
    compare
    expect "the tag '$tag' is compared as text" 0 'allowance 1.05'
    if [[ -e PWNED ]]; then
        report "the tag '$tag' was executed"
        rm -f PWNED
    fi
done

# --- missing cases and counts ------------------------------------------------

fixture absent 10000
compare
expect 'a case without reference is reported and passes' 0 'no reference'

fixture 10000 absent
compare
expect 'a case missing in the current state fails' 1 'MISSING' 'a is missing in the current state'

fixture 0 10000
compare
expect 'a zero count at the reference fails' 1 'counts zero instructions'
expect_no 'a zero count at the reference fails' 'no reference'

fixture 10000 0
compare
expect 'a zero count in the current state fails' 1 'counts zero instructions'

fixture absent 0
compare
expect 'a zero count without reference fails' 1 'counts zero instructions'

fixture 10000 10000
lines current 'a 10000' 'b 10000'
compare
expect 'a case in the current counts only fails' 1 'is in the current counts only'

fixture 10000 10000
lines reference 'a 10000' 'b 10000'
compare
expect 'a case in the reference counts only fails' 1 'is in the reference counts only'

fixture 10000 10000
lines current
lines reference
compare
expect 'no measured case fails' 1 'no case was measured'

for line in 'a ten' 'a' 'a 10 000' 'a -5' $'a 10000\r'; do
    fixture 10000 10000
    lines current "$line"
    compare
    expect "the count line '$line' fails with its line number" 1 'current:1'
done

fixture 10000 10000
lines reference 'a 10000' 'a 10000'
compare
expect 'a case that appears twice fails' 1 'reference:2' 'appears twice'

fixture 10000 10000
rm tags
compare
expect 'a missing file fails' 1 'cannot read tags'

# --- the reference argument --------------------------------------------------
# Each is rejected before anything is built or measured.

cd -- "$(dirname -- "$guard")"

guard_with HEAD HEAD
expect 'two arguments are rejected' 1 'usage:'

guard_with --output=x
expect 'an option as reference is rejected' 1 'not a commit'

guard_with 'HEAD^{tree}'
expect 'a tree as reference is rejected' 1 'not a commit'

guard_with no-such-reference-anywhere
expect 'an unknown reference is rejected' 1 'not a commit'

if ((failures > 0)); then
    printf '%d perf-guard test(s) failed\n' "$failures"
    exit 1
fi
printf 'perf-guard tests passed\n'
