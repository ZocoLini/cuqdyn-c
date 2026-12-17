// The scale to generate random solutions: which variables are in logarithm, the
// values that come out, and the solutions of a whole fit.

#include <assert.h>
#include <math.h>
#include <method_module/common_solver_operations.h>
#include <method_module/structure_paralleltestbed.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "config.h"
#include "cuqdyn.h"
#include "data_reader.h"
#include "ess_solver.h"
#include "example_files.h"

enum
{
    NORMAL,
    LOGARITHM
};

typedef struct
{
    double lower, upper;
    int scale;
    double translation;
} Row;

static const Row table[] = {
        // Positive
        {10.8, 270.7, LOGARITHM, 0.0},
        {1.0, 12.0, LOGARITHM, 0.0},
        {5e-8, 2e-6, LOGARITHM, 0.0},
        {0.5, 4.0, LOGARITHM, 0.0},
        // A negative lower bound is moved to 1
        {-5.0, 0.0, LOGARITHM, 6.0},
        {-2.0, 2.0, LOGARITHM, 3.0},
        {-1e5, -1.0, LOGARITHM, 100001.0},
        // A zero is moved to 1e-6, or to 1e-6 times upper if upper is less than 1
        {0.0, 200.0, LOGARITHM, 1e-6},
        {0.0, 1.0, LOGARITHM, 1e-6},
        {0.0, 0.1, LOGARITHM, 1e-7},
        {0.0, 1e-7, LOGARITHM, 1e-13},
        // Fixed
        {3.0, 3.0, NORMAL, 0.0},
        {0.0, 0.0, NORMAL, 0.0},
        {-2.0, -2.0, NORMAL, 0.0},
        // Too extreme for the logarithm
        {0.0, 1e-305, NORMAL, 0.0},
        {0.0, INFINITY, NORMAL, 0.0},
};
enum
{
    N_ROWS = sizeof(table) / sizeof(table[0])
};

static experiment_total *new_experiment(double *min, double *max, int log_scale)
{
    experiment_total *exp = calloc(1, sizeof(experiment_total));
    exp->test.bench.dim = N_ROWS;
    exp->test.bench.min_dom = min;
    exp->test.bench.max_dom = max;
    exp->test._log = log_scale;
    set_random_scales(exp);
    return exp;
}

static void destroy_experiment(experiment_total *exp)
{
    free(exp->test.bench.logindex);
    free(exp->test.bench.log_translation);
    free(exp->test.bench.log_min_dom);
    free(exp->test.bench.log_max_dom);
    free(exp);
}

static void test_table(void)
{
    double min[N_ROWS], max[N_ROWS], lower[N_ROWS], upper[N_ROWS], x[N_ROWS];
    for (int i = 0; i < N_ROWS; ++i)
    {
        min[i] = table[i].lower;
        max[i] = table[i].upper;
    }

    experiment_total *exp = new_experiment(min, max, 1);
    randombounds_(exp, lower, upper);

    for (int step = 0; step <= 1000; ++step)
    {
        const double u = step / 1000.0;
        for (int i = 0; i < N_ROWS; ++i)
        {
            x[i] = isinf(upper[i]) ? upper[i] : lower[i] + u * (upper[i] - lower[i]);
        }
        randomtonormal_(exp, x);
        for (int i = 0; i < N_ROWS; ++i)
        {
            assert(x[i] >= min[i] && x[i] <= max[i]);
            if (step == 500)
            {
                const double translation = table[i].translation;
                const double middle = table[i].scale == LOGARITHM
                                              ? sqrt((min[i] + translation) * (max[i] + translation)) - translation
                                              : (min[i] + max[i]) / 2.0;
                printf("[%g, %g]: %s, translation %g, middle %g\n", min[i], max[i],
                       exp->test.bench.logindex[i] ? "logarithm" : "normal", exp->test.bench.log_translation[i], x[i]);
                assert(exp->test.bench.logindex[i] == table[i].scale);
                assert(fabs(exp->test.bench.log_translation[i] - translation) <= 1e-12 * translation);
                assert(isinf(x[i]) || fabs(x[i] - middle) <= 1e-9 * fabs(middle));
            }
            // The draw reaches both bounds
            if ((step == 0 && !isinf(upper[i])) || step == 1000)
            {
                const double bound = step == 0 ? min[i] : max[i];
                assert(isinf(bound) || fabs(x[i] - bound) <= 1e-12 * fmax(fabs(min[i]), fabs(max[i])) + 1e-300);
            }
        }
    }
    destroy_experiment(exp);

    // Without log_scale nothing is in logarithm
    exp = new_experiment(min, max, 0);
    randombounds_(exp, lower, upper);
    for (int i = 0; i < N_ROWS; ++i)
    {
        assert(exp->test.bench.logindex[i] == NORMAL && lower[i] == min[i] && upper[i] == max[i]);
    }
    destroy_experiment(exp);
}

// The linker sends here every random solution of a fit (see CMakeLists.txt): each
// one that is generated has to go back to the normal scale before the next one
static double solutions[100000][2];
static int n_solutions;
static int fitting;
static int in_random_scale;

// The linker needs these names
// NOLINTBEGIN(bugprone-reserved-identifier)
void __real_randomtonormal_(void *exp, double *x);
void __wrap_randomtonormal_(void *exp, double *x)
{
    __real_randomtonormal_(exp, x);
    if (!fitting)
    {
        return;
    }
    assert(in_random_scale);
    in_random_scale = 0;
    if (n_solutions < 100000)
    {
        memcpy(solutions[n_solutions++], x, sizeof(solutions[0]));
    }
}

void __real___common_functions_MOD_random_vector_seed(void *exp, void *x, void *d, void *lower, void *upper);
void __wrap___common_functions_MOD_random_vector_seed(void *exp, void *x, void *d, void *lower, void *upper)
{
    assert(!in_random_scale);
    in_random_scale = 1;
    __real___common_functions_MOD_random_vector_seed(exp, x, d, lower, upper);
}

void __real___common_functions_MOD_random_vector_5(void *exp, void *x, void *d, void *lower, void *upper, void *part);
void __wrap___common_functions_MOD_random_vector_5(void *exp, void *x, void *d, void *lower, void *upper, void *part)
{
    assert(!in_random_scale);
    in_random_scale = 1;
    __real___common_functions_MOD_random_vector_5(exp, x, d, lower, upper, part);
}
// NOLINTEND(bugprone-reserved-identifier)

static N_Vector fit(const char *conf)
{
    CuqDynContext context = init_cuqdyn_context_from_file(conf, NULL);
    CuqdynData data;
    assert(read_data_file(example_data("logistic"), &data) == 0);

    n_solutions = 0;
    fitting = 1;
    N_Vector parameters = execute_ess_solver(get_sacess_conf(context), "output", data.times, data.observed_data,
                                             data.initial_values, NULL, data.observed_idx, ESS_COMM_WORLD);
    fitting = 0;
    assert(!in_random_scale);

    free(data.observed_idx);
    destroy_cuqdyn_context(context);
    return parameters;
}

// The bounds of the logistic model are [0, 1] and [0, 200], both translated by 1e-6
static void test_fit(void)
{
    N_Vector parameters = fit(example_conf("logistic"));

    // How many, and how many below the middle of each draw
    int counts[3] = {n_solutions, 0, 0};
    for (int i = 0; i < n_solutions; ++i)
    {
        assert(solutions[i][0] >= 0.0 && solutions[i][0] <= 1.0);
        assert(solutions[i][1] >= 0.0 && solutions[i][1] <= 200.0);
        counts[1] += solutions[i][0] < 1e-3;
        counts[2] += solutions[i][1] < sqrt(200e-6);
    }
#ifdef MPI
    MPI_Allreduce(MPI_IN_PLACE, counts, 3, MPI_INT, MPI_SUM, MPI_COMM_WORLD);
#endif
    const double below_1 = (double) counts[1] / counts[0];
    const double below_2 = (double) counts[2] / counts[0];
    printf("%d random solutions, %g and %g below the middle\n", counts[0], below_1, below_2);
    // More than the 25 of the start: the ones that replace stuck or repeated solutions too
    assert(counts[0] > 25);
    assert(below_1 > 0.3 && below_1 < 0.7);
    assert(below_2 > 0.3 && below_2 < 0.7);

    N_VDestroy(parameters);
}

// The file of tests/data runs eSS_seq, which an MPI build refuses
#ifndef MPI
// The logistic model with the first parameter negative
static void test_negative_bounds(void)
{
    N_Vector parameters = fit(TEST_DATA_DIR "/random_scale/negative-bounds.json");
    printf("negative bounds: %g %g\n", NV_Ith_S(parameters, 0), NV_Ith_S(parameters, 1));
    assert(fabs(NV_Ith_S(parameters, 0) + 0.1103) < 1e-3);
    assert(fabs(NV_Ith_S(parameters, 1) - 102.8) < 0.5);
    N_VDestroy(parameters);
}
#endif

int main(int argc, char **argv)
{
#ifdef MPI
    MPI_Init(&argc, &argv);
#endif

    setenv("SACESS_SEED", "1", 0);

    test_table();
    test_fit();
#ifndef MPI
    test_negative_bounds();
#endif

#ifdef MPI
    MPI_Finalize();
#endif
    return 0;
}
