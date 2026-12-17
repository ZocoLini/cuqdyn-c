#include <assert.h>
#include <config.h>
#include <cuqdyn.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <sunmatrix/sunmatrix_dense.h>

#ifdef MPI
#include <mpi.h>
#endif

#include "data_reader.h"
#include "ess_solver.h"
#include "example_files.h"
#include "matlab.h"
#include "nvector/nvector_serial.h"

#define OUTPUT_PATH "ess_output"
#define MAX_PARAMETERS 8

#define PARAMETER_TOLERANCE 1

/*
 * saCeSS splits maxevaluation over the ranks of a run, so 17 or 32 ranks on one
 * of these small problems leave each island too few evaluations to reach the
 * expected parameters. Under MPI each group of up to this many ranks solves the
 * scenarios on its own instead, which still runs saCeSS (and the sequential eSS
 * on a last group of one or two ranks).
 */
#define RANKS_PER_GROUP 3

#ifdef MPI
/*
 * Takes the place of the MPI function in the whole program, sacess included, to
 * check that a run leaves no message behind in the communicator it frees. Open
 * MPI gives the context id of that communicator to the next one, and the message
 * would reach the next run.
 */
int MPI_Comm_free(MPI_Comm *comm)
{
    int pending = 0;

    // The messages of the other ranks may take a moment to show up.
    PMPI_Barrier(*comm);
    for (int i = 0; i < 1000 && !pending; ++i)
    {
        PMPI_Iprobe(MPI_ANY_SOURCE, MPI_ANY_TAG, *comm, &pending, MPI_STATUS_IGNORE);
    }
    assert(!pending);

    return PMPI_Comm_free(comm);
}
#endif

typedef struct
{
    const char *model;
    const char *description;

    sunrealtype expected[MAX_PARAMETERS];

    int n_parameters;
} Scenario;

static const Scenario SCENARIOS[] = {
        {"lotka-volterra", "Lotka-Volterra", {0.5, 0.02, 0.02, 0.5}, 4},
        {"logistic", "Logistic Model", {0.1, 102}, 2},
        {"alpha-pinene", "Alpha-Pinene", {5.93e-5, 2.96e-5, 2.05e-5, 2.75e-5, 4.00e-5}, 5},
};

static const int N_SCENARIOS = sizeof(SCENARIOS) / sizeof(SCENARIOS[0]);

static void run_scenario(const Scenario *scenario, const EssComm comm)
{
    CuqDynContext context = init_cuqdyn_context_from_file(example_conf(scenario->model));

    CuqdynData data;
    assert(read_data_file(example_data(scenario->model), &data) == 0);

    N_Vector texp = data.times;
    SUNMatrix yexp = data.observed_data;
    N_Vector initial_values = copy_matrix_column(yexp, 0, 0, SM_ROWS_D(yexp));

    N_Vector xbest = execute_ess_solver(example_sacess_conf(scenario->model), OUTPUT_PATH, texp, yexp, initial_values,
                                        NULL, data.observed_idx, comm);

    int ok = 1;
    for (int i = 0; i < scenario->n_parameters; ++i)
    {
        ok = ok && fabs(NV_Ith_S(xbest, i) - scenario->expected[i]) < PARAMETER_TOLERANCE;
    }
    if (!ok)
    {
        fprintf(stderr, "%s: parameters off by more than %g:", scenario->description, (double) PARAMETER_TOLERANCE);
        for (int i = 0; i < scenario->n_parameters; ++i)
        {
            fprintf(stderr, " %g (expected %g)", NV_Ith_S(xbest, i), scenario->expected[i]);
        }
        fprintf(stderr, "\n");
    }
    assert(ok);

    N_VDestroy(xbest);

    N_VDestroy(data.initial_values);
    free(data.observed_idx);

    destroy_cuqdyn_context(context);
}

int main(int argc, char **argv)
{
    int rank = 0;

#ifdef MPI
    MPI_Init(&argc, &argv);
    MPI_Comm_rank(MPI_COMM_WORLD, &rank);

    MPI_Comm group_comm;
    MPI_Comm_split(MPI_COMM_WORLD, rank / RANKS_PER_GROUP, rank, &group_comm);
#else
    (void) argc;
    (void) argv;
    const EssComm group_comm = ESS_COMM_WORLD;
#endif

    for (int i = 0; i < N_SCENARIOS; ++i)
    {
        run_scenario(&SCENARIOS[i], group_comm);

        if (rank == 0)
        {
            printf("\tTest %d passed %s\n", i + 1, SCENARIOS[i].description);
        }
    }

#ifdef MPI
    MPI_Comm_free(&group_comm);
    MPI_Finalize();
#endif

    return 0;
}
