#!/usr/bin/env bash
# Writes tests/prettier/expected/ anew: what the Prettier version pinned in
# package.json prints for each comparison input of tests/formatter_prettier.rs.
# Needs Node and pnpm.  Run it after a change of the pinned version or of the
# comparison inputs (a new formatter fixture, an update of the yaml-test-suite),
# then bring the differences list in line as the head of that test file says.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
inputs=$(mktemp -d)
trap 'rm -rf "$inputs"' EXIT

cd "$here"
pnpm install --frozen-lockfile
RLSP_PRETTIER="inputs=$inputs" cargo test -p rlsp-yaml --test formatter_prettier \
  formatter_output_follows_prettier
mkdir -p "$here/expected"
node "$here/format.mjs" "$inputs" "$here/expected"
