#!/usr/bin/env bash
# test_converter.sh PYTHON SOURCE_DIR
# Converts the lotka-volterra-partobs XML files kept under tests/data/converter
# and checks that the output matches the JSON files shipped with the example.

set -euo pipefail

PYTHON=$1
SRC=$2
DATA="$SRC/tests/data/converter"
EXAMPLE="$SRC/example-files/lotka-volterra-partobs"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

"$PYTHON" "$SRC/scripts/config_xml2json.py" --name lotka-volterra-partobs \
  --cuqdyn "$DATA/cuqdyn.xml" --sacess "$DATA/sacess-serial.xml" -o "$TMP/ess_cuqdyn.json"
diff -u "$EXAMPLE/ess_cuqdyn.json" "$TMP/ess_cuqdyn.json"

"$PYTHON" "$SRC/scripts/config_xml2json.py" --name lotka-volterra-partobs \
  --cuqdyn "$DATA/cuqdyn.xml" --sacess "$DATA/sacess-mpi.xml" -o "$TMP/sacess_cuqdyn.json"
diff -u "$EXAMPLE/sacess_cuqdyn.json" "$TMP/sacess_cuqdyn.json"

echo "converter output matches example-files/lotka-volterra-partobs"
