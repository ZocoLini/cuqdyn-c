// The local solver nl2sol: with the Jacobian, and with finite differences.

#include <assert.h>
#include <float.h>
#include <math.h>
#include <nvector/nvector_serial.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sunmatrix/sunmatrix_dense.h>

#ifdef MPI
#include <mpi.h>
#endif

#include "config.h"
#include "data_reader.h"
#include "ess_solver.h"
#include "example_files.h"
#include "functions.h"
#include "method_module/evaluationinterface.h"
#include "method_module/structure_paralleltestbed.h"

void callnl2sol_(void *exp, void *(*fitnessfunction)(double *, void *), double *x0, long *neval, long *maxevals,
                 long *iter, int *NPROC, int *opt);

static int jacobian_calls;
static int function_calls;
static const double *lower;
static const double *upper;

static void check_bounds(const double *x, const int p)
{
    for (int i = 0; i < p; ++i)
    {
        assert(x[i] >= lower[i] && x[i] <= upper[i]);
    }
}

static output_function *new_output(const int n)
{
    output_function *res = calloc(1, sizeof(output_function));
    res->size_r = n;
    res->R = malloc(n * sizeof(double));
    res->size_j = 1;
    res->J = calloc(1, sizeof(double));
    return res;
}

static void set_value(output_function *res)
{
    for (int i = 0; i < res->size_r; ++i)
    {
        res->value += res->R[i] * res->R[i];
    }
}

// An exponential decay whose parameters are 2 and 3e-7
#define DECAY_N 12
static void *decay(double *x, void *data)
{
    (void) data;
    ++function_calls;
    check_bounds(x, 2);
    output_function *res = new_output(DECAY_N);
    for (int i = 0; i < DECAY_N; ++i)
    {
        const double t = i * 5e5;
        res->R[i] = x[0] * exp(-x[1] * t) - 2.0 * exp(-3e-7 * t);
    }
    set_value(res);
    return res;
}

static int decay_jacobian(double *x, void *data, double *dr)
{
    (void) data;
    ++jacobian_calls;
    for (int i = 0; i < DECAY_N; ++i)
    {
        const double t = i * 5e5;
        dr[i] = exp(-x[1] * t);
        dr[DECAY_N + i] = -x[0] * t * exp(-x[1] * t);
    }
    return 0;
}

static int failing_jacobian(double *x, void *data, double *dr)
{
    (void) x;
    (void) data;
    (void) dr;
    ++jacobian_calls;
    return 1;
}

// Rosenbrock that cannot be evaluated for x[0] > 1.5
static void *rosenbrock(double *x, void *data)
{
    (void) data;
    ++function_calls;
    check_bounds(x, 2);
    output_function *res = new_output(2);
    if (x[0] > 1.5)
    {
        res->value = res->R[0] = res->R[1] = DBL_MAX;
        return res;
    }
    res->R[0] = 10.0 * (x[1] - x[0] * x[0]);
    res->R[1] = 1.0 - x[0];
    set_value(res);
    return res;
}

static double cost_at(void *(*f)(double *, void *), double *x, experiment_total *exp)
{
    output_function *res = f(x, exp);
    const double cost = res->value;
    deallocateoutputfunction_(res, exp);
    return cost;
}

static void run(experiment_total *exp, void *(*f)(double *, void *), double *x, const int use_jacobian, long maxevals)
{
    long evals = 0;
    long iterations = 100;
    int nproc = 1;
    int opt = use_jacobian;

    function_calls = 0;
    jacobian_calls = 0;
    callnl2sol_(exp, f, x, &evals, &maxevals, &iterations, &nproc, &opt);
    printf("jacobian=%d: x = %g %g, %ld evaluations (%d of the Jacobian)\n", use_jacobian, x[0], x[1], evals,
           jacobian_calls);
    assert(evals == function_calls + jacobian_calls);
    assert(evals <= maxevals);
}

static void set_bounds(experiment_total *exp, double *min_dom, double *max_dom)
{
    exp->test.bench.min_dom = min_dom;
    exp->test.bench.max_dom = max_dom;
    lower = min_dom;
    upper = max_dom;
}

static void test_small_problems(void)
{
    experiment_total *exp = calloc(1, sizeof(experiment_total));
    exp->test.bench.dim = 2;

    double decay_min[2] = {0.1, 1e-8};
    double decay_max[2] = {10.0, 1e-5};
    set_bounds(exp, decay_min, decay_max);

    for (int use_jacobian = 0; use_jacobian < 2; ++use_jacobian)
    {
        exp->jacobian = decay_jacobian;
        double x[2] = {5.0, 1e-6};
        run(exp, decay, x, use_jacobian, 500);
        assert(fabs(x[0] - 2.0) < 1e-5 && fabs(x[1] - 3e-7) < 1e-11);
        assert(use_jacobian ? jacobian_calls > 0 : jacobian_calls == 0);
    }

    // Without a Jacobian, or if it fails, it uses finite differences
    exp->jacobian = NULL;
    double x[2] = {5.0, 1e-6};
    run(exp, decay, x, 1, 500);
    assert(fabs(x[0] - 2.0) < 1e-5 && fabs(x[1] - 3e-7) < 1e-11 && jacobian_calls == 0);

    exp->jacobian = failing_jacobian;
    x[0] = 5.0;
    x[1] = 1e-6;
    run(exp, decay, x, 1, 500);
    assert(fabs(x[0] - 2.0) < 1e-5 && fabs(x[1] - 3e-7) < 1e-11 && jacobian_calls > 0);

    // With bounds that start at zero and are much bigger than the parameter
    double zero_min[2] = {0.0, 0.0};
    double wide_max[2] = {10.0, 100.0};
    set_bounds(exp, zero_min, wide_max);
    x[0] = 5.0;
    x[1] = 1e-6;
    run(exp, decay, x, 0, 50);
    assert(fabs(x[0] - 2.0) < 1e-5 && fabs(x[1] - 3e-7) < 1e-11);

    // From a zero
    set_bounds(exp, zero_min, decay_max);
    exp->jacobian = decay_jacobian;
    for (int use_jacobian = 0; use_jacobian < 2; ++use_jacobian)
    {
        x[0] = 5.0;
        x[1] = 0.0;
        run(exp, decay, x, use_jacobian, 500);
        assert(fabs(x[0] - 2.0) < 1e-5 && fabs(x[1] - 3e-7) < 1e-11);
    }
    set_bounds(exp, decay_min, decay_max);

    // From a corner of the bounds
    x[0] = 10.0;
    x[1] = 1e-5;
    run(exp, decay, x, 0, 500);
    check_bounds(x, 2);
    assert(cost_at(decay, x, exp) < cost_at(decay, decay_max, exp));

    // With few evaluations it returns the best point, never a worse one
    for (long maxevals = 1; maxevals < 25; ++maxevals)
    {
        double start[2] = {5.0, 1e-6};
        x[0] = start[0];
        x[1] = start[1];
        run(exp, decay, x, 0, maxevals);
        assert(cost_at(decay, x, exp) <= cost_at(decay, start, exp));
    }

    // Neither when the Jacobian fails
    exp->jacobian = failing_jacobian;
    for (long maxevals = 1; maxevals < 40; ++maxevals)
    {
        x[0] = 0.8;
        x[1] = 1e-6;
        run(exp, decay, x, 1, maxevals);
    }

    // A region that cannot be evaluated
    double rosen_min[2] = {-5.0, -5.0};
    double rosen_max[2] = {5.0, 5.0};
    set_bounds(exp, rosen_min, rosen_max);
    x[0] = -1.2;
    x[1] = 1.0;
    run(exp, rosenbrock, x, 0, 500);
    assert(fabs(x[0] - 1.0) < 1e-4 && fabs(x[1] - 1.0) < 1e-4);

    // And a start inside it: the point does not change
    x[0] = 3.0;
    x[1] = 1.0;
    run(exp, rosenbrock, x, 0, 500);
    assert(x[0] == 3.0 && x[1] == 1.0);

    free(exp);
}

static experiment_total *new_experiment(CuqDynContext context, const CuqdynData *data)
{
    N_Vector initial_values = N_VClone(data->initial_values);
    N_VScale(1.0, data->initial_values, initial_values);

    experiment_total *exp = malloc(sizeof(experiment_total));
    create_expetiment_struct(get_sacess_conf(context), exp, 1, 0, "output", 1, data->times, data->observed_data,
                             initial_values, SACESS_COMM_WORLD);
    assert(exp->jacobian == NULL);
    exp->observed_idx = data->observed_idx;
    return exp;
}

static void destroy_experiment(experiment_total *exp, const CuqdynData *data)
{
    // destroyexp frees the times, the observed data and initial_values
    if (data->all_state_data != data->observed_data)
    {
        SUNMatDestroy(data->all_state_data);
    }
    destroyexp(exp);
    free(exp);
    N_VDestroy(data->initial_values);
    free(data->observed_idx);
}

// obj_jacobian against central differences of the residuals of obj_func. sigma, if
// there is one, has a value for each observed state.
static void check_model_jacobian(const char *model, double *sigma)
{
    CuqDynContext context = init_cuqdyn_context_from_file(example_conf(model), NULL);
    CuqdynData data;
    assert(read_data_file(example_data(model), &data) == 0);

    CostOptions *cost = &get_cuqdyn_conf(context)->cost;
    const CostOptions saved_cost = *cost;
    if (sigma != NULL)
    {
        cost->residual_model = RESIDUAL_MODEL_KNOWN_SIGMA;
        cost->sigma = sigma;
        cost->sigma_len = (int) SM_ROWS_D(data.observed_data);
    }

    experiment_total *exp = new_experiment(context, &data);

    const int p = exp->test.bench.dim;
    double *x = malloc(p * sizeof(double));
    for (int i = 0; i < p; ++i)
    {
        const double min = exp->test.bench.min_dom[i];
        const double max = exp->test.bench.max_dom[i];
        x[i] = min > 0.0 ? sqrt(min * max) : min + 0.4 * (max - min);
    }

    output_function *res = obj_func(x, exp);
    const int n = res->size_r;
    deallocateoutputfunction_(res, exp);

    double *dr = malloc((size_t) n * p * sizeof(double));
    assert(obj_jacobian(x, exp, dr) == 0);

    double worst = 0.0;
    for (int k = 0; k < p; ++k)
    {
        const double value = x[k];
        const double h = 1e-3 * fabs(value);
        x[k] = value + h;
        output_function *above = obj_func(x, exp);
        x[k] = value - h;
        output_function *below = obj_func(x, exp);
        x[k] = value;

        double difference = 0.0;
        double norm = 0.0;
        for (int i = 0; i < n; ++i)
        {
            const double expected = (above->R[i] - below->R[i]) / (2.0 * h);
            difference += pow(dr[(size_t) k * n + i] - expected, 2);
            norm += expected * expected;
        }
        deallocateoutputfunction_(above, exp);
        deallocateoutputfunction_(below, exp);
        worst = fmax(worst, sqrt(difference / fmax(norm, DBL_MIN)));
    }
    printf("%s: the Jacobian differs %.2e from central differences\n", model, worst);
    assert(worst < 1e-2);

    free(dr);
    free(x);
    *cost = saved_cost;
    destroy_experiment(exp, &data);
    destroy_cuqdyn_context(context);
}

// The files of tests/data/nl2sol run eSS_seq, which an MPI build refuses
#ifndef MPI

// Parameters of 3e-6 and 1.5e-6 between 0 and 1: the steps must follow the parameters, not the bounds
static void test_small_parameters(void)
{
    CuqDynContext context = init_cuqdyn_context_from_file(TEST_DATA_DIR "/nl2sol/small-parameters.json", NULL);
    CuqdynData data;
    assert(read_data_file(TEST_DATA_DIR "/nl2sol/small-parameters.txt", &data) == 0);
    experiment_total *exp = new_experiment(context, &data);
    exp->jacobian = obj_jacobian;

    double starts[][2] = {{1e-6, 7.5e-7}, {1.5e-5, 1.2e-5}, {1e-6, 0.0}, {0.0, 0.0}};
    for (int i = 0; i < 4; ++i)
    {
        for (int opt = 0; opt < 2; ++opt)
        {
            double x[2] = {starts[i][0], starts[i][1]};
            long evals = 0;
            long maxevals = 200;
            long iterations = 100;
            int nproc = 1;
            callnl2sol_(exp, obj_func, x, &evals, &maxevals, &iterations, &nproc, &opt);
            printf("small parameters, jacobian=%d, from %g %g: %g %g, %ld evaluations\n", opt, starts[i][0],
                   starts[i][1], x[0], x[1], evals);
            assert(fabs(x[0] - 3e-6) < 1e-9 && fabs(x[1] - 1.5e-6) < 1e-9);
            assert(evals < 100);
        }
    }

    destroy_experiment(exp, &data);
    destroy_cuqdyn_context(context);
}

// The linker sends here the calls to obj_jacobian of the library (see CMakeLists.txt)
static int model_jacobian_calls;
// The linker needs these names
// NOLINTBEGIN(bugprone-reserved-identifier)
int __real_obj_jacobian(double *x, void *data, double *dr);
int __wrap_obj_jacobian(double *x, void *data, double *dr)
{
    ++model_jacobian_calls;
    return __real_obj_jacobian(x, data, dr);
}
// NOLINTEND(bugprone-reserved-identifier)

// A whole fit with the solver of the configuration file. Returns its cost.
static double fit(const char *solver_file)
{
    CuqDynContext context = init_cuqdyn_context_from_file(example_conf("lotka-volterra-partobs"), solver_file);
    CuqdynData data;
    assert(read_data_file(example_data("lotka-volterra-partobs"), &data) == 0);

    N_Vector times = N_VClone(data.times);
    N_VScale(1.0, data.times, times);
    SUNMatrix observed = SUNMatClone(data.observed_data);
    SUNMatCopy(data.observed_data, observed);
    N_Vector initial_values = N_VClone(data.initial_values);
    N_VScale(1.0, data.initial_values, initial_values);

    model_jacobian_calls = 0;
    N_Vector parameters = execute_ess_solver(get_sacess_conf(context), "output", times, observed, initial_values, NULL,
                                             data.observed_idx, ESS_COMM_WORLD);

    experiment_total *exp = new_experiment(context, &data);
    const double cost = cost_at(obj_func, NV_DATA_S(parameters), exp);
    printf("%s: cost %.6f, %d calls to the Jacobian\n", solver_file, cost, model_jacobian_calls);

    N_VDestroy(parameters);
    destroy_experiment(exp, &data);
    destroy_cuqdyn_context(context);
    return cost;
}

static void test_solver_names(void)
{
    setenv("SACESS_SEED", "1", 0);

    const double with_jacobian = fit(TEST_DATA_DIR "/nl2sol/dn2gb.json");
    assert(model_jacobian_calls > 0);
    const double with_differences = fit(TEST_DATA_DIR "/nl2sol/dn2fb.json");
    assert(model_jacobian_calls == 0);

    // The best cost known is 27.854
    assert(with_jacobian < 27.87 && with_differences < 27.87);
}

#endif

int main(int argc, char **argv)
{
#ifdef MPI
    MPI_Init(&argc, &argv);
#else
    (void) argc;
    (void) argv;
#endif

    test_small_problems();

    double sigma[2] = {0.5, 4.0};
    check_model_jacobian("logistic", NULL);
    check_model_jacobian("lotka-volterra", NULL);
    check_model_jacobian("lotka-volterra", sigma);
    check_model_jacobian("lotka-volterra-partobs", NULL);
    check_model_jacobian("alpha-pinene-partobs", NULL);
    check_model_jacobian("linear-cascade3-partobs", NULL);

#ifndef MPI
    test_small_parameters();
    test_solver_names();
#endif

#ifdef MPI
    MPI_Finalize();
#endif

    return 0;
}
