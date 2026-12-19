#!/bin/bash
# parallel_fits and sacess_workers, from the file and from the arguments.
# Usage: test_process_split.sh EXAMPLE_DIR CONF_NAME COMMAND... (4 processes with MPI)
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

sed -E 's/"(maxevaluation|maxeval_worker)": *[0-9.e+]+/"\1": 100/' \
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

refuse "--parallel-fits must be" "$TMP/auto.json" -pf 0
refuse "--sacess-workers must be" "$TMP/auto.json" -sw 3x

if [ $# = 1 ]; then
  refuse "need the MPI build" "$TMP/auto.json" -sw 3
  echo "PASSED"
  exit 0
fi

ONE="10, 1 at a time, each with SaCeSS (3 workers + 1 coordinator)"
FOUR="10, 4 at a time, each with sequential eSS"

sed 's/"parallelization": {/&\n      "parallel_fits": 1,\n      "sacess_workers": 3,/' \
  "$TMP/auto.json" >"$TMP/split.json"

# Without the options every fit runs the sequential eSS
expect "$FOUR" "$TMP/auto.json"
grep -qF "Full-data fit: sequential eSS" "$TMP/log" || fail "the full-data fit does not run eSS"
cp "$TMP/out$RUN/cuqdyn-results.txt" "$TMP/four.txt"
# In debug builds the log names the process, also when every fit has its own group
if grep -qF "[sacess]" "$TMP/log"; then
  for p in 0 1 2 3; do
    grep -qE "^\\[sacess\\] DEBUG p$p: *Call to local solver" "$TMP/log" || fail "no local solver message of process $p"
  done
fi
expect "$FOUR" "$TMP/auto.json" -pf 4
cmp "$TMP/four.txt" "$TMP/out$RUN/cuqdyn-results.txt" || fail "-pf 4 does not give the same results"
# With output 1 every group writes its sacess files in its own folder
sed 's/"output": 0/"output": 1/' "$TMP/auto.json" >"$TMP/output.json"
expect "$FOUR" "$TMP/output.json" -pf 4
for g in 0 1 2 3; do
  [ -s "$TMP/out$RUN/group$g/sacess/convergence_id0.csv" ] || fail "group $g has no sacess files of its own"
done
# sacess builds its file names from the output path, however long it is
LONG="$TMP/$(printf 'a-long-output-folder-name-%.0s' 1 2 3 4)"
SACESS_SEED=1 "${CMD[@]}" solve -c "$TMP/output.json" -d "$EXAMPLE/data.txt" -o "$LONG" -sw 3 >"$TMP/log" 2>&1 ||
  fail "the run with a long output path did not finish"
[ -s "$LONG/sacess/percentage_id0.csv" ] || fail "no sacess files with a long output path"
expect "$ONE" "$TMP/auto.json" -sw 3
expect "$ONE" "$TMP/auto.json" --parallel-fits 1
expect "$ONE" "$TMP/split.json"
# The arguments take priority over the file
expect "$FOUR" "$TMP/split.json" --parallel-fits=4 --sacess-workers=auto
expect "$FOUR" "$TMP/split.json" -pf auto -sw auto
refuse "Use mpirun -np 8" "$TMP/split.json" -pf 2

refuse "at least 3 workers, got 2" "$TMP/auto.json" -sw 2
refuse "Use mpirun -np 5" "$TMP/auto.json" -sw 4
refuse "1 worker(s) + 1 coordinator" "$TMP/auto.json" -pf 2

echo "PASSED"
