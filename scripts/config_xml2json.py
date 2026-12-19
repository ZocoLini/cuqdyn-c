#!/usr/bin/env python3
"""Convert the old XML configuration pair into the JSON format.

    config_xml2json.py --cuqdyn cuqdyn.xml --sacess sacess-serial.xml -o ess_cuqdyn.json
    config_xml2json.py --cuqdyn cuqdyn.xml --sacess sacess-mpi.xml -o sacess_cuqdyn.json

With both files it writes a complete configuration. With --sacess alone it
writes a solver-only file, the kind passed to the CLI with -s, which has no
place for the bounds and the initial points of the XML.

Values are copied, never tuned. Every number keeps the token written in the
XML, so the JSON reads to the same double. Keys that sacess read with atoi
must be plain integers; anything the JSON would read differently (1e3, 2.5) is
refused with both readings. Whatever has no place in the JSON format is
refused rather than dropped. The exceptions are the parallelization block of a
sequential method, which nothing reads, and y_count, p_count and dim, which are
checked here and then follow from the equations and the bounds. The XML comments
end up in "description".

Standard library only, and Python 3.6 compatible.
"""

import argparse
import os
import re
import sys
from xml.dom import minidom

INT_RE = re.compile(r"^[+-]?[0-9]+$")
JSON_NUM_RE = re.compile(r"^-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?$")

RESIDUAL_MODELS = ("none", "known_sigma", "state_weights")
PARAMETERIZATIONS = ("natural", "log")
LOCAL_SOLVERS = ("dhc", "nl2sol.dn2gb", "nl2sol.dn2fb")
METHODS = {"ScatterSearch": "eSS_seq", "saCeSS": "SaCeSS"}
PARALLELIZATIONS = ("cooperative", "island")

# What "auto" means for the parallelization keys (AUTO_* in config.rs).
AUTO_PARALLELIZATION = {
    "reception_threshold": 1,
    "evals_threshold": 1,
    "mult_num_sendSol": 10,
    "minimum_num_sendSol": 20,
    "migration_max_time": 10,
}

# Keys of the XML that JSON does not have: they must be absent or "default".
DROPPED_USER_OPTIONS = ("weight", "tolc", "strategy", "inter_save")
DROPPED_GLOBAL_OPTIONS = (
    "initiate",
    "regenerate",
    "delete",
    "intens",
    "tolf",
    "diverse_criteria",
    "tolx",
)
DROPPED_LOCAL_OPTIONS = (
    "merit_filter",
    "distance_filter",
    "thfactor",
    "maxdistfactor",
    "wait_maxdist_limit",
    "wait_th_limit",
)


class ConversionError(Exception):
    pass


class Num(object):
    """A JSON number kept as the token it is written with."""

    def __init__(self, token):
        self.token = token


def fail(where, message):
    raise ConversionError("{}: {}".format(where, message))


# --- XML helpers --------------------------------------------------------------


def element_children(node):
    return [c for c in node.childNodes if c.nodeType == c.ELEMENT_NODE]


def collect_comments(node, out):
    for c in node.childNodes:
        if c.nodeType == c.COMMENT_NODE:
            text = " ".join(c.data.split())
            if text:
                out.append(text)
        elif c.nodeType == c.ELEMENT_NODE:
            collect_comments(c, out)


def check_unique_children(node, path, repeatable=()):
    seen = set()
    for c in element_children(node):
        if c.tagName in seen and c.tagName not in repeatable:
            fail(
                "{}/{}".format(path, c.tagName),
                "appears more than once (sacess reads the last one, "
                "other readers the first); keep one",
            )
        seen.add(c.tagName)
        check_unique_children(c, "{}/{}".format(path, c.tagName), repeatable)


def check_known_children(node, path, known):
    for c in element_children(node):
        if c.tagName not in known:
            fail("{}/{}".format(path, c.tagName), "unknown element")


def child(node, name):
    for c in element_children(node):
        if c.tagName == name:
            return c
    return None


def text_of(node, path):
    parts = []
    for c in node.childNodes:
        if c.nodeType in (c.TEXT_NODE, c.CDATA_SECTION_NODE):
            parts.append(c.data)
        elif c.nodeType == c.ELEMENT_NODE:
            fail(path, "expected text, found element <{}>".format(c.tagName))
    raw = "".join(parts)
    text = raw.strip()
    # The XML reader took a "default" with tabs or newlines as 0.
    if text == "default" and raw.replace(" ", "") != "default":
        fail(
            path,
            "'default' surrounded by tabs or newlines was read as 0, not as the "
            "default; write it on one line, or write the intended value",
        )
    return text


def child_text(node, name, path):
    c = child(node, name)
    if c is None:
        return None
    return text_of(c, "{}/{}".format(path, name))


# --- Token checks ---------------------------------------------------------------


def json_number(token, where):
    """A number that is copied as written, after the JSON normalisations."""
    tok = token.strip()
    if tok.startswith("+"):
        tok = tok[1:]
    neg = tok.startswith("-")
    body = tok[1:] if neg else tok
    m = re.match(r"^([0-9]*)\.([0-9]*)(.*)$", body)
    if m and (m.group(1) == "" or m.group(2) == ""):
        whole = m.group(1) or "0"
        frac = m.group(2) or "0"
        body = "{}.{}{}".format(whole, frac, m.group(3))
    tok = ("-" if neg else "") + body
    if not JSON_NUM_RE.match(tok):
        fail(where, "{!r} is not a plain decimal number".format(token.strip()))
    if float(tok) != float(token.strip()):
        fail(where, "{!r} changed value when normalised".format(token.strip()))
    return Num(tok)


def json_integer(token, where):
    """A key sacess reads with atoi: only a plain integer token is accepted."""
    tok = token.strip()
    if not INT_RE.match(tok):
        atoi = re.match(r"^\s*([+-]?[0-9]*)", tok).group(1)
        try:
            atoi_value = int(atoi) if atoi not in ("", "+", "-") else 0
        except ValueError:
            atoi_value = 0
        try:
            json_value = repr(float(tok))
        except ValueError:
            json_value = "an error"
        fail(
            where,
            "{!r}: sacess today reads {} (atoi), JSON would read {}; "
            "write the intended integer".format(tok, atoi_value, json_value),
        )
    return Num(str(int(tok)))


def number_list(text, where):
    toks = text.replace("\n", "").split(",")
    return [json_number(t, "{}[{}]".format(where, i)) for i, t in enumerate(toks)]


def is_default(text):
    return text is None or text == "default"


# --- cuqdyn.xml -----------------------------------------------------------------


def convert_cuqdyn(path, raw):
    doc = minidom.parseString(raw)
    root = doc.documentElement
    where = os.path.basename(path)
    if root.tagName != "cuqdyn-config":
        fail(
            where, "root element is <{}>, expected <cuqdyn-config>".format(root.tagName)
        )
    check_unique_children(root, root.tagName)
    check_known_children(
        root,
        root.tagName,
        ("tolerances", "ode_expr", "time_scaling", "y0", "alp", "cost", "fim"),
    )
    problem = {}
    options = []

    tol = child(root, "tolerances")
    if tol is None:
        fail(where, "missing <tolerances>")
    tp = "tolerances"
    check_known_children(tol, tp, ("rtol", "atol"))
    rtol = child_text(tol, "rtol", tp)
    atol = child_text(tol, "atol", tp)
    if rtol is None or atol is None:
        fail(where, "<tolerances> needs <rtol> and <atol>")
    problem["cvodes_tolerances"] = [
        ("rtol", json_number(rtol, "tolerances.rtol")),
        ("atol", number_list(atol, "tolerances.atol")),
    ]

    ode = child(root, "ode_expr")
    if ode is None:
        fail(where, "missing <ode_expr>")
    for c in ode.childNodes:
        if c.nodeType not in (c.TEXT_NODE,):
            fail("ode_expr", "only plain text is allowed (no comments or elements)")
    m = re.search(r"<ode_expr\b[^>]*>(.*?)</ode_expr>", raw, re.S)
    if m is None or "&" in m.group(1):
        fail("ode_expr", "entities are not allowed in the equations")
    y_count = ode.getAttribute("y_count")
    p_count = ode.getAttribute("p_count")
    if not y_count or not p_count:
        fail("ode_expr", "needs the y_count and p_count attributes")
    extra = [a for a in ode.attributes.keys() if a not in ("y_count", "p_count")]
    if extra:
        fail("ode_expr", "unknown attribute {}".format(extra[0]))
    lines = [line.strip() for line in text_of(ode, "ode_expr").splitlines()]
    if not lines or any(line == "" for line in lines):
        fail("ode_expr", "empty line in the equations")
    # A single line may also be the name of a compiled model.
    if len(lines) not in (1, int(json_integer(y_count, "ode_expr.y_count").token)):
        fail("ode_expr", "{} equations for y_count {}".format(len(lines), y_count))
    p_count = int(json_integer(p_count, "ode_expr.p_count").token)
    problem["ode_expr"] = lines

    y0 = child_text(root, "y0", root.tagName)
    if y0 is not None:
        problem["y0"] = number_list(y0, "y0")
    alp = child_text(root, "alp", root.tagName)
    if alp is not None:
        options.append(("alp", json_number(alp, "alp")))
    if y0 is not None:
        options.append(("estimation_initial_condition", "y0"))

    cost = child(root, "cost")
    if cost is not None:
        cp = "cost"
        check_known_children(
            cost,
            cp,
            (
                "residual_model",
                "sigma",
                "sigma_is_known",
                "sigma_floor",
                "observed_state_weights",
            ),
        )
        items = []
        rm = child_text(cost, "residual_model", cp)
        if rm is not None:
            if rm not in RESIDUAL_MODELS:
                fail("cost.residual_model", "unknown value {!r}".format(rm))
            items.append(("residual_model", rm))
        sigma = child_text(cost, "sigma", cp)
        if sigma is not None:
            items.append(("sigma", number_list(sigma, "cost.sigma")))
        known = child_text(cost, "sigma_is_known", cp)
        if known is not None:
            if known not in ("true", "false"):
                fail(
                    "cost.sigma_is_known",
                    "must be true or false, got {!r}".format(known),
                )
            # true is the default
            if known == "false":
                items.append(("sigma_is_known", False))
        floor = child_text(cost, "sigma_floor", cp)
        if floor is not None:
            items.append(("sigma_floor", json_number(floor, "cost.sigma_floor")))
        weights = child_text(cost, "observed_state_weights", cp)
        if weights is not None:
            items.append(
                (
                    "observed_state_weights",
                    number_list(weights, "cost.observed_state_weights"),
                )
            )
        options.append(("cost", items))

    fim = child(root, "fim")
    if fim is not None:
        fp = "fim"
        check_known_children(
            fim,
            fp,
            (
                "parameterization",
                "relative_ridge",
                "rank_tol_factor",
                "weak_fraction_threshold",
            ),
        )
        items = []
        par = child_text(fim, "parameterization", fp)
        if par is not None:
            if par not in PARAMETERIZATIONS:
                fail("fim.parameterization", "unknown value {!r}".format(par))
            items.append(("parameterization", par))
        for key in ("relative_ridge", "rank_tol_factor", "weak_fraction_threshold"):
            v = child_text(fim, key, fp)
            if v is not None:
                items.append((key, json_number(v, "fim." + key)))
        options.append(("fim", items))

    ts = child_text(root, "time_scaling", root.tagName)
    if ts is not None:
        options.append(("time_scaling", json_number(ts, "time_scaling")))

    return problem, options, p_count


# --- sacess XML -----------------------------------------------------------------


def require(node, name, path, fallback):
    v = child_text(node, name, path)
    if is_default(v):
        fail(
            "{}/{}".format(path, name),
            "required in JSON; the XML {} (sacess would use {}). "
            "Write the intended value".format(
                "has it as 'default'" if v == "default" else "omits it", fallback
            ),
        )
    return v


def reject_non_default(node, names, path):
    for name in names:
        v = child_text(node, name, path)
        if not is_default(v):
            fail("{}/{}".format(path, name), "not supported in the JSON format")


def optional_int(items, node, name, path, key):
    v = child_text(node, name, path)
    if not is_default(v):
        items.append((key, json_integer(v, key)))


def optional_num(items, node, name, path, key):
    v = child_text(node, name, path)
    if not is_default(v):
        items.append((key, json_number(v, key)))


def convert_local_options(method, mp):
    lo = child(method, "local_options")
    if lo is None:
        fail(
            mp,
            "missing <local_options> (solver, evalmax, n1, n2 and balance are required)",
        )
    lp = mp + "/local_options"
    check_known_children(
        lo,
        lp,
        DROPPED_LOCAL_OPTIONS
        + (
            "solver",
            "tol",
            "evalmax",
            "iterprint",
            "n1",
            "n2",
            "balance",
            "finish",
            "bestx",
        ),
    )
    reject_non_default(lo, DROPPED_LOCAL_OPTIONS, lp)
    k = "opt_solver.method.local_options."
    solver = require(lo, "solver", lp, '""')
    if solver not in LOCAL_SOLVERS:
        fail(
            lp + "/solver",
            "{!r} is not supported; use dhc, nl2sol.dn2gb or nl2sol.dn2fb".format(
                solver
            ),
        )
    local_items = [("solver", solver)]
    optional_int(local_items, lo, "tol", lp, k + "tol")
    local_items.append(
        ("evalmax", json_integer(require(lo, "evalmax", lp, "5000"), k + "evalmax"))
    )
    optional_int(local_items, lo, "iterprint", lp, k + "iterprint")
    local_items.append(("n1", json_integer(require(lo, "n1", lp, "-1"), k + "n1")))
    local_items.append(("n2", json_integer(require(lo, "n2", lp, "-1"), k + "n2")))
    local_items.append(
        ("balance", json_number(require(lo, "balance", lp, "-1"), k + "balance"))
    )
    finish = child_text(lo, "finish", lp)
    if not is_default(finish):
        if finish not in LOCAL_SOLVERS:
            fail(
                lp + "/finish",
                "{!r} is not supported; use dhc, nl2sol.dn2gb or nl2sol.dn2fb".format(
                    finish
                ),
            )
        local_items.append(("finish", finish))
    optional_int(local_items, lo, "bestx", lp, k + "bestx")
    return [(n.rsplit(".", 1)[-1], v) for n, v in local_items]


def is_auto(name, value):
    auto = AUTO_PARALLELIZATION.get(name)
    return auto is not None and float(value.token) == auto


def convert_sacess(path, raw, p_count):
    doc = minidom.parseString(raw)
    root = doc.documentElement
    r = root.tagName
    check_unique_children(root, r, repeatable=("point",))
    check_known_children(root, r, ("run", "method", "parallelization", "problem"))

    # run
    run = child(root, "run")
    if run is None:
        fail(r, "missing <run>")
    rp = r + "/run"
    check_known_children(
        run,
        rp,
        (
            "typebench",
            "id",
            "log_scale",
            "output",
            "verbose",
            "local_search",
            "maxtime",
            "stopping_criteria",
        ),
    )
    typebench = child_text(run, "typebench", rp)
    if typebench != "customized":
        fail(rp + "/typebench", "must be customized, got {!r}".format(typebench))
    rid = child_text(run, "id", rp)
    if rid is None or not INT_RE.match(rid) or int(rid) != 0:
        fail(rp + "/id", "must be 0, got {!r}".format(rid))
    if not is_default(child_text(run, "maxtime", rp)):
        fail(rp + "/maxtime", "not supported; sacess always overwrote it")
    run_items = []
    for name in ("log_scale", "output", "verbose", "local_search"):
        v = child_text(run, name, rp)
        if v is None:
            fail(rp + "/" + name, "missing (sacess exits without it)")
        num = json_integer(v, "opt_solver.run." + name)
        if name == "output":
            # Off by default: with MPI every rank writes to the same file.
            num = Num("0")
        if name == "local_search":
            # In JSON there is a local search when there are local_options.
            if num.token not in ("0", "1"):
                fail(rp + "/local_search", "must be 0 or 1, got {}".format(num.token))
            local_search = num.token == "1"
            continue
        run_items.append((name, num))
    stc = child(run, "stopping_criteria")
    if stc is None:
        fail(rp, "missing <stopping_criteria>")
    sp = rp + "/stopping_criteria"
    check_known_children(stc, sp, ("maxevaluation", "maxtime", "vtr"))
    stop_items = []
    me = require(stc, "maxevaluation", sp, "nothing: it exits")
    stop_items.append(
        (
            "maxevaluation",
            json_number(me, "opt_solver.run.stopping_criteria.maxevaluation"),
        )
    )
    mt = child_text(stc, "maxtime", sp)
    if mt == "default":
        # The XML reader took "default" as 0 seconds here.
        fail(
            sp + "/maxtime",
            "'default' was read as 0 and stops at once; remove the key for no limit",
        )
    if mt is not None:
        stop_items.append(
            ("maxtime", json_number(mt, "opt_solver.run.stopping_criteria.maxtime"))
        )
    # Without <vtr> the fit never stops for the cost.
    vtr = child_text(stc, "vtr", sp)
    if vtr is not None:
        stop_items.append(
            ("vtr", json_number(vtr, "opt_solver.run.stopping_criteria.vtr"))
        )
    run_items.append(("stopping_criteria", stop_items))

    # method
    method = child(root, "method")
    if method is None:
        fail(r, "missing <method>")
    mp = r + "/method"
    xml_name = method.getAttribute("name")
    if xml_name not in METHODS:
        fail(
            mp,
            "method {!r} cannot be converted; only ScatterSearch and saCeSS "
            "are supported".format(xml_name),
        )
    check_known_children(
        method, mp, ("user_options", "global_options", "local_options")
    )
    solver_name = METHODS[xml_name]
    search_items = [("solver", solver_name), ("dim_pop", "auto")]
    if solver_name == "SaCeSS":
        # Each worker now gets this budget; in XML it was split among the processes.
        stop_items[0] = ("maxeval_worker", stop_items[0][1])
        sys.stderr.write(
            "note: maxeval_worker is per worker; the XML maxevaluation was the total\n"
        )

    uo = child(method, "user_options")
    if uo is not None:
        up = mp + "/user_options"
        check_known_children(
            uo, up, DROPPED_USER_OPTIONS + ("prob_bound", "nstuck_solution")
        )
        reject_non_default(uo, DROPPED_USER_OPTIONS, up)
        optional_num(search_items, uo, "prob_bound", up, "prob_bound")
        optional_int(search_items, uo, "nstuck_solution", up, "nstuck_solution")

    go = child(method, "global_options")
    if go is not None:
        gp = mp + "/global_options"
        kept = ("dim_ref", "ndiverse", "combination", "n_stuck")
        check_known_children(go, gp, DROPPED_GLOBAL_OPTIONS + kept)
        reject_non_default(go, DROPPED_GLOBAL_OPTIONS, gp)
        for name in kept:
            optional_int(search_items, go, name, gp, name)
        for i, (name, v) in enumerate(search_items):
            if name == "dim_ref":
                search_items[1] = ("dim_pop", v)
                del search_items[i]
                break

    method_items = [("global_search", search_items)]
    if local_search:
        method_items.append(("local_options", convert_local_options(method, mp)))

    solver_items = [("run", run_items), ("method", method_items)]

    # parallelization
    par = child(root, "parallelization")
    if par is not None:
        pp = r + "/parallelization"
        pname = par.getAttribute("name")
        if pname not in PARALLELIZATIONS:
            fail(pp, "name must be cooperative or island, got {!r}".format(pname))
        ints = (
            "reception_threshold",
            "evals_threshold",
            "mult_num_sendSol",
            "minimum_num_sendSol",
        )
        check_known_children(par, pp, ints + ("migration_max_time",))
        items = [("name", pname)]
        for name in ints:
            v = child_text(par, name, pp)
            if v is None:
                fail(pp + "/" + name, "missing")
            items.append((name, json_integer(v, "opt_solver.parallelization." + name)))
        v = child_text(par, "migration_max_time", pp)
        if v is None:
            fail(pp + "/migration_max_time", "missing")
        items.append(
            (
                "migration_max_time",
                json_number(v, "opt_solver.parallelization.migration_max_time"),
            )
        )
        items = [(n, "auto" if is_auto(n, v) else v) for n, v in items]
        if solver_name == "SaCeSS":
            solver_items.append(("parallelization", items))

    # problem
    prob = child(root, "problem")
    if prob is None:
        fail(r, "missing <problem>")
    pr = r + "/problem"
    check_known_children(
        prob,
        pr,
        ("dim", "neq", "ineq", "int_var", "bin_var", "lb", "ub", "point", "cl", "cu"),
    )
    for name in ("neq", "ineq", "int_var", "bin_var"):
        v = child_text(prob, name, pr)
        if v is not None and (not INT_RE.match(v) or int(v) != 0):
            fail(pr + "/" + name, "must be 0 (no constraints or integer variables)")
    for name in ("cl", "cu"):
        if child(prob, name) is not None:
            fail(pr + "/" + name, "constraints are not supported")
    dim = child_text(prob, "dim", pr)
    if dim is None or not INT_RE.match(dim):
        fail(pr + "/dim", "missing or not an integer")
    dim = int(dim)
    lb = child_text(prob, "lb", pr)
    ub = child_text(prob, "ub", pr)
    if lb is None or ub is None:
        fail(pr, "needs <lb> and <ub>")
    lb = number_list(lb, "bounds.lb")
    ub = number_list(ub, "bounds.ub")
    points = []
    for i, pt in enumerate(c for c in element_children(prob) if c.tagName == "point"):
        if pt.hasAttribute("fx"):
            fail(pr + "/point", "the fx attribute is not supported")
        points.append(
            number_list(
                text_of(pt, pr + "/point"), "problem.init_solutions[{}]".format(i)
            )
        )
    if not points:
        fail(pr + "/point", "required in JSON; the XML has none")
    lengths = [len(lb), len(ub)] + [len(p) for p in points]
    if any(n != dim for n in lengths):
        fail(
            pr + "/dim",
            "dim {} does not match the lengths of lb, ub and point".format(dim),
        )
    if p_count is not None and dim != p_count:
        fail(
            pr + "/dim",
            "dim {} differs from the cuqdyn p_count {}".format(dim, p_count),
        )
    bounds = [("lb", lb), ("ub", ub)]
    return bounds, points, solver_items


# --- JSON emitter ---------------------------------------------------------------


def scalar(v):
    if isinstance(v, Num):
        return v.token
    if v is True:
        return "true"
    if v is False:
        return "false"
    if isinstance(v, str):
        return json_string(v)
    raise TypeError(v)


def json_string(s):
    out = ['"']
    for ch in s:
        if ch == '"':
            out.append('\\"')
        elif ch == "\\":
            out.append("\\\\")
        elif ch == "\n":
            out.append("\\n")
        elif ch == "\t":
            out.append("\\t")
        elif ord(ch) < 0x20:
            out.append("\\u{:04x}".format(ord(ch)))
        else:
            out.append(ch)
    out.append('"')
    return "".join(out)


def is_object(v):
    return isinstance(v, list) and v and isinstance(v[0], tuple)


def emit(v, indent):
    pad = "  " * indent
    if is_object(v):
        lines = []
        for i, (k, val) in enumerate(v):
            comma = "," if i + 1 < len(v) else ""
            lines.append(
                "{}  {}: {}{}".format(pad, json_string(k), emit(val, indent + 1), comma)
            )
        return "{\n" + "\n".join(lines) + "\n" + pad + "}"
    if isinstance(v, list):
        if v and isinstance(v[0], list):
            rows = ["{}  {}".format(pad, emit(row, indent + 1)) for row in v]
            return "[\n" + ",\n".join(rows) + "\n" + pad + "]"
        return "[" + ", ".join(scalar(x) for x in v) + "]"
    return scalar(v)


# --- main -----------------------------------------------------------------------


def read(path):
    with open(path, "rb") as f:
        data = f.read()
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError:
        fail(path, "not UTF-8")


def convert(cuqdyn_path, sacess_path, name):
    comments = []
    p_count = None
    if cuqdyn_path:
        raw = read(cuqdyn_path)
        problem, options, p_count = convert_cuqdyn(cuqdyn_path, raw)
        collect_comments(minidom.parseString(raw), comments)
    raw = read(sacess_path)
    bounds, points, solver = convert_sacess(sacess_path, raw, p_count)
    collect_comments(minidom.parseString(raw), comments)
    head = [("name", name), ("description", "\n".join(comments))]
    if not cuqdyn_path:
        return emit(head + [("opt_solver", solver)], 0) + "\n"

    head.append(("ode_expr", problem["ode_expr"]))
    head.append(("cvodes_tolerances", problem["cvodes_tolerances"]))
    head.append(("bounds", bounds))
    head.append(("init_solutions", points))
    if "y0" in problem:
        head.append(("y0", problem["y0"]))
    top = [("problem", head)]
    if options:
        top.append(("cuqdyn-c_options", options))
    top.append(("opt_solver", solver))
    return emit(top, 0) + "\n"


def main(argv=None):
    ap = argparse.ArgumentParser(
        description="Convert the old cuqdyn/sacess XML configuration to JSON."
    )
    ap.add_argument("--cuqdyn", help="cuqdyn.xml; omit to write a solver-only file")
    ap.add_argument("--sacess", required=True, help="the sacess XML file")
    ap.add_argument(
        "--name", help="value of the name key (default: the directory name)"
    )
    ap.add_argument("-o", "--output", help="output file (default: stdout)")
    args = ap.parse_args(argv)
    name = args.name
    if name is None:
        src = args.cuqdyn or args.sacess
        name = os.path.basename(os.path.dirname(os.path.abspath(src)))
    try:
        text = convert(args.cuqdyn, args.sacess, name)
    except ConversionError as e:
        sys.stderr.write("ERROR: {}\n".format(e))
        return 1
    except Exception as e:  # malformed XML and the like
        sys.stderr.write("ERROR: {}\n".format(e))
        return 1
    if args.output:
        with open(args.output, "w") as f:
            f.write(text)
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
