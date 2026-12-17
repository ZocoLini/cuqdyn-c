"""Converts the old XML files of every example and compares them with its JSON files.

Usage: test_converter.py SOURCE_DIR
"""

import json
import subprocess
import sys
import tempfile
from pathlib import Path


def load(path):
    # Numbers as text: 1e4 and 10000 are not the same here
    return json.loads(path.read_text(), parse_int=str, parse_float=str)


def main():
    source = Path(sys.argv[1])
    examples = sorted((source / "example-files").iterdir())
    failed = 0

    for example in examples:
        xml = source / "tests/data/converter" / example.name

        for old, new in (("serial", "ess"), ("mpi", "sacess")):
            with tempfile.TemporaryDirectory() as tmp:
                out = Path(tmp) / "out.json"
                subprocess.run(
                    [sys.executable, source / "scripts/config_xml2json.py"]
                    + ["--name", example.name, "--cuqdyn", xml / "cuqdyn.xml"]
                    + ["--sacess", xml / f"sacess-{old}.xml", "-o", out],
                    check=True,
                )
                converted = load(out)
            shipped = load(example / f"{new}_cuqdyn.json")

            # What we changed by hand in the JSON files: the description, no vtr,
            # and the cost model always written
            converted["problem"]["description"] = shipped["problem"]["description"]
            del converted["opt_solver"]["run"]["stopping_criteria"]["vtr"]
            converted["cuqdyn-c_options"].setdefault("cost", {"residual_model": "none"})

            ok = converted == shipped
            failed += not ok
            print("ok  " if ok else "FAIL", example.name, new)

    return 1 if failed or not examples else 0


if __name__ == "__main__":
    sys.exit(main())
