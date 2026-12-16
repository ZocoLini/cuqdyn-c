#!/bin/bash
# parallel_fits and sacess_workers, from the file and from the arguments. The
# command of an MPI build runs with 3 processes.
# Usage: test_process_split.sh EXAMPLE_DIR CONF_NAME COMMAND...
set -euo pipefail

EXAMPLE=$1
CONF=$2
shift 2
CMD=("$@")

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
RUN=0

fail() {
  echo "FAILED: $1"
  cat "$TMP/log"
  exit 1
}

sed -E 's/"maxevaluation": *[0-9.e+]+/"maxevaluation": 100/' \
  "$EXAMPLE/$CONF" >"$TMP/auto.json"

solve() { # conf arguments...
  local conf=$1
  shift
  RUN=$((RUN + 1))
  SACESS_SEED=1 "${CMD[@]}" solve -c "$conf" -d "$EXAMPLE/data.txt" -o "$TMP/out$RUN" "$@" >"$TMP/log" 2>&1
}

expect() { # text conf arguments...
  local text=$1
  shift
  solve "$@" || fail "the run did not finish: $*"
  grep -qF -- "$text" "$TMP/log" || fail "expected '$text': $*"
}

refuse() { # text conf arguments...
  local text=$1
  shift
  if solve "$@"; then fail "it was accepted: $*"; fi
  grep -qF -- "$text" "$TMP/log" || fail "expected '$text': $*"
  [ ! -e "$TMP/out$RUN" ] || fail "it left its output directory: $*"
}

refuse "--parallel-fits must be" "$TMP/auto.json" -p 0
refuse "--sacess-workers must be" "$TMP/auto.json" -sw 3x

if [ $# = 1 ]; then
  refuse "need the MPI build" "$TMP/auto.json" -sw 3
  echo "PASSED"
  exit 0
fi

ONE="10, 1 at a time, SaCeSS, 3 process(es) each"
THREE="10, 3 at a time, sequential eSS, 1 process(es) each"

sed 's/"parallelization": {/&\n      "parallel_fits": 1,\n      "sacess_workers": 3,/' \
  "$TMP/auto.json" >"$TMP/split.json"

expect "$THREE" "$TMP/auto.json"
expect "$ONE" "$TMP/auto.json" -sw 3
expect "$ONE" "$TMP/auto.json" --parallel-fits 1
expect "$ONE" "$TMP/split.json"
# The arguments take priority over the file
expect "$THREE" "$TMP/split.json" --parallel-fits=3 --sacess-workers=1
expect "$THREE" "$TMP/split.json" -p auto -sw auto
refuse "3 x 3 needs 9 processes, but the run has 3" "$TMP/split.json" -p 3

echo "PASSED"
