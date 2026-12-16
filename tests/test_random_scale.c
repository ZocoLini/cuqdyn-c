// The scale to generate random solutions: the table of random_in_log, the values
// that come out of it, and the solutions of a whole fit.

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
    double shift;
    /// The value in the middle of the draw
    double middle;
} Row;

static const Row table[] = {
        // Fixed
        {3.0, 3.0, NORMAL, 0.0, 3.0},
        {0.0, 0.0, NORMAL, 0.0, 0.0},
        // Negative lower bound
        {-5.0, 0.0, NORMAL, 0.0, -2.5},
        {-2.0, 2.0, NORMAL, 0.0, 0.0},
        {-1.0, 1000.0, NORMAL, 0.0, 499.5},
        {-1e5, -1.0, NORMAL, 0.0, -50000.5},
        // Positive, at least 10 times bigger
        {10.8, 270.7, LOGARITHM, 0.0, 54.0699},
        {1.0, 12.0, LOGARITHM, 0.0, 3.4641},
        {0.1, 1.0, LOGARITHM, 0.0, 0.316228},
        {0.004, 0.04, LOGARITHM, 0.0, 0.0126491},
        {5e-8, 2e-6, LOGARITHM, 0.0, 3.16228e-7},
        // Positive, less than 10 times bigger
        {0.5, 4.0, NORMAL, 0.0, 2.25},
        {1.0, 5.0, NORMAL, 0.0, 3.0},
        {1.0, 9.99, NORMAL, 0.0, 5.495},
        // Zero, with upper >= 10 or upper <= 0.1
        {0.0, 1e-7, LOGARITHM, 1e-14, 3.16128e-11},
        {0.0, 0.1, LOGARITHM, 0.01, 0.0231662},
        {0.0, 10.0, LOGARITHM, 1.0, 2.31662},
        {0.0, 200.0, LOGARITHM, 1.0, 13.1774},
        // Zero, with upper between 0.1 and 10
        {0.0, 1.0, NORMAL, 0.0, 0.5},
        {0.0, 0.11, NORMAL, 0.0, 0.055},
        {0.0, 9.99, NORMAL, 0.0, 4.995},
        // Too extreme for the logarithm
        {0.0, 1e-200, NORMAL, 0.0, 5e-201},
        {0.0, INFINITY, NORMAL, 0.0, INFINITY},
};
enum
{
    N_ROWS = sizeof(table) / sizeof(table[0])
};

static experiment_total *new_experiment(double *min, double *max, int log_scale, int int_var, int bin_var)
{
    experiment_total *exp = calloc(1, sizeof(experiment_total));
    exp->test.bench.dim = N_ROWS;
    exp->test.bench.min_dom = min;
    exp->test.bench.max_dom = max;
    exp->test._log = log_scale;
    exp->test.int_var = int_var;
    exp->test.bin_var = bin_var;
    set_random_scales(exp);
    return exp;
}

static void destroy_experiment(experiment_total *exp)
{
    free(exp->test.bench.logindex);
    free(exp->test.bench.log_shift);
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

    experiment_total *exp = new_experiment(min, max, 1, 0, 0);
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
                printf("[%g, %g]: %s, shift %g, middle %g\n", min[i], max[i],
                       exp->test.bench.logindex[i] ? "logarithm" : "normal", exp->test.bench.log_shift[i], x[i]);
                assert(exp->test.bench.logindex[i] == table[i].scale);
                assert(fabs(exp->test.bench.log_shift[i] - table[i].shift) <= 1e-12 * table[i].shift);
                assert(isinf(x[i]) || fabs(x[i] - table[i].middle) <= 1e-5 * fabs(table[i].middle));
            }
            // The draw reaches both bounds
            if ((step == 0 && !isinf(upper[i])) || step == 1000)
            {
                const double bound = step == 0 ? min[i] : max[i];
                assert(isinf(bound) || fabs(x[i] - bound) <= 1e-12 * fabs(max[i]) + 1e-300);
            }
        }
    }
    destroy_experiment(exp);

    // Without log_scale nothing is in logarithm, nor the last variables if they are integer or binary
    exp = new_experiment(min, max, 0, 0, 0);
    randombounds_(exp, lower, upper);
    for (int i = 0; i < N_ROWS; ++i)
    {
        assert(exp->test.bench.logindex[i] == NORMAL && lower[i] == min[i] && upper[i] == max[i]);
    }
    destroy_experiment(exp);

    exp = new_experiment(min, max, 1, N_ROWS - 8, 1);
    for (int i = 0; i < N_ROWS; ++i)
    {
        assert(exp->test.bench.logindex[i] == (i < 7 ? table[i].scale : NORMAL));
    }
    destroy_experiment(exp);
}

// The linker sends here every random solution of a fit (see CMakeLists.txt): each
// one that is generated has to go back to the normal scale before the next one
static double solutions[100000][2];
static int n_solutions;
static int fitting;
static int in_random_scale;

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

// The bounds of the logistic model are [0, 1], normal, and [0, 200], logarithm with a shift of 1
static void test_fit(void)
{
    N_Vector parameters = fit(example_conf("logistic"));

    // How many, and how many below the middle of each draw
    int counts[3] = {n_solutions, 0, 0};
    for (int i = 0; i < n_solutions; ++i)
    {
        assert(solutions[i][0] >= 0.0 && solutions[i][0] <= 1.0);
        assert(solutions[i][1] >= 0.0 && solutions[i][1] <= 200.0);
        counts[1] += solutions[i][0] < 0.5;
        counts[2] += solutions[i][1] < sqrt(201.0) - 1.0;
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
