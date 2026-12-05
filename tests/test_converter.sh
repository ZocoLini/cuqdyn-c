#!/usr/bin/env bash
# test_converter.sh PYTHON SOURCE_DIR
# Converts the lotka-volterra-partobs XML pair kept under tests/data/converter
# and checks that the output matches the JSON files shipped with the example.

set -euo pipefail

PYTHON=$1
SRC=$2
DATA="$SRC/tests/data/converter"
EXAMPLE="$SRC/example-files/lotka-volterra-partobs"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

"$PYTHON" "$SRC/scripts/config_xml2json.py" --name lotka-volterra-partobs \
  --cuqdyn "$DATA/cuqdyn.xml" --sacess "$DATA/sacess-serial.xml" -o "$TMP/cuqdyn.json"
diff -u "$EXAMPLE/cuqdyn.json" "$TMP/cuqdyn.json"

"$PYTHON" "$SRC/scripts/config_xml2json.py" --name lotka-volterra-partobs \
  --sacess "$DATA/sacess-mpi.xml" -o "$TMP/sacess-mpi.json"
diff -u "$EXAMPLE/sacess-mpi.json" "$TMP/sacess-mpi.json"

echo "converter output matches example-files/lotka-volterra-partobs"
