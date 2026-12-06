#!/usr/bin/env python3
"""Describe the C side of a problem as plain "key value..." lines.

    problem_info.py <cuqdyn.json> <data.txt> [name]
    problem_info.py --set-budget N <cuqdyn.json> <copy.json>

The two files are the ones the CLI takes (-c, -d). The output is the single
hand-over between the two sides of the validation: run_validation.sh writes it
to <output_dir>/<layer>/<name>/settings.txt, the MATLAB loader
(matlab/load_problem.m) takes its run settings from it - alpha, the integration
tolerances, the eSS budget - and checks everything both sides define twice
against it (sizes, bounds, initial point, initial condition, time grid, observed
states, sigma).

The second form copies a configuration with opt_solver.run.stopping_criteria.
maxevaluation replaced: the copy is what both sides then read their budget from.

A key the configuration leaves out gets the default of cuqdyn-rs
(modules/cuqdyn-rs/src/config.rs). Only the standard library is used, so the
script runs wherever the CLI does.
"""

import json
import math
import sys

# The defaults of cuqdyn-rs for the keys read here that may be left out.
DEFAULT_ALP = 0.025
DEFAULT_RESIDUAL_MODEL = "none"
DEFAULT_LOG_SCALE = 1


def fmt(values):
    return " ".join(repr(float(v)) for v in values)


def read_config(path):
    with open(path, encoding="utf-8") as handle:
        return json.load(handle)


def read_data(path):
    """The CLI's data format: "rows cols" header, then t y1 .. yn per row."""
    with open(path, encoding="utf-8") as handle:
        tokens = handle.read().split()
    rows, cols = int(tokens[0]), int(tokens[1])
    flat = [float(tok) for tok in tokens[2 : 2 + rows * cols]]
    if len(flat) != rows * cols:
        raise ValueError(f"{path}: expected {rows}x{cols} values, found {len(flat)}")
    return [flat[i * cols : (i + 1) * cols] for i in range(rows)]


def set_budget(budget, source, target):
    conf = read_config(source)
    try:
        criteria = conf["opt_solver"]["run"]["stopping_criteria"]
    except KeyError:
        sys.exit(f"{source}: no opt_solver.run.stopping_criteria")
    criteria["maxevaluation"] = int(float(budget))
    with open(target, "w", encoding="utf-8") as handle:
        json.dump(conf, handle, indent=2)
        handle.write("\n")


def main(argv):
    if len(argv) == 5 and argv[1] == "--set-budget":
        set_budget(argv[2], argv[3], argv[4])
        return
    if len(argv) not in (3, 4):
        sys.exit(__doc__)
    config_file, data_file = argv[1:3]

    conf = read_config(config_file)
    solver = conf["opt_solver"]
    data = read_data(data_file)

    n_states = int(conf["ode_expr"]["y_count"])
    n_params = int(conf["ode_expr"]["p_count"])
    if len(data[0]) != n_states + 1:
        sys.exit(
            f"{data_file}: {len(data[0]) - 1} state columns, {config_file} declares {n_states}"
        )

    # A state is observed iff its column is finite for every t > 0 (README,
    # "Partial observability"); a column mixing NaN and values is an error in
    # the CLI too.
    observed = []
    for j in range(1, n_states + 1):
        column = [row[j] for row in data[1:]]
        missing = sum(math.isnan(v) for v in column)
        if missing == 0:
            observed.append(j)
        elif missing != len(column):
            sys.exit(f"{data_file}: state {j} mixes NaN with values")

    out = []
    if len(argv) == 4:
        out.append(f"name {argv[3]}")
    out.append(f"n_states {n_states}")
    out.append(f"n_params {n_params}")
    out.append(f"m {len(data)}")
    out.append("times " + fmt(row[0] for row in data))
    out.append("y0 " + fmt(data[0][1:]))
    out.append("observed_idx " + " ".join(str(j) for j in observed))  # 1-based

    cost = conf.get("cost", {})
    out.append("alp " + repr(float(conf.get("alp", DEFAULT_ALP))))
    out.append("rtol " + repr(float(conf["tolerances"]["rtol"])))
    out.append("atol " + fmt(conf["tolerances"]["atol"]))
    out.append("residual_model " + cost.get("residual_model", DEFAULT_RESIDUAL_MODEL))
    if cost.get("sigma") is not None:
        out.append("sigma " + fmt(cost["sigma"]))

    run = solver["run"]
    local = solver["method"].get("local_options", {})
    out.append("maxeval " + str(int(float(run["stopping_criteria"]["maxevaluation"]))))
    out.append("log_scale " + str(run.get("log_scale", DEFAULT_LOG_SCALE)))
    out.append("local_solver " + str(local.get("solver", "default")))
    out.append("local_tol " + str(local.get("tol", "default")))
    points = solver.get("init_solutions") or [None]
    for key, values, where in (
        ("lb", conf["bounds"]["lb"], "bounds.lb"),
        ("ub", conf["bounds"]["ub"], "bounds.ub"),
        ("x0", points[0], "opt_solver.init_solutions[0]"),
    ):
        if values is None or len(values) != n_params:
            count = 0 if values is None else len(values)
            sys.exit(f"{config_file}: {where} has {count} values, p_count is {n_params}")
        out.append(f"{key} " + fmt(values))

    print("\n".join(out))


if __name__ == "__main__":
    main(sys.argv)
