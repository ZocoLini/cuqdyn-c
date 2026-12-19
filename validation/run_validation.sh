#!/bin/bash
# The single entry point of the MATLAB-vs-C validation.
#
#   validation/run_validation.sh <command> [options]
#
# Commands
#   build         configure and build with validation/ registered (the top-level
#                 CMakeLists.txt is not edited); with --np, the MPI build
#   layer <1..6>  run one layer; layers 2 and 4 share one comparator
#   references    regenerate the versioned MATLAB references of layers 1-4 for a
#                 problem (validation/references/<name>.txt, plus golden.txt for
#                 layer 1), after checking that the C and the MATLAB side define
#                 the same problem, and record the sha256 of the MATLAB code
#                 they come from in references/matlab_checksums.txt
#   checksums     check that the MATLAB code is still the code the references
#                 come from (default: the copies in --c_repo)
#   report        gather every report under --output_dir into REPORT.md
#
# The problem, as the directory that defines it on each side
#   --problem=NAME[,NAME]|all   the presets (default: all); see PRESETS below
#   --c_problem=DIR      the C side: ess_cuqdyn.json and data.txt (and
#                        sacess_cuqdyn.json for --np), the layout of
#                        example-files/<x>/ (relative to --c_repo)
#   --matlab_problem=DIR the MATLAB side: define_problem_<X>.m, prob_mod_*.m and
#                        its data folder (relative to --matlab_repo)
#   --matlab_problem_name=X   when that directory holds several define_problem_*.m
#   --name=NAME          names the references and the outputs (default: the
#                        basename of --c_problem)
#
# Locations (the two installations are always given explicitly)
#   --c_repo=DIR         REQUIRED: where cuqdyn-c is installed (the repository)
#   --matlab_repo=DIR    REQUIRED by references and layers 5 and 6: where
#                        CUQDyn1_Plus is installed
#   --cuqdyn_repo=DIR    the same for the presets whose reference is CUQDyn1.m:
#                        where the Matlab/ examples of the original CUQDyn are
#   --meigo=DIR          MEIGO64 (default: $MEIGO64_PATH, then
#                        <c_repo>/CUQDyn/Matlab/MEIGO64-master)
#   --matlab=EXE         MATLAB executable (default: matlab on PATH)
#   --matlab_module=NAME environment module providing MATLAB, loaded when there
#                        is no executable (clusters)
#   --python=EXE         python3 with numpy (default: $PYTHON, then python3)
#   --env=FILE           sourced first: compilers, cmake, rust
#   --build_dir=DIR      default: <c_repo>/build/release-serial, or
#                        <c_repo>/build/release-mpi with --np
#   --output_dir=DIR     default: validation/results; never versioned
#
# Run settings
#   --seeds=N            layer 6: seeds 1..N on both sides (default 10)
#   --seed_list="3 4"    layer 6: exactly these seeds
#   --side=c|matlab|report|all   layer 6: one half only (default all)
#   --np=N               layer 6: the C side is the MPI build under N processes
#                        with the example's sacess_cuqdyn.json at the same budget.
#                        Its seeds go to c-np<N>/ and the comparison to
#                        report-np<N>.md, next to the serial ones. The MATLAB
#                        side does not change, so --side=c reuses its seeds
#   --parallel_fits=N    layer 6 with --np: the -pf and -sw of the CLI. Without
#   --sacess_workers=N   them every fit is the sequential eSS; with them it is
#                        SaCeSS, N = pf x (sw + 1), and the directory is
#                        c-np<N>-pf<N>-sw<N>/
#   --mpirun="CMD"       layer 6 with --np: the launcher, given -n N after it
#                        (default: mpirun -x SACESS_SEED, OpenMPI)
#   --base_seed=N        layer 5: launch k is seeded N + k (default 20260917)
#   --port=N             layer 5: TCP port on 127.0.0.1 (default: a free one)
#   --budget=N           eSS evaluations, for smoke runs (default: the preset's,
#                        or the configuration's for --c_problem; with references
#                        it ends up in the frozen files, so only for a trial run)
#   --sbatch             submit to SLURM, one job per problem (layers 5 and 6,
#                        references)
#   --sbatch_opts="..."  extra sbatch options (partition, time, memory)
#   --max_matlab=N       layer 6 with --sbatch: at most N MATLAB seeds of one
#                        problem at a time (the licences of a cluster run out)
#
# Examples (C=~/cuqdyn-c, M=~/CUQDyn1_Plus)
#   validation/run_validation.sh build --c_repo=$C
#   validation/run_validation.sh layer 1 --c_repo=$C
#   validation/run_validation.sh layer 5 --c_repo=$C --matlab_repo=$M --problem=lv2 --budget=300
#   validation/run_validation.sh layer 6 --c_repo=$C --matlab_repo=$M --problem=all --sbatch \
#       --matlab_module=MATLAB/2024b
#   validation/run_validation.sh layer 6 --c_repo=$C --matlab_repo=$M --problem=lv2 --np=30 \
#       --side=c --sbatch
#   validation/run_validation.sh layer 6 --c_repo=$C --matlab_repo=$M --problem=lv2 --np=16 \
#       --parallel_fits=4 --sacess_workers=3 --side=c --sbatch
#   validation/run_validation.sh references --c_repo=$C --matlab_repo=$M --problem=lv2
#   validation/run_validation.sh layer 5 --c_repo=$C --matlab_repo=$M \
#       --c_problem=example-files/linear-cascade-partobs \
#       --matlab_problem=EXAMPLES/LinearCascade --matlab_problem_name=LinearCascade

set -euo pipefail

VALIDATION="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# The problems: name, the C side relative to --c_repo, the MATLAB side, the eSS
# budget of the MATLAB runs the references were frozen with (the [meta] maxeval
# of references/<name>.txt), the define_problem_<X>.m to take when the MATLAB
# directory holds several ("-" when it holds one), and the reference: plus, a
# CUQDyn1_Plus problem relative to --matlab_repo (the partially observed ones),
# or cuqdyn1, a CUQDyn1.m example of the original CUQDyn relative to
# --cuqdyn_repo (the fully observed ones). An example may carry another budget
# (sir has the 1000 of the MATLAB example script), so each preset sets its own.
PRESETS='
lv2       example-files/lotka-volterra-partobs   EXAMPLES/LV             20000  -               plus
ap        example-files/alpha-pinene-partobs     EXAMPLES/AP             10000  -               plus
sir       example-files/sir-partobs              EXAMPLES/SIR            20000  -               plus
nfkb      example-files/nfkb-partobs             EXAMPLES/NFKB           20000  -               plus
lc2       example-files/linear-cascade-partobs   EXAMPLES/LinearCascade  1000   LinearCascade   plus
lc3       example-files/linear-cascade3-partobs  EXAMPLES/LinearCascade  2100   LinearCascade3  plus
lv-full   example-files/lotka-volterra           Lotka-Volterra          3000   -               cuqdyn1
ap-full   example-files/alpha-pinene             Alpha-pinene            3000   -               cuqdyn1
logistic  example-files/logistic                 Logistic                3000   -               cuqdyn1
'
SELF="$VALIDATION/run_validation.sh"

usage() {
  sed -n '2,/^set -euo/p' "$SELF" | sed -e '$d' -e 's/^# \{0,1\}//'
}

COMMAND_LINE="$0 $*"

die() {
  echo "run_validation: $*" >&2
  exit 1
}

# ---------------------------------------------------------------- options --

COMMAND=${1:-}
[ -n "$COMMAND" ] || {
  usage
  exit 1
}
shift
LAYER=""
if [ "$COMMAND" = layer ]; then
  LAYER=${1:-}
  case "$LAYER" in
  1 | 2 | 3 | 4 | 5 | 6) shift ;;
  *) die "layer needs a number from 1 to 6" ;;
  esac
fi

C_REPO=""
MATLAB_REPO=""
CUQDYN_REPO=""
MEIGO=""
MATLAB_EXE=""
MATLAB_MODULE=""
ENV_FILE=""
PYTHON="${PYTHON:-python3}"
BUILD_DIR=""
OUTPUT_DIR=""
PROBLEM=""
C_PROBLEM=""
MATLAB_PROBLEM=""
MATLAB_PROBLEM_NAME=""
NAME=""
SEEDS=10
SEED_LIST=""
SIDE=all
BASE_SEED=20260917
PORT=""
BUDGET=""
SBATCH=0
SBATCH_OPTS=""
MAX_MATLAB=""
NP=""
PARALLEL_FITS=""
SACESS_WORKERS=""
MPIRUN="mpirun -x SACESS_SEED"
PASS_THROUGH=()

for arg in "$@"; do
  case "$arg" in
  --c_repo=*) C_REPO="$(cd "${arg#*=}" 2>/dev/null && pwd)" || die "--c_repo: no such directory: ${arg#*=}" ;;
  --matlab_repo=*) MATLAB_REPO="${arg#*=}" ;;
  --cuqdyn_repo=*) CUQDYN_REPO="${arg#*=}" ;;
  --meigo=*) MEIGO="${arg#*=}" ;;
  --matlab=*) MATLAB_EXE="${arg#*=}" ;;
  --matlab_module=*) MATLAB_MODULE="${arg#*=}" ;;
  --env=*) ENV_FILE="${arg#*=}" ;;
  --python=*) PYTHON="${arg#*=}" ;;
  --build_dir=*) BUILD_DIR="${arg#*=}" ;;
  --output_dir=*) OUTPUT_DIR="${arg#*=}" ;;
  --problem=*) PROBLEM="${arg#*=}" ;;
  --c_problem=*) C_PROBLEM="${arg#*=}" ;;
  --matlab_problem=*) MATLAB_PROBLEM="${arg#*=}" ;;
  --matlab_problem_name=*) MATLAB_PROBLEM_NAME="${arg#*=}" ;;
  --name=*) NAME="${arg#*=}" ;;
  --seeds=*) SEEDS="${arg#*=}" ;;
  --seed_list=*) SEED_LIST="${arg#*=}" ;;
  --side=*) SIDE="${arg#*=}" ;;
  --base_seed=*) BASE_SEED="${arg#*=}" ;;
  --port=*) PORT="${arg#*=}" ;;
  --budget=*) BUDGET="${arg#*=}" ;;
  --np=*) NP="${arg#*=}" ;;
  --parallel_fits=*) PARALLEL_FITS="${arg#*=}" ;;
  --sacess_workers=*) SACESS_WORKERS="${arg#*=}" ;;
  --mpirun=*) MPIRUN="${arg#*=}" ;;
  --sbatch) SBATCH=1 ;;
  --sbatch_opts=*) SBATCH_OPTS="${arg#*=}" ;;
  --max_matlab=*) MAX_MATLAB="${arg#*=}" ;;
  -h | --help)
    usage
    exit 0
    ;;
  *) die "unknown option $arg (see --help)" ;;
  esac
  # What a SLURM job needs to run the same command for one problem.
  case "$arg" in
  --sbatch | --sbatch_opts=* | --max_matlab=* | --problem=* | --seed_list=* | --side=* | --port=*) ;;
  *) PASS_THROUGH+=("$arg") ;;
  esac
done

if [ -n "$ENV_FILE" ]; then
  [ -f "$ENV_FILE" ] || die "--env file not found: $ENV_FILE"
  # shellcheck disable=SC1090
  source "$ENV_FILE"
fi

abspath() {
  # Relative paths are relative to where the script was called from.
  case "$1" in
  /*) echo "$1" ;;
  *) echo "$PWD/$1" ;;
  esac
}

# The two installations are never guessed: every command says where the C
# repository is, and the ones that run MATLAB where CUQDyn1_Plus is.
case "$COMMAND" in
-h | --help | help) ;;
*) [ -n "$C_REPO" ] || die "--c_repo=DIR is required: the directory where cuqdyn-c is installed" ;;
esac
# Unknown preset names die here, before the loop that reads them in a subshell.
if [ -n "$PROBLEM" ] && [ "$PROBLEM" != all ]; then
  for p in $(echo "$PROBLEM" | tr ',' ' '); do
    echo "$PRESETS" | awk -v n="$p" '$1 == n' | grep -q . || die "no preset $p (presets: $(echo "$PRESETS" | awk 'NF {printf "%s ", $1}'))"
  done
fi
[ -z "$MATLAB_REPO" ] || MATLAB_REPO="$(abspath "$MATLAB_REPO")"
[ -z "$CUQDYN_REPO" ] || CUQDYN_REPO="$(abspath "$CUQDYN_REPO")"
if [ -z "$MEIGO" ]; then
  MEIGO="${MEIGO64_PATH:-$C_REPO/CUQDyn/Matlab/MEIGO64-master}"
fi
MEIGO="$(abspath "$MEIGO")"
case "$NP" in
"" | [1-9] | [1-9][0-9] | [1-9][0-9][0-9] | [1-9][0-9][0-9][0-9]) ;;
*) die "--np needs a number of processes, got: $NP" ;;
esac
[ -n "$NP" ] || [ -z "$PARALLEL_FITS$SACESS_WORKERS" ] ||
  die "--parallel_fits and --sacess_workers need --np"
# The variant of scripts/build.sh: MPI only for a parallel run.
VARIANT=serial
[ -z "$NP" ] || VARIANT=mpi
[ -n "$BUILD_DIR" ] || BUILD_DIR="$C_REPO/build/release-$VARIANT"
BUILD_DIR="$(abspath "$BUILD_DIR")"
[ -n "$OUTPUT_DIR" ] || OUTPUT_DIR="$VALIDATION/results"
OUTPUT_DIR="$(abspath "$OUTPUT_DIR")"
BIN="$BUILD_DIR/validation"
CLI="$BUILD_DIR/modules/cli/cli"

# ------------------------------------------------------------------ helpers --

find_matlab() {
  # Sets MATLAB_EXE or returns 1. A module is only loaded when there is no
  # executable, so a MATLAB on PATH always wins.
  if [ -n "$MATLAB_EXE" ] && command -v "$MATLAB_EXE" >/dev/null 2>&1; then
    return 0
  fi
  if command -v matlab >/dev/null 2>&1; then
    MATLAB_EXE=matlab
    return 0
  fi
  if [ -n "$MATLAB_MODULE" ] && type module >/dev/null 2>&1; then
    module load "$MATLAB_MODULE" || return 1
    if command -v matlab >/dev/null 2>&1; then
      MATLAB_EXE=matlab
      return 0
    fi
  fi
  return 1
}

need_matlab() {
  [ -n "$MATLAB_REPO" ] || die "--matlab_repo=DIR is required: the directory where CUQDyn1_Plus is installed"
  [ -d "$MATLAB_REPO/src" ] || die "no CUQDyn1_Plus in $MATLAB_REPO (expected $MATLAB_REPO/src)"
  find_matlab || die "MATLAB not found: put it on PATH, or pass --matlab=EXE or --matlab_module=NAME"
}

run_matlab() {
  # run_matlab <dir to cd into> <statement> <log file>
  "$MATLAB_EXE" -batch "cd('$1'); $2" >"$3" 2>&1
}

need_binary() {
  [ -x "$1" ] || die "$(basename "$1") not built in $BUILD_DIR - run: $SELF build"
}

free_port() {
  "$PYTHON" -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])'
}

# A problem is a directory on each side. select_problem takes a preset line
# ("name c_dir matlab_dir budget matlab_name reference") or the command-line
# options and fills these values, the paths absolute.
P_NAME="" P_CUQDYN="" P_DATA="" P_MATLAB="" P_MATLAB_DIR="" P_MATLAB_NAME="" P_BUDGET="" P_SACESS="" P_KIND=""

under_repo() {
  # under_repo <repo> <path>: absolute as given, otherwise relative to the repo
  case "$2" in
  /*) echo "$2" ;;
  *) echo "$1/$2" ;;
  esac
}

select_problem() {
  local name c_dir matlab_dir budget matlab_name reference base
  read -r name c_dir matlab_dir budget matlab_name reference <<<"$1"
  if [ -z "$name" ]; then
    [ -n "$C_PROBLEM" ] || die "the C side needs --c_problem=DIR (or --problem=<preset>)"
    c_dir="$(under_repo "$C_REPO" "${C_PROBLEM%/}")"
    name="${NAME:-$(basename "$c_dir")}"
    matlab_dir="$MATLAB_PROBLEM"
    P_MATLAB_NAME="$MATLAB_PROBLEM_NAME"
  else
    c_dir="$C_REPO/$c_dir"
    P_MATLAB_NAME=""
    [ "${matlab_name:--}" = - ] || P_MATLAB_NAME="$matlab_name"
  fi
  [ -d "$c_dir" ] || die "$name: C problem directory not found: $c_dir"
  P_NAME="$name"
  P_CUQDYN="$c_dir/ess_cuqdyn.json"
  P_DATA="$c_dir/data.txt"
  # The configuration of an MPI run (#23): only read with --np.
  P_SACESS="$c_dir/sacess_cuqdyn.json"
  # --budget wins over the preset's; with neither, the configuration's stands.
  P_BUDGET="${BUDGET:-$budget}"
  P_KIND="${reference:-plus}"
  base="$MATLAB_REPO"
  [ "$P_KIND" = plus ] || base="$CUQDYN_REPO"
  P_MATLAB=""
  P_MATLAB_DIR="$matlab_dir"
  if [ -n "$matlab_dir" ] && [ -n "$base" ]; then
    P_MATLAB="$(under_repo "$base" "$matlab_dir")"
  elif [ -n "$matlab_dir" ]; then
    case "$matlab_dir" in /*) P_MATLAB="$matlab_dir" ;; esac
  fi
}

check_c_files() {
  local f
  for f in "$P_CUQDYN" "$P_DATA"; do
    [ -f "$f" ] || die "$P_NAME: file not found: $f"
  done
}

# write_settings <dir>: the hand-over to MATLAB and the comparators, plus, with
# a budget (--budget or the preset's), a copy of the configuration carrying it
# (P_CUQDYN then points to the copy, so both sides get the same number).
#
# The SLURM tasks of one campaign share the directory and write the same
# content, so both files are written aside and moved into place: a reader never
# sees half a file. Failures are fatal by hand, because the layer functions run
# where "set -e" is off (run_layer || status=1).
write_settings() {
  local dir="$1" tmp copy
  mkdir -p "$dir"
  check_c_files
  tmp="$dir/.tmp.${SLURM_JOB_ID:-0}.$$.${SLURM_ARRAY_TASK_ID:-0}"
  if [ -n "$P_BUDGET" ]; then
    "$PYTHON" "$VALIDATION/tools/problem_info.py" --set-budget "$P_BUDGET" "$P_CUQDYN" "$tmp.json" ||
      die "$P_NAME: cannot set the budget in $P_CUQDYN"
    copy="$dir/$(basename "$P_CUQDYN")"
    mv "$tmp.json" "$copy"
    P_CUQDYN="$copy"
  fi
  "$PYTHON" "$VALIDATION/tools/problem_info.py" "$P_CUQDYN" "$P_DATA" "$P_NAME" \
    >"$tmp.txt" || die "$P_NAME: cannot read the C side of the problem"
  {
    [ -z "$P_MATLAB" ] || echo "matlab_problem $P_MATLAB"
    echo "matlab_kind $P_KIND"
    [ -z "$P_MATLAB_NAME" ] || echo "matlab_problem_name $P_MATLAB_NAME"
    echo "matlab_repo $MATLAB_REPO"
    echo "meigo $MEIGO"
  } >>"$tmp.txt"
  mv "$tmp.txt" "$dir/settings.txt"
}

# write_run_info <dir>: everything needed to launch the same run again.
write_run_info() {
  local dir="$1" commit tmp
  commit="$(git -C "$C_REPO" rev-parse HEAD 2>/dev/null || echo unknown)"
  if [ -n "$(git -C "$C_REPO" status --porcelain --untracked-files=no 2>/dev/null)" ]; then
    commit="$commit (with uncommitted changes)"
  fi
  tmp="$dir/.run_info.${SLURM_JOB_ID:-0}.$$.${SLURM_ARRAY_TASK_ID:-0}"
  {
    echo "command $COMMAND_LINE"
    echo "date $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "host $(hostname)"
    echo "commit $commit"
    echo "matlab ${MATLAB_EXE:+$(command -v "$MATLAB_EXE")}"
    echo "layer5_base_seed $BASE_SEED"
    echo "layer5_local_solver ${CUQDYN_L5_LOCAL_SOLVER:-dhc}"
    echo "layer6_seeds ${SEED_LIST:-1..$SEEDS}"
    [ -z "$NP" ] || echo "layer6_np $NP ($MPIRUN)"
    [ -z "$PARALLEL_FITS" ] || echo "layer6_parallel_fits $PARALLEL_FITS"
    [ -z "$SACESS_WORKERS" ] || echo "layer6_sacess_workers $SACESS_WORKERS"
  } >"$tmp"
  mv "$tmp" "$dir/run_info.txt"
}

need_matlab_problem() {
  [ "$P_KIND" = plus ] || [ -n "$P_MATLAB" ] ||
    die "$P_NAME: its reference is CUQDyn1.m: --cuqdyn_repo=DIR is required"
  [ -n "$P_MATLAB" ] || die "$P_NAME: the MATLAB side needs --matlab_problem=DIR (relative to --matlab_repo)"
  [ -d "$P_MATLAB" ] || die "$P_NAME: MATLAB problem directory not found: $P_MATLAB"
}

preset_line() {
  # preset_line <name>: its PRESETS line, or an error
  local line
  line="$(echo "$PRESETS" | awk -v n="$1" '$1 == n')"
  [ -n "$line" ] || die "no preset $1 (presets: $(echo "$PRESETS" | awk 'NF {printf "%s ", $1}'))"
  echo "$line"
}

problem_list() {
  # One line per problem to loop over: a preset line, or an empty line when
  # the problem comes from --c_problem / --matlab_problem.
  local p
  if [ -n "$C_PROBLEM$MATLAB_PROBLEM" ]; then
    echo ""
  elif [ -z "$PROBLEM" ] || [ "$PROBLEM" = all ]; then
    echo "$PRESETS" | awk 'NF'
  else
    for p in $(echo "$PROBLEM" | tr ',' ' '); do
      preset_line "$p"
    done
  fi
}

# -------------------------------------------------------------------- build --

cmd_build() {
  mkdir -p "$BUILD_DIR"
  # Configuring an existing build directory again only adds the hook.
  (
    cd "$BUILD_DIR"
    cmake -DCMAKE_TOOLCHAIN_FILE="$C_REPO/toolchains/${VARIANT}_toolchain.cmake" \
      -DCMAKE_BUILD_TYPE=Release \
      -DCMAKE_PROJECT_cuqdyn_INCLUDE="$VALIDATION/cmake/register.cmake" \
      "$C_REPO"
    make -j "$(nproc)"
  )
  echo "Built. Next: $SELF layer 1"
}

# ------------------------------------------------------------------- layers --

cmd_layer1() {
  local out="$OUTPUT_DIR/layer1"
  need_binary "$BIN/test_golden"
  mkdir -p "$out"
  "$BIN/test_golden" "$VALIDATION/references/golden.txt" 1e-9 | tee "$out/report.txt"
}

# The comparators exit with the number of failed checks, or 77 when the
# references they need are absent.
skip_or_status() {
  if [ "$1" = 77 ]; then
    echo "$P_NAME: no references - skipped; generate them with: $SELF references"
    return 0
  fi
  return "$1"
}

cmd_layer2_4() {
  local out="$OUTPUT_DIR/layer2_4/$P_NAME"
  need_binary "$BIN/test_baseline"
  check_c_files
  local rc=0
  mkdir -p "$out"
  "$BIN/test_baseline" "$VALIDATION" "$P_NAME" "$P_CUQDYN" "$P_DATA" | tee "$out/report.txt" || rc=$?
  skip_or_status "$rc"
}

cmd_layer3() {
  local out="$OUTPUT_DIR/layer3/$P_NAME" ref="$VALIDATION/references/$P_NAME.txt"
  need_binary "$BIN/test_cost_replay"
  check_c_files
  local rc=0
  mkdir -p "$out"
  "$BIN/test_cost_replay" "$ref" "$P_CUQDYN" "$P_DATA" | tee "$out/report.txt" || rc=$?
  skip_or_status "$rc"
}

cmd_layer5() {
  local out="$OUTPUT_DIR/layer5/$P_NAME" port c_pid
  need_binary "$BIN/pipeline_meigo"
  need_matlab
  need_matlab_problem
  rm -rf "$out"
  # The program creates $out/c, so the logs of the C side are next to it.
  mkdir -p "$out/matlab"
  write_settings "$out"
  write_run_info "$out"
  port="${PORT:-$(free_port)}"

  echo "=== $P_NAME: C pipeline, MEIGO served by MATLAB (port $port, base seed $BASE_SEED) ==="
  CUQDYN_MEIGO_PORT="$port" CUQDYN_MEIGO_TRACE_DIR="$out/c" \
    "$BIN/pipeline_meigo" solve -c "$P_CUQDYN" -d "$P_DATA" -o "$out/c" \
    >"$out/c.log" 2>&1 &
  c_pid=$!
  sleep 2
  run_matlab "$VALIDATION/matlab" \
    "meigo_server('$out/settings.txt', $port, $BASE_SEED, '$out/c')" "$out/meigo_server.log" || {
      kill "$c_pid" 2>/dev/null || true
      die "meigo_server failed - see $out/meigo_server.log"
    }
  wait "$c_pid" || die "pipeline_meigo failed - see $out/c.log"

  echo "=== $P_NAME: MATLAB pipeline, same seeds ==="
  run_matlab "$VALIDATION/matlab" \
    "run_pipeline_cvodes('$out/settings.txt', $BASE_SEED, '$out/matlab')" "$out/matlab/run.log" ||
    die "run_pipeline_cvodes failed - see $out/matlab/run.log"

  echo "=== $P_NAME: comparison ==="
  "$PYTHON" "$VALIDATION/tools/compare_lockstep.py" "$P_NAME" --c-dir "$out/c" \
    --matlab-dir "$out/matlab" --settings "$out/settings.txt" --report "$out/report.md"
}

cmd_layer6() {
  local out="$OUTPUT_DIR/layer6/$P_NAME" seeds seed start log
  # The C side of a parallel run lives next to the serial one, so both are
  # compared with the same MATLAB seeds.
  local c_out="$out/c" report="$out/report.md" launch=() note=() split=() tag=""
  seeds="${SEED_LIST:-$(seq -s ' ' 1 "$SEEDS")}"
  if [ -n "$NP" ]; then
    [ -z "$PARALLEL_FITS" ] || split+=(-pf "$PARALLEL_FITS")
    [ -z "$SACESS_WORKERS" ] || split+=(-sw "$SACESS_WORKERS")
    tag="np$NP${PARALLEL_FITS:+-pf$PARALLEL_FITS}${SACESS_WORKERS:+-sw$SACESS_WORKERS}"
    c_out="$out/c-$tag"
    report="$out/report-$tag.md"
    # Word-split on purpose: the launcher may carry options.
    read -r -a launch <<<"$MPIRUN"
    launch+=(-n "$NP")
  fi
  mkdir -p "$c_out" "$out/matlab"
  if [ -n "$NP" ]; then
    # An MPI run takes sacess_cuqdyn.json, a whole configuration, instead of
    # ess_cuqdyn.json, with the budget of the serial side. SaCeSS shares that
    # number among the processes of the run (see README.md).
    check_c_files
    [ -f "$P_SACESS" ] || die "$P_NAME: --np needs $P_SACESS, the configuration of an MPI run"
    if [ -z "$P_BUDGET" ]; then
      P_BUDGET="$("$PYTHON" "$VALIDATION/tools/problem_info.py" "$P_CUQDYN" "$P_DATA" |
        awk '$1 == "maxeval" {print $2}')"
      [ -n "$P_BUDGET" ] || die "$P_NAME: cannot read the budget of $P_CUQDYN"
    fi
    P_CUQDYN="$P_SACESS"
    # A parallel run writes its settings beside its seeds and never rewrites
    # the ones the MATLAB seeds in $out were run with: it has to match them.
    write_settings "$c_out"
    if [ -f "$out/settings.txt" ]; then
      cmp -s "$c_out/settings.txt" "$out/settings.txt" ||
        die "$P_NAME: the settings of this run differ from $out/settings.txt, the ones its MATLAB seeds were run with (the budget?)"
    else
      cp "$c_out/settings.txt" "$out/settings.txt"
    fi
    case "$SIDE" in
    all | c) write_run_info "$c_out" ;;
    matlab) write_run_info "$out" ;;
    esac
  else
    write_settings "$out"
    write_run_info "$out"
  fi

  if [ "$SIDE" = all ] || [ "$SIDE" = c ]; then
    need_binary "$CLI"
    for seed in $seeds; do
      if [ -f "$c_out/seed_$seed/cuqdyn-results.txt" ]; then
        echo "$P_NAME: C seed $seed already done, skipping"
        continue
      fi
      # The program creates the directory. An unfinished run may have left one.
      rm -rf "$c_out/seed_$seed"
      log="$c_out/seed_$seed.log"
      echo "=== $P_NAME: C seed $seed${NP:+ ($NP processes)} ==="
      # Wall clock per seed, so the two sides can be compared on cost as well
      # as on results. gen_baseline.m writes the same file on its side.
      start=$(date +%s.%N)
      if [ -n "$NP" ]; then
        # mpirun would read the list of problems from the standard input.
        SACESS_SEED="$seed" "${launch[@]}" "$CLI" solve -c "$P_CUQDYN" -d "$P_DATA" \
          -o "$c_out/seed_$seed" ${split[@]+"${split[@]}"} </dev/null >"$log" 2>&1 ||
          die "C seed $seed failed - see $log"
      else
        SACESS_SEED="$seed" "$CLI" solve -c "$P_CUQDYN" -d "$P_DATA" \
          -o "$c_out/seed_$seed" >"$log" 2>&1 || die "C seed $seed failed - see $log"
      fi
      awk -v a="$start" -v b="$(date +%s.%N)" 'BEGIN{printf "seconds %.3f\n", b-a}' \
        >"$c_out/seed_$seed/timing.txt"
    done
  fi

  if [ "$SIDE" = all ] || [ "$SIDE" = matlab ]; then
    need_matlab
    need_matlab_problem
    echo "=== $P_NAME: MATLAB seeds $seeds ==="
    run_matlab "$VALIDATION/matlab" \
      "gen_baseline('$out/settings.txt', 6, 'Seeds', [$seeds], 'OutDir', '$out/matlab')" \
      "$out/matlab/run_$(echo "$seeds" | tr ' ' '_').log" ||
      die "the MATLAB side failed - see $out/matlab/"
  fi

  if [ "$SIDE" = all ] || [ "$SIDE" = report ]; then
    if [ -n "$NP" ]; then
      note=(--c-mpi "$NP" "$P_CUQDYN")
      # One process for each fit is the sequential eSS too.
      [ ${#split[@]} = 0 ] || [ "$PARALLEL_FITS" = "$NP" ] || note+=("--c-split=${split[*]}")
    fi
    "$PYTHON" "$VALIDATION/tools/compare_baseline.py" "$P_NAME" --c-dir "$c_out" \
      --matlab-dir "$out/matlab" --report "$report" ${note[@]+"${note[@]}"} \
      --judge "$BIN/test_cost_replay" "$P_CUQDYN" "$P_DATA"
  fi
}

run_layer() {
  case "$LAYER" in
  1) cmd_layer1 ;;
  2 | 4) cmd_layer2_4 ;;
  3) cmd_layer3 ;;
  5) cmd_layer5 ;;
  6) cmd_layer6 ;;
  esac
}

JOB_COMMAND=() JOB_TAG="" JOB_WHAT=""

# SLURM: the job runs this same script for one problem. Layer 6 becomes an
# array with one MATLAB seed per task, one job for the C seeds, and a report
# job that waits for both.
submit() {
  # submit <extra sbatch options...> -- <extra run_validation options...>
  local opts=() id log="%j"
  while [ "$1" != -- ]; do
    case "$1" in
    --array=*) log="%A_%a" ;;
    esac
    opts+=("$1")
    shift
  done
  shift
  mkdir -p "$OUTPUT_DIR/slurm"
  # shellcheck disable=SC2086
  id=$(sbatch --parsable --job-name="cuqdyn-$JOB_TAG-$JOB_WHAT" \
    --output="$OUTPUT_DIR/slurm/${JOB_TAG}_${JOB_WHAT}_$log.log" \
    --export=ALL,MATLAB_MODULE="$MATLAB_MODULE" $SBATCH_OPTS "${opts[@]}" \
    "$VALIDATION/tools/slurm_job.sh" "$SELF" "${JOB_COMMAND[@]}" "${PASS_THROUGH[@]}" \
    ${1:+"$@"}) || die "$JOB_TAG $JOB_WHAT: sbatch refused the job"
  echo "$id"
}

submit_layer() {
  local preset="$1" sel=() a c r
  [ -z "$preset" ] || sel=("--problem=$P_NAME")
  JOB_COMMAND=(layer "$LAYER") JOB_TAG="layer$LAYER" JOB_WHAT="$P_NAME"
  if [ "$LAYER" = 6 ]; then
    # --side picks the halves to submit, so the C side of a parallel run can
    # reuse the MATLAB seeds already in --output_dir.
    local after="afterok" c_opts=()
    # One SLURM task per MPI process, a core each, on as many nodes as needed.
    [ -z "$NP" ] || c_opts=(--ntasks="$NP" --cpus-per-task=1)
    if [ "$SIDE" = all ] || [ "$SIDE" = matlab ]; then
      a=$(submit --array="1-$SEEDS${MAX_MATLAB:+%$MAX_MATLAB}" -- "${sel[@]}" --side=matlab --seed_list=@TASK@)
      after="$after:$a"
      echo "$P_NAME: MATLAB seeds job $a (array)"
    fi
    if [ "$SIDE" = all ] || [ "$SIDE" = c ]; then
      c=$(submit ${c_opts[@]+"${c_opts[@]}"} -- "${sel[@]}" --side=c)
      after="$after:$c"
      echo "$P_NAME: C seeds job $c${NP:+ ($NP processes)}"
    fi
    if [ "$after" = afterok ]; then
      r=$(submit -- "${sel[@]}" --side=report)
    else
      r=$(submit --dependency="$after" -- "${sel[@]}" --side=report)
    fi
    echo "$P_NAME: report job $r"
  else
    a=$(submit -- "${sel[@]}")
    echo "$P_NAME: job $a"
  fi
}

# --------------------------------------------------------------- references --

cmd_references() {
  local out sel a
  if [ "$SBATCH" = 1 ]; then
    JOB_COMMAND=(references) JOB_TAG=references
    while IFS= read -r preset; do
      select_problem "$preset"
      JOB_WHAT="$P_NAME"
      sel=()
      [ -z "$preset" ] || sel=("--problem=$P_NAME")
      a=$(submit -- "${sel[@]}")
      echo "$P_NAME: job $a"
    done < <(problem_list)
    return 0
  fi

  need_matlab
  mkdir -p "$OUTPUT_DIR/references"
  # Layer 1 depends on no problem and takes seconds: it comes with every call.
  echo "=== layer 1: golden vectors ==="
  run_matlab "$VALIDATION/matlab" "gen_golden('$VALIDATION/references/golden.txt', '$MATLAB_REPO')" \
    "$OUTPUT_DIR/references/layer1.log" || die "gen_golden failed - see $OUTPUT_DIR/references/layer1.log"
  write_checksum golden
  while IFS= read -r preset; do
    select_problem "$preset"
    need_matlab_problem
    out="$OUTPUT_DIR/references/$P_NAME"
    write_settings "$out"
    # Both sides must describe the same problem before anything is frozen.
    echo "=== $P_NAME: do the C and the MATLAB side define the same problem? ==="
    run_matlab "$VALIDATION/matlab" \
      "n = check_problem('$out/settings.txt'); exit(min(n, 1))" "$out/check_problem.log" ||
      die "$P_NAME: the two sides differ - see $out/check_problem.log"
    grep -E '^  warning' "$out/check_problem.log" || true
    echo "=== $P_NAME: layers 2 and 4 (layer 4 is a full run of the reference) ==="
    run_matlab "$VALIDATION/matlab" "gen_baseline('$out/settings.txt', [2 4])" "$out/layers_2_4.log" ||
      die "gen_baseline failed - see $out/layers_2_4.log"
    echo "=== $P_NAME: layer 3 (one recorded eSS search) ==="
    run_matlab "$VALIDATION/matlab" "gen_cost_replay('$out/settings.txt')" "$out/layer3.log" ||
      die "gen_cost_replay failed - see $out/layer3.log"
    [ -z "$preset" ] || write_checksum "$P_NAME"
  done < <(problem_list)
  echo "References rewritten under $VALIDATION/references; review them with: git -C $C_REPO status --short validation"
}

# ---------------------------------------------------------------- checksums --
#
# One sha256 per reference over the .m files it was generated with: golden over
# CUQDyn1_Plus/src and validation/matlab, a problem over those, MEIGO and its
# MATLAB directory. Carriage returns are dropped, so a Windows checkout agrees.

CHECKSUMS="$VALIDATION/references/matlab_checksums.txt"

hash_dir() {
  # hash_dir <dir> <label>: one "sha256  <label>/<path>" line per .m file
  local f
  (cd "$1" && find . -type f -name '*.m' | LC_ALL=C sort) | while IFS= read -r f; do
    printf '%s  %s\n' "$(tr -d '\r' <"$1/$f" | sha256sum | cut -d' ' -f1)" "$2/${f#./}"
  done
}

code_checksum() {
  # code_checksum golden | <name>: the latter after select_problem
  local d
  for d in "$MATLAB_REPO/src" "$VALIDATION/matlab"; do
    [ -d "$d" ] || die "MATLAB directory not found: $d"
  done
  if [ "$1" != golden ]; then
    [ -d "$MEIGO" ] || die "MEIGO not found: $MEIGO"
    need_matlab_problem
  fi
  {
    hash_dir "$MATLAB_REPO/src" CUQDyn1_Plus/src
    hash_dir "$VALIDATION/matlab" validation/matlab
    if [ "$1" != golden ]; then
      hash_dir "$MEIGO" MEIGO64
      hash_dir "$P_MATLAB" "$P_KIND/$P_MATLAB_DIR"
    fi
  } | sha256sum | cut -d' ' -f1
}

write_checksum() {
  # write_checksum <name>: record the code <name> was just generated with;
  # the SLURM jobs of one call share the file, hence the lock
  local sum
  sum="$(code_checksum "$1")"
  (
    flock 9 || true
    {
      echo "# sha256 of the MATLAB code each reference comes from"
      echo "# (written by run_validation.sh references, checked by run_validation.sh checksums)"
      {
        if [ -f "$CHECKSUMS" ]; then awk -v n="$1" '!/^#/ && NF && $1 != n' "$CHECKSUMS"; fi
        echo "$1 $sum"
      } | LC_ALL=C sort
    } >"$CHECKSUMS.tmp.$$"
    mv "$CHECKSUMS.tmp.$$" "$CHECKSUMS"
  ) 9>"$OUTPUT_DIR/references/.checksums.lock"
}

check_checksum() {
  # check_checksum <name> <hint>: 0 when the code is the recorded one
  local want got
  want="$(awk -v n="$1" '$1 == n { print $2 }' "$CHECKSUMS")"
  got="$(code_checksum "$1")"
  if [ -z "$want" ]; then
    echo "$1: no checksum recorded - $2"
    return 1
  elif [ "$want" != "$got" ]; then
    echo "$1: the MATLAB code changed since its references were generated - $2"
    return 1
  fi
  echo "$1: ok"
}

cmd_checksums() {
  local status=0
  [ -f "$CHECKSUMS" ] || die "not found: $CHECKSUMS"
  # The copies in the C repository unless given.
  [ -n "$MATLAB_REPO" ] || MATLAB_REPO="$C_REPO/CUQDyn1_Plus"
  [ -n "$CUQDYN_REPO" ] || CUQDYN_REPO="$C_REPO/CUQDyn/Matlab"
  check_checksum golden "regenerate: $SELF references" || status=1
  while IFS= read -r preset; do
    [ -n "$preset" ] || continue
    select_problem "$preset"
    check_checksum "$P_NAME" "regenerate: $SELF references --problem=$P_NAME" || status=1
  done < <(problem_list)
  exit "$status"
}

# ------------------------------------------------------------------- report --

cmd_report() {
  local f out="$OUTPUT_DIR/REPORT.md"
  {
    echo "# cuqdyn-c validation report"
    echo
    echo "Generated $(date -u +%Y-%m-%dT%H:%MZ) from $OUTPUT_DIR"
    for f in "$OUTPUT_DIR"/layer1/report.txt "$OUTPUT_DIR"/layer2_4/*/report.txt \
      "$OUTPUT_DIR"/layer3/*/report.txt; do
      [ -f "$f" ] || continue
      echo
      echo "## ${f#"$OUTPUT_DIR"/}"
      echo
      echo '```'
      tail -n 12 "$f"
      echo '```'
    done
    for f in "$OUTPUT_DIR"/layer5/*/report.md "$OUTPUT_DIR"/layer6/*/report*.md; do
      [ -f "$f" ] || continue
      echo
      echo "## ${f#"$OUTPUT_DIR"/}"
      echo
      # The per-launch tables stay in the layer's own report.
      grep -E '^(Launches|MATLAB:|C:  |Medians farther)|^\| (MATLAB|C|theta_hat|params_median|q_low|q_up|cov_p|std_y) ' "$f" || true
    done
  } >"$out"
  echo "Report written: $out"
}

# --------------------------------------------------------------------- main --

main() {
  case "$COMMAND" in
  build) cmd_build ;;
  references) cmd_references ;;
  checksums) cmd_checksums ;;
  report) cmd_report ;;
  layer)
    if [ "$LAYER" = 1 ]; then
      cmd_layer1
      exit 0
    fi
    status=0
    while IFS= read -r preset; do
      select_problem "$preset"
      if [ "$SBATCH" = 1 ]; then
        [ "$LAYER" -ge 5 ] || die "--sbatch is for layers 5 and 6; layers 1-4 take seconds"
        submit_layer "$preset"
      else
        run_layer || status=1
      fi
    done < <(problem_list)
    exit "$status"
    ;;
  -h | --help | help) usage ;;
  *) die "unknown command $COMMAND (see --help)" ;;
  esac
}

# A brace group is parsed whole: bash has read the exit before main starts, so
# editing this file while a job runs cannot break the job.
{
  main
  exit
}
