#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# The wasm32-wasip1 build must answer exactly as the native binary does: for every fixture, `read --schema-version`
# and `check` are run both ways and their stdout, stderr and exit status compared byte for byte. Books files are also
# read `--as books`, and the QuickBooks ledger with its Account List. Any difference fails, and is printed.
#
#   sh scripts/wasm-parity.sh target/release/quarter-ingest target/wasm32-wasip1/release/quarter-ingest.wasm
set -eu
native=$1
wasm=$2
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# One key for both runs: the native run makes it on first use, and the wasm run reads the same file as /home.
HOME=$work/home
export HOME
# The native binary keeps its key under XDG_CONFIG_HOME when that is set (GitHub's runners set it); the wasm run sees
# only HOME, so both must find the key there.
unset XDG_CONFIG_HOME
mkdir -p "$HOME"

cases=0
failed=0
run_both() {
  cases=$((cases + 1))
  set +e
  "$native" "$@" >"$work/n.out" 2>"$work/n.err"
  n=$?
  node --no-warnings scripts/wasi-run.mjs "$wasm" "$@" >"$work/w.out" 2>"$work/w.err"
  w=$?
  set -e
  if [ "$n" != "$w" ] || ! cmp -s "$work/n.out" "$work/w.out" || ! cmp -s "$work/n.err" "$work/w.err"; then
    failed=$((failed + 1))
    echo "DIFFERS: quarter-ingest $* (exit native $n, wasm $w)"
    diff "$work/n.out" "$work/w.out" | head -5 || true
    diff "$work/n.err" "$work/w.err" | head -5 || true
  fi
}

files=$(find fixtures crates/readers/tests -type f ! -name '*.py' ! -name '*.md' ! -name '*.rs' | sort)
for f in $files; do
  run_both read --format jsonl --schema-version "$f"
  run_both check "$f"
done
for f in fixtures/books/*.csv fixtures/books/*.xlsx; do
  run_both read --format jsonl --schema-version --as books "$f"
done
run_both read --format jsonl --schema-version --as books \
  --accounts fixtures/books/quickbooks-account-list-types.csv fixtures/books/quickbooks-general-ledger-distribution.csv
run_both read --format jsonl --schema-version --as books fixtures/books/quickbooks-general-ledger-distribution.csv

# The one known difference: an operating-system error carries the host's own error number (a missing file is os error
# 2 natively and 44 under WASI). That case is compared with the number taken out, and is the only one that is.
cases=$((cases + 1))
set +e
"$native" read --format jsonl --schema-version no-such-file.csv >"$work/n.out" 2>"$work/n.err"
n=$?
node --no-warnings scripts/wasi-run.mjs "$wasm" read --format jsonl --schema-version no-such-file.csv \
  >"$work/w.out" 2>"$work/w.err"
w=$?
set -e
sed 's/(os error [0-9]*)/(os error N)/' "$work/n.err" >"$work/n.err2"
sed 's/(os error [0-9]*)/(os error N)/' "$work/w.err" >"$work/w.err2"
if [ "$n" != "$w" ] || ! cmp -s "$work/n.out" "$work/w.out" || ! cmp -s "$work/n.err2" "$work/w.err2"; then
  failed=$((failed + 1))
  echo "DIFFERS: quarter-ingest read no-such-file.csv, beyond the os error number (exit native $n, wasm $w)"
fi

if [ "$failed" != 0 ]; then
  echo "wasm parity: $failed of $cases cases differ"
  exit 1
fi
echo "wasm parity: $cases cases the same as the native binary, byte for byte (the missing-file case apart from the os error number)"
