#!/bin/bash
# The program creates the output directory, and stops if it already exists.
# Usage: test_output_dir.sh EXAMPLE_DIR CONF_NAME COMMAND...
set -euo pipefail

EXAMPLE=$1
CONF=$2
shift 2
CMD=("$@")

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

fail() {
  echo "FAILED: $1"
  cat "$TMP/log"
  exit 1
}

sed -E 's/"maxevaluation": *[0-9.e+]+/"maxevaluation": 100/' \
  "$EXAMPLE/$CONF" >"$TMP/conf.json"

solve() { # data output
  SACESS_SEED=1 "${CMD[@]}" solve -c "$TMP/conf.json" -d "$1" -o "$2" >"$TMP/log" 2>&1
}

# A failed run does not leave an empty directory behind. Not checked under MPI:
# mpirun may kill the process that removes it when another one fails first.
if [ $# = 1 ]; then
  if solve "$TMP/no-data.txt" "$TMP/out/run/"; then fail "it ran without data"; fi
  [ ! -e "$TMP/out/run" ] || fail "the failed run left its directory"
fi

# The directory and its parents are created
solve "$EXAMPLE/data.txt" "$TMP/out/run/" || fail "the run did not finish"
[ -s "$TMP/out/run/cuqdyn-results.txt" ] || fail "no results in the new directory"

# A directory that exists is not touched
cp "$TMP/out/run/cuqdyn-results.txt" "$TMP/before.txt"
touch -d '2001-01-01' "$TMP/out/run/cuqdyn-results.txt"
if solve "$EXAMPLE/data.txt" "$TMP/out/run"; then fail "it ran on a used directory"; fi
[ "$(grep -c 'is already used' "$TMP/log")" = 1 ] || fail "the message is not shown once"
cmp "$TMP/before.txt" "$TMP/out/run/cuqdyn-results.txt" || fail "the old results changed"
[ "$(date -r "$TMP/out/run/cuqdyn-results.txt" +%Y)" = 2001 ] || fail "the old results were written again"

echo "PASSED"
