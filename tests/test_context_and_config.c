#include <assert.h>
#include <float.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>

#include "config.h"
#include "example_files.h"
#include "input/sacess_conf.h"

/// The fields must have the same offsets in Rust and in C.
static void check_layout(size_t (*rust_layout)(size_t *, size_t), const size_t *expected, size_t n, size_t c_size)
{
    size_t actual[64];
    assert(n < sizeof(actual) / sizeof(actual[0]));

    for (size_t i = 0; i <= n; i++)
    {
        actual[i] = SIZE_MAX;
    }

    assert(rust_layout(actual, n + 1) == c_size);

    for (size_t i = 0; i < n; i++)
    {
        if (actual[i] != expected[i])
        {
            fprintf(stderr, "field %zu: Rust offset %zu, C offset %zu\n", i, actual[i], expected[i]);
        }
        assert(actual[i] == expected[i]);
    }
    assert(actual[n] == SIZE_MAX);
}

static void check_sacess_conf_layout(void)
{
    const size_t expected[] = {
            offsetof(SacessConf, log_scale),
            offsetof(SacessConf, output),
            offsetof(SacessConf, verbose),
            offsetof(SacessConf, local_search),
            offsetof(SacessConf, maxevaluation),
            offsetof(SacessConf, maxtime),
            offsetof(SacessConf, vtr),
            offsetof(SacessConf, method),
            offsetof(SacessConf, prob_bound),
            offsetof(SacessConf, nstuck_solution),
            offsetof(SacessConf, dim_ref),
            offsetof(SacessConf, ndiverse),
            offsetof(SacessConf, combination),
            offsetof(SacessConf, n_stuck),
            offsetof(SacessConf, solver),
            offsetof(SacessConf, finish),
            offsetof(SacessConf, evalmax),
            offsetof(SacessConf, tol),
            offsetof(SacessConf, iterprint),
            offsetof(SacessConf, n1),
            offsetof(SacessConf, n2),
            offsetof(SacessConf, balance),
            offsetof(SacessConf, bestx),
            offsetof(SacessConf, has_parallelization),
            offsetof(SacessConf, par_type),
            offsetof(SacessConf, reception_threshold),
            offsetof(SacessConf, evals_threshold),
            offsetof(SacessConf, mult_num_sendSol),
            offsetof(SacessConf, minimum_num_sendSol),
            offsetof(SacessConf, migration_max_time),
            offsetof(SacessConf, dim),
            offsetof(SacessConf, lb),
            offsetof(SacessConf, ub),
            offsetof(SacessConf, n_init_solutions),
            offsetof(SacessConf, init_solutions),
    };

    check_layout(sacess_conf_layout, expected, sizeof(expected) / sizeof(expected[0]), sizeof(SacessConf));
}

static void check_cuqdyn_conf_layout(void)
{
    const size_t t = offsetof(CuqdynConf, tolerances);
    const size_t o = offsetof(CuqdynConf, ode_expr);
    const size_t y = offsetof(CuqdynConf, y0);
    const size_t c = offsetof(CuqdynConf, cost);
    const size_t f = offsetof(CuqdynConf, fim);
    const size_t p = offsetof(CuqdynConf, parallel);

    const size_t expected[] = {
            t + offsetof(Tolerances, rtol),
            t + offsetof(Tolerances, atol_len),
            t + offsetof(Tolerances, atol),
            o + offsetof(OdeExpr, y_count),
            o + offsetof(OdeExpr, p_count),
            o + offsetof(OdeExpr, exprs),
            offsetof(CuqdynConf, time_scaling),
            y + offsetof(Y0, len),
            y + offsetof(Y0, array),
            offsetof(CuqdynConf, estimation_initial_condition),
            offsetof(CuqdynConf, alp),
            c + offsetof(CostOptions, residual_model),
            c + offsetof(CostOptions, sigma_len),
            c + offsetof(CostOptions, sigma),
            c + offsetof(CostOptions, sigma_is_known),
            c + offsetof(CostOptions, sigma_floor),
            c + offsetof(CostOptions, weights_len),
            c + offsetof(CostOptions, weights),
            f + offsetof(FimConfigOptions, parameterization),
            f + offsetof(FimConfigOptions, relative_ridge),
            f + offsetof(FimConfigOptions, rank_tol_factor),
            f + offsetof(FimConfigOptions, weak_fraction_threshold),
            p + offsetof(ParallelOptions, parallel_fits),
            p + offsetof(ParallelOptions, sacess_workers),
    };

    check_layout(cuqdyn_conf_layout, expected, sizeof(expected) / sizeof(expected[0]), sizeof(CuqdynConf));
}

int main()
{
    check_sacess_conf_layout();
    check_cuqdyn_conf_layout();

    CuqDynContext context = init_cuqdyn_context_from_file(example_conf("logistic"), NULL);

    assert(context != NULL);

    CuqdynConf *config = get_cuqdyn_conf(context);

    assert(config->tolerances.rtol == 1e-8);
    assert(config->tolerances.atol[0] == 1e-8);
    assert(config->tolerances.atol_len == 1);

    assert(config->ode_expr.y_count == 1);
    assert(config->ode_expr.p_count == 2);

    // States and parameters are indexed from zero, as the evaluator registers them.
    char *exp_expr = "p0 * y0 * (1 - y0 / p1)";
    int i = 0;

    while (exp_expr[i] != '\0')
    {
        assert(exp_expr[i] == config->ode_expr.exprs[0][i]);
        i++;
    }

    assert(config->y0.len == 0);
    assert(config->y0.array == NULL);
    assert(config->estimation_initial_condition == ESTIMATION_IC_DATA);

    // Neither key is in the file.
    assert(config->parallel.parallel_fits == 0);
    assert(config->parallel.sacess_workers == 0);

    // The solver settings sacess gets come from the same file.
    const SacessConf *sacess = get_sacess_conf(context);
    assert(sacess != NULL);
#ifdef MPI
    assert(sacess->method == SACESS_METHOD_SACESS);
#else
    assert(sacess->method == SACESS_METHOD_ESS_SEQ);
#endif
    assert(sacess->dim == config->ode_expr.p_count);
    assert(sacess->n_init_solutions >= 1);
    // No vtr in the file: sacess never stops on the cost value.
    assert(sacess->vtr == -DBL_MAX);
    assert(get_sacess_conf(NULL) == NULL);

    destroy_cuqdyn_context(context);

    return 0;
}
