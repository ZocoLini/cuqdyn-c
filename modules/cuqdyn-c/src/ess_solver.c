#include "ess_solver.h"

#include <functions.h>
#include <method_module/structure_paralleltestbed.h>
#include <nvector/nvector_serial.h>
#include <stdlib.h>
#include <unistd.h>

#include "config.h"
#include "cuqdyn.h"
#include "method_module/common_solver_operations.h"
#include "method_module/solversinterface.h"

#ifdef MPI
#include <mpi.h>
#endif

N_Vector execute_ess_solver(const struct SacessConf *sacess_conf, const char *path, N_Vector texp, SUNMatrix yexp,
                            N_Vector initial_condition, N_Vector initial_params, int *observed_idx, EssComm comm)
{
    experiment_total *exptotal;
    result_solver result;
    int init;

    int nproc;
    int rank;

    CuqdynConf *conf = get_cuqdyn_conf(get_cuqdyn_context());

#ifdef MPI
    MPI_Comm_size(comm, &nproc);
    MPI_Comm_rank(comm, &rank);
#else
    nproc = 1;
    rank = 0;
#endif

    exptotal = (experiment_total *) malloc(sizeof(experiment_total));
    init = 1;
    create_expetiment_struct(sacess_conf, &exptotal[0], nproc, rank, path, init, texp, yexp, initial_condition, comm);

    if (initial_params != NULL)
    {
        for (int i = 0; i < NV_LENGTH_S(initial_params); i++)
        {
            exptotal[0].test.bench.X0[0][i] = NV_Ith_S(initial_params, i);
        }
    }

    // INIT RESULT STRUCT
    init_result_data(&result, exptotal->test.bench.dim);

    for (int i = 0; i < conf->ode_expr.p_count; ++i)
    {
        exptotal[0].test.bench.min_dom[i] /= conf->time_scaling;
        exptotal[0].test.bench.max_dom[i] /= conf->time_scaling;

        if (initial_params == NULL)
        {
            exptotal[0].test.bench.X0[0][i] /= conf->time_scaling;
        }
    }

    // The objective compares only the measured states.
    exptotal[0].observed_idx = observed_idx;
    set_random_scales(&exptotal[0]);
    exptotal[0].jacobian = obj_jacobian;

    execute_Solver(exptotal, &result, obj_func);

    const long dim = exptotal[0].test.bench.dim;

    N_Vector predicted_params = New_Serial(dim);
    for (long i = 0; i < dim; ++i)
    {
        NV_Ith_S(predicted_params, i) = result.bestx_value[i];
    }

    destroy_result_data(&result);
    destroyexp(exptotal);
    free(exptotal);

    return predicted_params;
}
