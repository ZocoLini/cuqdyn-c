#include <float.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>

#include "config.h"
#include "data_reader.h"
#include "example_files.h"
#include "functions.h"
#include "matlab.h"
#include "method_module/evaluationinterface.h"
#include "method_module/structure_paralleltestbed.h"
#include "sunmatrix/sunmatrix_dense.h"

#ifdef MPI
#include <mpi.h>
#endif

#define MODEL "alpha-pinene"

int main(int argc, char **argv)
{
#ifdef MPI
    // create_expetiment_struct talks over the communicator it is given.
    MPI_Init(&argc, &argv);
#else
    (void) argc;
    (void) argv;
#endif

    CuqDynContext context = init_cuqdyn_context_from_file(example_conf(MODEL), example_solver_override(MODEL));

    CuqdynData data;
    assert(read_data_file(example_data(MODEL), &data) == 0);

    N_Vector texp = data.times;
    SUNMatrix yexp = data.observed_data;
    N_Vector initial_values = copy_matrix_row(yexp, 0, 0, SM_ROWS_D(yexp));

    experiment_total *exp_total = malloc(sizeof(experiment_total));
    create_expetiment_struct(get_sacess_conf(context), &exp_total[0], 1, 0, "output", 1, texp, yexp, initial_values,
                             SACESS_COMM_WORLD);
    exp_total[0].observed_idx = data.observed_idx;

    double x[5] = {1.0, 1.0, 1.0, 1.0, 1.0};

    output_function *out = obj_func(x, exp_total);

    printf("Value %lf\n", out->value);
    assert(isfinite(out->value) && out->value < DBL_MAX);
    const int size_r = out->size_r;
    assert(size_r == SM_ROWS_D(yexp) * SM_COLUMNS_D(yexp));

    deallocateoutputfunction_(out, exp_total);

    // A point that cannot be evaluated costs DBL_MAX, whatever the reason, so
    // the optimiser drops it instead of the run stopping. One CVODES step is
    // not enough to reach the first data time, so the integration fails.
    const char *caller_steps = getenv("CUQDYN_CVODES_MAX_NUM_STEPS");
    char *saved_steps = caller_steps != NULL ? strdup(caller_steps) : NULL;
    setenv("CUQDYN_CVODES_MAX_NUM_STEPS", "1", 1);
    out = obj_func(x, exp_total);
    if (saved_steps != NULL)
    {
        setenv("CUQDYN_CVODES_MAX_NUM_STEPS", saved_steps, 1);
        free(saved_steps);
    }
    else
    {
        unsetenv("CUQDYN_CVODES_MAX_NUM_STEPS");
    }
    assert(out->value == DBL_MAX && out->J[0] == DBL_MAX);
    assert(out->size_r == size_r && out->g == NULL);
    for (int k = 0; k < out->size_r; ++k)
    {
        assert(out->R[k] == DBL_MAX);
    }
    deallocateoutputfunction_(out, exp_total);

    // Same for a NaN parameter, which CVODES cannot integrate either.
    double x_nan[5] = {NAN, 1.0, 1.0, 1.0, 1.0};
    out = obj_func(x_nan, exp_total);
    assert(out->value == DBL_MAX);
    for (int k = 0; k < out->size_r; ++k)
    {
        assert(out->R[k] == DBL_MAX);
    }
    deallocateoutputfunction_(out, exp_total);

    // And for an integration that succeeds but leaves a cost that is not
    // finite, here through an infinite data point.
    const sunrealtype saved_point = SM_ELEMENT_D(exp_total[0].yexp, 0, 1);
    SM_ELEMENT_D(exp_total[0].yexp, 0, 1) = INFINITY;
    out = obj_func(x, exp_total);
    SM_ELEMENT_D(exp_total[0].yexp, 0, 1) = saved_point;
    assert(out->value == DBL_MAX);
    for (int k = 0; k < out->size_r; ++k)
    {
        assert(out->R[k] == DBL_MAX);
    }
    deallocateoutputfunction_(out, exp_total);

    // And the next good point is evaluated as usual.
    out = obj_func(x, exp_total);
    assert(isfinite(out->value) && out->value < DBL_MAX);
    deallocateoutputfunction_(out, exp_total);
    destroyexp(exp_total);
    free(exp_total);
    N_VDestroy(data.initial_values);
    free(data.observed_idx);
    destroy_cuqdyn_context(context);

#ifdef MPI
    MPI_Finalize();
#endif

    return 0;
}
