#!/bin/bash
# bench.sh <config.json> [bench_name]

if [ ! -f "$1" ]; then
  echo "Usage: $0 <config.json> [bench_name]"
  exit 1
fi
CONFIG=$(realpath "$1")

if [ ! -d ./build/debug-serial/benches ]; then
  echo "Error: serial benchmarks build directory not found."
  exit 1
fi

bash scripts/init_venv.sh

ISOLATED_CPUS_LIST="0-11"

(
  cd ./build/debug-serial/benches || exit 1
  if [ -z "$2" ]; then
    for bench in bench_*; do
      taskset -c $ISOLATED_CPUS_LIST ./"$bench" "$CONFIG"
    done
  else
    taskset -c $ISOLATED_CPUS_LIST ./"$2" "$CONFIG"
  fi
)
