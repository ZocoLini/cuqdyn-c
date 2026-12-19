#!/usr/bin/env python3
"""Layer-6 comparison: MATLAB seed ensemble vs C seed ensemble.

Layers 2 and 4 are compared by the C harness (test_baseline) and layer 3 by
test_cost_replay; this script handles the only layer where a scalar pass/fail
makes no sense, because both sides ran a stochastic optimiser. Instead it
compares the two *distributions*:

  - the cost each side reached, every theta_hat judged by one cost: the C
    cost at tolerances 100 times tighter than the run's;
  - per-parameter theta_hat: median and IQR side by side, the ratio of
    medians and their distance in units of the seed spread (the larger IQR);
  - band width per state (mean over time of q_up - q_low): medians, their
    ratio and their distance in units of the seed spread;
  - empirical coverage of the true trajectory by the bands, per state.

No thresholds: the two sides use different integrators and optimisers, so a
difference is read against the spread of each side over its own seeds.

Usage (run_validation.sh layer 6 calls it like this):
    python3 compare_baseline.py lv2 --matlab-dir OUT/matlab --c-dir OUT/c         --report OUT/report.md

Writes the report and, when matplotlib is available, a PNG per figure next to
it. Exit code 0 always: layer 6 is a report to be
read, not a gate - the numbers need a human eye precisely because optimiser
noise is part of what is being measured.
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile

import numpy as np

# ----------------------------------------------------------------- parsing --


def read_matrix(path):
    """Plain 'rows cols' + values format used across the project."""
    with open(path) as f:
        rows, cols = (int(x) for x in f.readline().split())
        data = np.loadtxt(f)
    return data.reshape(rows, cols)


def parse_c_results(path):
    """Parse the [Section] blocks of cuqdyn-results.txt into arrays."""
    sections = {}
    with open(path) as f:
        lines = [line.strip() for line in f if line.strip()]
    i = 0
    while i < len(lines):
        m = re.match(r"\[(\w+)\]", lines[i])
        if not m:
            i += 1
            continue
        name = m.group(1)
        header = lines[i + 1].split()
        if len(header) == 1:  # vector: length, then one line of values
            n = int(header[0])
            values = np.array([float(x) for x in lines[i + 2].split()])
            assert len(values) == n, f"{name}: expected {n} values"
            sections[name] = values
            i += 3
        else:  # matrix: rows cols, then rows lines
            rows, cols = int(header[0]), int(header[1])
            block = [[float(x) for x in lines[i + 2 + r].split()] for r in range(rows)]
            sections[name] = np.array(block)
            i += 2 + rows
    return sections


def read_seconds(d):
    """Wall clock of one seed, or None when the run predates the timing file."""
    path = os.path.join(d, "timing.txt")
    if not os.path.isfile(path):
        return None
    with open(path) as f:
        for line in f:
            if line.startswith("seconds"):
                return float(line.split()[1])
    return None


def load_matlab_seeds(root):
    seeds = []
    if not os.path.isdir(root):
        sys.exit(f"No {root} - run gen_baseline('<model>', 5, seeds) first")
    for name in sorted(os.listdir(root)):
        d = os.path.join(root, name)
        if not name.startswith("seed_") or not os.path.isfile(
            os.path.join(d, "q_up.txt")
        ):
            continue
        seeds.append(
            {
                "theta_hat": read_matrix(os.path.join(d, "theta_hat.txt")).ravel(),
                "params_median": read_matrix(
                    os.path.join(d, "params_median.txt")
                ).ravel(),
                "q_low": read_matrix(os.path.join(d, "q_low.txt")),
                "q_up": read_matrix(os.path.join(d, "q_up.txt")),
                "seconds": read_seconds(d),
            }
        )
    if not seeds:
        sys.exit(f"{root} has no finished seed_* directories")
    return seeds


def variety(sections, name, suffix="fim"):
    """A band section of cuqdyn-results.txt: Q_low_<suffix> since the library
    produces both covariance varieties, plain Q_low in older result files."""
    return (
        sections[f"{name}_{suffix}"]
        if f"{name}_{suffix}" in sections
        else sections[name]
    )


def load_c_seeds(root):
    seeds = []
    if not os.path.isdir(root):
        sys.exit(f"No C runs under {root} - run: run_validation.sh layer 6 --side=c")
    for name in sorted(os.listdir(root)):
        path = os.path.join(root, name, "cuqdyn-results.txt")
        if not name.startswith("seed_") or not os.path.isfile(path):
            continue
        sec = parse_c_results(path)
        seeds.append(
            {
                "theta_hat": sec["ParamsInit"],
                "params_median": sec["Params"],
                "q_low": variety(sec, "Q_low"),
                "q_up": variety(sec, "Q_up"),
                "seconds": read_seconds(os.path.join(root, name)),
            }
        )
    if not seeds:
        sys.exit(f"{root} has no finished seed_*/cuqdyn-results.txt")
    return seeds


# ---------------------------------------------------------------- analysis --


def iqr(x, axis=0):
    lo, hi = np.percentile(x, [25, 75], axis=axis)
    return lo, hi


def param_table(mat_seeds, c_seeds, key, title):
    m = np.array([s[key] for s in mat_seeds])
    c = np.array([s[key] for s in c_seeds])
    if m.shape[1] != c.shape[1]:
        sys.exit(f"{title}: MATLAB has {m.shape[1]} params, C has {c.shape[1]}")

    med_m, med_c = np.median(m, axis=0), np.median(c, axis=0)
    lo_m, hi_m = iqr(m)
    lo_c, hi_c = iqr(c)
    spread = spread_units(med_c - med_m, hi_m - lo_m, hi_c - lo_c, med_m)
    with np.errstate(divide="ignore", invalid="ignore"):
        ratio = np.where(med_m != 0, med_c / med_m, np.nan)

    lines = [
        f"### {title}",
        "",
        "| param | MATLAB median [IQR] | C median [IQR] | C/MATLAB | distance / spread |",
        "|---|---|---|---|---|",
    ]
    for j in range(m.shape[1]):
        lines.append(
            f"| p{j + 1} | {med_m[j]:.4g} [{lo_m[j]:.4g}, {hi_m[j]:.4g}] "
            f"| {med_c[j]:.4g} [{lo_c[j]:.4g}, {hi_c[j]:.4g}] "
            f"| {ratio[j]:.3f} | {spread[j]:.2g} |"
        )
    lines.append("")
    lines.append(
        f"Medians farther apart than the seed spread (distance / spread > 1; spread: the larger IQR, at least 0.1% of the MATLAB median): "
        f"{int((spread > 1).sum())} / {m.shape[1]}."
    )
    lines.append("")
    return lines


# Below this relative difference two integrators and optimisers are not told apart.
RESOLUTION = 1e-3


def spread_units(diff, width_m, width_c, median):
    """|diff| over the larger IQR of the two sides, at least RESOLUTION * |median|."""
    width = np.maximum(np.maximum(width_m, width_c), RESOLUTION * np.abs(median))
    with np.errstate(divide="ignore", invalid="ignore"):
        out = np.abs(diff) / width
    out[np.abs(diff) == 0] = 0.0
    return out


def judged_costs(seeds, judge):
    """The cost of each seed's theta_hat by the judge (test_cost_replay, config, data)."""
    binary, config, data = judge
    with tempfile.TemporaryDirectory() as tmp:
        with open(config, encoding="utf-8") as f:
            conf = json.load(f)
        tol = conf["problem"]["cvodes_tolerances"]
        tol["rtol"] = tol["rtol"] / 100
        tol["atol"] = [a / 100 for a in tol["atol"]]
        tight = os.path.join(tmp, "judge.json")
        with open(tight, "w", encoding="utf-8") as f:
            json.dump(conf, f)
        thetas = np.array([s["theta_hat"] for s in seeds])
        ref = os.path.join(tmp, "evals.txt")
        with open(ref, "w") as f:
            f.write(f"[evals]\n{thetas.shape[0]} {thetas.shape[1]}\n")
            for t in thetas:
                f.write(" ".join(repr(float(x)) for x in t) + " 0\n")
        out = subprocess.run(
            [binary, ref, tight, data, "-"], capture_output=True, text=True, check=False
        ).stdout
    costs = {int(k): float(v) for k, v in re.findall(r"^J_c (\d+) (\S+)$", out, re.M)}
    return np.array([costs.get(k, np.nan) for k in range(len(seeds))])


def cost_table(mat_seeds, c_seeds, judge):
    jm, jc = judged_costs(mat_seeds, judge), judged_costs(c_seeds, judge)
    lines = [
        "### Cost reached (theta_hat, one judge)",
        "",
        "| side | median | min | max |",
        "|---|---|---|---|",
    ]
    for name, j in (("MATLAB", jm), ("C", jc)):
        lines.append(
            f"| {name} | {np.nanmedian(j):.6g} | {np.nanmin(j):.6g} | {np.nanmax(j):.6g} |"
        )
    lines += [
        "",
        "Every theta_hat is judged by the same cost: the C cost with tolerances "
        "100 times tighter than the run's. Lower is a better fit.",
        "",
        "Per seed, sorted: "
        + ", ".join(
            f"{name} {v:.6g}"
            for v, name in sorted([(v, "M") for v in jm] + [(v, "C") for v in jc])
        ),
        "",
    ]
    return lines


def band_tables(mat_seeds, c_seeds, truth, times):
    widths_m = np.array([s["q_up"] - s["q_low"] for s in mat_seeds])  # seeds x m x ns
    widths_c = np.array([s["q_up"] - s["q_low"] for s in c_seeds])
    mean_w_m = widths_m[:, 1:, :].mean(axis=1)  # per-seed mean width, skip t0
    mean_w_c = widths_c[:, 1:, :].mean(axis=1)
    med_w_m = np.median(mean_w_m, axis=0)
    med_w_c = np.median(mean_w_c, axis=0)
    lo_m, hi_m = iqr(mean_w_m)
    lo_c, hi_c = iqr(mean_w_c)
    spread = spread_units(med_w_c - med_w_m, hi_m - lo_m, hi_c - lo_c, med_w_m)

    cov_m = coverage(mat_seeds, truth)
    cov_c = coverage(c_seeds, truth)

    ns = truth.shape[1]
    lines = [
        "### Bands per state",
        "",
        "| state | MATLAB median width [IQR] | C median width [IQR] | C/MATLAB "
        "| distance / spread | MATLAB coverage | C coverage |",
        "|---|---|---|---|---|---|---|",
    ]
    for k in range(ns):
        with np.errstate(divide="ignore", invalid="ignore"):
            r = med_w_c[k] / med_w_m[k] if med_w_m[k] != 0 else np.nan
        lines.append(
            f"| y{k + 1} | {med_w_m[k]:.4g} [{lo_m[k]:.4g}, {hi_m[k]:.4g}] "
            f"| {med_w_c[k]:.4g} [{lo_c[k]:.4g}, {hi_c[k]:.4g}] | {r:.3f} "
            f"| {spread[k]:.2g} | {cov_m[k]:.3f} | {cov_c[k]:.3f} |"
        )
    lines.append("")
    lines.append(
        "distance / spread: the distance between the medians over the larger "
        "IQR of the two sides, or over 0.1% of the MATLAB median when the seeds "
        "of both sides agree more closely than that. Below 1, the sides differ "
        "less than the seeds of one side among themselves."
    )
    lines.append("")
    lines.append(
        "Coverage = fraction of points (t>0, all seeds) where the true "
        "trajectory falls inside [q_low, q_up]. Nominal is "
        "1 - 2*alp (0.95 for lv2, 0.90 for nfkb)."
    )
    lines.append("")
    return lines


def timing_table(mat_seeds, c_seeds, mpi=None):
    """Median wall clock per seed on each side, and how many times faster C is.

    Medians rather than means: one seed landing in a hard basin should not set
    the number. Runs made before timing.txt existed simply have no entry.
    mpi is (processes, budget) when the C side was a parallel run.
    """
    m = [s["seconds"] for s in mat_seeds if s["seconds"] is not None]
    c = [s["seconds"] for s in c_seeds if s["seconds"] is not None]
    if not m or not c:
        missing = "MATLAB" if not m else "C"
        return [
            "### Wall clock",
            "",
            f"No data on the {missing} side: those runs predate "
            "timing.txt. Re-running the campaign fills it in.",
            "",
        ]

    med_m, med_c = float(np.median(m)), float(np.median(c))
    lines = [
        "### Wall clock",
        "",
        "| side | seeds timed | median s/seed | min | max |",
        "|---|---|---|---|---|",
        f"| MATLAB | {len(m)} | {med_m:.1f} | {min(m):.1f} | {max(m):.1f} |",
        f"| C | {len(c)} | {med_c:.1f} | {min(c):.1f} | {max(c):.1f} |",
        "",
    ]
    if med_c > 0 and mpi is not None:
        lines.append(
            f"**C is {med_m / med_c:.1f}x faster** per seed, comparing medians. "
            f"The C side ran on {mpi[0]} processes with the budget of its "
            f"sacess_cuqdyn.json ({mpi[1]} evaluations per eSS run), so this is "
            "time to a result, not the cost of the same work."
        )
        lines.append("")
    elif med_c > 0:
        lines.append(
            f"**C is {med_m / med_c:.1f}x faster** per seed, comparing medians "
            "at the same evaluation budget. This compares whole "
            "pipelines, not kernels: integration, the LOO loop and "
            "the band computation are all included."
        )
        lines.append("")
    return lines


def coverage(seeds, truth):
    ns = truth.shape[1]
    inside = np.zeros(ns)
    total = 0
    for s in seeds:
        ok = (truth[1:, :] >= s["q_low"][1:, :]) & (truth[1:, :] <= s["q_up"][1:, :])
        inside += ok.sum(axis=0)
        total += ok.shape[0]
    return inside / total


def maybe_plots(mat_seeds, c_seeds, outstem):
    try:
        import matplotlib

        matplotlib.use("Agg")
        import matplotlib.pyplot as plt
    except ImportError:
        return ["(matplotlib not available: no figures)", ""]

    m = np.array([s["theta_hat"] for s in mat_seeds])
    c = np.array([s["theta_hat"] for s in c_seeds])
    n = m.shape[1]

    fig, ax = plt.subplots(figsize=(max(6, 0.6 * n), 4))
    positions_m = np.arange(n) - 0.18
    positions_c = np.arange(n) + 0.18
    bm = ax.boxplot(m, positions=positions_m, widths=0.3, patch_artist=True)
    bc = ax.boxplot(c, positions=positions_c, widths=0.3, patch_artist=True)
    for box in bm["boxes"]:
        box.set_facecolor("#4878CF")
    for box in bc["boxes"]:
        box.set_facecolor("#EE854A")
    ax.set_xticks(range(n))
    ax.set_xticklabels([f"p{j + 1}" for j in range(n)], rotation=45)
    ax.set_yscale("log")
    ax.set_title("theta_hat per seed: MATLAB (blue) vs C (orange)")
    fig.tight_layout()
    png = f"{outstem}_theta.png"
    fig.savefig(png, dpi=120)
    plt.close(fig)
    return [f"![theta_hat]({os.path.basename(png)})", ""]


# -------------------------------------------------------------------- main --


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    ap.add_argument("model", help="problem name")
    ap.add_argument("--matlab-dir", required=True, help="MATLAB seeds (seed_<k>/)")
    ap.add_argument("--c-dir", required=True, help="C seeds (seed_<k>/)")
    ap.add_argument("--report", required=True, help="markdown report to write")
    ap.add_argument(
        "--c-mpi",
        nargs=2,
        metavar=("NP", "SACESS_JSON"),
        help="the C side was the MPI build under NP processes, with this configuration",
    )
    ap.add_argument(
        "--judge",
        nargs=3,
        metavar=("TEST_COST_REPLAY", "CONFIG", "DATA"),
        help="judge every theta_hat with the C cost of this configuration",
    )
    ap.add_argument(
        "--c-split",
        default="",
        metavar="OPTIONS",
        help="the -pf and -sw options of that run; without them no fit is SaCeSS",
    )
    args = ap.parse_args()

    mat_root = args.matlab_dir
    c_root = args.c_dir
    mpi = None
    if args.c_mpi:
        with open(args.c_mpi[1], encoding="utf-8") as f:
            run = json.load(f)["opt_solver"]["run"]
        mpi = (
            int(args.c_mpi[0]),
            int(float(run["stopping_criteria"]["maxevaluation"])),
        )

    mat_seeds = load_matlab_seeds(mat_root)
    c_seeds = load_c_seeds(c_root)
    # The true trajectory and the time grid describe the problem: the MATLAB
    # side writes them next to its seeds, so the report needs nothing else.
    truth = read_matrix(os.path.join(mat_root, "truth.txt"))
    times = read_matrix(os.path.join(mat_root, "times.txt")).ravel()

    rel = os.path.abspath

    lines = [
        f"# Layer-6 baseline - {args.model}",
        "",
        f"MATLAB: {len(mat_seeds)} seeds ({rel(mat_root)})",
        f"C:      {len(c_seeds)} seeds ({rel(c_root)})",
        "",
    ]
    if mpi is not None:
        lines += [
            f"The C side is the MPI build under {mpi[0]} processes with "
            f"{rel(args.c_mpi[1])}. "
            + (
                f"Its processes are split with {args.c_split}: every fit is SaCeSS, "
                f"and its processes share {mpi[1]} evaluations."
                if args.c_split
                else "Every fit is the sequential eSS, and the leave-one-out refits "
                "run in parallel."
            ),
            "",
        ]
    lines += [
        "Both sides run the full pipeline with their own stochastic "
        "optimiser; what is comparable are the distributions, not the "
        "seeds one by one.",
        "",
    ]

    if args.judge:
        lines += cost_table(mat_seeds, c_seeds, args.judge)
    lines += param_table(
        mat_seeds, c_seeds, "theta_hat", "theta_hat (fit on the full data)"
    )
    lines += param_table(
        mat_seeds, c_seeds, "params_median", "Median parameters of the LOO ensemble"
    )
    lines += band_tables(mat_seeds, c_seeds, truth, times)
    lines += timing_table(mat_seeds, c_seeds, mpi)
    report = args.report
    lines += maybe_plots(mat_seeds, c_seeds, os.path.splitext(report)[0])

    with open(report, "w") as f:
        f.write("\n".join(lines))
    print(f"Report written: {report}")
    print("\n".join(lines[:40]))


if __name__ == "__main__":
    main()
