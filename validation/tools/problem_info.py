#!/usr/bin/env python3
"""Describe the C side of a problem as plain "key value..." lines.

    problem_info.py <ess_cuqdyn.json> <data.txt> [name]
    problem_info.py --set-budget N <ess_cuqdyn.json> <copy.json>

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
    problem = conf["problem"]
    options = conf.get("cuqdyn-c_options", {})
    solver = conf["opt_solver"]
    data = read_data(data_file)

    # One equation per state, one bound per parameter. A single string may also
    # be the name of a compiled model, whose size only cuqdyn-rs knows; the CLI
    # checks the data file against it.
    n_states = len(data[0]) - 1
    n_params = len(problem["bounds"]["lb"])
    equations = problem["ode_expr"]
    if len(equations) > 1 and len(equations) != n_states:
        sys.exit(
            f"{data_file}: {n_states} state columns, {config_file} has {len(equations)} equations"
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
    # The initial condition of the cost, as the CLI; predictions use the first data row.
    from_y0 = options.get("estimation_initial_condition", "data") == "y0"
    out.append("y0 " + fmt(problem["y0"] if from_y0 else data[0][1:]))
    out.append("observed_idx " + " ".join(str(j) for j in observed))  # 1-based

    cost = options.get("cost", {})
    out.append("alp " + repr(float(options.get("alp", DEFAULT_ALP))))
    out.append("rtol " + repr(float(problem["cvodes_tolerances"]["rtol"])))
    out.append("atol " + fmt(problem["cvodes_tolerances"]["atol"]))
    out.append("residual_model " + cost.get("residual_model", DEFAULT_RESIDUAL_MODEL))
    if cost.get("sigma") is not None:
        out.append("sigma " + fmt(cost["sigma"]))

    run = solver["run"]
    # No local_options, no local search.
    local = solver["method"].get("local_options", {"solver": "none", "tol": "none"})
    out.append("maxeval " + str(int(float(run["stopping_criteria"]["maxevaluation"]))))
    out.append("log_scale " + str(run.get("log_scale", DEFAULT_LOG_SCALE)))
    out.append("local_solver " + str(local.get("solver", "default")))
    out.append("local_tol " + str(local.get("tol", "default")))
    points = problem.get("init_solutions") or [None]
    for key, values, where in (
        ("lb", problem["bounds"]["lb"], "problem.bounds.lb"),
        ("ub", problem["bounds"]["ub"], "problem.bounds.ub"),
        ("x0", points[0], "problem.init_solutions[0]"),
    ):
        if values is None or len(values) != n_params:
            count = 0 if values is None else len(values)
            sys.exit(f"{config_file}: {where} has {count} values, not {n_params}")
        out.append(f"{key} " + fmt(values))

    print("\n".join(out))


if __name__ == "__main__":
    main(sys.argv)
