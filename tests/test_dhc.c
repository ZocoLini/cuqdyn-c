// The local solver dhc with a cost that can be NaN.

#include <assert.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

#include "method_module/structure_paralleltestbed.h"

void call_dhc(void *exp, int *dim, int *tolerance, void *(*fitnessfunction)(double *, void *), double *x, double *value,
              long *numeval) __asm__("__localsolverinterfacec_MOD_calldhcinterface");

// A parabola with its minimum in (0.5, 0.5). It is NaN for x[0] > 0.6
static void *parabola(double *x, void *data)
{
    (void) data;
    output_function *res = calloc(1, sizeof(output_function));
    const double a = x[0] - 0.5;
    const double b = x[1] - 0.5;
    res->value = x[0] > 0.6 ? NAN : 1.0 + a * a + b * b;
    return res;
}

static void run(experiment_total *exp, const double x0, const double x1)
{
    int dim = 2;
    int tolerance = 2;
    double x[2] = {x0, x1};
    double value = 0.0;
    long evals = 0;

    call_dhc(exp, &dim, &tolerance, parabola, x, &value, &evals);
    printf("from (%g, %g): (%g, %g), cost %g, %ld evaluations\n", x0, x1, x[0], x[1], value, evals);
    assert(isfinite(value) && value < 1.01);
    assert(x[0] <= 0.6);
}

int main(void)
{
    experiment_total *exp = calloc(1, sizeof(experiment_total));
    parallelization_strategy strategy = {.NPROC = 1};
    double min_dom[2] = {0.0, 0.0};
    double max_dom[2] = {1.0, 1.0};
    exp->par_st = &strategy; // the MPI build reads it
    exp->test.bench.dim = 2;
    exp->test.bench.min_dom = min_dom;
    exp->test.bench.max_dom = max_dom;

    run(exp, 0.2, 0.2);
    run(exp, 0.55, 0.9);
    // The first point is NaN too
    run(exp, 0.65, 0.5);

    free(exp);
    return 0;
}
