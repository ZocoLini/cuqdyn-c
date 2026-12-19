#include "cuqdyn.h"

#include <data_reader.h>
#include <ess_solver.h>
#include <input/sacess_conf.h>
#include <math.h>
#include <nvector/nvector_serial.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "config.h"
#include "matlab.h"
#include "ode_solver.h"
#include "run_config.h"
#include "sunmatrix/sunmatrix_dense.h"
#include "uq_bands.h"
#ifdef MPI
#include <mpi.h>
#endif

/// Stops every rank. MPI_Abort does not flush stdio, so it is done before.
static void cuqdyn_fatal(const int code)
{
    fflush(NULL);
#ifdef MPI
    int initialized = 0;
    int finalized = 0;
    MPI_Initialized(&initialized);
    MPI_Finalized(&finalized);
    if (initialized && !finalized)
    {
        MPI_Abort(MPI_COMM_WORLD, code);
    }
#endif
    exit(code);
}

#ifdef MPI
/// Size of part `part` when `total` is split into `parts` as evenly as possible, the first parts taking the remainder.
static long share_size(const long total, const long parts, const long part)
{
    return total / parts + (part < total % parts ? 1 : 0);
}

/// Where part `part` of that split starts, 0-based.
static long share_start(const long total, const long parts, const long part)
{
    const long remainder = total % parts;

    return part * (total / parts) + (part < remainder ? part : remainder);
}

typedef struct
{
    long n_groups;
    long group;
} Groups;

static Groups make_groups(const long n_groups, const int nproc, const int rank)
{
    Groups groups;

    groups.n_groups = n_groups;
    groups.group = 0;
    while (rank >= share_start(nproc, groups.n_groups, groups.group) + share_size(nproc, groups.n_groups, groups.group))
    {
        ++groups.group;
    }

    return groups;
}
#endif

SUNContext get_sundials_ctx()
{
    static SUNContext ctx = NULL;

    if (ctx == NULL)
    {
        SUNContext_Create(SUN_COMM_NULL, &ctx);
    }

    return ctx;
}

CuqdynResult *create_cuqdyn_result(void)
{
    // Zeroed, so a field the caller does not set is NULL rather than garbage.
    return calloc(1, sizeof(CuqdynResult));
}
void destroy_cuqdyn_result(CuqdynResult *result)
{
    if (result == NULL)
    {
        return;
    }

    SUNMatDestroy(result->predicted_data_median);
    destroy_uq_bands(&result->fim);
    destroy_uq_bands(&result->hybrid);
    SUNMatDestroy(result->media_tot);
    SUNMatDestroy(result->loo_params);
    SUNMatDestroy(result->resid_loo);

    N_VDestroy(result->predicted_params_median);
    N_VDestroy(result->times);
    N_VDestroy(result->parameters_init);

    free(result->observed_idx);
    free(result);
}

CuqdynResult *cuqdyn_algo(const char *data_file, const char *output_file)
{
    int rank;

#ifdef MPI
    int nproc;
    MPI_Comm_size(MPI_COMM_WORLD, &nproc);
    MPI_Comm_rank(MPI_COMM_WORLD, &rank);
#else
    rank = 0;
#endif
    CuqdynConf *config = get_cuqdyn_conf(get_cuqdyn_context());
    const struct SacessConf *sacess_conf = get_sacess_conf(get_cuqdyn_context());

    CuqdynData data;
    if (read_data_file(data_file, &data) != 0)
    {
        fprintf(stderr, "Error reading data file: %s\n", data_file);
        exit(1);
    }

    // Every rank does the same check, so all of them stop.
    char check_msg[512];
    if (cuqdyn_check_run_config(config, sacess_conf, &data, check_msg, sizeof(check_msg)) != 0)
    {
        fprintf(stderr, "ERROR: invalid configuration for %s: %s\n", data_file, check_msg);
        exit(1);
    }
    bool sacess = false;
#ifdef MPI
    const long n_groups = cuqdyn_fit_groups(&config->parallel, nproc, data.m - 1, check_msg, sizeof(check_msg));
    if (n_groups == 0)
    {
        if (rank == 0)
        {
            fprintf(stderr, "ERROR: %s\n", check_msg);
        }
        destroy_cuqdyn_data(&data);
        return NULL;
    }
    sacess = cuqdyn_uses_sacess(&config->parallel, nproc, n_groups);
    if (rank == 0)
    {
        cuqdyn_print_fit_groups(nproc, data.m - 1, n_groups, sacess, stdout);
    }
#endif
    if (rank == 0)
    {
        cuqdyn_print_config_warnings(sacess_conf, sacess, stderr);
    }

    N_Vector times = data.times;
    TransposedObservedData observed_data = data.observed_data;
    const int n_obs = data.n_obs;
    const long n_states = config->ode_expr.y_count;

    N_Vector scaled_times = N_VNew_Serial(NV_LENGTH_S(times), get_sundials_ctx());

    for (int i = 0; i < NV_LENGTH_S(times); ++i)
    {
        NV_Ith_S(scaled_times, i) = NV_Ith_S(times, i) * config->time_scaling;
    }

    const sunrealtype t0 = NV_Ith_S(scaled_times, 0);
    // Row 1 of the data file has every state, hidden ones included; predictions start there.
    N_Vector initial_condition = New_Serial(NV_LENGTH_S(data.initial_values));
    memcpy(NV_DATA_S(initial_condition), NV_DATA_S(data.initial_values),
           NV_LENGTH_S(data.initial_values) * sizeof(sunrealtype));

    // The cost starts from problem.y0 only if asked to, as the CUQDyn1 scripts do.
    N_Vector estimation_condition = New_Serial(NV_LENGTH_S(initial_condition));
    if (config->estimation_initial_condition == ESTIMATION_IC_Y0)
    {
        memcpy(NV_DATA_S(estimation_condition), config->y0.array, config->y0.len * sizeof(sunrealtype));
    }
    else
    {
        if (config->y0.len != 0 && rank == 0)
        {
            fprintf(stderr, "WARNING: problem.y0 is not used, estimation_initial_condition is \"data\"\n");
        }
        N_VScale(1.0, initial_condition, estimation_condition);
    }

    // observed_data is transposed: rows are measured states, columns time points
    const long n = SM_ROWS_D(observed_data);
    const long m = SM_COLUMNS_D(observed_data);

    SUNMatrix resid_loo = NULL;
    MatrixArray media_matrix = create_matrix_array(m - 1); // We will save transposed matrices inside the array
    SUNMatrix predicted_params_matrix = NULL;
    N_Vector initial_params = New_Serial(config->ode_expr.p_count);

#ifdef MPI
    // Every rank gets the same groups, so it needs no communication.
    const Groups groups = make_groups(n_groups, nproc, rank);
    // The group's first rank leads it and reports to rank 0.
    const int is_leader = rank == share_start(nproc, groups.n_groups, groups.group);
    // Refits of the group and the first of them, 1-based like the loop index.
    const long iterations = share_size(m - 1, groups.n_groups, groups.group);
    const long start_index = share_start(m - 1, groups.n_groups, groups.group) + 1;

    MPI_Comm group_comm;
    MPI_Comm_split(MPI_COMM_WORLD, (int) groups.group, rank, &group_comm);

    // SaCeSS uses every process, and the sequential eSS only the first of each group.
    const bool runs_full_fit = sacess || rank == 0;
    const bool runs_refits = sacess || is_leader;
    const EssComm full_fit_comm = sacess ? MPI_COMM_WORLD : MPI_COMM_SELF;
    const EssComm refit_comm = sacess ? group_comm : MPI_COMM_SELF;

    // With output 1 each group writes its sacess files in its own folder, or the groups would mix them.
    char refit_dir[4096];
    if (sacess_conf->output == 1 && groups.n_groups > 1)
    {
        snprintf(refit_dir, sizeof(refit_dir), "%s/group%ld", output_file, groups.group);
    }
    else
    {
        snprintf(refit_dir, sizeof(refit_dir), "%s", output_file);
    }
#else
    const bool runs_full_fit = true;
    const bool runs_refits = true;
    const EssComm full_fit_comm = ESS_COMM_WORLD;
    const EssComm refit_comm = ESS_COMM_WORLD;
    const char *refit_dir = output_file;
    const int is_leader = 1;
    const long iterations = m - 1;
    const long start_index = 1;
#endif

    if (rank == 0)
    {
        resid_loo = NewDenseMatrix(m, n);
        // One row per leave-one-out refit. It used to have m rows with the
        // first left at zero, which dragged the median and would wreck the
        // covariance the hybrid method takes from this ensemble.
        predicted_params_matrix = NewDenseMatrix(m - 1, config->ode_expr.p_count);
    }

    // The full-data fit.
    if (runs_full_fit)
    {
        N_Vector texp = copy_vector_remove_indices(scaled_times, create_array((long[]) {}, 0));
        SUNMatrix yexp = copy_matrix_remove_rows(observed_data, create_array((long[]) {}, 0));

        N_Vector tmp_initial_condition = copy_vector_remove_indices(estimation_condition, create_array((long[]) {}, 0));

        N_Vector predicted_params = execute_ess_solver(sacess_conf, output_file, texp, yexp, tmp_initial_condition,
                                                       NULL, data.observed_idx, full_fit_comm);

        memcpy(NV_DATA_S(initial_params), NV_DATA_S(predicted_params),
               NV_LENGTH_S(predicted_params) * sizeof(sunrealtype));

        N_VDestroy(predicted_params);
    }

#ifdef MPI
    // Every refit starts from rank 0's fit, whatever the other ranks ended up with.
    MPI_Bcast(NV_DATA_S(initial_params), NV_LENGTH_S(initial_params), MPI_DOUBLE, 0, MPI_COMM_WORLD);
#endif

    N_Vector residuals = New_Serial(n);
    const long end_index = iterations + start_index;

    for (long i = start_index; i < end_index && runs_refits; ++i)
    {
        LongArray indices_to_remove = create_array((long[]) {i + 1}, 1);

        N_Vector texp = copy_vector_remove_indices(scaled_times, indices_to_remove);
        SUNMatrix yexp = copy_matrix_remove_columns(observed_data, indices_to_remove);

        N_Vector tmp_initial_condition = copy_vector_remove_indices(estimation_condition, create_array((long[]) {}, 0));

        N_Vector predicted_params = execute_ess_solver(sacess_conf, refit_dir, texp, yexp, tmp_initial_condition,
                                                       initial_params, data.observed_idx, refit_comm);

        // Only the leader of a group hands the refit on.
        if (!is_leader)
        {
            N_VDestroy(predicted_params);
            continue;
        }

        // Saving the ode solution data obtained with the predicted params
        TransposedStates predicted_obs_states = solve_ode(predicted_params, initial_condition, t0, scaled_times, NULL);
        if (predicted_obs_states == NULL)
        {
            // A refit cannot be dropped: its row would be missing.
            fprintf(stderr, "ERROR: could not integrate the ODE with the parameters refitted without time point %ld\n",
                    i);
            cuqdyn_fatal(1);
        }

        for (int j = 0; j < n_obs; ++j)
        {
            const long state = data.observed_idx[j];
            const sunrealtype observed = SM_ELEMENT_D(observed_data, j, i);
            const sunrealtype predicted = SM_ELEMENT_D(predicted_obs_states, state, i);

            NV_Ith_S(residuals, j) = fabs(observed - predicted);
        }

#ifdef MPI
        long predicted_obs_states_len = SM_COLUMNS_D(predicted_obs_states) * SM_ROWS_D(predicted_obs_states);
        if (rank != 0)
        {
            // Sending
            // Tag 0 is used to send the acutal i (row / time)
            // Tag 1 is used to send the residuals vector
            // Tag 2 is used to send the predicted data matrix
            // Tag 3 is used to send the predicted params vector
            // We also need to send the actual i to the master process
            MPI_Send(&i, 1, MPI_LONG, 0, 0, MPI_COMM_WORLD);
            MPI_Send(NV_DATA_S(residuals), NV_LENGTH_S(residuals), MPI_DOUBLE, 0, 1, MPI_COMM_WORLD);
            MPI_Send(SM_DATA_D(predicted_obs_states), (int) predicted_obs_states_len, MPI_DOUBLE, 0, 2, MPI_COMM_WORLD);
            MPI_Send(NV_DATA_S(predicted_params), NV_LENGTH_S(predicted_params), MPI_DOUBLE, 0, 3, MPI_COMM_WORLD);
        }
        else
        {
#endif
            set_matrix_row(resid_loo, residuals, i, 0, NV_LENGTH_S(residuals));
            matrix_array_set_index(media_matrix, i - 1, predicted_obs_states);
            set_matrix_row(predicted_params_matrix, predicted_params, i - 1, 0, NV_LENGTH_S(predicted_params));
#ifdef MPI
            // Receiving from the leaders of the other groups. Group 0 has the
            // most refits, so rank 0 reaches every step any group does.
            long slaved_index;
            const long step = i - start_index;

            for (long group = 1; group < groups.n_groups; ++group)
            {
                if (step >= share_size(m - 1, groups.n_groups, group))
                {
                    continue;
                }

                const int slave = (int) share_start(nproc, groups.n_groups, group);

                MPI_Recv(&slaved_index, 1, MPI_LONG, slave, 0, MPI_COMM_WORLD, MPI_STATUS_IGNORE);

                // Receriving the residuals of other processes
                MPI_Recv(NV_DATA_S(residuals), NV_LENGTH_S(residuals), MPI_DOUBLE, slave, 1, MPI_COMM_WORLD,
                         MPI_STATUS_IGNORE);
                set_matrix_row(resid_loo, residuals, slaved_index, 0, NV_LENGTH_S(residuals));

                // Receiving the predicted data matrix
                MPI_Recv(SM_DATA_D(predicted_obs_states), (int) predicted_obs_states_len, MPI_DOUBLE, slave, 2,
                         MPI_COMM_WORLD, MPI_STATUS_IGNORE);
                matrix_array_set_index(media_matrix, slaved_index - 1, predicted_obs_states);

                // Receiving the predicted params
                MPI_Recv(NV_DATA_S(predicted_params), NV_LENGTH_S(predicted_params), MPI_DOUBLE, slave, 3,
                         MPI_COMM_WORLD, MPI_STATUS_IGNORE);
                set_matrix_row(predicted_params_matrix, predicted_params, slaved_index - 1, 0,
                               NV_LENGTH_S(predicted_params));
            }
        }
#endif
        if (rank == 0)
        {
            fprintf(stdout, "Iteration %ld of %ld done\n", i - start_index + 1, end_index - start_index);
        }

        N_VDestroy(predicted_params);
        SUNMatDestroy(predicted_obs_states);
    }

    N_VDestroy(residuals);

#ifdef MPI
    MPI_Comm_free(&group_comm);

    printf("%ld iterations of rank %d finalized\n", runs_refits ? iterations : 0L, rank);
#endif

    if (rank != 0)
    {
        N_VDestroy(estimation_condition);
        N_VDestroy(initial_condition);
        N_VDestroy(scaled_times);
        N_VDestroy(initial_params);
        destroy_matrix_array(media_matrix);
        SUNMatDestroy(resid_loo);
        SUNMatDestroy(predicted_params_matrix);
        destroy_cuqdyn_data(&data);
        return NULL;
    }

    // media_matrix is transposed so predicted data median is also transposed
    TransposedStates predicted_data_median = matrix_array_get_median(media_matrix);

    N_Vector predicted_params_median = get_matrix_cols_median(predicted_params_matrix);
    for (int i = 0; i < NV_LENGTH_S(predicted_params_median); ++i) // Parameters are also affected by the time scaling
    {
        NV_Ith_S(predicted_params_median, i) = NV_Ith_S(predicted_params_median, i) * config->time_scaling;
    }

    const double alp = config->alp;

    // The base both varieties start from; neither ends up owning it.
    SUNMatrix q_low_base = NewDenseMatrix(m, n_states);
    SUNMatrix q_up_base = NewDenseMatrix(m, n_states);

    for (long k = 0; k < n_states; ++k)
    {
        SM_ELEMENT_D(q_low_base, 0, k) = NV_Ith_S(initial_condition, k);
        SM_ELEMENT_D(q_up_base, 0, k) = NV_Ith_S(initial_condition, k);
    }

    conformal_bands(media_matrix, resid_loo, data.observed_idx, n_obs, alp, q_low_base, q_up_base);

    /* ---- Delta-method bands for the hidden states ---------------------- */
    UqBands fim_bands = {0};
    UqBands hybrid_bands = {0};
    TransposedStates media_tot = solve_ode(initial_params, initial_condition, t0, scaled_times, NULL);

    if (media_tot == NULL)
    {
        fprintf(stderr, "ERROR: could not solve the ODE at the best-fit parameters\n");
        conformal_only_bands(q_low_base, q_up_base, m, n_states, &fim_bands, &hybrid_bands);
    }
    else if (delta_method_bands(initial_params, estimation_condition, initial_condition, t0, scaled_times, media_tot,
                                observed_data, data.observed_idx, n_obs, predicted_params_matrix, q_low_base, q_up_base,
                                &fim_bands, &hybrid_bands) != 0)
    {
        fprintf(stderr, "ERROR: the delta-method bands are incomplete\n");
    }

    SUNMatDestroy(q_low_base);
    SUNMatDestroy(q_up_base);

    destroy_matrix_array(media_matrix);
    N_VDestroy(estimation_condition);
    N_VDestroy(initial_condition);

    CuqdynResult *result = create_cuqdyn_result();

    result->predicted_data_median = predicted_data_median;
    result->predicted_params_median = predicted_params_median;
    result->fim = fim_bands;
    result->hybrid = hybrid_bands;
    result->media_tot = media_tot;
    result->parameters_init = initial_params;
    result->loo_params = predicted_params_matrix;
    result->resid_loo = resid_loo;
    result->n_obs = n_obs;
    result->n_states = n_states;

    result->times = New_Serial(NV_LENGTH_S(times));
    memcpy(NV_DATA_S(result->times), NV_DATA_S(times), NV_LENGTH_S(times) * sizeof(sunrealtype));

    result->observed_idx = malloc(n_obs * sizeof(int));
    memcpy(result->observed_idx, data.observed_idx, n_obs * sizeof(int));

    N_VDestroy(scaled_times);
    destroy_cuqdyn_data(&data);

    return result;
}

LongArray create_array(long *data, const long len)
{
    LongArray array;
    array.data = data;
    array.len = len;
    return array;
}

LongArray create_empty_array()
{
    LongArray array;
    array.data = NULL;
    array.len = 0;
    return array;
}

long array_get_index(LongArray array, long i) { return array.data[i]; }

MatrixArray create_matrix_array(long len)
{
    MatrixArray array;
    array.len = len;
    array.data = (SUNMatrix *) calloc(len, sizeof(SUNMatrix));
    return array;
}

void destroy_matrix_array(MatrixArray array)
{
    if (array.data == NULL)
    {
        fprintf(stderr, "ERROR: Matrix array data is NULL in function destroy_matrix_array()\n");
        return;
    }

    for (int i = 0; i < array.len; ++i)
    {
        SUNMatDestroy(array.data[i]);
    }

    free((void *) array.data);
}

SUNMatrix matrix_array_get_index(MatrixArray array, long i)
{
    if (i < 0 || i >= array.len)
    {
        printf("ERROR: Index out of bounds in function matrix_array_get_index()\n");
        return NULL;
    }

    if (array.data == NULL)
    {
        fprintf(stderr, "ERROR: Matrix array data is NULL in function matrix_array_get_index()\n");
        return NULL;
    }

    return array.data[i];
}

void matrix_array_set_index(MatrixArray array, long i, SUNMatrix matrix)
{
    if (i < 0 || i >= array.len)
    {
        printf("ERROR: Index out of bounds in function matrix_array_get_index()\n");
        return;
    }

    long rows = SM_ROWS_D(matrix);
    long cols = SM_COLUMNS_D(matrix);

    if (array.data == NULL)
    {
        fprintf(stderr, "ERROR: Matrix array data is NULL in function matrix_array_get_index()\n");
        return;
    }

    array.data[i] = NewDenseMatrix(rows, cols);

    memcpy(SM_DATA_D(array.data[i]), SM_DATA_D(matrix), rows * cols * sizeof(sunrealtype));
}

int compare_sunrealtype(const void *a, const void *b)
{
    double x = *(sunrealtype *) a;
    double y = *(sunrealtype *) b;

    if (x < y)
        return -1;
    if (x > y)
        return 1;
    return 0;
}

SUNMatrix matrix_array_get_median(MatrixArray matrix_array)
{
    SUNMatrix first_matrix = matrix_array_get_index(matrix_array, 0);
    long rows = SM_ROWS_D(first_matrix);
    long cols = SM_COLUMNS_D(first_matrix);

    long max_z = matrix_array.len;

    SUNMatrix medians_matrix = NewDenseMatrix(rows, cols);

    sunrealtype values[max_z];

    for (int i = 0; i < rows; ++i)
    {
        for (int j = 0; j < cols; ++j)
        {
            for (int z = 0; z < max_z; ++z)
            {
                SUNMatrix actual_matrix = matrix_array_get_index(matrix_array, z);
                values[z] = SM_ELEMENT_D(actual_matrix, i, j);
            }

            // Sorting the vector to obtain the median easily
            qsort(values, max_z, sizeof(values[0]), compare_sunrealtype);

            SM_ELEMENT_D(medians_matrix, i, j) =
                    max_z & 0b1 ? values[(max_z - 1) / 2] : (values[max_z / 2 - 1] + values[max_z / 2]) / 2;
        }
    }

    return medians_matrix;
}

N_Vector matrix_array_depth_vector_at(MatrixArray array, long i, long j)
{
    N_Vector vec = New_Serial(array.len);

    for (int k = 0; k < array.len; ++k)
    {
        NV_Ith_S(vec, k) = SM_ELEMENT_D(matrix_array_get_index(array, k), i, j);
    }

    return vec;
}

N_Vector get_matrix_cols_median(SUNMatrix matrix)
{
    long rows = SM_ROWS_D(matrix);
    long cols = SM_COLUMNS_D(matrix);

    N_Vector medians_vector = New_Serial(cols);
    sunrealtype *medians = NV_DATA_S(medians_vector);

    sunrealtype copied_col[rows];

    for (int j = 0; j < cols; ++j)
    {
        for (int i = 0; i < rows; ++i)
        {
            copied_col[i] = SM_ELEMENT_D(matrix, i, j);
        }

        // Sorting the vector to obtain the median easily
        qsort(copied_col, rows, sizeof(copied_col[0]), compare_sunrealtype);

        medians[j] = rows & 0b1 ? copied_col[(rows - 1) / 2] : (copied_col[rows / 2 - 1] + copied_col[rows / 2]) / 2;
    }

    return medians_vector;
}
